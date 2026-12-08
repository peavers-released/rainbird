import { useMemo } from "react";
import { useLive } from "../data";
import { areasWith, type Area, type ScheduleLink } from "./nav";

/** The nav map with the schedules as they are now, for the rail, sub-nav and palette. */
export function useAreas(): Area[] {
  const { schedule } = useLive();
  const list: ScheduleLink[] | null =
    schedule.state === "ready" ? schedule.data.schedules.map((s) => ({ id: s.id, name: s.name, in_use: s.in_use })) : null;
  // The schedules are read again every minute; the map changes only when a name or the one in use does.
  const key = list === null ? null : JSON.stringify(list);
  return useMemo(() => areasWith(key === null ? null : (JSON.parse(key) as ScheduleLink[])), [key]);
}
