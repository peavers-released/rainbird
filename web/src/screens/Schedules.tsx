import { useState, type ReactElement } from "react";
import { Navigate, useNavigate, useParams, useSearchParams } from "react-router";
import { AlertDialog } from "@astryxdesign/core/AlertDialog";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Dialog, DialogHeader } from "@astryxdesign/core/Dialog";
import { EmptyState } from "@astryxdesign/core/EmptyState";
import { HStack } from "@astryxdesign/core/HStack";
import { List, ListItem } from "@astryxdesign/core/List";
import { MoreMenu } from "@astryxdesign/core/MoreMenu";
import { Selector } from "@astryxdesign/core/Selector";
import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { VStack } from "@astryxdesign/core/VStack";
import {
  createSchedule,
  deleteSchedule,
  renameSchedule,
  setScheduleRule,
  useSchedule,
  type Program,
  type Schedule,
  type ScheduleSet,
} from "../api";
import { useLive } from "../data";
import { duration, summary, when } from "../format";
import { IconSchedule } from "../kit/icons";
import { Failed, PageHead, Section, SectionHead, SettingRow, Waiting } from "../kit/kit";
import { DriftBanner, PendingBadge, SyncBanner } from "../sync";
import { startMinutes } from "../week";
import { WeekGrid } from "./WeekGrid";

/** As the api checks a schedule's name (profiles.rs). */
const MAX_NAME = 40;
const NO_RULE = "none";
const EMPTY = "empty";
const FIELD_WIDTH = 320;

export const scheduleLink = (id: number) => `/schedules/${id}`;
const runLink = (set: ScheduleSet, run: Program | "new") => `/schedules/${set.id}/runs/${run === "new" ? "new" : run.id}`;

/** "9 zones: 6 at 17 min, 3 at 5 min": a run's zones in a line, grouped when they share minutes. */
function zonesLine(p: Program): string {
  const on = p.run_times.filter((r) => r.minutes > 0);
  if (on.length === 0) return "No zones";
  const byMinutes = new Map<number, number>();
  for (const r of on) byMinutes.set(r.minutes, (byMinutes.get(r.minutes) ?? 0) + 1);
  const groups = [...byMinutes].sort((a, b) => b[1] - a[1]);
  const parts = groups.slice(0, 3).map(([m, n]) => `${n} at ${m} min`);
  return `${on.length} ${on.length === 1 ? "zone" : "zones"}: ${parts.join(", ")}${groups.length > 3 ? ", …" : ""}`;
}

function nameProblem(name: string, schedules: ScheduleSet[], self?: number): string | null {
  const n = name.trim();
  if (n === "") return "Give it a name.";
  if (n.length > MAX_NAME) return `Up to ${MAX_NAME} characters.`;
  if (n.includes("/")) return "A name has no slashes.";
  if (schedules.some((s) => s.id !== self && s.name.trim().toLowerCase() === n.toLowerCase())) return `There is a schedule named ${n} already.`;
  return null;
}

/** The schedules once read; until then, the page to show instead. */
function useSchedules(): { data: Schedule } | { page: ReactElement } {
  const { schedule, refreshSchedule } = useLive();
  if (schedule.state === "loading") return { page: <Waiting label="Reading the schedules" /> };
  if (schedule.state === "failed") return { page: <Failed what="the schedules" error={schedule.error} retry={() => void refreshSchedule()} /> };
  return { data: schedule.data };
}

/** `/schedules`: opens the schedule in use, or a new one when there are none. */
export default function Schedules() {
  const got = useSchedules();
  if ("page" in got) return got.page;
  const first = got.data.schedules.find((s) => s.in_use) ?? got.data.schedules[0];
  return <Navigate to={first ? scheduleLink(first.id) : "/schedules/new"} replace />;
}

/** `/schedules/new`: name a schedule, empty or a copy of another (`?from=`). */
export function NewSchedule() {
  const { setSchedule, tell } = useLive();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const got = useSchedules();
  const list = "data" in got ? got.data.schedules : [];
  const from = list.find((s) => String(s.id) === params.get("from"));
  const [name, setName] = useState(from ? `${from.name} copy` : "");
  const [start, setStart] = useState(from ? String(from.id) : EMPTY);
  const [busy, setBusy] = useState(false);
  if ("page" in got) return got.page;
  const problem = name === "" ? null : nameProblem(name, list);
  const save = async () => {
    if (problem || name.trim() === "") return;
    setBusy(true);
    const n = name.trim();
    let made: number | undefined;
    const ok = await tell(async () => {
      const next = await createSchedule(n, start === EMPTY ? undefined : Number(start));
      setSchedule(next);
      made = next.schedules.find((s) => s.name === n)?.id;
    }, `Made ${n}`);
    setBusy(false);
    if (ok) navigate(made ? scheduleLink(made) : "/schedules");
  };
  return (
    <VStack gap={8}>
      <PageHead
        title="New schedule"
        description="A schedule is a set of runs, and each run waters some zones on set days and times. One schedule is in use at a time; keep others ready, such as one for each water restriction stage. A new one waits until you put it in use."
      />
      <Section>
        <VStack gap={6}>
          <TextInput
            label="Name"
            placeholder="Summer"
            value={name}
            onChange={setName}
            onEnter={() => void save()}
            width={FIELD_WIDTH}
            status={problem ? { type: "error", message: problem } : undefined}
          />
          <Selector
            label="Start from"
            value={start}
            width={FIELD_WIDTH}
            onChange={(v) => v && setStart(v)}
            options={[
              { value: EMPTY, label: "No runs" },
              ...list.map((s) => ({ value: String(s.id), label: `A copy of ${s.name}`, description: summary(s.runs) })),
            ]}
          />
          <HStack gap={2}>
            <Button label="Make it" variant="primary" clickAction={save} isDisabled={!!problem || name.trim() === ""} isLoading={busy} />
            <Button label="Cancel" variant="ghost" href={from ? scheduleLink(from.id) : "/schedules"} isDisabled={busy} />
          </HStack>
        </VStack>
      </Section>
    </VStack>
  );
}

function RenameSchedule({ set, isOpen, onClose, schedule }: { set: ScheduleSet; isOpen: boolean; onClose: () => void; schedule: Schedule }) {
  const { setSchedule, tell } = useLive();
  const [name, setName] = useState(set.name);
  const [busy, setBusy] = useState(false);
  const problem = nameProblem(name, schedule.schedules, set.id);
  const save = async () => {
    if (problem) return;
    setBusy(true);
    const n = name.trim();
    const ok = await tell(async () => setSchedule(await renameSchedule(set.id, n)), `Renamed ${set.name} to ${n}`);
    setBusy(false);
    if (ok) onClose();
  };
  return (
    <Dialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (open) setName(set.name);
        if (!open && !busy) onClose();
      }}
      purpose="form"
      width={440}
      padding={6}
    >
      <VStack gap={6}>
        <DialogHeader title={`Rename ${set.name}`} hasDivider={false} />
        <TextInput label="Name" value={name} onChange={setName} onEnter={() => void save()} status={problem ? { type: "error", message: problem } : undefined} />
        <HStack gap={2} hAlign="end">
          <Button label="Cancel" variant="ghost" clickAction={onClose} isDisabled={busy} />
          <Button label="Save" variant="primary" clickAction={save} isDisabled={!!problem || name.trim() === set.name} isLoading={busy} />
        </HStack>
      </VStack>
    </Dialog>
  );
}

/** One run in a line: what it is called, when it waters, how long, and its zones. */
function RunRow({ set, run }: { set: ScheduleSet; run: Program }) {
  return (
    <ListItem
      itemKey={run.id}
      href={runLink(set, run)}
      label={<Text weight="medium">{run.name}</Text>}
      description={
        <VStack gap={0.5}>
          <Text type="supporting" color="secondary">
            {run.active ? when(run) : "Not set to water: no days, start time or minutes yet"}
          </Text>
          <Text type="supporting" color="secondary">
            {zonesLine(run)}
          </Text>
        </VStack>
      }
      align="first-line"
      endContent={
        <HStack gap={3} vAlign="center">
          {run.pending && <PendingBadge />}
          {run.active && (
            <Text className="mono" color="secondary">
              {duration(startMinutes(run))}
              {run.starts.length > 1 ? ` × ${run.starts.length}` : ""}
            </Text>
          )}
          <Text color="secondary">Edit</Text>
        </HStack>
      }
    />
  );
}

/** Which restriction stage puts this schedule in use by itself. */
function RuleRow({ set, schedule }: { set: ScheduleSet; schedule: Schedule }) {
  const { setSchedule, tell, restrictions } = useLive();
  const following = !!restrictions?.following;
  const today = !!restrictions?.rule && set.rule === restrictions.rule;
  return (
    <SettingRow
      title="Used automatically for"
      description={
        following
          ? today
            ? "Your water utility is at this stage now."
            : "When your water utility moves to this stage, this schedule goes in use by itself."
          : "Follow your water utility in Settings › Water restrictions, and the schedule for its stage goes in use by itself."
      }
    >
      <Selector
        label="Used automatically for"
        isLabelHidden
        size="sm"
        width={260}
        value={set.rule ?? NO_RULE}
        options={[
          { value: NO_RULE, label: "No stage" },
          ...schedule.rules.map((r) => {
            const holder = schedule.schedules.find((s) => s.rule === r.rule && s.id !== set.id);
            return { value: r.rule, label: r.label, description: holder ? `Moves here from ${holder.name}` : undefined };
          }),
        ]}
        changeAction={async (v) => {
          const rule = v === NO_RULE || v === null ? null : v;
          const label = schedule.rules.find((r) => r.rule === rule)?.label;
          await tell(
            async () => setSchedule(await setScheduleRule(set.id, rule)),
            rule ? `${set.name} is the schedule for ${label}` : `${set.name} is not tied to a stage`,
          );
        }}
      />
    </SettingRow>
  );
}

/** `/schedules/:schedule`: one schedule, its runs, and what to do with it. */
export function SchedulePage() {
  const { schedule: id } = useParams();
  const { setSchedule, tell, restrictions, status } = useLive();
  const navigate = useNavigate();
  const [confirm, setConfirm] = useState<"use" | "delete" | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [busy, setBusy] = useState(false);
  const got = useSchedules();
  if ("page" in got) return got.page;
  const data = got.data;
  const set = data.schedules.find((s) => String(s.id) === id);
  if (!set) {
    return (
      <EmptyState
        icon={<IconSchedule />}
        title="No such schedule"
        description="It may have been deleted."
        actions={<Button label="Open the schedule in use" href="/schedules" />}
      />
    );
  }
  const current = data.schedules.find((s) => s.in_use);
  const paused = status.state === "ready" ? status.data.rain_delay_days : 0;
  const stageHolds = restrictions?.following && current?.rule && current.rule === restrictions.rule;
  const run = async () => {
    setBusy(true);
    try {
      if (confirm === "use") {
        await tell(async () => setSchedule(await useSchedule(set.id)), `${set.name} is in use. Sending it to the controller.`);
      } else if (confirm === "delete") {
        const ok = await tell(async () => setSchedule(await deleteSchedule(set.id)), `Deleted ${set.name}`);
        if (ok) navigate("/schedules");
      }
    } finally {
      setBusy(false);
      setConfirm(null);
    }
  };

  return (
    <VStack gap={8}>
      <PageHead
        title={set.name}
        description={
          (set.in_use ? "In use: its runs water on their days." : `Not in use: its runs wait. ${current ? `${current.name} is in use now.` : "No schedule is in use."}`) +
          (set.rule_label ? ` The schedule for ${set.rule_label}.` : "")
        }
        actions={
          <>
            {set.in_use ? (
              <Badge variant="success" label="In use" />
            ) : (
              <Button label="Use this schedule" variant="primary" clickAction={() => setConfirm("use")} />
            )}
            <MoreMenu
              label={`More for ${set.name}`}
              alignment="end"
              items={[
                { label: "Rename", onClick: () => setRenaming(true) },
                { label: "Duplicate", onClick: () => navigate(`/schedules/new?from=${set.id}`) },
                { type: "divider" },
                {
                  label: "Delete",
                  variant: "destructive",
                  isDisabled: set.in_use,
                  description: set.in_use ? "Put another schedule in use first" : undefined,
                  onClick: () => setConfirm("delete"),
                },
              ]}
            />
          </>
        }
      />
      {data.clash && <Banner status="error" title="More runs water at once than the controller holds" description={data.clash} />}
      <DriftBanner />
      <SyncBanner />

      <Section>
        <SectionHead title="Runs" note="Each run waters its zones one after another, at each of its start times, on its days.">
          {set.runs.length > 0 && <Button label="Add a run" size="sm" href={runLink(set, "new")} />}
        </SectionHead>
        {set.runs.length === 0 ? (
          <EmptyState
            icon={<IconSchedule />}
            title="No runs"
            description={`While ${set.name} is in use nothing waters on its own${set.rule ? ", which may be what this stage calls for" : ""}. Add a run to water on set days.`}
            actions={<Button label="Add a run" href={runLink(set, "new")} />}
            isCompact
          />
        ) : (
          <List density="balanced" hasDividers edge="flush" aria-label={`Runs in ${set.name}`}>
            {set.runs.map((r) => (
              <RunRow key={r.id} set={set} run={r} />
            ))}
          </List>
        )}
      </Section>

      <Section>
        <SectionHead title="Water restrictions" />
        <RuleRow set={set} schedule={data} />
      </Section>

      {set.runs.some((r) => r.active) && (
        <Section>
          <SectionHead title={set.in_use ? "The next 7 days" : "The next 7 days, if it were in use"} />
          <WeekGrid programs={set.runs.map((r) => ({ ...r, enabled: true }))} pausedDays={set.in_use ? paused : 0} />
        </Section>
      )}

      <RenameSchedule set={set} isOpen={renaming} schedule={data} onClose={() => setRenaming(false)} />
      <AlertDialog
        isOpen={confirm !== null}
        onOpenChange={(open) => {
          if (!open && !busy) setConfirm(null);
        }}
        title={confirm === "use" ? `Use ${set.name}?` : `Delete ${set.name}?`}
        description={
          confirm === "use"
            ? `Its runs start watering: ${summary(set.runs)}.${current ? ` ${current.name}'s runs stop.` : ""}${stageHolds ? ` ${current?.name} is the schedule for today's water restriction stage; ${set.name} stays in use until the stage changes.` : ""}`
            : `${set.name} and its ${set.runs.length === 1 ? "run" : `${set.runs.length} runs`} are deleted. This cannot be undone.`
        }
        actionLabel={confirm === "use" ? "Use it" : "Delete"}
        actionVariant={confirm === "use" ? "primary" : "destructive"}
        isActionLoading={busy}
        onAction={run}
      />
    </VStack>
  );
}
