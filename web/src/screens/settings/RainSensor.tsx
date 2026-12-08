import { useEffect, useState } from "react";
import { Switch } from "@astryxdesign/core/Switch";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { setRainSensor } from "../../api";
import { useLive } from "../../data";
import { Failed, PageHead, Section, SettingRow, Waiting } from "../../kit/kit";
import { PendingBadge } from "../../sync";

export default function RainSensor() {
  const { status, act, refreshStatus } = useLive();
  const enabled = status.state === "ready" ? status.data.rain_sensor_enabled : undefined;
  const [obeyed, setObeyed] = useState(enabled);
  useEffect(() => setObeyed(enabled), [enabled]);
  if (status.state === "loading") return <Waiting label="Reading the controller" />;
  if (status.state === "failed") return <Failed what="the controller" error={status.error} retry={() => void refreshStatus()} />;
  const s = status.data;
  const wet = s.rain_sensor_active;
  return (
    <VStack gap={8}>
      <PageHead
        title="Rain sensor"
        description="The sensor wired to the controller. When it reports rain, the controller can skip scheduled runs. Watering a zone by hand goes ahead whatever it says."
      />
      <Section>
        {obeyed === undefined ? (
          <Text color="secondary">This controller does not say whether it obeys its sensor, so the app cannot change it.</Text>
        ) : (
          <SettingRow
            title="Skip runs when it rains"
            description={
              obeyed
                ? wet
                  ? "The sensor reports rain now, so scheduled runs are skipped until it dries."
                  : "Scheduled runs are skipped while the sensor reports rain. It is dry now."
                : wet
                  ? "Off: the sensor reports rain now, and scheduled runs go ahead anyway."
                  : "Off: scheduled runs go ahead whatever the sensor says."
            }
          >
            {s.rain_sensor_pending && <PendingBadge />}
            <Switch
              label="Skip runs when it rains"
              isLabelHidden
              value={obeyed}
              onChange={setObeyed}
              changeAction={async (on) => {
                const ok = await act(() => setRainSensor(on), on ? "Runs are skipped while it rains" : "Runs go ahead whatever the sensor says");
                if (!ok) setObeyed(!on);
              }}
            />
          </SettingRow>
        )}
      </Section>
    </VStack>
  );
}
