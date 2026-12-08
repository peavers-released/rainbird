import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Card } from "@astryxdesign/core/Card";
import { DropdownMenu } from "@astryxdesign/core/DropdownMenu";
import { Grid } from "@astryxdesign/core/Grid";
import { Heading } from "@astryxdesign/core/Heading";
import { HStack } from "@astryxdesign/core/HStack";
import { Link } from "@astryxdesign/core/Link";
import { StatusDot } from "@astryxdesign/core/StatusDot";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { checkRestrictions, inUse, setRainDelay, stopWatering, type Program, type Schedule, type Status } from "../api";
import { useLive } from "../data";
import { age, day, dayName, days, duration, moment, summary } from "../format";
import { Failed, Section, SectionHead, Waiting } from "../kit/kit";
import { SyncBanner } from "../sync";
import { cyclic, nextRun, startMinutes, type Run } from "../week";
import { WeekGrid } from "./WeekGrid";

/** The api's messages start lower-case; on their own they read as sentences. */
const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const PAUSES = [1, 2, 3, 7, 14];

const clock = (minute: number) =>
  `${String(Math.floor(minute / 60) % 24).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}`;

/** "today at 19:00", "Wednesday at 06:00". */
function at(date: Date, run: Run, now: Date): string {
  const name = dayName(date, now);
  return `${name === "Today" || name === "Tomorrow" ? name.toLowerCase() : name} at ${run.start}`;
}

/**
 * Which zone of a run is watering, when the zone running now is one of a run
 * that started today and has not finished: "Evening run · zone 4 of 9 · done about 20:30".
 */
function inRun(programs: Program[], zone: number, now: Date): string | null {
  const next = nextRun(programs, now);
  if (!next?.running) return null;
  const program = programs.find((p) => p.id === next.run.program);
  const zones = program?.run_times.filter((r) => r.minutes > 0) ?? [];
  const index = zones.findIndex((r) => r.zone === zone);
  if (!program || index < 0) return null;
  return `${program.name} run · zone ${index + 1} of ${zones.length} · done about ${clock(next.run.at + next.run.minutes)}`;
}

/** What is happening now, in one sentence, and the one or two things to do about it. */
function Now({ status, schedule }: { status: Status; schedule: Schedule | null }) {
  const { act, now } = useLive();
  const today = new Date(now);
  const programs = schedule ? inUse(schedule) : [];
  const running = status.zones.filter((z) => z.running);
  const pause = (n: number) => act(() => setRainDelay(n), `Paused scheduled watering for ${days(n)}`);

  if (running.length > 0) {
    const zone = running[0];
    const context = inRun(programs, zone.zone, today) ?? "Started by hand";
    return (
      <VStack gap={4} className="home-now">
        <Text type="label" className="home-now-label" data-tone="water">
          Watering now
        </Text>
        <Heading level={1} type="display-2">
          {running.map((z) => z.name).join(", ")}
        </Heading>
        <Text color="secondary">{context}</Text>
        <HStack gap={2} wrap="wrap">
          <Button label="Stop watering" variant="destructive" clickAction={async () => void (await act(stopWatering, "Stopped watering"))} />
        </HStack>
      </VStack>
    );
  }

  if (status.rain_delay_days > 0) {
    return (
      <VStack gap={4} className="home-now">
        <Text type="label" className="home-now-label" data-tone="warning">
          Paused
        </Text>
        <Heading level={1} type="display-2">
          Scheduled watering is paused for {status.rain_delay_days === 1 ? "today" : `${days(status.rain_delay_days)}`}.
        </Heading>
        <Text color="secondary">The controller counts the days down by itself. Watering a zone by hand still works.</Text>
        <HStack gap={2} wrap="wrap">
          <Button label="Resume now" variant="primary" clickAction={async () => void (await act(() => setRainDelay(0), "Scheduled watering is back on"))} />
        </HStack>
      </VStack>
    );
  }

  const next = schedule ? nextRun(programs, today) : null;
  const unknown = schedule ? cyclic(programs) : [];
  const program = next && programs.find((p) => p.id === next.run.program);
  const later = next && program && (
    <>
      Next is the <span className="home-run">{next.run.name}</span> run, {at(next.date, next.run, today)}.
    </>
  );
  return (
    <VStack gap={4} className="home-now">
      <Text type="label" className="home-now-label">
        Right now
      </Text>
      <Heading level={1} type="display-2" textWrap="balance">
        Nothing is watering.{" "}
        {later ?? (schedule === null ? "" : unknown.length > 0 ? "" : "Nothing is set to water on its own.")}
      </Heading>
      {next && program && (
        <Text color="secondary">
          It waters {program.run_times.filter((r) => r.minutes > 0).length} zones one after another and takes about{" "}
          {duration(startMinutes(program))}.
        </Text>
      )}
      {unknown.length > 0 && (
        <Text color="secondary">
          {unknown.map((p) => p.name).join(" and ")} {unknown.length === 1 ? "waters" : "water"} every few days; only the
          controller knows which day is next.
        </Text>
      )}
      <HStack gap={2} wrap="wrap">
        <Button label="Water a zone" href="/zones" />
        <DropdownMenu
          button={{ label: "Pause watering", variant: "secondary" }}
          items={PAUSES.map((n) => ({ label: n === 7 ? "For a week" : n === 14 ? "For two weeks" : `For ${days(n)}`, onClick: () => void pause(n) }))}
        />
      </HStack>
    </VStack>
  );
}

/** The schedule in use, the restriction stage and the rain sensor, side by side. */
function Glance({ status, schedule }: { status: Status; schedule: Schedule | null }) {
  const { restrictions: r, tell, setRestrictions, refreshSchedule } = useLive();
  const current = schedule?.schedules.find((s) => s.in_use);
  const wet = status.rain_sensor_active;
  const obeyed = status.rain_sensor_enabled;
  const followed = r?.following && r.profile && current && r.profile === current.name;
  const restrictionTone = !r?.following ? "neutral" : r.problem ? "warning" : followed ? "success" : r.stage ? "warning" : "neutral";
  return (
    <Grid columns={{ minWidth: 240 }} gap={4}>
      <Card padding={5}>
        <VStack gap={2}>
          <Text type="label" color="secondary">
            Schedule in use
          </Text>
          <Text size="lg" weight="semibold">
            {current?.name ?? "None"}
          </Text>
          <Text type="supporting" color="secondary">
            {current ? summary(current.runs) : schedule ? "Pick one on the Schedules page." : "Reading…"}
          </Text>
          <Link href="/schedules">See its runs</Link>
        </VStack>
      </Card>
      <Card padding={5}>
        <VStack gap={2}>
          <Text type="label" color="secondary">
            Water restrictions
          </Text>
          <HStack gap={2} vAlign="center">
            <StatusDot variant={restrictionTone} label={r?.problem ? "Needs a look" : "Stage"} />
            <Text size="lg" weight="semibold">
              {!r?.following ? "Not followed" : r.stage ? `Stage ${r.stage}${r.since ? ` since ${day(r.since)}` : ""}` : "Stage unknown"}
            </Text>
          </HStack>
          <Text type="supporting" color="secondary">
            {!r?.following
              ? "Choose your water utility in Settings to switch schedules with its stage."
              : r.problem
                ? sentence(r.problem)
                : followed
                  ? `${current?.name} is the schedule for it.${r.checked_at ? ` Checked ${moment(r.checked_at)}.` : ""}`
                  : r.profile
                    ? `It calls for ${r.profile}, but ${current?.name ?? "another"} is in use: chosen by hand. It switches when the stage changes.`
                    : "No schedule is set for this stage."}
          </Text>
          {r?.upcoming && (
            <Text type="supporting" color="secondary">
              Stage {r.upcoming.stage} starts {day(r.upcoming.from)}.
            </Text>
          )}
          {r?.following ? (
            <Link
              href="#"
              onClick={(e) => {
                e.preventDefault();
                void tell(async () => {
                  const checked = await checkRestrictions();
                  setRestrictions(checked);
                  await refreshSchedule();
                  if (checked.problem) throw new Error(checked.problem);
                }, "Checked the water restrictions");
              }}
            >
              Check now
            </Link>
          ) : (
            <Link href="/settings/restrictions">Choose a utility</Link>
          )}
        </VStack>
      </Card>
      <Card padding={5}>
        <VStack gap={2}>
          <Text type="label" color="secondary">
            Rain
          </Text>
          <HStack gap={2} vAlign="center">
            <StatusDot variant={wet ? "warning" : "success"} label={wet ? "Rain" : "Dry"} />
            <Text size="lg" weight="semibold">
              {wet ? "The sensor reports rain" : "Dry"}
            </Text>
          </HStack>
          <Text type="supporting" color="secondary">
            {obeyed === undefined
              ? "This controller does not say whether it obeys the sensor."
              : obeyed
                ? wet
                  ? "Scheduled runs are skipped until it dries."
                  : "Scheduled runs are skipped while it rains."
                : wet
                  ? "Ignored: scheduled runs go ahead anyway."
                  : "Ignored: scheduled runs go ahead whatever it says."}
          </Text>
          <Link href="/settings/rain">Change in Settings</Link>
        </VStack>
      </Card>
    </Grid>
  );
}

export default function Home() {
  const { status, schedule, refreshStatus, refreshSchedule } = useLive();
  if (status.state === "loading") return <Waiting label="Reading the controller" />;
  if (status.state === "failed") return <Failed what="the controller" error={status.error} retry={() => void refreshStatus()} />;
  const s = status.data;
  const sched = schedule.state === "ready" ? schedule.data : null;
  return (
    <VStack gap={8}>
      <Now status={s} schedule={sched} />
      <SyncBanner />
      <Glance status={s} schedule={sched} />
      <Section>
        <SectionHead title="The next 7 days">
          <Link href="/schedules">Edit runs</Link>
        </SectionHead>
        {schedule.state === "ready" ? (
          <WeekGrid programs={inUse(schedule.data)} pausedDays={s.rain_delay_days} />
        ) : schedule.state === "loading" ? (
          <Waiting label="Reading the schedules" />
        ) : (
          <Banner
            status="error"
            title="Could not read the schedules"
            description={schedule.error}
            endContent={<Button label="Try again" size="sm" clickAction={() => refreshSchedule()} />}
          />
        )}
      </Section>
      <Text type="supporting" color="secondary">
        {s.model} · read {age(s.read_at, Date.now())}
      </Text>
    </VStack>
  );
}
