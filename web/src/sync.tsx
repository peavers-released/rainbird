import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { HStack } from "@astryxdesign/core/HStack";
import { dismissDrift, inUse, keepDrift } from "./api";
import { useLive } from "./data";
import { moment, when } from "./format";
import { nextRun, span } from "./week";

/**
 * The app holds the schedule and a worker on the server sends changes to
 * the controller in the background. These say where that stands.
 */

/** A start this close, in minutes, may come before a change reaches the controller. */
const SOON_MINUTES = 60;

/** Shown while changes are on their way to the controller, or failing to get there. */
export function SyncBanner() {
  const { schedule, now } = useLive();
  if (schedule.state !== "ready") return null;
  const { sync } = schedule.data;
  const programs = inUse(schedule.data);
  if (sync.state === "synced") return null;
  if (sync.state === "failing") {
    const tried = sync.attempted_at ? ` Last tried ${moment(sync.attempted_at)}.` : "";
    return (
      <Banner
        status="error"
        title="The controller does not have the latest changes"
        description={`${sync.error ?? "It did not answer."}${tried} The app keeps trying every few minutes, and the controller waters the old way until then.`}
      />
    );
  }
  const waiting = programs.filter((p) => p.pending);
  const next = nextRun(waiting, new Date(now));
  const starts = next && new Date(next.date).setHours(0, next.run.at, 0, 0);
  if (next && starts && (starts - now) / 60_000 <= SOON_MINUTES) {
    return (
      <Banner
        status="warning"
        title="Sending changes to the controller"
        description={`${next.run.name} is due at ${span(next.run)}. If the change has not arrived by then, that start runs the old way.`}
      />
    );
  }
  return (
    <Banner
      status="info"
      title="Sending changes to the controller"
      description="The app has them. The controller gets them in the background, usually within a minute."
    />
  );
}

/** A run on its way to the controller. */
export function PendingBadge() {
  return <Badge variant="info" label="Sending to the controller" />;
}

/**
 * Someone changed runs at the controller itself. The app put its own
 * back; this offers to take the controller's instead.
 */
export function DriftBanner() {
  const { schedule, setSchedule, tell } = useLive();
  if (schedule.state !== "ready" || !schedule.data.drift) return null;
  const { at, programs } = schedule.data.drift;
  const names = programs.map((p) => p.name).join(" and ");
  const theirs = programs.map((p) => `${p.name}: ${p.active ? when(p) : "not watering"}`).join("; ");
  return (
    <Banner
      status="warning"
      title={`${names} ${programs.length === 1 ? "was" : "were"} changed at the controller`}
      description={`Found ${moment(at)}. The app put its own version back. The controller had ${theirs}.`}
      endContent={
        <HStack gap={2} wrap="wrap">
          <Button
            label="Use the controller's"
            size="sm"
            clickAction={async () => void (await tell(async () => setSchedule(await keepDrift()), "Kept the controller's version"))}
          />
          <Button
            label="Keep the app's"
            size="sm"
            variant="ghost"
            clickAction={async () => void (await tell(async () => setSchedule(await dismissDrift()), "Kept the app's version"))}
          />
        </HStack>
      }
    />
  );
}
