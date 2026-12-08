import type { Program, ProgramChange } from "./api";

/**
 * A program being edited, and what the editor says about it before it goes
 * to the controller. The api checks again (api/src/schedule.rs `plan`): these
 * checks are here so the page can say what is wrong as you type.
 */

export const WEEKDAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"] as const;
/** As api/src/schedule.rs: at most four starts, up to six hours a zone, every 1 to 14 days. */
export const MAX_STARTS = 4;
export const MAX_RUN_MINUTES = 360;
export const MAX_CYCLE_DAYS = 14;

export type Frequency = ProgramChange["frequency"];

export interface Draft {
  frequency: Frequency;
  weekdays: string[];
  everyDays: number;
  /** "HH:MM", as typed; empty while a new one is being filled in. */
  starts: string[];
  /** Minutes per start for every wired zone; 0 leaves it out. */
  minutes: Record<number, number>;
}

/** A new program: weekdays, none ticked, no starts, no zones. */
export function blankDraft(wired: number[]): Draft {
  const minutes: Record<number, number> = {};
  for (const zone of wired) minutes[zone] = 0;
  return { frequency: "weekdays", weekdays: [], everyDays: 2, starts: ["06:00"], minutes };
}

/** A program as the editor starts from it. One the controller marks off starts as weekdays with none ticked. */
export function draftOf(p: Program, wired: number[]): Draft {
  const minutes: Record<number, number> = {};
  for (const zone of wired) minutes[zone] = 0;
  for (const r of p.run_times) minutes[r.zone] = r.minutes;
  return {
    frequency: p.frequency === "off" ? "weekdays" : p.frequency,
    weekdays: p.frequency === "weekdays" ? [...p.weekdays] : [],
    everyDays: p.every_days ?? 2,
    starts: [...p.starts],
    minutes,
  };
}

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

/** The start times that read as times, earliest first, each once. */
function cleanStarts(starts: string[]): string[] {
  return [...new Set(starts.filter((s) => TIME.test(s)))].sort();
}

/** What `PUT /api/runs/{id}` takes for a draft. */
export function changeOf(d: Draft): ProgramChange {
  return {
    frequency: d.frequency,
    ...(d.frequency === "weekdays" ? { weekdays: WEEKDAYS.filter((w) => d.weekdays.includes(w)) } : {}),
    ...(d.frequency === "every_n_days" ? { every_days: d.everyDays } : {}),
    starts: cleanStarts(d.starts),
    run_times: Object.entries(d.minutes)
      .map(([zone, minutes]) => ({ zone: Number(zone), minutes }))
      .filter((r) => r.minutes > 0)
      .sort((a, b) => a.zone - b.zone),
  };
}

export function sameChange(a: Draft, b: Draft): boolean {
  return JSON.stringify(changeOf(a)) === JSON.stringify(changeOf(b));
}

/** What stops a draft from being saved. */
export function errors(d: Draft): string[] {
  const out: string[] = [];
  const typed = d.starts.filter((s) => s !== "");
  if (typed.some((s) => !TIME.test(s))) out.push("A start time does not read as a time, such as 06:00.");
  if (new Set(typed).size !== typed.length) out.push("A start time is listed twice.");
  if (typed.length > MAX_STARTS) out.push(`A program has at most ${MAX_STARTS} start times.`);
  if (Object.values(d.minutes).some((m) => !Number.isInteger(m) || m < 0 || m > MAX_RUN_MINUTES))
    out.push(`Run times are whole minutes, 0 to ${MAX_RUN_MINUTES}.`);
  if (d.frequency === "every_n_days" && !(Number.isInteger(d.everyDays) && d.everyDays >= 1 && d.everyDays <= MAX_CYCLE_DAYS))
    out.push(`Every 1 to ${MAX_CYCLE_DAYS} days.`);
  return out;
}

/** Why a draft that saves would still never water. */
export function idleBecause(d: Draft): string | null {
  const c = changeOf(d);
  if (c.starts.length === 0) return "It has no start times, so it never waters.";
  if (c.run_times.length === 0) return "No zone has a run time, so it never waters.";
  if (d.frequency === "weekdays" && d.weekdays.length === 0) return "No day is ticked, so it never waters.";
  return null;
}

/** Minutes one start takes: every zone in turn, at the seasonal adjust. */
export function perStart(d: Draft, seasonalAdjust = 100): number {
  const total = Object.values(d.minutes).reduce((sum, m) => sum + (m > 0 ? m : 0), 0);
  return Math.round((total * seasonalAdjust) / 100);
}

const minutesOf = (hhmm: string) => {
  const [h, m] = hhmm.split(":").map(Number);
  return h * 60 + m;
};

const clock = (minutes: number) => {
  const m = ((minutes % 1440) + 1440) % 1440;
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
};

/** When a start that lasts `minutes` ends: "07:57", or "00:30 the next day". */
export function endOf(start: string, minutes: number): string {
  const end = minutesOf(start) + minutes;
  return end >= 1440 ? `${clock(end)} the next day` : clock(end);
}

/** The days two programs both water on, in words, when the browser can tell; null when they share none or only the controller knows. */
function sharedDays(a: { frequency: string; weekdays: string[]; every_days?: number }, b: typeof a): string | null {
  const daily = (p: typeof a) =>
    (p.frequency === "every_n_days" && (p.every_days ?? 1) === 1) || (p.frequency === "weekdays" && p.weekdays.length === 7);
  if (daily(a) && daily(b)) return "every day";
  if (daily(a) || daily(b)) {
    const other = daily(a) ? b : a;
    if (other.frequency === "weekdays") return dayList(other.weekdays);
    if (other.frequency === "odd_days") return "odd days";
    if (other.frequency === "even_days") return "even days";
    return null;
  }
  if (a.frequency === "weekdays" && b.frequency === "weekdays") {
    const both = a.weekdays.filter((d) => b.weekdays.includes(d));
    return both.length > 0 ? dayList(both) : null;
  }
  if (a.frequency === b.frequency && (a.frequency === "odd_days" || a.frequency === "even_days"))
    return a.frequency === "odd_days" ? "odd days" : "even days";
  return null;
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

function dayList(days: string[]): string {
  const names = WEEKDAYS.filter((d) => days.includes(d)).map((d) => DAY_NAMES[d]);
  return names.length < 2 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}

const overlap = (a: number, aLength: number, b: number, bLength: number) => a < b + bLength && b < a + aLength;

/**
 * Starts that run into each other. The controller waters one zone at a
 * time, so a start that comes while another is still running waits, and
 * finishes later than its own times say.
 */
export function clashes(d: Draft, seasonalAdjust: number, id: number | null, programs: Program[]): string[] {
  const length = perStart(d, seasonalAdjust);
  const starts = changeOf(d).starts;
  if (length === 0 || idleBecause(d)) return [];
  const out: string[] = [];
  for (let i = 1; i < starts.length; i++) {
    if (minutesOf(starts[i]) < minutesOf(starts[i - 1]) + length)
      out.push(`The ${starts[i]} start begins before the ${starts[i - 1]} one ends at ${endOf(starts[i - 1], length)}.`);
  }
  const mine = { frequency: d.frequency, weekdays: d.weekdays, every_days: d.everyDays };
  for (const other of programs) {
    if (other.id === id || !other.active || !other.enabled) continue;
    const days = sharedDays(mine, other);
    if (!days) continue;
    const otherLength = other.minutes_per_start;
    for (const s of starts) {
      for (const o of other.starts) {
        if (overlap(minutesOf(s), length, minutesOf(o), otherLength))
          out.push(`On ${days}, the ${s} start runs into ${other.name} at ${o}, which lasts until ${endOf(o, otherLength)}.`);
      }
    }
  }
  return out;
}
