import {
  compareApiTimestamps,
  type ConversationAspect,
  type ConversationMessage,
} from "$lib/api/nodeConversation";

export function hasAspect(
  message: ConversationMessage,
  aspect: ConversationAspect,
): boolean {
  return aspect === "einwand"
    ? message.references.some(({ kind }) => kind === "wendet_ein_gegen")
    : message.purpose === aspect;
}

/** Joins two lists in reading order; the later state of a message wins. */
export function mergeMessages(
  messages: ConversationMessage[],
  incoming: ConversationMessage[],
): ConversationMessage[] {
  const merged = new Map(messages.map((message) => [message.id, message]));
  for (const message of incoming) {
    const current = merged.get(message.id);
    if (
      !current ||
      compareApiTimestamps(message.updated_at, current.updated_at) >= 0
    )
      merged.set(message.id, message);
  }
  return [...merged.values()].sort(
    (left, right) =>
      compareApiTimestamps(left.created_at, right.created_at) ||
      left.id.localeCompare(right.id),
  );
}

/**
 * Applies reported changes to the loaded part of a conversation. Without the
 * complete history, a change further back would leave a hole and is left out.
 */
export function applyMessageChanges(
  messages: ConversationMessage[],
  changes: ConversationMessage[],
  view: { aspect: ConversationAspect | null; complete: boolean },
): ConversationMessage[] {
  if (!changes.length) return messages;
  const { aspect, complete } = view;
  const known = new Set(messages.map((message) => message.id));
  const oldest = messages[0];
  const merged = mergeMessages(
    messages,
    changes.filter(
      (message) =>
        known.has(message.id) ||
        complete ||
        !oldest ||
        compareApiTimestamps(message.created_at, oldest.created_at) >= 0,
    ),
  );
  const changed = new Map(changes.map((message) => [message.id, message]));
  return merged
    .filter((message) => !aspect || hasAspect(message, aspect))
    .map((message) => {
      if (!message.references.some((item) => changed.has(item.message_id)))
        return message;
      // The quoted passage must disappear together with its contribution.
      const references = message.references.map((reference) => {
        const target = changed.get(reference.message_id);
        if (!target) return reference;
        if (target.deleted_at)
          return { ...reference, state: "removed" as const, excerpt: null };
        return target.revision > reference.revision
          ? { ...reference, state: "changed" as const }
          : reference;
      });
      return { ...message, references };
    });
}
