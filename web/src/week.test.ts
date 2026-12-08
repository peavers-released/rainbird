import { describe, expect, it } from "vitest";
import type { Program } from "./api";
import { cyclic, nextRun, runsOn, span, startMinutes, watersOn, week } from "./week";

const program = (p: Partial<Program>): Program => ({
  pending: false,
  id: 1,
  enabled: true,
  name: "Morning",
  frequency: "weekdays",
  weekdays: ["wed", "sat"],
  starts: ["06:00"],
  run_times: [],
  seasonal_adjust: 100,
  minutes_per_start: 117,
  active: true,
  ...p,
});

// Saturday 5 December 2026, local time.
const saturday = (h = 12, m = 0) => new Date(2026, 11, 5, h, m);

describe("watersOn", () => {
  it("reads each frequency", () => {
    expect(watersOn(program({}), saturday())).toBe(true);
    expect(watersOn(program({ weekdays: ["fri"] }), saturday())).toBe(false);
    expect(watersOn(program({ frequency: "odd_days" }), saturday())).toBe(true);
    expect(watersOn(program({ frequency: "odd_days" }), new Date(2026, 11, 31))).toBe(false);
    expect(watersOn(program({ frequency: "even_days" }), saturday())).toBe(false);
    expect(watersOn(program({ frequency: "every_n_days", every_days: 1 }), saturday())).toBe(true);
    expect(watersOn(program({ frequency: "every_n_days", every_days: 3 }), saturday())).toBeNull();
    expect(watersOn(program({ active: false }), saturday())).toBe(false);
  });
});

describe("runs", () => {
  const programs = [program({}), program({ id: 2, name: "Evening", starts: ["19:00"], minutes_per_start: 90 })];
  it("orders a day's starts", () => {
    expect(runsOn(programs, saturday()).map((r) => r.start)).toEqual(["06:00", "19:00"]);
  });
  it("lays out the week from today", () => {
    const days = week(programs, saturday());
    expect(days).toHaveLength(7);
    expect(days.filter((d) => d.runs.length > 0).map((d) => d.date.getDay())).toEqual([6, 3]);
  });
  it("finds the next run, or the one running", () => {
    expect(nextRun(programs, saturday(12))?.run.start).toBe("19:00");
    expect(nextRun(programs, saturday(19, 30))).toMatchObject({ running: true });
    const after = nextRun(programs, saturday(21));
    expect(after?.date.getDay()).toBe(3);
    expect(after?.run.start).toBe("06:00");
    expect(nextRun([program({ active: false })], saturday())).toBeNull();
  });
  it("takes the api's length, which has the seasonal adjust in it already", () => {
    expect(startMinutes(program({ seasonal_adjust: 50, minutes_per_start: 59 }))).toBe(59);
  });
  it("names every-few-days programs it cannot place", () => {
    expect(cyclic([program({ frequency: "every_n_days", every_days: 3 }), program({})])).toHaveLength(1);
  });
  it("writes a span", () => {
    expect(span({ at: 360, minutes: 117 })).toBe("06:00–07:57");
  });
});
