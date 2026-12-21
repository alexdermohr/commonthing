import { afterEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";
import { minuteClock } from "./minuteClock";

describe("minuteClock", () => {
  afterEach(() => vi.useRealTimers());

  it("advances on each full minute while subscribed", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2027-03-10T17:59:30Z"));
    const seen: string[] = [];
    const stop = minuteClock.subscribe((d) => seen.push(d.toISOString()));
    vi.advanceTimersByTime(30_000);
    vi.advanceTimersByTime(60_000);
    stop();
    expect(seen).toEqual([
      "2027-03-10T17:59:30.000Z",
      "2027-03-10T18:00:00.000Z",
      "2027-03-10T18:01:00.000Z",
    ]);
    expect(vi.getTimerCount()).toBe(0);
    expect(get(minuteClock)).toBeInstanceOf(Date);
  });
});
