import { useState } from "react";
import { Button } from "@astryxdesign/core/Button";
import { Dialog, DialogHeader } from "@astryxdesign/core/Dialog";
import { HStack } from "@astryxdesign/core/HStack";
import { NumberInput } from "@astryxdesign/core/NumberInput";
import { StatusDot } from "@astryxdesign/core/StatusDot";
import { Table, pixel, proportional, type TableColumn } from "@astryxdesign/core/Table";
import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { VStack } from "@astryxdesign/core/VStack";
import { inUse, renameZone, startZone, stopWatering, type Program, type Zone } from "../api";
import { useLive } from "../data";
import { Failed, PageHead, Pinned, Section, SectionHead, Waiting } from "../kit/kit";

const DEFAULT_MINUTES = 10;
const MAX_MINUTES = 180;
/** As the api checks a zone's name (settings.rs). */
const MAX_NAME = 40;

type Row = Zone & { uses: string } & Record<string, unknown>;

/** "17 min in Morning, 13 in Evening": what the schedule in use gives a zone. */
function uses(zone: number, runs: Program[]): string {
  const parts = runs
    .map((p) => ({ name: p.name, minutes: p.run_times.find((r) => r.zone === zone)?.minutes ?? 0 }))
    .filter((p) => p.minutes > 0)
    .map((p, i) => `${p.minutes}${i === 0 ? " min" : ""} in ${p.name}`);
  return parts.join(", ");
}

/** Rename one zone; an empty name goes back to its number. */
function RenameDialog({ zone, onClose }: { zone: Zone | null; onClose: () => void }) {
  const { settings, setStatus, refreshSchedule, refreshSettings, tell } = useLive();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const pinned = settings.state === "ready" ? settings.data.zones.env : null;
  const save = async () => {
    if (!zone) return;
    setBusy(true);
    const n = name.trim();
    const ok = await tell(async () => {
      setStatus(await renameZone(zone.zone, n));
      await Promise.all([refreshSchedule(), refreshSettings()]);
    }, n ? `Zone ${zone.zone} is ${n}` : `Zone ${zone.zone} has no name now`);
    setBusy(false);
    if (ok) onClose();
  };
  const tooLong = name.trim().length > MAX_NAME;
  return (
    <Dialog
      isOpen={zone !== null}
      onOpenChange={(open) => {
        if (open && zone) setName(zone.name === `Zone ${zone.zone}` ? "" : zone.name);
        if (!open && !busy) onClose();
      }}
      purpose="form"
      width={440}
      padding={6}
    >
      <VStack gap={6}>
        <DialogHeader
          title={`Rename zone ${zone?.zone ?? ""}`}
          subtitle="The name shows everywhere: runs, Home and agents. The controller keeps its number."
          hasDivider={false}
        />
        {pinned && <Pinned by={pinned} />}
        <TextInput
          label="Name"
          placeholder={zone ? `Zone ${zone.zone}` : ""}
          value={name}
          onChange={setName}
          onEnter={() => void save()}
          isDisabled={!!pinned}
          status={tooLong ? { type: "error", message: `Up to ${MAX_NAME} characters.` } : undefined}
        />
        <HStack gap={2} hAlign="end">
          <Button label="Cancel" variant="ghost" clickAction={onClose} isDisabled={busy} />
          <Button label="Save" variant="primary" clickAction={save} isDisabled={!!pinned || tooLong} isLoading={busy} />
        </HStack>
      </VStack>
    </Dialog>
  );
}

export default function Zones() {
  const { status, schedule, act, refreshStatus } = useLive();
  const [minutes, setMinutes] = useState<Record<number, number>>({});
  const [renaming, setRenaming] = useState<Zone | null>(null);
  if (status.state === "loading") return <Waiting label="Reading the controller" />;
  if (status.state === "failed") return <Failed what="the controller" error={status.error} retry={() => void refreshStatus()} />;
  const runs = schedule.state === "ready" ? inUse(schedule.data) : null;
  const zones: Row[] = status.data.zones.map((z) => ({ ...z, uses: runs ? uses(z.zone, runs) : "" }));
  const used = runs ? zones.filter((z) => z.uses !== "" || z.running) : zones;
  const spare = runs ? zones.filter((z) => z.uses === "" && !z.running) : [];

  const columns = (quiet: boolean): TableColumn<Row>[] => [
    {
      key: "name",
      header: "Zone",
      width: proportional(1),
      renderCell: (z) => (
        <HStack gap={3} vAlign="center">
          <StatusDot variant={z.running ? "accent" : "neutral"} label={z.running ? "Watering" : "Off"} isPulsing={z.running} />
          <VStack gap={0}>
            <Text type="label">{z.name}</Text>
            <Text type="supporting" color="secondary">
              {z.running ? `Zone ${z.zone} · watering now` : quiet ? `Zone ${z.zone}` : `Zone ${z.zone} · ${z.uses}`}
            </Text>
          </VStack>
        </HStack>
      ),
    },
    {
      key: "minutes",
      header: "Minutes",
      width: pixel(120),
      renderCell: (z) =>
        z.running ? null : (
          <NumberInput
            label={`Minutes for ${z.name}`}
            isLabelHidden
            size="sm"
            units="min"
            isIntegerOnly
            min={1}
            max={MAX_MINUTES}
            value={minutes[z.zone] ?? DEFAULT_MINUTES}
            onChange={(v) => setMinutes((m) => ({ ...m, [z.zone]: v }))}
          />
        ),
    },
    {
      key: "action",
      header: "",
      width: pixel(220),
      align: "end",
      renderCell: (z) => (
        <HStack gap={2} hAlign="end">
          {z.running ? (
            <Button label="Stop" variant="destructive" size="sm" clickAction={async () => void (await act(stopWatering, `Stopped ${z.name}`))} />
          ) : (
            <Button
              label="Water now"
              size="sm"
              clickAction={async () => {
                const m = minutes[z.zone] ?? DEFAULT_MINUTES;
                await act(() => startZone(z.zone, m), `Watering ${z.name} for ${m} min`);
              }}
            />
          )}
          <Button label="Rename" size="sm" variant="ghost" clickAction={() => setRenaming(z)} />
        </HStack>
      ),
    },
  ];

  return (
    <VStack gap={8}>
      <PageHead
        title="Zones"
        description="The areas of your yard, as wired to the controller. Water one now for as long as you like, or rename it. One zone waters at a time, so starting one stops the one running."
      />
      <Section>
        <SectionHead
          title={runs ? "Watered by the schedule in use" : `${zones.length} zones`}
          note={runs ? "Each with the minutes its runs give it." : undefined}
        />
        <Table data={used} columns={columns(false)} idKey="zone" density="balanced" dividers="rows" hasHover />
      </Section>
      {spare.length > 0 && (
        <Section>
          <SectionHead title="Not in any run in use" note="Wired, but the schedule in use does not water them. Water them by hand here." />
          <Table data={spare} columns={columns(true)} idKey="zone" density="compact" dividers="rows" hasHover />
        </Section>
      )}
      <RenameDialog zone={renaming} onClose={() => setRenaming(null)} />
    </VStack>
  );
}
