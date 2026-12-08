import type { Program } from "./api";

/**
 * When the schedule waters, worked out in the browser from the programs the
 * controller holds: each start runs the program's zones one after another,
 * in zone order, for its run times at its seasonal adjust. Days are the
 * browser's; the controller keeps its own clock (they agree when both are
 * set to the network's time).
 */

const WEEKDAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/** One start of one program on one day. */
export interface Run {
  /** The program's id. */
  program: number;
  name: string;
  /** "06:00". */
  start: string;
  /** Minutes after midnight. */
  at: number;
  minutes: number;
}

export interface Day {
  date: Date;
  runs: Run[];
}

/** How long one start lasts: every zone in turn. The api has already applied the seasonal adjust. */
export function startMinutes(p: Program): number {
  return p.minutes_per_start;
}

/** Whether a program waters on `date`; null when only the controller knows (every few days). */
export function watersOn(p: Program, date: Date): boolean | null {
  if (!p.active || !p.enabled) return false;
  switch (p.frequency) {
    case "weekdays":
      return p.weekdays.includes(WEEKDAYS[date.getDay()]);
    case "odd_days":
      return date.getDate() % 2 === 1 && date.getDate() !== 31;
    case "even_days":
      return date.getDate() % 2 === 0;
    case "every_n_days":
      return (p.every_days ?? 1) === 1 ? true : null;
    default:
      return false;
  }
}

/** Programs that water every few days: the controller alone knows which day comes next. */
export function cyclic(programs: Program[]): Program[] {
  return programs.filter((p) => p.active && p.enabled && p.frequency === "every_n_days" && (p.every_days ?? 1) > 1);
}

const minutesOf = (hhmm: string) => {
  const [h, m] = hhmm.split(":").map(Number);
  return h * 60 + m;
};

/** The runs on `date`, earliest first. */
export function runsOn(programs: Program[], date: Date): Run[] {
  return programs
    .filter((p) => watersOn(p, date) === true)
    .flatMap((p) =>
      p.starts.map((start) => ({ program: p.id, name: p.name, start, at: minutesOf(start), minutes: startMinutes(p) })),
    )
    .sort((a, b) => a.at - b.at || a.program - b.program);
}

/** `count` days from `from`'s day, each with its runs. */
export function week(programs: Program[], from: Date, count = 7): Day[] {
  return Array.from({ length: count }, (_, i) => {
    const date = new Date(from.getFullYear(), from.getMonth(), from.getDate() + i);
    return { date, runs: runsOn(programs, date) };
  });
}

/** The next run that has not finished by `now`, within eight days; null when none is known. */
export function nextRun(programs: Program[], now: Date): { date: Date; run: Run; running: boolean } | null {
  const minute = now.getHours() * 60 + now.getMinutes();
  for (const [i, day] of week(programs, now, 8).entries()) {
    for (const run of day.runs) {
      if (i === 0 && run.at + run.minutes <= minute) continue;
      return { date: day.date, run, running: i === 0 && run.at <= minute };
    }
  }
  return null;
}

/** "06:00" and 117 minutes as "06:00–07:57". */
export function span(run: Pick<Run, "at" | "minutes">): string {
  const end = (run.at + run.minutes) % (24 * 60);
  const hhmm = (m: number) => `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
  return `${hhmm(run.at)}–${hhmm(end)}`;
}
