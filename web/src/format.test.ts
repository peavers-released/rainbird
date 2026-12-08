import { describe, expect, it } from "vitest";
import { reason } from "./api";
import type { Program } from "./api";
import { age, day, dayName, days, duration, summary, when } from "./format";

describe("age", () => {
  const now = 1_000_000 * 1000;
  it("reads fresh readings as just now", () => {
    expect(age(1_000_000, now)).toBe("just now");
    expect(age(1_000_005, now)).toBe("just now");
  });
  it("counts seconds, then minutes", () => {
    expect(age(1_000_000 - 40, now)).toBe("40 s ago");
    expect(age(1_000_000 - 190, now)).toBe("3 min ago");
  });
});

describe("days", () => {
  it("says one day in the singular", () => {
    expect(days(1)).toBe("1 day");
    expect(days(3)).toBe("3 days");
  });
});

describe("when", () => {
  const program = { frequency: "weekdays" as const, weekdays: ["fri"], starts: ["06:00", "08:00"] };
  it("names the days and the starts", () => {
    expect(when(program)).toBe("Fridays at 06:00 and 08:00");
    expect(when({ ...program, weekdays: ["mon", "wed", "fri"], starts: ["19:00"] })).toBe(
      "Mondays, Wednesdays and Fridays at 19:00",
    );
    expect(when({ ...program, weekdays: ["sun", "mon", "tue", "wed", "thu", "fri", "sat"], starts: [] })).toBe(
      "Every day",
    );
  });
  it("reads the other frequencies", () => {
    expect(when({ frequency: "every_n_days", weekdays: [], every_days: 3, starts: ["05:30"] })).toBe(
      "Every 3 days at 05:30",
    );
    expect(when({ frequency: "odd_days", weekdays: [], starts: [] })).toBe("Odd days");
    expect(when({ frequency: "every_n_days", weekdays: [], every_days: 1, starts: ["05:30"] })).toBe(
      "Every day at 05:30",
    );
  });
});

describe("summary", () => {
  const program = (p: Partial<Program>): Program => ({
    pending: false,
    id: 1,
    enabled: true,
    name: "Program A",
    frequency: "weekdays",
    weekdays: ["fri"],
    starts: ["06:00"],
    run_times: [],
    seasonal_adjust: 100,
    minutes_per_start: 10,
    active: true,
    ...p,
  });
  it("lists only the programs that water", () => {
    expect(summary([program({}), program({ active: false }), program({ frequency: "even_days", starts: ["19:00"] })])).toBe(
      "Fridays at 06:00; Even days at 19:00",
    );
    expect(summary([program({ active: false })])).toBe("No watering");
  });
  it("tells programs on the same days together", () => {
    expect(summary([program({ starts: ["19:00"] }), program({ starts: ["06:00", "08:00"] })])).toBe("Fridays at 06:00, 08:00 and 19:00");
  });
});

describe("day", () => {
  it("reads an ISO date as month and day", () => {
    expect(day("2026-11-20")).toBe("Nov 20");
    expect(day("not a date")).toBe("not a date");
  });
});

describe("duration", () => {
  it("uses hours past the hour", () => {
    expect(duration(45)).toBe("45 min");
    expect(duration(120)).toBe("2 h");
    expect(duration(117)).toBe("1 h 57 min");
  });
});

describe("reason", () => {
  it("uses the api's own words", async () => {
    const res = new Response(JSON.stringify({ error: "minutes must be 1 to 180" }), { status: 400 });
    expect(await reason(res)).toBe("minutes must be 1 to 180");
  });
  it("names a missing api plainly", async () => {
    expect(await reason(new Response("<html>bad gateway</html>", { status: 502 }))).toBe(
      "The sprinkler service is not answering.",
    );
  });
});

describe("dayName", () => {
  const today = new Date(2026, 11, 5, 12);
  it("says today, tomorrow, then the weekday", () => {
    expect(dayName(new Date(2026, 11, 5, 19), today)).toBe("Today");
    expect(dayName(new Date(2026, 11, 6), today)).toBe("Tomorrow");
    expect(dayName(new Date(2026, 11, 9), today)).toBe("Wednesday");
    expect(dayName(new Date(2026, 11, 16), today)).toBe("Wed Dec 16");
  });
});
