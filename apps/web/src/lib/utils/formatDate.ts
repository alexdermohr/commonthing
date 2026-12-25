const FALLBACK = "Unbekannt";
const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/;

const DAY: Intl.DateTimeFormatOptions = {
  day: "numeric",
  month: "long",
  year: "numeric",
};
const formatDay = new Intl.DateTimeFormat("de-DE", DAY);
// A bare calendar date names a day, not a moment: never shift it by time zone.
const formatCalendarDate = new Intl.DateTimeFormat("de-DE", {
  ...DAY,
  timeZone: "UTC",
});
const formatMoment = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "long",
  timeStyle: "short",
});

function parse(iso: string | undefined | null): Date | null {
  const date = new Date(iso ?? "");
  return Number.isNaN(date.getTime()) ? null : date;
}

/** The one written form of a day: "11. Juli 2026". */
export function formatDate(iso: string | undefined | null): string {
  const date = parse(iso);
  if (!date) return FALLBACK;
  return (DATE_ONLY.test(iso ?? "") ? formatCalendarDate : formatDay).format(
    date,
  );
}

/** The one written form of a moment: "11. Juli 2026 um 13:11". */
export function formatDateTime(iso: string | undefined | null): string {
  const date = parse(iso);
  return date ? formatMoment.format(date) : FALLBACK;
}
