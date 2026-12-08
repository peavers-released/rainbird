import { Button } from "@astryxdesign/core/Button";
import { HStack } from "@astryxdesign/core/HStack";
import { Link } from "@astryxdesign/core/Link";
import { RadioList, RadioListItem } from "@astryxdesign/core/RadioList";
import { Selector } from "@astryxdesign/core/Selector";
import { StatusDot } from "@astryxdesign/core/StatusDot";
import { Table, pixel, proportional, type TableColumn } from "@astryxdesign/core/Table";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { checkRestrictions, getRestrictions, setFollowing, setScheduleRule, type Schedule, type SourceId } from "../../api";
import { useLive } from "../../data";
import { day, moment, summary } from "../../format";
import { Failed, PageHead, Pinned, Section, SectionHead, Waiting } from "../../kit/kit";

/** The api's messages start lower-case; on their own they read as sentences. */
const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const NONE = "none";

type Row = { rule: string; label: string; schedule?: number; today: boolean } & Record<string, unknown>;

/** Which schedule goes in use for each rule, chosen here or on the schedule itself. */
function RuleTable({ schedule }: { schedule: Schedule }) {
  const { restrictions, setSchedule, tell } = useLive();
  const rows: Row[] = schedule.rules.map((r) => ({
    rule: r.rule,
    label: r.label,
    schedule: schedule.schedules.find((s) => s.rule === r.rule)?.id,
    today: restrictions?.rule === r.rule,
  }));
  const choose = (row: Row, value: string | null) => {
    if (value === null) return;
    const next = value === NONE ? null : Number(value);
    if (next === (row.schedule ?? null)) return;
    const picked = schedule.schedules.find((s) => s.id === next);
    void tell(
      async () => setSchedule(next !== null ? await setScheduleRule(next, row.rule) : await setScheduleRule(row.schedule as number, null)),
      picked ? `${picked.name} is the schedule for ${row.label}` : `No schedule for ${row.label}`,
    );
  };
  const columns: TableColumn<Row>[] = [
    {
      key: "label",
      header: "Stage",
      width: proportional(1),
      renderCell: (r) => (
        <HStack gap={2} vAlign="center">
          <Text type="label">{r.label}</Text>
          {r.today && (
            <>
              <StatusDot variant="success" label="Today" />
              <Text type="supporting" color="secondary">
                Today
              </Text>
            </>
          )}
        </HStack>
      ),
    },
    {
      key: "schedule",
      header: "Schedule",
      width: pixel(260),
      renderCell: (r) => (
        <Selector
          label={`Schedule for ${r.label}`}
          isLabelHidden
          size="sm"
          width={240}
          value={r.schedule === undefined ? NONE : String(r.schedule)}
          onChange={(v) => choose(r, v)}
          options={[
            { value: NONE, label: "None: leave things as they are" },
            ...schedule.schedules.map((s) => ({ value: String(s.id), label: s.name, description: summary(s.runs) })),
          ]}
        />
      ),
    },
  ];
  return <Table data={rows} columns={columns} idKey="rule" density="balanced" dividers="rows" />;
}

/** The stage in force, when it was read, and what comes next. */
function Today() {
  const { restrictions: r, tell, setRestrictions, refreshSchedule } = useLive();
  if (!r) return <Waiting label="Reading the restrictions" />;
  return (
    <VStack gap={2}>
      <Text size="lg" weight="semibold">
        {r.stage ? `Stage ${r.stage}${r.since ? `, since ${day(r.since)}` : ""}` : "The stage is not known yet"}
      </Text>
      <Text color="secondary">
        {r.problem
          ? sentence(r.problem)
          : r.profile
            ? `${r.rule_label ?? "This stage"} calls for ${r.profile}.${r.applied ? ` ${r.applied} was put in use${r.applied_at ? ` on ${moment(r.applied_at)}` : ""}.` : ""}`
            : r.rule_label
              ? `No schedule is set for ${r.rule_label}, so the schedule in use stays as it is.`
              : ""}
      </Text>
      {r.upcoming && (
        <Text color="secondary">
          Stage {r.upcoming.stage} starts {day(r.upcoming.from)}.
        </Text>
      )}
      <HStack gap={3} vAlign="center">
        <Button
          label="Check now"
          size="sm"
          clickAction={async () =>
            void (await tell(async () => {
              const checked = await checkRestrictions();
              setRestrictions(checked);
              await refreshSchedule();
              if (checked.problem) throw new Error(checked.problem);
            }, "Checked the water restrictions"))
          }
        />
        {r.checked_at && (
          <Text type="supporting" color="secondary">
            Last checked {moment(r.checked_at)}
          </Text>
        )}
      </HStack>
    </VStack>
  );
}

export default function WaterRestrictions() {
  const { settings, setSettings, refreshSettings, setRestrictions, schedule, refreshSchedule, tell } = useLive();
  if (settings.state === "loading") return <Waiting label="Reading the settings" />;
  if (settings.state === "failed") return <Failed what="the settings" error={settings.error} retry={() => void refreshSettings()} />;
  const r = settings.data.restrictions;
  const choose = (value: string) => {
    const source = value === NONE ? null : (value as SourceId);
    const name = r.sources.find((s) => s.id === source)?.name;
    void tell(async () => {
      setSettings(await setFollowing(source));
      setRestrictions(await (source ? checkRestrictions() : getRestrictions()));
      await refreshSchedule();
    }, source ? `Following ${name}` : "No longer following a water utility");
  };
  return (
    <VStack gap={8}>
      <PageHead
        title="Water restrictions"
        description="Where your water utility sets watering stages, the app reads the stage every three hours and, when it changes, puts the schedule you chose for that stage in use. It never guesses: a page it cannot read, or a stage with no schedule, leaves things as they are and says so."
      />
      <Section>
        <SectionHead title="Your water utility" />
        {r.env && <Pinned by={r.env} />}
        <RadioList label="Follow the restrictions of" isLabelHidden value={r.source ?? NONE} onChange={choose} isDisabled={!!r.env}>
          <RadioListItem value={NONE} label="None" description="The schedule in use changes only when you change it." />
          {r.sources.map((s) => (
            <RadioListItem
              key={s.id}
              value={s.id}
              label={s.name}
              description={
                <>
                  {s.area}.{" "}
                  <Link href={s.url} isExternalLink>
                    Its watering rules
                  </Link>
                </>
              }
            />
          ))}
        </RadioList>
      </Section>
      {r.source && (
        <>
          <Section>
            <SectionHead title="Today" />
            <Today />
          </Section>
          <Section>
            <SectionHead
              title="A schedule for each stage"
              note={
                <>
                  Each holds your own watering days and times within the utility's rules. Make and edit them on{" "}
                  <Link href="/schedules">Schedules</Link>.
                </>
              }
            />
            {schedule.state === "ready" ? (
              <RuleTable schedule={schedule.data} />
            ) : schedule.state === "loading" ? (
              <Waiting label="Reading the schedules" />
            ) : (
              <Failed what="the schedules" error={schedule.error} retry={() => void refreshSchedule()} />
            )}
          </Section>
        </>
      )}
    </VStack>
  );
}
