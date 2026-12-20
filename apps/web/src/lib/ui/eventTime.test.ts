import { describe, expect, it } from "vitest";
import { eventInput, eventLabel, localMinute } from "./eventTime";

describe("event times", () => {
  it("keeps the original instant and converts device-local input", () => {
    const original = { start: "2027-04-04T07:30:12Z" };
    const from = localMinute(original.start);
    expect(eventInput(from, "", original).time).toEqual(original);
    const fresh = eventInput(from, "").time;
    expect(localMinute(fresh?.start)).toBe(from);
    expect(fresh?.end).toBeUndefined();
    expect(eventLabel(fresh!)).toContain("2027");
  });
  it("distinguishes no date from a missing start, an impossible date and a reversed interval", () => {
    expect(eventInput("", "")).toEqual({ time: null, error: "" });
    expect(eventLabel()).toContain("nicht separat angegeben");
    expect(
      eventLabel({
        start: "2027-01-21T18:00:00Z",
        end: "2027-01-21T16:00:00Z",
      }),
    ).toContain("nicht separat angegeben");
    const start = "2027-02-20T14:30";
    for (const [a, b] of [
      ["", start],
      ["2027-02-30T14:30", ""],
      [start, start],
      [start, "2027-02-19T23:59"],
    ])
      expect(eventInput(a, b).error).toBeTruthy();
    expect(eventInput(start, "2027-02-21T00:15").time?.end).toBeTruthy();
  });
});
