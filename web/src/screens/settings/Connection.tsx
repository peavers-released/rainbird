import { useState } from "react";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { HStack } from "@astryxdesign/core/HStack";
import { MetadataList, MetadataListItem } from "@astryxdesign/core/MetadataList";
import { Switch } from "@astryxdesign/core/Switch";
import { SegmentedControl, SegmentedControlItem } from "@astryxdesign/core/SegmentedControl";
import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { VStack } from "@astryxdesign/core/VStack";
import { setController, setTimeZone, testController, type ConnectionChange, type Reached, type Scheme, type Settings } from "../../api";
import { useLive } from "../../data";
import { Failed, PageHead, Pinned, Section, SectionHead, SettingRow, Waiting, message } from "../../kit/kit";

/**
 * The controller's address, PIN and protocol, tried before they are kept.
 * Used by first-run setup and by Settings › Connection. A part the
 * environment pins shows as such and is not sent.
 */
export function ConnectionForm({ settings, onSaved, saveLabel = "Save" }: { settings: Settings; onSaved: (reached: Reached) => void; saveLabel?: string }) {
  const c = settings.controller;
  const pinned = (v: string) => c.env.includes(v);
  const [host, setHost] = useState(c.host ?? "");
  const [pin, setPin] = useState("");
  const [scheme, setScheme] = useState<Scheme>(c.scheme);
  const [result, setResult] = useState<{ ok: true; reached: Reached } | { ok: false; error: string } | null>(null);
  const [busy, setBusy] = useState<"test" | "save" | null>(null);

  const change = (): ConnectionChange => ({
    ...(pinned("RAINBIRD_HOST") ? {} : { host: host.trim() }),
    ...(pinned("RAINBIRD_PASSWORD") || pin === "" ? {} : { pin }),
    ...(pinned("RAINBIRD_SCHEME") ? {} : { scheme }),
  });
  const ready = (pinned("RAINBIRD_HOST") || host.trim() !== "") && (pinned("RAINBIRD_PASSWORD") || c.pin_set || pin !== "");
  const run = async (kind: "test" | "save") => {
    setBusy(kind);
    try {
      const reached = await (kind === "test" ? testController : setController)(change());
      setResult({ ok: true, reached });
      if (kind === "save") {
        setPin("");
        onSaved(reached);
      }
    } catch (e) {
      setResult({ ok: false, error: message(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <VStack gap={5}>
      <VStack gap={1}>
        <TextInput
          label="Address"
          description="The controller's IP address or host name on your network. Your router lists it; give it a fixed address there so it does not move."
          placeholder="192.168.1.20"
          value={host}
          onChange={setHost}
          isDisabled={pinned("RAINBIRD_HOST")}
          width={320}
          autoComplete="off"
        />
        {pinned("RAINBIRD_HOST") && <Pinned by="RAINBIRD_HOST" />}
      </VStack>
      <VStack gap={1}>
        <TextInput
          type="password"
          label="PIN"
          description="The controller's password, set in the Rain Bird app. Three wrong tries lock the controller out for 15 minutes."
          placeholder={c.pin_set ? "Saved: leave empty to keep it" : ""}
          value={pin}
          onChange={setPin}
          isDisabled={pinned("RAINBIRD_PASSWORD")}
          width={320}
          autoComplete="new-password"
        />
        {pinned("RAINBIRD_PASSWORD") && <Pinned by="RAINBIRD_PASSWORD" />}
      </VStack>
      <VStack gap={2}>
        <Text type="label">Protocol</Text>
        <SegmentedControl label="Protocol" value={scheme} onChange={(v) => setScheme(v === "http" ? "http" : "https")} size="sm" isDisabled={pinned("RAINBIRD_SCHEME")}>
          <SegmentedControlItem value="https" label="HTTPS" />
          <SegmentedControlItem value="http" label="HTTP" />
        </SegmentedControl>
        <Text type="supporting" color="secondary">
          Newer LNK WiFi modules answer only on HTTPS, older ones only on HTTP.
        </Text>
        {pinned("RAINBIRD_SCHEME") && <Pinned by="RAINBIRD_SCHEME" />}
      </VStack>
      {result?.ok === true && (
        <Banner
          status="success"
          title={`Found an ${result.reached.model} with ${result.reached.zones.length} zones`}
          description={`Firmware ${result.reached.protocol}.`}
        />
      )}
      {result?.ok === false && <Banner status="error" title="The controller did not answer" description={result.error} />}
      <HStack gap={2}>
        <Button label={saveLabel} variant="primary" isDisabled={!ready || busy !== null} isLoading={busy === "save"} clickAction={() => run("save")} />
        <Button label="Try it" variant="secondary" isDisabled={!ready || busy !== null} isLoading={busy === "test"} clickAction={() => run("test")} />
      </HStack>
    </VStack>
  );
}

/** This browser's time zone, which the household's is taken to be. */
const browserZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** Keep the controller's clock right, for a controller kept off the internet. */
function ClockRow({ settings }: { settings: Settings }) {
  const { setSettings, tell } = useLive();
  const zone = settings.clock.time_zone ?? null;
  const [on, setOn] = useState(zone !== null);
  return (
    <SettingRow
      title="Keep the controller's clock right"
      pinnedBy={settings.clock.env}
      description={
        zone
          ? `Every hour the app reads the controller's clock and sets it when it is more than 15 seconds off, in ${zone}, daylight saving included. Never while a zone waters, or in the two minutes either side of midnight.`
          : `The controller waters by its own clock, which Rain Bird's cloud sets. If the controller cannot reach the internet, turn this on and the app sets it, in this browser's time zone (${browserZone()}).`
      }
    >
      <Switch
        label="Keep the controller's clock right"
        isLabelHidden
        value={on}
        onChange={setOn}
        isDisabled={!!settings.clock.env}
        changeAction={async (next) => {
          const name = next ? browserZone() : null;
          const ok = await tell(
            async () => setSettings(await setTimeZone(name)),
            name ? `Keeping the controller's clock in ${name}` : "Leaving the controller's clock alone",
          );
          if (!ok) setOn(!next);
        }}
      />
    </SettingRow>
  );
}

export default function Connection() {
  const { settings, status, setSettings, refreshSettings, refreshStatus, refreshSchedule } = useLive();
  if (settings.state === "loading") return <Waiting label="Reading the settings" />;
  if (settings.state === "failed") return <Failed what="the settings" error={settings.error} retry={() => void refreshSettings()} />;
  const s = settings.data;
  return (
    <VStack gap={8}>
      <PageHead title="Connection" description="How the app reaches your Rain Bird controller: over its LNK WiFi module, on your own network. Nothing goes through Rain Bird's cloud." />
      <Section>
        <SectionHead title="Controller" note="Saving tries the controller first, and keeps the change only if it answers." />
        <ConnectionForm
          settings={s}
          onSaved={() => {
            void refreshSettings();
            void refreshStatus();
            void refreshSchedule();
            setSettings({ ...s, controller: { ...s.controller, set_up: true } });
          }}
        />
      </Section>
      <Section>
        <SectionHead title="Clock" />
        <ClockRow settings={s} />
      </Section>
      {status.state === "ready" && (
        <Section>
          <SectionHead title="What it reports" />
          <MetadataList>
            <MetadataListItem label="Model">{status.data.model}</MetadataListItem>
            <MetadataListItem label="Model ID">
              <Text className="mono">{status.data.model_id}</Text>
            </MetadataListItem>
            <MetadataListItem label="Firmware">
              <Text className="mono">{status.data.protocol}</Text>
            </MetadataListItem>
            <MetadataListItem label="Zones wired">{status.data.zones.map((z) => z.zone).join(", ")}</MetadataListItem>
          </MetadataList>
        </Section>
      )}
    </VStack>
  );
}
