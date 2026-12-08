import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useLocation } from "react-router";
import { AppShell, useAppShellMobile } from "@astryxdesign/core/AppShell";
import { Button } from "@astryxdesign/core/Button";
import { Divider } from "@astryxdesign/core/Divider";
import { DropdownMenu } from "@astryxdesign/core/DropdownMenu";
import { Heading } from "@astryxdesign/core/Heading";
import { HStack } from "@astryxdesign/core/HStack";
import { Icon } from "@astryxdesign/core/Icon";
import { IconButton } from "@astryxdesign/core/IconButton";
import { Layout, LayoutContent, LayoutHeader, LayoutPanel } from "@astryxdesign/core/Layout";
import { MobileNav, MobileNavToggle } from "@astryxdesign/core/MobileNav";
import { StatusDot } from "@astryxdesign/core/StatusDot";
import { Text } from "@astryxdesign/core/Text";
import { Tooltip } from "@astryxdesign/core/Tooltip";
import { TopNav } from "@astryxdesign/core/TopNav";
import { VStack } from "@astryxdesign/core/VStack";
import { stopWatering } from "../api";
import { APP_NAME } from "../brand";
import { useLive } from "../data";
import {
  IconMore,
  IconOverview,
  IconSchedule,
  IconSettings,
  IconSidebar,
  IconZones,
  Mark,
  MoonIcon,
  SunIcon,
} from "../kit/icons";
import { useColorModeContext } from "./colorMode";
import { useAreas } from "./areas";
import { locate, periodOf, type Area, type NavPage } from "./nav";
import { Palette } from "./Palette";
import { RouterLink } from "./RouterLink";

const ICONS: Record<string, () => ReactNode> = {
  home: IconOverview,
  zones: IconZones,
  schedules: IconSchedule,
  settings: IconSettings,
};

/** One row of the rail: the area's glyph and name. Folded, the name moves into a tooltip. */
function RailLink({ area, current, folded }: { area: Area; current: boolean; folded: boolean }) {
  const Glyph = ICONS[area.id];
  const link = (
    <RouterLink href={area.href} className="rail-link" aria-current={current ? "page" : undefined} aria-label={folded ? area.label : undefined}>
      <Glyph />
      <Text type="inherit" className="rail-label">
        {area.label}
      </Text>
    </RouterLink>
  );
  return folded ? (
    <Tooltip content={area.label} placement="end">
      {link}
    </Tooltip>
  ) : (
    link
  );
}

function RailMenu({ folded = false }: { folded?: boolean }) {
  const { pathname } = useLocation();
  const areas = useAreas();
  const here = locate(pathname, areas)?.area.id;
  return (
    <VStack as="nav" aria-label="Areas" className="rail-group rail-menu">
      {areas.map((a) => (
        <RailLink key={a.id} area={a} current={a.id === here} folded={folded} />
      ))}
    </VStack>
  );
}

/**
 * The controller, at the foot of the rail: whether it answers, its model and
 * address, and one menu for the rest (light or dark, its settings).
 */
function ControllerFoot({ folded = false }: { folded?: boolean }) {
  const { status, settings } = useLive();
  const { dark, toggle } = useColorModeContext();
  const host = settings.state === "ready" ? settings.data.controller.host : null;
  const answering = status.state === "ready";
  const dot = (
    <StatusDot
      variant={status.state === "failed" ? "error" : answering ? "success" : "neutral"}
      label={status.state === "failed" ? "Not answering" : answering ? "Answering" : "Connecting"}
      tooltip={status.state === "failed" ? status.error : undefined}
    />
  );
  return (
    <HStack gap={2} vAlign="center" hAlign={folded ? "center" : "between"} className="rail-status">
      {!folded && (
        <HStack gap={2} vAlign="center">
          {dot}
          <VStack gap={0} className="rail-status-details">
            <Text type="inherit" className="rail-status-name" maxLines={1}>
              {answering ? status.data.model : status.state === "failed" ? "Controller not answering" : "Controller"}
            </Text>
            {host && (
              <Text type="code" className="rail-status-host" maxLines={1}>
                {host}
              </Text>
            )}
          </VStack>
        </HStack>
      )}
      <DropdownMenu
        placement="above"
        alignment="end"
        menuWidth={200}
        renderTrigger={(props) => <IconButton {...props} label="Appearance and controller" variant="ghost" size="sm" icon={<IconMore />} />}
        items={[
          { id: "mode", label: dark ? "Light mode" : "Dark mode", icon: dark ? <SunIcon /> : <MoonIcon />, onClick: toggle },
          { type: "divider" },
          { id: "controller", label: "Controller settings", href: "/settings/controller" },
        ]}
      />
    </HStack>
  );
}

const RAIL_KEY = "rainbird.rail";

/** Whether the rail is folded to its icons, remembered per browser. */
function useRailCollapsed(): [boolean, (v: boolean) => void] {
  const [collapsed, set] = useState(() => {
    try {
      return localStorage.getItem(RAIL_KEY) === "collapsed";
    } catch {
      return false;
    }
  });
  const setCollapsed = useCallback((v: boolean) => {
    set(v);
    try {
      localStorage.setItem(RAIL_KEY, v ? "collapsed" : "open");
    } catch {
      // Private mode: the choice lasts for this page only.
    }
  }, []);
  return [collapsed, setCollapsed];
}

function Brand({ className }: { className?: string }) {
  return (
    <RouterLink href="/" className={`rail-brand${className ? ` ${className}` : ""}`} aria-label={APP_NAME}>
      <Mark size={20} />
      <Text type="inherit" className="rail-wordmark">
        {APP_NAME}
      </Text>
    </RouterLink>
  );
}

/** The rail: the mark and name in a head as tall as the bar beside it, the areas, then the controller. */
function Rail({ folded }: { folded: boolean }) {
  return (
    <VStack className="rail" data-folded={folded || undefined}>
      <HStack vAlign="center" className="rail-head">
        <Brand />
      </HStack>
      <RailMenu folded={folded} />
      <VStack className="rail-foot">
        <ControllerFoot folded={folded} />
      </VStack>
    </VStack>
  );
}

/** An area's pages beside the page, in their groups. The look is `.subnav` in kit/shell.css. */
function SubNav({ area, page }: { area: Area; page: NavPage | null }) {
  return (
    <VStack as="nav" aria-label={`${area.label} pages`} paddingInline={3} paddingBlock={5} className="subnav">
      {area.groups.map((g, index) => (
        <VStack
          key={g.title ?? `group-${index}`}
          role="group"
          aria-labelledby={g.title ? `${area.id}-nav-${index}` : undefined}
          aria-label={g.title ? undefined : `More ${area.label.toLowerCase()} pages`}
          gap={0.5}
          className="subnav-group"
        >
          {g.title && (
            <Heading level={2} id={`${area.id}-nav-${index}`} className="subnav-label">
              {g.title}
            </Heading>
          )}
          {g.pages.map((p) => (
            <RouterLink key={p.href} href={p.href} className="subnav-link" aria-current={p === page ? "page" : undefined}>
              {p.label}
            </RouterLink>
          ))}
        </VStack>
      ))}
    </VStack>
  );
}

/** On a phone the sub-nav is a menu under the page's name in the bar. */
function SubNavMenu({ area, page }: { area: Area; page: NavPage | null }) {
  return (
    <DropdownMenu
      menuWidth={240}
      renderTrigger={(props) => <Button {...props} label={page?.label ?? area.label} variant="ghost" size="sm" endContent={<Icon icon="chevronDown" />} />}
      items={area.groups.map((g, index) => ({
        type: "section" as const,
        id: g.title ?? `group-${index}`,
        title: g.title,
        items: g.pages.map((p) => ({ id: p.href, label: p.label, href: p.href })),
      }))}
    />
  );
}

/**
 * Water running, wherever you are: a pulsing signal dot, the zone, and Stop.
 * Nothing when the garden is dry, so the bar keeps its height.
 */
function Watering() {
  const { status, act } = useLive();
  if (status.state !== "ready") return null;
  const running = status.data.zones.filter((z) => z.running);
  if (running.length === 0) return null;
  return (
    <HStack gap={2} vAlign="center" className="watering-pill" role="status">
      <StatusDot variant="accent" label="Watering" isPulsing />
      <Text type="supporting" maxLines={1}>
        {running.map((z) => z.name).join(", ")}
      </Text>
      <Button label="Stop" size="sm" variant="ghost" clickAction={async () => void (await act(stopWatering, "Stopped all watering"))} />
    </HStack>
  );
}

/** Where you are, above the page: the rail's fold button, the area, the page in it, then Search. */
function AreaBar({
  area,
  page,
  collapsed,
  onCollapsedChange,
  onSearch,
}: {
  area: Area;
  page: NavPage | null;
  collapsed: boolean;
  onCollapsedChange: (v: boolean) => void;
  onSearch: () => void;
}) {
  const { isMobile } = useAppShellMobile();
  const period = periodOf({ area, page });
  return (
    <HStack gap={3} vAlign="center" className="area-bar">
      {!isMobile && (
        <>
          <HStack className="area-bar-toggle">
            <IconButton label={collapsed ? "Show the sidebar" : "Hide the sidebar"} variant="ghost" size="sm" icon={<IconSidebar />} onClick={() => onCollapsedChange(!collapsed)} />
          </HStack>
          <Divider orientation="vertical" className="area-bar-rule" />
        </>
      )}
      <HStack className="area-bar-titles">
        <Text type="inherit" className="area-bar-title">
          {area.label}
        </Text>
        {area.groups.length > 0 &&
          (isMobile ? (
            <SubNavMenu area={area} page={page} />
          ) : (
            page && (
              <Text key={page.href} type="inherit" className="area-bar-meta motion-fade">
                {page.label}
              </Text>
            )
          ))}
      </HStack>
      <HStack gap={2} vAlign="center" className="area-bar-end">
        <Watering />
        {period && !isMobile && (
          <Text key={period} type="inherit" className="area-bar-period motion-fade">
            {period}
          </Text>
        )}
        {!isMobile && (
          <Tooltip content="Search · ⌘K / Ctrl+K" placement="below">
            <IconButton label="Search" variant="ghost" size="sm" className="nav-search" icon={<Icon icon="search" />} onClick={onSearch} aria-keyshortcuts="Meta+K Control+K /" />
          </Tooltip>
        )}
      </HStack>
    </HStack>
  );
}

/** The page inside its area: the bar above, the sub-nav beside it when there is one. */
function AreaFrame({
  collapsed,
  onCollapsedChange,
  onSearch,
  children,
}: {
  collapsed: boolean;
  onCollapsedChange: (v: boolean) => void;
  onSearch: () => void;
  children: ReactNode;
}) {
  const { pathname } = useLocation();
  const { isMobile } = useAppShellMobile();
  const here = locate(pathname, useAreas());
  const contentRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    document.title = `${here?.page?.label ?? here?.area.label ?? APP_NAME} · ${APP_NAME}`;
    contentRef.current?.scrollTo({ top: 0, left: 0, behavior: "instant" });
  }, [pathname, here?.page?.label, here?.area.label]);
  const content = (
    <LayoutContent ref={contentRef} label={here?.page?.label ?? here?.area.label ?? "Page content"} padding={isMobile ? 4 : 8}>
      {/* Keyed by path, so every page arrives with shell.css's entrance. */}
      <VStack key={pathname} className="page-enter">
        {children}
      </VStack>
    </LayoutContent>
  );
  if (!here) return <Layout height="fill" className="area-frame" content={content} />;
  return (
    <Layout
      height="fill"
      className="area-frame"
      header={
        <LayoutHeader hasDivider padding={0} label="Where you are">
          <AreaBar area={here.area} page={here.page} collapsed={collapsed} onCollapsedChange={onCollapsedChange} onSearch={onSearch} />
        </LayoutHeader>
      }
      start={
        here.area.groups.length > 0 && !isMobile ? (
          <LayoutPanel hasDivider padding={0} width="var(--rb-rail-width)">
            <SubNav key={here.area.id} area={here.area} page={here.page} />
          </LayoutPanel>
        ) : undefined
      }
      content={content}
    />
  );
}

/** On a phone there is no rail: a slim bar opens the areas in a drawer. */
function PhoneBar({ onSearch }: { onSearch: () => void }) {
  const { isMobile } = useAppShellMobile();
  if (!isMobile) return null;
  return (
    <TopNav
      label="Main"
      heading={
        <HStack gap={2} vAlign="center">
          <MobileNavToggle label="Open menu" />
          <Brand className="phone-brand" />
        </HStack>
      }
      endContent={<IconButton label="Search" variant="ghost" size="sm" className="nav-search" icon={<Icon icon="search" />} onClick={onSearch} />}
    />
  );
}

/** The palette's open state and its shortcuts: ⌘K or Ctrl+K anywhere, / outside a text field. */
function usePalette(): [boolean, (open: boolean) => void] {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((o) => !o);
        return;
      }
      const t = e.target as HTMLElement | null;
      const typing = !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
      if (e.key === "/" && !typing && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        setOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return [open, setOpen];
}

export function Shell({ children }: { children: ReactNode }) {
  const [collapsed, setCollapsed] = useRailCollapsed();
  const [searching, setSearching] = usePalette();
  const openSearch = () => setSearching(true);
  return (
    <>
      <Palette isOpen={searching} onOpenChange={setSearching} />
      <AppShell
        height="fill"
        variant="section"
        contentPadding={0}
        sideNav={<Rail folded={collapsed} />}
        topNav={<PhoneBar onSearch={openSearch} />}
        mobileNav={{
          breakpoint: "lg",
          hasToggle: false,
          content: (
            <MobileNav header={APP_NAME}>
              <RailMenu />
              <ControllerFoot />
            </MobileNav>
          ),
        }}
      >
        <AreaFrame collapsed={collapsed} onCollapsedChange={setCollapsed} onSearch={openSearch}>
          {children}
        </AreaFrame>
      </AppShell>
    </>
  );
}
