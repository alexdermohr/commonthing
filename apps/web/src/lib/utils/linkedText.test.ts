import { describe, expect, it } from "vitest";
import { linkedText } from "./linkedText";

describe("linkedText", () => {
  it("keeps every character and links only web addresses", () => {
    const text =
      "Siehe https://example.org/a?b=1, dazu (http://example.org/c). Und javascript:alert(1)";
    const parts = linkedText(text);
    expect(parts.map((part) => part.text).join("")).toBe(text);
    expect(parts.flatMap((part) => part.href ?? [])).toEqual([
      "https://example.org/a?b=1",
      "http://example.org/c",
    ]);
  });

  it("keeps brackets that belong to the address", () => {
    expect(linkedText("https://example.org/Knoten_(Handwerk)")).toEqual([
      {
        text: "https://example.org/Knoten_(Handwerk)",
        href: "https://example.org/Knoten_(Handwerk)",
      },
    ]);
  });

  it("leaves text without an address alone", () => {
    expect(linkedText("Nur Text")).toEqual([{ text: "Nur Text" }]);
    expect(linkedText("https://")).toEqual([{ text: "https://" }]);
  });
});
