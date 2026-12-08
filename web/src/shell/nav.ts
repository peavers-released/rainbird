/**
 * Where everything lives: the rail's areas, and inside each the groups of
 * pages its sub-nav lists. An area with no groups is one page and opens no
 * sub-nav. The rail, the sub-nav, the bar above the page, the phone's page
 * menu and the command palette all read this one map.
 *
 * Each area answers one question: what is happening now and next (Home),
 * the parts of the yard (Zones), when it waters (Schedules). Everything that
 * sets the app up is Settings.
 */
export type NavPage = { href: string; label: string; period?: string; keywords?: string };
/** A group with no title lists its pages under the one before, with no heading. */
export type NavGroup = { title?: string; pages: NavPage[] };
export type Area = { id: string; label: string; href: string; groups: NavGroup[]; period?: string; keywords?: string };

const areas: Omit<Area, "href">[] = [
  { id: "home", label: "Home", groups: [], period: "Now and next", keywords: "overview dashboard status next stop pause" },
  { id: "zones", label: "Zones", groups: [], keywords: "water now manual stations start stop rename names" },
  { id: "schedules", label: "Schedules", groups: [], keywords: "runs programs week stages start times profiles use" },
  {
    id: "settings",
    label: "Settings",
    groups: [
      {
        title: "Controller",
        pages: [{ href: "/settings/controller", label: "Connection", keywords: "address ip pin password host network" }],
      },
      {
        title: "Watering",
        pages: [
          { href: "/settings/rain", label: "Rain sensor", keywords: "rain sensor skip obey ignore bypass" },
          { href: "/settings/restrictions", label: "Water restrictions", keywords: "utility follow stage drought rules" },
        ],
      },
      {
        title: "App",
        pages: [
          { href: "/settings/appearance", label: "Appearance", keywords: "dark light theme mode" },
          { href: "/settings/agents", label: "Agents and API", keywords: "mcp rest assistant automation" },
          { href: "/settings/about", label: "About", keywords: "version license data" },
        ],
      },
    ],
  },
];

const OWN: Record<string, string> = { home: "/", zones: "/zones", schedules: "/schedules" };

/** Every area; an area's own link opens its first page. */
export const AREAS: Area[] = areas.map((a) => ({ ...a, href: OWN[a.id] ?? a.groups[0]?.pages[0]?.href ?? "/" }));

/** A schedule as the sub-nav lists it. */
export type ScheduleLink = { id: number; name: string; in_use: boolean };

/**
 * The areas with the Schedules sub-nav filled in: the schedule in use, the
 * others, and a page to make a new one. Until the schedules are read, it
 * has none and `/schedules` stands alone.
 */
export function areasWith(schedules: ScheduleLink[] | null, areaList: Area[] = AREAS): Area[] {
  if (!schedules) return areaList;
  const link = (s: ScheduleLink): NavPage => ({ href: `/schedules/${s.id}`, label: s.name, keywords: "schedule runs" });
  const inUse = schedules.filter((s) => s.in_use);
  const others = schedules.filter((s) => !s.in_use);
  const groups: NavGroup[] = [
    ...(inUse.length ? [{ title: "In use", pages: inUse.map(link) }] : []),
    ...(others.length ? [{ title: inUse.length ? "Not in use" : "Schedules", pages: others.map(link) }] : []),
    { pages: [{ href: "/schedules/new", label: "New schedule", keywords: "add make create copy duplicate" }] },
  ];
  return areaList.map((a) => (a.id === "schedules" ? { ...a, groups } : a));
}

/** Every page, with the area it is in, for the palette. */
export function allPages(areaList: Area[] = AREAS): { area: Area; page: NavPage }[] {
  return areaList.flatMap((area) =>
    area.groups.length === 0
      ? [{ area, page: { href: area.href, label: area.label, period: area.period, keywords: area.keywords } }]
      : area.groups.flatMap((g) => g.pages.map((page) => ({ area, page }))),
  );
}

/** How closely `href` names `pathname`: its length when it does, -1 when not. `/` names only itself. */
function reach(pathname: string, href: string): number {
  if (href === "/") return pathname === "/" ? 1 : -1;
  return pathname === href || pathname.startsWith(`${href}/`) ? href.length : -1;
}

/** The area and page `pathname` is in: the page whose href names it most closely. */
export function locate(pathname: string, areaList: Area[] = AREAS): { area: Area; page: NavPage | null } | null {
  let best: { area: Area; page: NavPage | null; reach: number } | null = null;
  for (const area of areaList) {
    // An area's own link names its pages' addresses too, but less closely than they do.
    const own = area.groups.length === 0 ? reach(pathname, area.href) : reach(pathname, area.href) - 1;
    if (own > (best?.reach ?? -1)) best = { area, page: null, reach: own };
    for (const page of area.groups.flatMap((g) => g.pages)) {
      const r = reach(pathname, page.href);
      if (r > (best?.reach ?? -1)) best = { area, page, reach: r };
    }
  }
  return best && { area: best.area, page: best.page };
}

/** The period of the page at `here`: the page's, or a one-page area's own. */
export function periodOf(here: { area: Area; page: NavPage | null } | null): string | undefined {
  if (!here) return undefined;
  return here.page ? here.page.period : here.area.groups.length === 0 ? here.area.period : undefined;
}
