import { HStack } from "@astryxdesign/core/HStack";
import { Heading } from "@astryxdesign/core/Heading";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import type { Settings } from "../api";
import { APP_NAME } from "../brand";
import { Mark } from "../kit/icons";
import { ConnectionForm } from "./settings/Connection";

/**
 * The first page a new install shows: no controller yet, so nothing else can
 * work. One panel in the middle of the room; once the controller answers, the
 * app opens.
 */
export default function Setup({ settings, onDone }: { settings: Settings; onDone: () => void }) {
  return (
    <VStack hAlign="center" vAlign="center" padding={4} className="setup">
      <VStack gap={6} padding={8} className="setup-panel">
        <HStack gap={2} vAlign="center">
          <Mark size={28} />
          <Text weight="semibold" size="lg">
            {APP_NAME}
          </Text>
        </HStack>
        <VStack gap={2}>
          <Heading level={1} type="display-3">
            Connect your controller
          </Heading>
          <Text as="p" color="secondary">
            The app talks to a Rain Bird controller with an LNK WiFi module, on your own network. It needs the
            controller's address and the PIN you set for it in the Rain Bird app.
          </Text>
        </VStack>
        <ConnectionForm settings={settings} onSaved={onDone} saveLabel="Connect" />
      </VStack>
    </VStack>
  );
}
