import { describe, expect, it } from "vitest";
import { repeatableKeys } from "./operationKey";

describe("repeatableKeys", () => {
  it("keeps the key for a repeated request until it is changed or confirmed", () => {
    const { keyFor, forget } = repeatableKeys();
    const first = keyFor(["Titel", "Text"]);
    expect(keyFor(["Titel", "Text"])).toBe(first);
    const second = keyFor(["Titel", "Neuer Text"]);
    expect(second).not.toBe(first);
    forget();
    expect(keyFor(["Titel", "Neuer Text"])).not.toBe(second);
  });
});
