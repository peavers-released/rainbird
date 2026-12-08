import { useState } from "react";
import { useNavigate, useParams } from "react-router";
import { AlertDialog } from "@astryxdesign/core/AlertDialog";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { EmptyState } from "@astryxdesign/core/EmptyState";
import { HStack } from "@astryxdesign/core/HStack";
import { NumberInput } from "@astryxdesign/core/NumberInput";
import { Selector } from "@astryxdesign/core/Selector";
import { Table, pixel, proportional, type TableColumn } from "@astryxdesign/core/Table";
import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { TimeInput, type ISOTimeString } from "@astryxdesign/core/TimeInput";
import { ToggleButton, ToggleButtonGroup } from "@astryxdesign/core/ToggleButton";
import { VStack } from "@astryxdesign/core/VStack";
import { createRun, deleteRun, setRun, type Program, type ScheduleSet, type Zone } from "../api";
import { useLive } from "../data";
import { duration, when } from "../format";
import { IconSchedule } from "../kit/icons";
import { Failed, PageHead, Section, SectionHead, Waiting } from "../kit/kit";
import {
  MAX_CYCLE_DAYS,
  MAX_RUN_MINUTES,
  MAX_STARTS,
  WEEKDAYS,
  blankDraft,
  changeOf,
  clashes,
  draftOf,
  endOf,
  errors,
  idleBecause,
  perStart,
  sameChange,
  type Draft,
  type Frequency,
} from "../program";
import { scheduleLink } from "./Schedules";

const DAY_LABELS: Record<string, string> = { sun: "Sun", mon: "Mon", tue: "Tue", wed: "Wed", thu: "Thu", fri: "Fri", sat: "Sat" };

type ZoneRow = { zone: number; name: string } & Record<string, unknown>;

/** As the api checks a program's name (profiles.rs `program_name`). */
const MAX_NAME = 40;

function nameProblem(name: string, others: Program[]): string | null {
  const n = name.trim();
  if (n === "") return "Give the run a name, such as Morning.";
  if (n.length > MAX_NAME) return `A name is at most ${MAX_NAME} characters.`;
  if (/^\d+$/.test(n) || /^[abc]$/i.test(n)) return "That reads as a number or a controller slot: use a word.";
  if (n.includes("/")) return "A name has no slashes.";
  if (others.some((p) => p.name.trim().toLowerCase() === n.toLowerCase())) return `This schedule has a run named ${n} already.`;
  return null;
}

/** Where a run's schedule page is, with that schedule open. */

/**
 * Make a run or edit one: its name, its days, start times and the minutes
 * each zone waters at every start. Saving changes the app's schedules at
 * once (POST /api/schedules/{id}/runs, PUT /api/runs/{id}); the server loads
 * runs into the controller's three slots in the background.
 */
export default function RunEdit() {
  const { schedule: scheduleId = "", id = "" } = useParams();
  const { schedule, status, refreshSchedule, refreshStatus } = useLive();
  if (schedule.state === "loading") return <Waiting label="Reading the schedules" />;
  if (schedule.state === "failed") return <Failed what="the schedules" error={schedule.error} retry={() => void refreshSchedule()} />;
  const isNew = id === "new";
  const set = schedule.data.schedules.find((s) => String(s.id) === scheduleId);
  const program = isNew ? null : set?.runs.find((p) => String(p.id) === id);
  if (!set || (!isNew && !program)) {
    return (
      <EmptyState
        icon={<IconSchedule />}
        title={set ? "There is no such run" : "There is no such schedule"}
        description="It may have been deleted."
        actions={<Button label="Back to the schedules" href="/schedules" />}
      />
    );
  }
  if (status.state === "loading") return <Waiting label="Reading the zones" />;
  if (status.state === "failed") return <Failed what="the zones" error={status.error} retry={() => void refreshStatus()} />;
  const adjust = Math.max(100, ...schedule.data.schedules.flatMap((s) => s.runs).map((p) => p.seasonal_adjust));
  return <Editor key={program?.id ?? "new"} program={program ?? null} zones={status.data.zones} set={set} adjust={adjust} />;
}

/** "Every 3 days" reads "every 3 days" mid-sentence; day names keep their capital. */
function midSentence(text: string): string {
  return /^(Sun|Mon|Tue|Wed|Thu|Fri|Sat)/.test(text) ? text : text.charAt(0).toLowerCase() + text.slice(1);
}

function Editor({ program, zones, set, adjust: fallback }: { program: Program | null; zones: Zone[]; set: ScheduleSet; adjust: number }) {
  const navigate = useNavigate();
  const { setSchedule, tell } = useLive();
  // Every run in the schedule waters once it is in use: check this one against them all.
  const programs = set.runs.map((p) => ({ ...p, enabled: true }));
  const back = scheduleLink(set.id);
  const wired = zones.map((z) => z.zone);
  const [initial] = useState(() => (program ? draftOf(program, wired) : blankDraft(wired)));
  const [draft, setDraft] = useState<Draft>(initial);
  const change = (next: Partial<Draft>) => setDraft((d) => ({ ...d, ...next }));
  const [name, setName] = useState(program?.name ?? "");
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState(false);

  // A new run waters at the controller's seasonal adjust, like the rest.
  const adjust = program?.seasonal_adjust ?? fallback;
  const others = programs.filter((p) => p.id !== program?.id);
  const badName = nameProblem(name, others);
  const problems = [...(badName ? [badName] : []), ...errors(draft)];
  const changed = !program || !sameChange(draft, initial) || name.trim() !== program.name;
  const length = perStart(draft, adjust);
  const idle = idleBecause(draft);
  const overlaps = errors(draft).length === 0 ? clashes(draft, adjust, program?.id ?? null, programs) : [];
  const shown = name.trim() || "New run";
  const planned = changeOf(draft);
  const zoneCount = Object.values(draft.minutes).filter((m) => m > 0).length;

  const save = async () => {
    const body = { ...planned, name: name.trim() };
    const ok = await tell(
      async () => setSchedule(await (program ? setRun(program.id, body) : createRun(set.id, body))),
      set.in_use ? `Saved ${shown}. The controller gets it before its next start.` : `Saved ${shown} in ${set.name}.`,
    );
    if (ok) navigate(back);
  };
  /** Scale every zone's minutes, for a hotter or cooler spell. */
  const scale = (factor: number) =>
    change({
      minutes: Object.fromEntries(
        Object.entries(draft.minutes).map(([z, m]) => [z, m > 0 ? Math.min(MAX_RUN_MINUTES, Math.max(1, Math.round(m * factor))) : 0]),
      ),
    });
  const remove = async () => {
    if (!program) return;
    setBusy(true);
    try {
      const ok = await tell(async () => setSchedule(await deleteRun(program.id)), `Deleted ${program.name}`);
      if (ok) navigate(back);
    } finally {
      setBusy(false);
      setDeleting(false);
    }
  };

  const zoneRows: ZoneRow[] = zones.map((z) => ({ zone: z.zone, name: z.name }));
  const zoneColumns: TableColumn<ZoneRow>[] = [
    {
      key: "name",
      header: "Zone",
      width: proportional(1),
      renderCell: (r) => (
        <VStack gap={0}>
          <Text>{r.name}</Text>
          <Text type="supporting" color="secondary" className="mono">
            Zone {r.zone}
          </Text>
        </VStack>
      ),
    },
    {
      key: "minutes",
      header: "Minutes each start",
      width: pixel(170),
      align: "end",
      renderCell: (r) => (
        <NumberInput
          label={`Minutes for ${r.name}`}
          isLabelHidden
          size="sm"
          units="min"
          isIntegerOnly
          min={0}
          max={MAX_RUN_MINUTES}
          value={draft.minutes[r.zone] ?? 0}
          onChange={(v) => change({ minutes: { ...draft.minutes, [r.zone]: v } })}
          width={130}
        />
      ),
    },
  ];

  const actions = (
    <>
      {program && <Button label="Delete" variant="ghost" clickAction={() => setDeleting(true)} />}
      <Button label="Cancel" variant="ghost" href={back} />
      <Button label="Save" variant="primary" isDisabled={!changed || problems.length > 0} clickAction={save} />
    </>
  );

  return (
    <VStack gap={8}>
      <PageHead
        title={program ? program.name : "New run"}
        description={
          idle
            ? `In ${set.name}. Set its days, a start time and some minutes for it to water.`
            : `In ${set.name}. Waters ${midSentence(when({ ...planned, weekdays: planned.weekdays ?? [] }))}: ${zoneCount} ${zoneCount === 1 ? "zone" : "zones"} one after another, about ${duration(length)} each start.${set.in_use ? "" : ` It waters only while ${set.name} is in use.`}`
        }
        actions={actions}
      />

      <Section>
        <SectionHead title="Name" />
        <TextInput
          label="Name"
          isLabelHidden
          placeholder="Morning"
          value={name}
          onChange={setName}
          width={320}
          status={badName && name !== "" ? { type: "error", message: badName } : undefined}
        />
      </Section>

      <Section>
        <SectionHead title="Days" />
        <Selector
          label="Waters on"
          isLabelHidden
          size="sm"
          presentation="adaptive"
          width={260}
          value={draft.frequency}
          onChange={(v) => v && change({ frequency: v as Frequency })}
          options={[
            { value: "weekdays", label: "Days of the week" },
            { value: "every_n_days", label: "Every few days" },
            { value: "odd_days", label: "Odd days of the month" },
            { value: "even_days", label: "Even days of the month" },
          ]}
        />
        {draft.frequency === "weekdays" && (
          <ToggleButtonGroup
            label="Days of the week"
            type="multiple"
            size="sm"
            value={draft.weekdays}
            onChange={(v) => change({ weekdays: Array.isArray(v) ? v : [] })}
          >
            {WEEKDAYS.map((d) => (
              <ToggleButton key={d} value={d} label={DAY_LABELS[d]} />
            ))}
          </ToggleButtonGroup>
        )}
        {draft.frequency === "every_n_days" && (
          <VStack gap={2}>
            <NumberInput
              label="Every"
              size="sm"
              units="days"
              isIntegerOnly
              min={1}
              max={MAX_CYCLE_DAYS}
              value={draft.everyDays}
              onChange={(v) => change({ everyDays: v })}
              width={140}
            />
            <Text type="supporting" color="secondary">
              The controller counts the days from its own start day for this program, so the week view cannot tell which days those are.
            </Text>
          </VStack>
        )}
        {(draft.frequency === "odd_days" || draft.frequency === "even_days") && (
          <Text type="supporting" color="secondary">
            {draft.frequency === "odd_days" ? "The 1st, 3rd, 5th and so on of each month." : "The 2nd, 4th, 6th and so on of each month."}
          </Text>
        )}
      </Section>

      <Section>
        <SectionHead title="Start times" note={`Each start waters the zones below one after another. Up to ${MAX_STARTS} a day.`} />
        <VStack gap={2}>
          {draft.starts.map((s, i) => (
            <HStack key={i} gap={3} vAlign="center">
              <TimeInput
                label={`Start ${i + 1}`}
                isLabelHidden
                size="sm"
                hourFormat="24h"
                increment={5}
                presentation="text-input"
                value={/^\d\d:\d\d$/.test(s) ? (s as unknown as ISOTimeString) : undefined}
                onChange={(v) => change({ starts: draft.starts.map((x, j) => (j === i ? (v ?? "").slice(0, 5) : x)) })}
                width={130}
              />
              <Text type="supporting" color="secondary" className="mono">
                {s && length > 0 ? `until ${endOf(s, length)}` : ""}
              </Text>
              <Button label="Remove" size="sm" variant="ghost" clickAction={() => change({ starts: draft.starts.filter((_, j) => j !== i) })} />
            </HStack>
          ))}
          <HStack>
            <Button
              label="Add a start time"
              size="sm"
              isDisabled={draft.starts.length >= MAX_STARTS}
              clickAction={() => change({ starts: [...draft.starts, ""] })}
            />
          </HStack>
        </VStack>
      </Section>

      <Section>
        <SectionHead
          title="Zones"
          note={`Minutes each zone waters at every start; 0 leaves it out. Each start takes ${duration(length)}${adjust !== 100 ? `, at the controller's ${adjust}% seasonal adjust` : ""}.`}
        >
          <Button label="All 10% less" size="sm" variant="ghost" clickAction={() => scale(0.9)} />
          <Button label="All 10% more" size="sm" variant="ghost" clickAction={() => scale(1.1)} />
        </SectionHead>
        <Table data={zoneRows} columns={zoneColumns} idKey="zone" density="compact" dividers="rows" />
      </Section>

      {(problems.length > 0 || idle || overlaps.length > 0) && (
        <VStack gap={3}>
          {problems.length > 0 && <Banner status="error" title="Fix these to save" description={problems.join(" ")} />}
          {idle && problems.length === 0 && <Banner status="warning" title="This run will not water" description={idle} />}
          {overlaps.length > 0 && (
            <Banner
              status="warning"
              title="Starts run into each other"
              description={`${overlaps.join(" ")} The controller waters one zone at a time, so a later start waits and finishes late.`}
            />
          )}
        </VStack>
      )}

      <HStack gap={2} hAlign="end">
        {actions}
      </HStack>

      <AlertDialog
        isOpen={deleting}
        onOpenChange={(open) => {
          if (!open && !busy) setDeleting(false);
        }}
        title={`Delete ${program?.name ?? ""}?`}
        description={`It is gone from ${set.name}${program?.slot ? ", and the controller drops it" : ""}. This cannot be undone.`}
        actionLabel="Delete"
        actionVariant="destructive"
        isActionLoading={busy}
        onAction={remove}
      />
    </VStack>
  );
}
