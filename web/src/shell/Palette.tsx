import { useMemo, useRef } from "react";
import { useNavigate } from "react-router";
import { CommandPalette, CommandPaletteInput } from "@astryxdesign/core/CommandPalette";
import { Text } from "@astryxdesign/core/Text";
import type { SearchableItem, SearchSource } from "@astryxdesign/core/Typeahead";
import { VStack } from "@astryxdesign/core/VStack";
import { checkRestrictions, stopWatering } from "../api";
import { useLive } from "../data";
import { useColorModeContext } from "./colorMode";
import { useAreas } from "./areas";
import { allPages } from "./nav";
import { rank, type Candidate } from "./search";

/**
 * The command palette (⌘K, or / anywhere but a text field): every page and
 * a few actions, found by their names and what else people call them.
 */
type Row = { group: string; hint?: string; run: () => void };
type Item = SearchableItem<Row>;

export function Palette({ isOpen, onOpenChange }: { isOpen: boolean; onOpenChange: (open: boolean) => void }) {
  const navigate = useNavigate();
  const live = useLive();
  const { dark, toggle } = useColorModeContext();
  const areas = useAreas();

  // Read when the source runs, so the source never changes and the palette keeps its state.
  const current = useRef({ navigate, live, dark, toggle, areas });
  current.current = { navigate, live, dark, toggle, areas };
  const items = useRef(new Map<string, Item>());

  const source = useMemo((): SearchSource<Item> => {
    const keep = (list: Item[]) => {
      for (const i of list) items.current.set(i.id, i);
      return list;
    };
    const go = (href: string) => () => current.current.navigate(href);

    const actions = (): (Candidate & { run: () => void })[] => {
      const { live, dark, toggle } = current.current;
      const following = live.restrictions?.following;
      return [
        {
          id: "act:stop",
          label: "Stop all watering",
          keywords: "off halt cancel zone",
          run: () => void live.act(stopWatering, "Stopped all watering"),
        },
        ...(following
          ? [
              {
                id: "act:check",
                label: "Check the water restrictions",
                keywords: "stage utility now",
                run: () =>
                  void live.tell(async () => {
                    live.setRestrictions(await checkRestrictions());
                    await live.refreshSchedule();
                  }, "Checked the water restrictions"),
              },
            ]
          : []),
        { id: "act:mode", label: dark ? "Light mode" : "Dark mode", keywords: "theme appearance colour color", run: toggle },
      ];
    };

    const pageItems = (q: string, limit: number): Item[] =>
      rank(
        q,
        allPages(current.current.areas).map(({ area, page }) => ({
          id: `page:${page.href}`,
          label: page.label,
          context: page.label === area.label ? undefined : area.label,
          keywords: page.keywords,
          href: page.href,
        })),
        limit,
      ).map((p) => ({ id: p.id, label: p.label, auxiliaryData: { group: "Pages", hint: p.context, run: go(p.href) } }));

    const actionItems = (q: string | null): Item[] => {
      const list = actions();
      const chosen = q === null ? list : rank(q, list, 4);
      return chosen.map((a) => ({ id: a.id, label: a.label, auxiliaryData: { group: "Actions", run: a.run } }));
    };

    return {
      bootstrap: () =>
        keep([
          ...current.current.areas.map((a) => ({ id: `area:${a.id}`, label: a.label, auxiliaryData: { group: "Go to", run: go(a.href) } })),
          ...actionItems(null),
        ]),
      async search(query) {
        const q = query.trim();
        if (!q) return [];
        return keep([...pageItems(q, 6), ...actionItems(q)]);
      },
    };
  }, []);

  return (
    <CommandPalette<Item>
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      label="Search and go"
      width={560}
      maxHeight={480}
      searchSource={source}
      input={<CommandPaletteInput label="Search pages and actions" placeholder="Search pages and actions" />}
      onValueChange={(id) => items.current.get(id)?.auxiliaryData?.run()}
      emptySearchText="Nothing matches. Try a page's name, or stop, pause, rename."
      renderItem={(item) => (
        <VStack gap={0}>
          <Text maxLines={1}>{item.label}</Text>
          {item.auxiliaryData?.hint && (
            <Text type="supporting" color="secondary" maxLines={1}>
              {item.auxiliaryData.hint}
            </Text>
          )}
        </VStack>
      )}
    />
  );
}
