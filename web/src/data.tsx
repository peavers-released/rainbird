import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useToast } from "@astryxdesign/core/Toast";
import {
  getRestrictions,
  getSchedule,
  getSettings,
  getStatus,
  type Restrictions,
  type Schedule,
  type Settings,
  type Status,
} from "./api";
import { message } from "./kit/kit";

/**
 * What every page reads, read once for all of them: the controller's state,
 * the schedules and their runs, the water restrictions as last
 * checked, and the app's settings. The api answers all of them from its
 * database at once, so they are read often: the controller's state every few
 * seconds while the page is open (the api reads the controller itself at
 * most every 15 seconds), the schedule every few seconds while a change is on
 * its way to the controller. Every read has three states, and a read that
 * fails after one worked keeps the last good one on screen.
 */
export type Load<T> = { state: "loading" } | { state: "failed"; error: string } | { state: "ready"; data: T };

/** How often an open page reads the controller's state again. */
const STATUS_MS = 5_000;
/** The schedules change when someone edits a run, here or at the controller. */
const SCHEDULE_MS = 60_000;
/** While a change is on its way to the controller, to show when it arrives. */
const SYNCING_MS = 3_000;

interface Live {
  /** Ticks every few seconds, for "read 40 s ago". */
  now: number;
  settings: Load<Settings>;
  status: Load<Status>;
  schedule: Load<Schedule>;
  restrictions: Restrictions | null;
  refreshSettings: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  refreshSchedule: () => Promise<void>;
  setSettings: (s: Settings) => void;
  setStatus: (s: Status) => void;
  setSchedule: (s: Schedule) => void;
  setRestrictions: (r: Restrictions) => void;
  /** Run a change, say how it went in a toast; true when it worked. */
  tell: (run: () => Promise<unknown>, done: string) => Promise<boolean>;
  /** A change to the controller whose answer is a fresh reading. */
  act: (change: () => Promise<Status>, done: string) => Promise<boolean>;
}

const LiveContext = createContext<Live | null>(null);

export function useLive(): Live {
  const live = useContext(LiveContext);
  if (!live) throw new Error("useLive needs the LiveProvider");
  return live;
}

/** Keep the last good reading when a later one fails. */
function failed<T>(prev: Load<T>, e: unknown): Load<T> {
  return prev.state === "ready" ? prev : { state: "failed", error: message(e) };
}

/** Run `fn` now and every `ms` while the page is visible, and again when it comes back. */
function usePoll(fn: () => Promise<void>, ms: number, enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    void fn();
    const poll = window.setInterval(() => {
      if (document.visibilityState === "visible") void fn();
    }, ms);
    const onVisible = () => {
      if (document.visibilityState === "visible") void fn();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(poll);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [fn, ms, enabled]);
}

export function LiveProvider({ children }: { children: ReactNode }) {
  const showToast = useToast();
  const [now, setNow] = useState(() => Date.now());
  const [settings, setSettingsLoad] = useState<Load<Settings>>({ state: "loading" });
  const [status, setStatusLoad] = useState<Load<Status>>({ state: "loading" });
  const [schedule, setScheduleLoad] = useState<Load<Schedule>>({ state: "loading" });
  const [restrictions, setRestrictions] = useState<Restrictions | null>(null);

  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 5_000);
    return () => window.clearInterval(tick);
  }, []);

  const refreshSettings = useCallback(async () => {
    try {
      setSettingsLoad({ state: "ready", data: await getSettings() });
    } catch (e) {
      setSettingsLoad((prev) => failed(prev, e));
    }
  }, []);
  useEffect(() => void refreshSettings(), [refreshSettings]);
  const setUp = settings.state === "ready" && settings.data.controller.set_up;

  const refreshStatus = useCallback(async () => {
    try {
      setStatusLoad({ state: "ready", data: await getStatus() });
    } catch (e) {
      setStatusLoad((prev) => failed(prev, e));
    }
  }, []);

  /** The restrictions, then the schedules. */
  const refreshSchedule = useCallback(async () => {
    try {
      setRestrictions(await getRestrictions());
    } catch {
      // The restrictions wait for the next try.
    }
    try {
      setScheduleLoad({ state: "ready", data: await getSchedule() });
    } catch (e) {
      setScheduleLoad((prev) => failed(prev, e));
    }
  }, []);

  const syncing = schedule.state === "ready" && (schedule.data.sync.state !== "synced" || status.state === "ready" && status.data.rain_sensor_pending);
  usePoll(refreshStatus, STATUS_MS, setUp);
  usePoll(refreshSchedule, syncing ? SYNCING_MS : SCHEDULE_MS, setUp);

  const tell = useCallback(
    async (run: () => Promise<unknown>, done: string) => {
      try {
        await run();
        showToast({ body: done });
        return true;
      } catch (e) {
        showToast({ body: message(e), type: "error" });
        return false;
      }
    },
    [showToast],
  );

  const act = useCallback(
    (change: () => Promise<Status>, done: string) =>
      tell(async () => {
        setStatusLoad({ state: "ready", data: await change() });
        setNow(Date.now());
      }, done),
    [tell],
  );

  const value = useMemo<Live>(
    () => ({
      now,
      settings,
      status,
      schedule,
      restrictions,
      refreshSettings,
      refreshStatus,
      refreshSchedule,
      setSettings: (data) => setSettingsLoad({ state: "ready", data }),
      setStatus: (data) => setStatusLoad({ state: "ready", data }),
      setSchedule: (data) => setScheduleLoad({ state: "ready", data }),
      setRestrictions,
      tell,
      act,
    }),
    [now, settings, status, schedule, restrictions, refreshSettings, refreshStatus, refreshSchedule, tell, act],
  );
  return <LiveContext.Provider value={value}>{children}</LiveContext.Provider>;
}
