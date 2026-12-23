import type {
  AspectCounts,
  ConversationMessage,
} from "../../src/lib/api/nodeConversation";

/** What a contribution carries besides its text, author and times. */
export const PLAIN: Pick<
  ConversationMessage,
  "revision" | "revised_at" | "purpose" | "removed_by" | "references"
> = {
  revision: 1,
  revised_at: null,
  purpose: null,
  removed_by: null,
  references: [],
};

export function countAspects(
  messages: Partial<ConversationMessage>[],
): AspectCounts {
  const count = (test: (message: Partial<ConversationMessage>) => unknown) =>
    messages.filter(test).length;
  return {
    frage: count(({ purpose }) => purpose === "frage"),
    quelle: count(({ purpose }) => purpose === "quelle"),
    einwand: count(({ references }) =>
      references?.some(({ kind }) => kind === "wendet_ein_gegen"),
    ),
  };
}
