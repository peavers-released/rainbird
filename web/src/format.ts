import type { Program } from "./api";

/** "just now", "40 s ago", "3 min ago": how old a reading is. */
export function age(readAt: number, now: number): string {
  const seconds = Math.max(0, Math.round(now / 1000 - readAt));
  if (seconds < 10) return "just now";
  if (seconds < 60) return `${seconds} s ago`;
  return `${Math.floor(seconds / 60)} min ago`;
}

export function days(n: number): string {
  return n === 1 ? "1 day" : `${n} days`;
}

const DAY_NAMES: Record<string, string> = {
  sun: "Sundays",
  mon: "Mondays",
  tue: "Tuesdays",
  wed: "Wednesdays",
  thu: "Thursdays",
  fri: "Fridays",
  sat: "Saturdays",
};

/** "a", "a and b", "a, b and c". */
function and(items: string[]): string {
  return items.length < 2 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`;
}

type Timing = Pick<Program, "frequency" | "weekdays" | "every_days" | "starts">;

/** The days a program waters: "Wednesdays and Saturdays", "Every 3 days". */
function on(p: Timing): string {
  return p.frequency === "weekdays"
    ? p.weekdays.length === 7
      ? "Every day"
      : and(p.weekdays.map((d) => DAY_NAMES[d] ?? d))
    : p.frequency === "every_n_days"
      ? (p.every_days ?? 1) === 1
        ? "Every day"
        : `Every ${days(p.every_days ?? 1)}`
      : p.frequency === "odd_days"
        ? "Odd days"
        : p.frequency === "even_days"
          ? "Even days"
          : "Off";
}

/** When a program waters: "Fridays at 06:00 and 08:00". */
export function when(p: Timing): string {
  return p.starts.length > 0 ? `${on(p)} at ${and(p.starts)}` : on(p);
}

const MONTH_NAMES = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "2026-11-20" as "Nov 20". */
export function day(iso: string): string {
  const [, m, d] = iso.split("-").map(Number);
  return m >= 1 && m <= 12 && d ? `${MONTH_NAMES[m - 1]} ${d}` : iso;
}

/** "45 min", "2 h", "1 h 57 min". */
export function duration(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (h === 0) return `${m} min`;
  return m === 0 ? `${h} h` : `${h} h ${m} min`;
}

/**
 * What a whole schedule waters, programs on the same days told together:
 * "Fridays at 06:00, 08:00 and 19:00".
 */
export function summary(programs: Program[]): string {
  const byDays = new Map<string, Set<string>>();
  for (const p of programs.filter((p) => p.active)) {
    const starts = byDays.get(on(p)) ?? new Set<string>();
    p.starts.forEach((s) => starts.add(s));
    byDays.set(on(p), starts);
  }
  if (byDays.size === 0) return "No watering";
  return [...byDays]
    .map(([days, starts]) => (starts.size > 0 ? `${days} at ${and([...starts].sort())}` : days))
    .join("; ");
}

const WEEKDAY_NAMES = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** A day as people say it from `today`: "Today", "Tomorrow", "Wednesday", or "Wed Dec 16" past a week. */
export function dayName(date: Date, today: Date): string {
  const start = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diff = Math.round((start(date) - start(today)) / 86_400_000);
  if (diff === 0) return "Today";
  if (diff === 1) return "Tomorrow";
  if (diff > 1 && diff < 7) return WEEKDAY_NAMES[date.getDay()];
  return `${WEEKDAY_NAMES[date.getDay()].slice(0, 3)} ${MONTH_NAMES[date.getMonth()]} ${date.getDate()}`;
}

/** Unix seconds as "Dec 5, 19:04". */
export function moment(unix: number): string {
  const d = new Date(unix * 1000);
  const hhmm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  return `${MONTH_NAMES[d.getMonth()]} ${d.getDate()}, ${hhmm}`;
}
