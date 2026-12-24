import { beforeEach, describe, expect, it, vi } from "vitest";

const stored = vi.hoisted(() => new Map<string, string>());
vi.mock("$lib/auth/sensitiveSession", () => ({
  sensitiveSession: {
    read: (_account: string, key: string) => stored.get(key) ?? null,
    write: (_account: string, key: string, value: string) =>
      !!stored.set(key, value),
    remove: (_account: string, key: string) => stored.delete(key),
  },
}));

import { forgetDraft, keepDraft, readDraft } from "./conversationDrafts";

const key = "weltgewebe:conversation-drafts:a";

describe("conversationDrafts", () => {
  beforeEach(() => stored.clear());

  it("keeps drafts apart and leaves nothing behind once all are gone", () => {
    keepDraft("a", "one", { content: "1" });
    keepDraft("a", "two", { content: "2" });
    keepDraft("a", "one", null);
    expect(readDraft("a", "one")).toBeNull();
    expect(readDraft("a", "two")).toEqual({ content: "2" });
    keepDraft("a", "two", null);
    expect(stored.has(key)).toBe(false);
  });

  it("drops the least recently written draft beyond twenty", () => {
    for (let index = 0; index < 20; index += 1)
      keepDraft("a", `room-${index}`, { index });
    keepDraft("a", "room-0", { index: "again" });
    keepDraft("a", "room-20", { index: 20 });
    expect(readDraft("a", "room-0")).toEqual({ index: "again" });
    expect(readDraft("a", "room-1")).toBeNull();
    expect(readDraft("a", "room-20")).toEqual({ index: 20 });
  });

  it("forgets only what was sent, not what replaced it", () => {
    keepDraft("a", "room", { content: "newer" });
    forgetDraft("a", "room", { content: "sent" });
    expect(readDraft("a", "room")).toEqual({ content: "newer" });
    forgetDraft("a", "room", { content: "newer" });
    expect(readDraft("a", "room")).toBeNull();
  });

  it("starts empty when the stored value is damaged", () => {
    stored.set(key, "[");
    expect(readDraft("a", "room")).toBeNull();
    stored.set(key, "[1]");
    keepDraft("a", "room", { content: "x" });
    expect(readDraft("a", "room")).toEqual({ content: "x" });
  });
});
