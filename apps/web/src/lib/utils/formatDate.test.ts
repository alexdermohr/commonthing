import { describe, it, expect } from "vitest";
import { formatDate, formatDateTime } from "./formatDate";

describe("formatDate", () => {
  it("returns the fallback for nullish or malformed input", () => {
    for (const value of [undefined, null, "", "not-a-date"]) {
      expect(formatDate(value)).toBe("Unbekannt");
      expect(formatDateTime(value)).toBe("Unbekannt");
    }
  });

  it("writes a moment as its local day", () => {
    const lateEvening = new Date(2026, 4, 26, 23, 30).toISOString();
    const earlyMorning = new Date(2026, 4, 27, 0, 30).toISOString();
    expect(formatDate(lateEvening)).toBe("26. Mai 2026");
    expect(formatDate(earlyMorning)).toBe("27. Mai 2026");
  });

  it("never shifts a bare calendar date", () => {
    expect(formatDate("2026-01-02")).toBe("2. Januar 2026");
  });

  it("writes a moment without seconds", () => {
    expect(formatDateTime(new Date(2026, 4, 26, 9, 5, 42).toISOString())).toBe(
      "26. Mai 2026 um 09:05",
    );
  });
});
