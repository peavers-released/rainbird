import { MetadataList, MetadataListItem } from "@astryxdesign/core/MetadataList";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { APP_NAME } from "../../brand";
import { useLive } from "../../data";
import { PageHead, Section, SectionHead } from "../../kit/kit";

export default function About() {
  const { settings, status } = useLive();
  const s = settings.state === "ready" ? settings.data : null;
  return (
    <VStack gap={8}>
      <PageHead title="About" description={`${APP_NAME} runs a Rain Bird controller from your own network: no Rain Bird account, no cloud.`} />
      <Section>
        <SectionHead title="This app" />
        <MetadataList>
          <MetadataListItem label="Version">
            <Text className="mono">{s?.version ?? "…"}</Text>
          </MetadataListItem>
          <MetadataListItem label="Data">
            <Text className="mono">{s?.data_dir ?? "…"}</Text>
          </MetadataListItem>
          <MetadataListItem label="Controller">{status.state === "ready" ? `${status.data.model}, firmware ${status.data.protocol}` : "Not answering"}</MetadataListItem>
          <MetadataListItem label="Licence">MIT</MetadataListItem>
        </MetadataList>
        <Text as="p" type="supporting" color="secondary" className="section-description">
          The data folder holds the settings (with the controller's PIN, readable by the app alone), the saved schedules,
          and what the water restrictions last applied. Back it up with the rest of your home server.
        </Text>
      </Section>
      <Section>
        <SectionHead title="Rain Bird" />
        <Text as="p" color="secondary" className="section-description">
          Rain Bird is a trademark of Rain Bird Corporation. This app is not made, endorsed or supported by Rain Bird; it
          talks to the controller's local API as Rain Bird's own app does.
        </Text>
      </Section>
    </VStack>
  );
}
