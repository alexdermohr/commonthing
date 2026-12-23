import { describe, expect, it } from "vitest";
import { repeatableKeys } from "./operationKey";

describe("repeatableKeys", () => {
  it("keeps the key for a repeated request and changes it with the request", () => {
    const keyFor = repeatableKeys();
    const first = keyFor(["Titel", "Text"]);
    expect(keyFor(["Titel", "Text"])).toBe(first);
    const second = keyFor(["Titel", "Neuer Text"]);
    expect(second).not.toBe(first);
    expect(repeatableKeys()(["Titel", "Neuer Text"])).not.toBe(second);
  });
});
