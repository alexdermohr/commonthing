const TIME = new Intl.DateTimeFormat("de-DE", {
  hour: "2-digit",
  minute: "2-digit",
});
const DAY = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
});
const DAY_WITH_YEAR = new Intl.DateTimeFormat("de-DE", {
  day: "numeric",
  month: "long",
  year: "numeric",
});

function startOfDay(date: Date): number {
  return new Date(
    date.getFullYear(),
    date.getMonth(),
    date.getDate(),
  ).getTime();
}

/** Local calendar day, used to group contributions. */
export function dayKey(iso: string): number {
  return startOfDay(new Date(iso));
}

export function formatTime(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "" : TIME.format(date);
}

export function formatDay(iso: string, now = new Date()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const days = Math.round((startOfDay(now) - startOfDay(date)) / 86_400_000);
  if (days === 0) return "Heute";
  if (days === 1) return "Gestern";
  return (
    date.getFullYear() === now.getFullYear() ? DAY : DAY_WITH_YEAR
  ).format(date);
}

/** Time for today, otherwise the day: enough to judge how recent something is. */
export function formatRecent(iso: string, now = new Date()): string {
  const day = formatDay(iso, now);
  return day === "Heute" ? formatTime(iso) : day;
}
