import { describe, expect, it } from "vitest";
import type { Program } from "./api";
import { changeOf, clashes, draftOf, endOf, errors, idleBecause, perStart, sameChange } from "./program";

const program = (p: Partial<Program>): Program => ({
  pending: false,
  id: 1,
  enabled: true,
  name: "Morning",
  frequency: "weekdays",
  weekdays: ["wed", "sat"],
  starts: ["06:00"],
  run_times: [
    { zone: 1, name: "Front", minutes: 5 },
    { zone: 4, name: "Lawn", minutes: 17 },
  ],
  seasonal_adjust: 100,
  minutes_per_start: 22,
  active: true,
  ...p,
});

const WIRED = [1, 2, 3, 4];

describe("draftOf and changeOf", () => {
  it("round-trips a program, every wired zone listed", () => {
    const d = draftOf(program({}), WIRED);
    expect(d.minutes).toEqual({ 1: 5, 2: 0, 3: 0, 4: 17 });
    expect(changeOf(d)).toEqual({
      frequency: "weekdays",
      weekdays: ["wed", "sat"],
      starts: ["06:00"],
      run_times: [
        { zone: 1, minutes: 5 },
        { zone: 4, minutes: 17 },
      ],
    });
  });

  it("sends days only with the frequency that has them", () => {
    const d = { ...draftOf(program({}), WIRED), frequency: "every_n_days" as const, everyDays: 3 };
    expect(changeOf(d)).not.toHaveProperty("weekdays");
    expect(changeOf(d).every_days).toBe(3);
    expect(changeOf({ ...d, frequency: "odd_days" })).not.toHaveProperty("every_days");
  });

  it("sorts start times, drops blanks and repeats, and keeps weekdays in week order", () => {
    const d = { ...draftOf(program({}), WIRED), starts: ["19:00", "", "06:00", "06:00"], weekdays: ["sat", "wed"] };
    expect(changeOf(d).starts).toEqual(["06:00", "19:00"]);
    expect(changeOf(d).weekdays).toEqual(["wed", "sat"]);
  });

  it("treats a program the controller marks off as weekdays with none ticked", () => {
    const d = draftOf(program({ frequency: "off", weekdays: [], starts: [], run_times: [] }), WIRED);
    expect(d.frequency).toBe("weekdays");
    expect(d.weekdays).toEqual([]);
    expect(idleBecause(d)).toMatch(/no start times/);
  });

  it("sees no change in the program it started from", () => {
    const d = draftOf(program({}), WIRED);
    expect(sameChange(d, { ...d, starts: ["06:00", ""] })).toBe(true);
    expect(sameChange(d, { ...d, minutes: { ...d.minutes, 2: 4 } })).toBe(false);
  });
});

describe("errors", () => {
  const d = draftOf(program({}), WIRED);
  it("passes a good program", () => expect(errors(d)).toEqual([]));
  it("catches bad times, repeats and too many starts", () => {
    expect(errors({ ...d, starts: ["6am"] })).toHaveLength(1);
    expect(errors({ ...d, starts: ["06:00", "06:00"] })).toHaveLength(1);
    expect(errors({ ...d, starts: ["01:00", "02:00", "03:00", "04:00", "05:00"] })).toHaveLength(1);
  });
  it("catches run times and intervals out of range", () => {
    expect(errors({ ...d, minutes: { 1: 361 } })).toHaveLength(1);
    expect(errors({ ...d, frequency: "every_n_days", everyDays: 15 })).toHaveLength(1);
  });
});

describe("perStart and endOf", () => {
  it("adds every zone's minutes at the seasonal adjust", () => {
    const d = draftOf(program({}), WIRED);
    expect(perStart(d)).toBe(22);
    expect(perStart(d, 50)).toBe(11);
  });
  it("says when a start ends, past midnight too", () => {
    expect(endOf("06:00", 117)).toBe("07:57");
    expect(endOf("23:30", 60)).toBe("00:30 the next day");
  });
});

describe("clashes", () => {
  const evening = program({ id: 2, name: "Evening", starts: ["19:00"], minutes_per_start: 90 });
  it("finds a start that runs into another program on a shared day", () => {
    const d = { ...draftOf(program({}), WIRED), starts: ["18:50"] };
    expect(clashes(d, 100, 1, [program({}), evening])).toEqual([
      "On Wednesdays and Saturdays, the 18:50 start runs into Evening at 19:00, which lasts until 20:30.",
    ]);
  });
  it("ignores programs on other days, and itself", () => {
    const d = { ...draftOf(program({}), WIRED), starts: ["18:50"], weekdays: ["fri"] };
    expect(clashes(d, 100, 1, [program({}), evening])).toEqual([]);
  });
  it("finds its own starts running into each other", () => {
    const d = { ...draftOf(program({}), WIRED), starts: ["06:00", "06:10"] };
    expect(clashes(d, 100, 1, [])).toEqual(["The 06:10 start begins before the 06:00 one ends at 06:22."]);
  });
});
