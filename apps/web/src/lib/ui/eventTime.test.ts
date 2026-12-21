import { describe, expect, it } from "vitest";
import { eventInput, eventLabel, eventPhase, localMinute } from "./eventTime";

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

describe("event phase", () => {
  const at = (local: string) => new Date(local);
  const start = at("2027-03-10T17:00").toISOString();
  const end = at("2027-03-10T19:00").toISOString();

  it("separates upcoming, running and past events with an end", () => {
    const time = { start, end };
    expect(eventPhase(time, at("2027-03-10T16:59"))).toBe("upcoming");
    expect(eventPhase(time, at("2027-03-10T18:00"))).toBe("running");
    expect(eventPhase(time, at("2027-03-10T19:00"))).toBe("past");
    expect(eventLabel(time, at("2027-03-09T12:00"))).not.toMatch(
      /Heute|Vorbei|Läuft/,
    );
    expect(eventLabel(time, at("2027-03-10T09:00"))).toMatch(/^Heute · /);
    expect(eventLabel(time, at("2027-03-10T18:00"))).toMatch(
      /^Läuft gerade · /,
    );
    expect(eventLabel(time, at("2027-03-11T08:00"))).toMatch(/^Vorbei · /);
  });

  it("treats an event without end as current for the rest of its day", () => {
    const time = { start };
    expect(eventPhase(time, at("2027-03-10T23:59"))).toBe("running");
    expect(eventLabel(time, at("2027-03-10T23:59"))).toMatch(/^Heute · /);
    expect(eventPhase(time, at("2027-03-11T00:00"))).toBe("past");
  });

  it("gives no phase for missing or invalid times", () => {
    expect(eventPhase()).toBeUndefined();
    expect(eventPhase({ start: end, end: start })).toBeUndefined();
    expect(eventLabel(undefined, at("2027-03-10T12:00"))).toBe(
      "Termin nicht separat angegeben",
    );
  });
});
