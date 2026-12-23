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

function inReadingOrder(
  left: ConversationMessage,
  right: ConversationMessage,
): number {
  return (
    compareApiTimestamps(left.created_at, right.created_at) ||
    left.id.localeCompare(right.id)
  );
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
  return [...merged.values()].sort(inReadingOrder);
}

/**
 * Applies reported changes to the loaded part of a conversation. It starts at
 * `from`, the oldest contribution the server returned, even when that one is no
 * longer shown; without `from` everything is loaded. A change further back
 * would leave a hole and is left out until its page is read.
 */
export function applyMessageChanges(
  messages: ConversationMessage[],
  changes: ConversationMessage[],
  view: {
    aspect: ConversationAspect | null;
    from: ConversationMessage | null;
  },
): ConversationMessage[] {
  if (!changes.length) return messages;
  const { aspect, from } = view;
  const known = new Set(messages.map((message) => message.id));
  const merged = mergeMessages(
    messages,
    changes.filter(
      (message) =>
        !from || known.has(message.id) || inReadingOrder(message, from) >= 0,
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
