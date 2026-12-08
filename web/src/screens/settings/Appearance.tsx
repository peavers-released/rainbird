import { SegmentedControl, SegmentedControlItem } from "@astryxdesign/core/SegmentedControl";
import { VStack } from "@astryxdesign/core/VStack";
import { PageHead, Section, SettingRow } from "../../kit/kit";
import { useColorModeContext, type Preference } from "../../shell/colorMode";

export default function Appearance() {
  const { preference, setPreference } = useColorModeContext();
  return (
    <VStack gap={8}>
      <PageHead title="Appearance" description="How the app looks in this browser. Each browser keeps its own choice." />
      <Section>
        <SettingRow title="Theme" description="Dark is the graphite room the app is drawn for; light is the same on paper. System follows this device.">
          <SegmentedControl label="Theme" value={preference} onChange={(v) => setPreference(v as Preference)} size="sm">
            <SegmentedControlItem value="dark" label="Dark" />
            <SegmentedControlItem value="light" label="Light" />
            <SegmentedControlItem value="system" label="System" />
          </SegmentedControl>
        </SettingRow>
      </Section>
    </VStack>
  );
}
