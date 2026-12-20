import type { EventTime } from "$lib/map/types";

export function localMinute(stamp?: string): string {
  if (!stamp) return "";
  const d = new Date(stamp);
  if (!Number.isFinite(d.getTime())) return "";
  return new Date(d.getTime() - d.getTimezoneOffset() * 60000)
    .toISOString()
    .slice(0, 16);
}

// Browser datetime-local has no offset. Never silently normalize a missing
// hour in spring or pick one of two matching hours in autumn.
function parseLocal(input: string, original?: string) {
  if (original && localMinute(original) === input) return original;
  if (!/^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(input)) return;
  const d = new Date(input);
  if (!Number.isFinite(d.getTime()) || localMinute(d.toISOString()) !== input)
    return;
  const shift =
    new Date(d.getTime() + 86400000).getTimezoneOffset() -
    d.getTimezoneOffset();
  if (
    shift > 0 &&
    localMinute(new Date(d.getTime() + shift * 60000).toISOString()) === input
  )
    return;
  return d.toISOString();
}

export function eventInput(
  from: string,
  until: string,
  previous?: EventTime,
): { time: EventTime | null; error: string } {
  if (!from && !until) return { time: null, error: "" };
  if (!from) return { time: null, error: "Bitte zuerst den Beginn angeben." };
  const start = parseLocal(from, previous?.start);
  const end = until ? parseLocal(until, previous?.end) : undefined;
  if (!start || (until && !end))
    return {
      time: null,
      error:
        "Diese Ortszeit fehlt oder kommt doppelt vor. Bitte eine eindeutige Uhrzeit wählen.",
    };
  if (end && Date.parse(end) <= Date.parse(start))
    return { time: null, error: "Das Ende muss nach dem Beginn liegen." };
  return { time: end ? { start, end } : { start }, error: "" };
}

export function eventLabel(time?: EventTime) {
  if (
    !time ||
    !localMinute(time.start) ||
    (time.end &&
      (!localMinute(time.end) ||
        Date.parse(time.end) <= Date.parse(time.start)))
  )
    return "Termin nicht separat angegeben";
  const fmt = new Intl.DateTimeFormat("de-DE", {
    weekday: "short",
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    timeZoneName: "short",
  });
  return time.end
    ? fmt.formatRange(new Date(time.start), new Date(time.end))
    : fmt.format(new Date(time.start));
}
