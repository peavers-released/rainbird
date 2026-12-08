// The api's answers, as api/src/sprinklers.rs serializes them.

export interface Zone {
  zone: number;
  name: string;
  running: boolean;
}

export interface Status {
  model: string;
  model_id: string;
  protocol: string;
  zones: Zone[];
  running: number[];
  /** The sensor reports rain. */
  rain_sensor_active: boolean;
  /** The controller obeys the sensor; false when it is bypassed. As set in the app, even before the controller has it. */
  rain_sensor_enabled?: boolean;
  /** The rain sensor setting has not reached the controller yet. */
  rain_sensor_pending: boolean;
  rain_delay_days: number;
  /** Unix seconds. */
  read_at: number;
}

export interface RunTime {
  zone: number;
  name: string;
  /** Minutes per start, before seasonal adjust. */
  minutes: number;
}

/** A run: when to water and for how long. It belongs to one schedule. */
export interface Program {
  id: number;
  name: string;
  /** The controller's slot that holds it now: "A", "B" or "C". */
  slot?: string;
  /** The schedule it belongs to. */
  schedule?: number;
  /** Its schedule is in use: it waters. */
  enabled: boolean;
  frequency: "weekdays" | "every_n_days" | "odd_days" | "even_days" | "off";
  /** "sun" to "sat", when the frequency is "weekdays". */
  weekdays: string[];
  every_days?: number;
  /** "HH:MM", earliest first. */
  starts: string[];
  run_times: RunTime[];
  seasonal_adjust: number;
  minutes_per_start: number;
  active: boolean;
  /** Changed in the app, and not on the controller yet. */
  pending: boolean;
}

/** What `PUT /api/runs/{id}` takes: the whole run, replaced. */
export interface ProgramChange {
  frequency: "weekdays" | "every_n_days" | "odd_days" | "even_days";
  /** "sun" to "sat", only for "weekdays". */
  weekdays?: string[];
  /** 1 to 14, only for "every_n_days". */
  every_days?: number;
  starts: string[];
  /** Zones left out are taken out of the run. */
  run_times: { zone: number; minutes: number }[];
}

/** Whether the controller holds what the app says. */
export interface Sync {
  /** "pending": a change is on its way. "failing": the last try to send one failed. */
  state: "synced" | "pending" | "failing";
  /** When the oldest change the controller does not have was made. Unix seconds. */
  pending_since?: number;
  /** When the controller last caught up. Unix seconds. */
  synced_at?: number;
  /** Why the last try failed; also set while synced when the hourly check could not reach it. */
  error?: string;
  attempted_at?: number;
}

/** A schedule: a named set of runs. */
export interface ScheduleSet {
  id: number;
  name: string;
  /** Its runs water. */
  in_use: boolean;
  /** The water restriction rule it is for ("stage-1"), and its label. */
  rule?: string;
  rule_label?: string;
  runs: Program[];
}

/** Every schedule as the app holds it. The controller gets changes in the background. */
export interface Schedule {
  schedules: ScheduleSet[];
  /** The id of the schedule in use. */
  in_use?: number;
  /** The water restriction rules a schedule can be for. */
  rules: { rule: string; label: string }[];
  /** When the controller's schedule was last read or written. Unix seconds. */
  read_at: number;
  sync: Sync;
  /** Runs someone changed at the controller, which the app's replaced. */
  drift?: { at: number; programs: Program[] };
  /** More runs water at once than the controller holds. */
  clash?: string;
}

/** The runs of the schedule in use. */
export const inUse = (s: Schedule): Program[] => s.schedules.find((x) => x.in_use)?.runs ?? [];

/** Every run of every schedule. */
export const allRuns = (s: Schedule): Program[] => s.schedules.flatMap((x) => x.runs);

/** The water utility's restrictions, as the api last checked them. */
export interface Restrictions {
  /** The api puts the schedule each stage calls for in use. */
  following: boolean;
  source: string;
  stage?: number;
  /** "2026-11-20". */
  since?: string;
  upcoming?: { stage: number; from: string };
  /** The rule today's stage calls for ("stage-3-winter") and its label. */
  rule?: string;
  rule_label?: string;
  /** The schedule set for that rule, if any. */
  profile?: string;
  /** The schedule last put in use for the restrictions. */
  applied?: string;
  /** Unix seconds. */
  applied_at?: number;
  /** Unix seconds. */
  checked_at?: number;
  problem?: string;
}

export type Scheme = "https" | "http";
export type SourceId = "wtcpua";

export interface SourceInfo {
  id: SourceId;
  name: string;
  area: string;
  url: string;
}

/** The app's settings, as api/src/settings.rs shows them: never the PIN. */
export interface Settings {
  controller: {
    host?: string | null;
    scheme: Scheme;
    pin_set: boolean;
    /** An address and a PIN are both known. */
    set_up: boolean;
    /** Environment variables that pin parts of it. */
    env: string[];
  };
  zones: { names: Record<string, string>; env?: string | null };
  restrictions: { source?: SourceId | null; env?: string | null; sources: SourceInfo[] };
  /** The IANA zone the api keeps the controller's clock in; none leaves it alone. */
  clock: { time_zone?: string | null; env?: string | null };
  data_dir: string;
  version: string;
}

/** A controller that answered. */
export interface Reached {
  model: string;
  model_id: string;
  protocol: string;
  zones: number[];
}

export interface ConnectionChange {
  host?: string;
  pin?: string;
  scheme?: Scheme;
}

/** The api's own words when it refuses, else the HTTP status. */
async function call<T = Status>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) {
    throw new Error(await reason(res));
  }
  return (await res.json()) as T;
}

export async function reason(res: Response): Promise<string> {
  try {
    const body = (await res.json()) as { error?: unknown };
    if (typeof body.error === "string" && body.error) return body.error;
  } catch {
    // Not JSON: nginx's own page when the api is down.
  }
  return res.status === 502 || res.status === 504
    ? "The sprinkler service is not answering."
    : `The request failed (${res.status}).`;
}

export const getStatus = () => call("GET", "/api/status");
export const getSchedule = () => call<Schedule>("GET", "/api/schedules");
export const startZone = (zone: number, minutes: number) =>
  call("POST", `/api/zones/${zone}/start`, { minutes });
export const renameZone = (zone: number, name: string) => call("PUT", `/api/zones/${zone}/name`, { name });
export const stopWatering = () => call("POST", "/api/stop");
/** Pause scheduled watering for `days`; 0 resumes it. */
export const setRainDelay = (days: number) => call("PUT", "/api/rain-delay", { days });
export const setRainSensor = (enabled: boolean) => call("PUT", "/api/rain-sensor", { enabled });
/** A run as the editor sends it: the whole of it, with its name. */
export type ProgramBody = ProgramChange & { name?: string };
export const createRun = (schedule: number, body: ProgramBody) =>
  call<Schedule>("POST", `/api/schedules/${schedule}/runs`, body);
export const setRun = (id: number, body: ProgramBody) => call<Schedule>("PUT", `/api/runs/${id}`, body);
export const deleteRun = (id: number) => call<Schedule>("DELETE", `/api/runs/${id}`);
export const createSchedule = (name: string, copyOf?: number) =>
  call<Schedule>("POST", "/api/schedules", copyOf === undefined ? { name } : { name, copy_of: copyOf });
export const renameSchedule = (id: number, name: string) => call<Schedule>("PUT", `/api/schedules/${id}`, { name });
/** Set the water restriction rule a schedule is for; null clears it. */
export const setScheduleRule = (id: number, rule: string | null) => call<Schedule>("PUT", `/api/schedules/${id}`, { rule });
export const useSchedule = (id: number) => call<Schedule>("POST", `/api/schedules/${id}/use`);
export const deleteSchedule = (id: number) => call<Schedule>("DELETE", `/api/schedules/${id}`);
/** Take back the runs changed at the controller. */
export const keepDrift = () => call<Schedule>("POST", "/api/drift/keep");
/** Keep the app's runs over the ones changed at the controller. */
export const dismissDrift = () => call<Schedule>("POST", "/api/drift/dismiss");
export const getRestrictions = () => call<Restrictions>("GET", "/api/restrictions");
export const checkRestrictions = () => call<Restrictions>("POST", "/api/restrictions/check");
export const getSettings = () => call<Settings>("GET", "/api/settings");
/** Reach a controller without keeping it. */
export const testController = (change: ConnectionChange) => call<Reached>("POST", "/api/settings/controller/test", change);
/** Keep a controller once it answers. */
export const setController = (change: ConnectionChange) => call<Reached>("PUT", "/api/settings/controller", change);
export const setZoneNames = (zones: Record<string, string>) => call<Settings>("PUT", "/api/settings/names", { zones });
export const setTimeZone = (timeZone: string | null) => call<Settings>("PUT", "/api/settings/clock", { time_zone: timeZone });
export const setFollowing = (source: SourceId | null) => call<Settings>("PUT", "/api/settings/restrictions", { source });
