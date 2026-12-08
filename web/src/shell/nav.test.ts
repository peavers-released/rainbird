import { describe, expect, it } from "vitest";
import { AREAS, allPages, areasWith, locate } from "./nav";

describe("locate", () => {
  it("finds the page that names the address most closely", () => {
    expect(locate("/")?.area.id).toBe("home");
    expect(locate("/schedules")?.area.id).toBe("schedules");
    expect(locate("/schedules/3/runs/new")?.area.id).toBe("schedules");
    expect(locate("/settings/rain")?.page?.label).toBe("Rain sensor");
    expect(locate("/settings/controller")?.area.id).toBe("settings");
    expect(locate("/nowhere")).toBeNull();
  });
  it("opens an area at its first page", () => {
    expect(AREAS.find((a) => a.id === "settings")?.href).toBe("/settings/controller");
    expect(AREAS.find((a) => a.id === "zones")?.href).toBe("/zones");
  });
  it("lists every page once", () => {
    const hrefs = allPages().map((p) => p.page.href);
    expect(new Set(hrefs).size).toBe(hrefs.length);
  });
});

describe("areasWith", () => {
  const areas = areasWith([
    { id: 1, name: "Stage 1", in_use: true },
    { id: 2, name: "Stage 2", in_use: false },
  ]);
  it("lists each schedule in the sub-nav, the one in use first", () => {
    const groups = areas.find((a) => a.id === "schedules")!.groups;
    expect(groups.map((g) => g.title)).toEqual(["In use", "Not in use", undefined]);
    expect(groups.flatMap((g) => g.pages.map((p) => p.href))).toEqual(["/schedules/1", "/schedules/2", "/schedules/new"]);
  });
  it("keeps a schedule's runs under it", () => {
    expect(locate("/schedules/2/runs/5", areas)?.page?.label).toBe("Stage 2");
    expect(locate("/schedules/new", areas)?.page?.label).toBe("New schedule");
    expect(locate("/schedules", areas)?.area.id).toBe("schedules");
    expect(locate("/settings/controller", areas)?.page?.label).toBe("Connection");
  });
});
