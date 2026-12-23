import { describe, expect, it } from "vitest";
import { dayKey, formatDay, formatRecent } from "./conversationTime";

const now = new Date(2026, 11, 23, 15, 0);
const at = (...parts: [number, number, number, number?]) =>
  new Date(...parts).toISOString();

describe("conversationTime", () => {
  it("names nearby days and dates older ones", () => {
    expect(formatDay(at(2026, 11, 23, 0), now)).toBe("Heute");
    expect(formatDay(at(2026, 11, 22, 23), now)).toBe("Gestern");
    expect(formatDay(at(2026, 11, 1), now)).toBe("Dienstag, 1. Dezember");
    expect(formatDay(at(2025, 11, 23), now)).toBe("23. Dezember 2025");
    expect(formatDay("unbekannt", now)).toBe("");
  });

  it("shows the time only for today", () => {
    expect(formatRecent(at(2026, 11, 23, 9), now)).toBe("09:00");
    expect(formatRecent(at(2026, 11, 22, 9), now)).toBe("Gestern");
  });

  it("groups by local calendar day", () => {
    expect(dayKey(at(2026, 11, 23, 0))).toBe(dayKey(at(2026, 11, 23, 23)));
    expect(dayKey(at(2026, 11, 22, 23))).not.toBe(dayKey(at(2026, 11, 23, 0)));
  });
});
