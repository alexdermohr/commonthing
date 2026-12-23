import { describe, expect, it } from "vitest";
import type { ConversationMessage } from "$lib/api/nodeConversation";
import { applyMessageChanges, mergeMessages } from "./conversationMessages";

function message(
  minute: number,
  changes: Partial<ConversationMessage> = {},
): ConversationMessage {
  const at = `2026-12-23T10:${String(minute).padStart(2, "0")}:00Z`;
  return {
    id: `beitrag-${minute}`,
    conversation_id: "raum",
    author_account_id: "garnrolle",
    author_title: "Mira",
    content: `Beitrag ${minute}`,
    created_at: at,
    updated_at: at,
    deleted_at: null,
    revision: 1,
    revised_at: null,
    purpose: null,
    removed_by: null,
    references: [],
    ...changes,
  };
}
const ids = (messages: ConversationMessage[]) => messages.map(({ id }) => id);
const everything = { aspect: null, from: null };

describe("mergeMessages", () => {
  it("keeps reading order and never goes back to an older state", () => {
    const edited = message(2, {
      content: "neu",
      updated_at: "2026-12-23T10:30:00Z",
    });
    const merged = mergeMessages(
      [edited, message(3)],
      [message(2), message(1)],
    );
    expect(ids(merged)).toEqual(["beitrag-1", "beitrag-2", "beitrag-3"]);
    expect(merged[1].content).toBe("neu");
  });
});

describe("applyMessageChanges", () => {
  it("leaves out changes before the loaded part, which would hide a hole", () => {
    const loaded = [message(10), message(11)];
    const changes = [message(2), message(12)];
    expect(
      ids(
        applyMessageChanges(loaded, changes, {
          aspect: null,
          from: loaded[0],
        }),
      ),
    ).toEqual(["beitrag-10", "beitrag-11", "beitrag-12"]);
    expect(ids(applyMessageChanges(loaded, changes, everything))).toEqual([
      "beitrag-2",
      "beitrag-10",
      "beitrag-11",
      "beitrag-12",
    ]);
  });

  it("still takes changes after the loaded start when that one is hidden", () => {
    const start = message(10, { purpose: "frage" });
    const last = message(20, { purpose: "frage" });
    const view = { aspect: "frage" as const, from: start };
    const later = { updated_at: "2026-12-23T11:00:00Z" };
    const without = applyMessageChanges(
      [start, last],
      [message(10, later)],
      view,
    );
    expect(ids(without)).toEqual(["beitrag-20"]);
    const next = applyMessageChanges(
      without,
      [
        message(15, { purpose: "frage", ...later }),
        message(5, { purpose: "frage", ...later }),
      ],
      view,
    );
    expect(ids(next)).toEqual(["beitrag-15", "beitrag-20"]);
  });

  it("removes a quoted passage together with its contribution", () => {
    const objection = message(5, {
      references: [
        {
          kind: "wendet_ein_gegen",
          message_id: "beitrag-1",
          revision: 1,
          state: "current",
          author_title: "Mira",
          excerpt: "Beitrag 1",
        },
      ],
    });
    const later = "2026-12-23T11:00:00Z";
    const [, edited] = applyMessageChanges(
      [message(1), objection],
      [message(1, { revision: 2, updated_at: later })],
      everything,
    );
    expect(edited.references[0]).toMatchObject({
      state: "changed",
      excerpt: "Beitrag 1",
    });
    const [, removed] = applyMessageChanges(
      [message(1), objection],
      [message(1, { content: null, deleted_at: later, updated_at: later })],
      everything,
    );
    expect(removed.references[0]).toMatchObject({
      state: "removed",
      excerpt: null,
    });
  });

  it("keeps a narrowed view narrow", () => {
    const view = { aspect: "frage" as const, from: null };
    const question = message(1, { purpose: "frage" });
    const next = applyMessageChanges(
      [question],
      [
        message(1, { updated_at: "2026-12-23T11:00:00Z" }),
        message(2),
        message(3, { purpose: "frage" }),
      ],
      view,
    );
    expect(ids(next)).toEqual(["beitrag-3"]);
  });
});
