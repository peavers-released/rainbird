import { describe, expect, it } from "vitest";
import { rank, score } from "./search";

describe("rank", () => {
  const items = [
    { id: "a", label: "Saved schedules", keywords: "profiles stages" },
    { id: "b", label: "Stop all watering", keywords: "off halt" },
    { id: "c", label: "Connection", context: "Settings", keywords: "address pin" },
  ];
  it("needs every word", () => {
    expect(score("saved sched", items[0])).toBeGreaterThan(0);
    expect(score("saved zones", items[0])).toBe(-1);
  });
  it("reads keywords and context", () => {
    expect(rank("pin", items, 5).map((i) => i.id)).toEqual(["c"]);
    expect(rank("settings", items, 5).map((i) => i.id)).toEqual(["c"]);
    expect(rank("profiles", items, 5).map((i) => i.id)).toEqual(["a"]);
  });
  it("puts a label that starts with the query first", () => {
    expect(rank("s", items, 5).map((i) => i.id)).toEqual(["a", "b", "c"]);
  });
});
