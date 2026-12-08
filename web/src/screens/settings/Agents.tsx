import { CodeBlock } from "@astryxdesign/core/CodeBlock";
import { Table, pixel, proportional, type TableColumn } from "@astryxdesign/core/Table";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { PageHead, Section, SectionHead } from "../../kit/kit";

type Row = { name: string; what: string } & Record<string, unknown>;

const TOOLS: Row[] = [
  { name: "status", what: "Every zone, what is watering, the rain sensor and any pause" },
  { name: "start_zone", what: "Water one zone now for some minutes" },
  { name: "stop_watering", what: "Stop all watering" },
  { name: "set_rain_delay", what: "Pause scheduled watering for some days" },
  { name: "set_rain_sensor", what: "Skip runs when it rains, or not" },
  { name: "rename_zone", what: "Give a zone a name" },
  { name: "schedules", what: "Every schedule and its runs, and which is in use" },
  { name: "add_schedule", what: "Make a schedule, empty or as a copy of another" },
  { name: "change_schedule", what: "Rename a schedule, or set the restriction stage it is for" },
  { name: "use_schedule", what: "Put a schedule in use" },
  { name: "delete_schedule", what: "Delete a schedule that is not in use" },
  { name: "add_run", what: "Add a run to a schedule" },
  { name: "set_run", what: "Replace one run" },
  { name: "delete_run", what: "Delete one run" },
  { name: "restrictions", what: "The water restriction stage, as last checked" },
  { name: "check_restrictions", what: "Read the stage now and follow it" },
];

export default function Agents() {
  const origin = window.location.origin;
  const mcp = `${origin}/api/mcp`;
  const columns: TableColumn<Row>[] = [
    { key: "name", header: "Tool", width: pixel(180), renderCell: (r) => <Text className="mono">{r.name}</Text> },
    { key: "what", header: "What it does", width: proportional(1), renderCell: (r) => <Text color="secondary">{r.what}</Text> },
  ];
  return (
    <VStack gap={8}>
      <PageHead
        title="Agents and API"
        description="Agents can read and run the sprinklers through the app's MCP server, and scripts through its REST API. Both do exactly what the pages do, and need no sign-in: keep the app on your home network."
      />
      <Section>
        <SectionHead title="MCP server" note="Streamable HTTP, with JSON answers. Add it to any MCP client by its address." />
        <CodeBlock code={mcp} language="plaintext" title="Address" hasLanguageLabel={false} width="100%" />
        <CodeBlock
          code={JSON.stringify({ mcpServers: { sprinklers: { type: "http", url: mcp } } }, null, 2)}
          language="json"
          title="Client configuration"
          width="100%"
        />
        <Table data={TOOLS} columns={columns} idKey="name" density="compact" dividers="rows" />
      </Section>
      <Section>
        <SectionHead title="REST" note="JSON over HTTP under /api. Writes from a browser must come from this app's own address." />
        <CodeBlock
          language="bash"
          title="Examples"
          width="100%"
          code={[
            `curl ${origin}/api/status`,
            `curl -X POST ${origin}/api/zones/4/start -H 'content-type: application/json' -d '{"minutes":10}'`,
            `curl -X POST ${origin}/api/stop`,
            `curl -X PUT ${origin}/api/rain-delay -H 'content-type: application/json' -d '{"days":2}'`,
          ].join("\n")}
        />
      </Section>
    </VStack>
  );
}
