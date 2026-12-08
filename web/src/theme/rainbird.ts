import { defineTheme } from "@astryxdesign/core/theme";
import { neutralTheme } from "@astryxdesign/theme-neutral/built";

/**
 * The whole look of the app. Change the feel here, not in pages.
 *
 * Darkroom: a graphite room. The page is the darkest graphite, in an inset
 * panel with a hairline and rounded corners; the rail around it is one step
 * up, overlays one step up again. A page is open space divided by hairlines
 * (kit/shell.css), not stacked boxes.
 *
 * Colour is meaning, never decoration: green is all well (dry, following the
 * rules), amber needs a look (rain holding the schedule, a stage the
 * schedule does not follow), coral failed. Water running is the one cool
 * colour, the signal blue: a zone watering, a program's start, focus.
 * Everything else, the accent included, is neutral ink, so a primary button
 * is ink on graphite. Inter for the interface, Geist Mono for times, zones
 * and addresses. Dark is the default; light is the same system on paper.
 * Faces are self-hosted (see main.tsx). Build with `npm run theme`; the
 * output sits beside this file, untracked.
 */
type Pair = [light: string, dark: string];

// The graphite ramp, darkest first. A raised surface is always lighter than
// what it sits on.
const bg: Pair = ["#f4f4f2", "#0a0b0d"];
const surface1: Pair = ["#ffffff", "#111317"];
const page: Pair = ["#ffffff", "#0a0b0d"];
const rail: Pair = ["#f4f4f2", "#111317"];
const surface2: Pair = ["#f7f7f5", "#171a1f"];
const surface3: Pair = ["#ededea", "#1e2228"];

const line: Pair = ["#e3e3df", "#22262d"];
const lineStrong: Pair = ["#cfcfca", "#2f343c"];

const ink: Pair = ["#0e1013", "#ecedef"];
const ink2: Pair = ["#4b515a", "#a9afb8"];
const ink3: Pair = ["#6e747d", "#7a818b"];
const onInk: Pair = ["#ffffff", "#0a0b0d"];

// Meaning, each with a soft fill for badges and notes. Never the only
// signal: every one also has a word.
const keep: Pair = ["#0e8a5a", "#3ddc97"];
const keepSoft: Pair = ["rgb(14 138 90 / 0.1)", "rgb(61 220 151 / 0.12)"];
const remove: Pair = ["#d93a2b", "#ff6b5e"];
const removeSoft: Pair = ["rgb(217 58 43 / 0.09)", "rgb(255 107 94 / 0.12)"];
const warn: Pair = ["#a86a00", "#f5b841"];
const warnSoft: Pair = ["rgb(168 106 0 / 0.1)", "rgb(245 184 65 / 0.12)"];
const noteSoft: Pair = ["rgb(14 16 19 / 0.05)", "rgb(236 237 239 / 0.07)"];
// Water running: Darkroom's signal, the one cool colour.
const signal: Pair = ["#4f5bd5", "#8c9eff"];
const signalSoft: Pair = ["rgb(79 91 213 / 0.1)", "rgb(140 158 255 / 0.14)"];

export const rainbirdTheme = defineTheme({
  name: "rainbird",
  extends: neutralTheme,
  typography: {
    body: {
      family: "Inter Variable",
      fallbacks: 'system-ui, -apple-system, "Segoe UI", Roboto, Helvetica, Arial, sans-serif',
    },
    heading: { family: "Inter Variable", fallbacks: "system-ui, -apple-system, sans-serif" },
    code: { family: "Geist Mono", fallbacks: "ui-monospace, SFMono-Regular, Menlo, monospace" },
  },
  // Calm and exact: things settle without overshoot, a touch quicker than core.
  motion: { tempo: 0.85, character: "crisp" },
  tokens: {
    "--color-background-body": bg,
    "--color-background-surface": surface1,
    "--color-background-card": page,
    "--color-background-popover": surface2,
    "--color-background-muted": surface3,
    "--color-skeleton": surface3,
    "--color-border": line,
    "--color-border-emphasized": lineStrong,
    "--color-text-primary": ink,
    "--color-text-secondary": ink2,
    "--color-text-disabled": ink3,
    "--color-icon-primary": ink,
    "--color-icon-secondary": ink2,
    "--color-icon-disabled": ink3,
    // The accent is ink: selection and the primary button are neutral.
    "--color-accent": ink,
    "--color-on-accent": onInk,
    "--color-accent-muted": surface3,
    "--color-text-accent": ink,
    "--color-icon-accent": ink,
    "--focus-outline-color": signal,
    "--color-success": keep,
    "--color-success-muted": keepSoft,
    "--color-text-success": keep,
    "--color-on-success": ["#ffffff", "#03140c"],
    "--color-on-success-muted": keep,
    "--color-error": remove,
    "--color-error-muted": removeSoft,
    "--color-text-error": remove,
    "--color-on-error": ["#ffffff", "#1f0705"],
    "--color-on-error-muted": remove,
    "--color-warning": warn,
    "--color-warning-muted": warnSoft,
    "--color-text-warning": warn,
    "--color-on-warning": ["#ffffff", "#1f1400"],
    "--color-on-warning-muted": warn,
    "--color-info": ink2,
    "--color-info-muted": noteSoft,
    "--color-text-info": ink,
    "--color-on-info": onInk,
    "--color-on-info-muted": ink,
    "--color-shadow": ["rgb(14 16 19 / 0.12)", "rgb(0 0 0 / 0.6)"],
    // Darkroom's corners: 6px controls, 8px panels, 4px badges.
    "--radius-inner": "4px",
    "--radius-element": "6px",
    "--radius-container": "8px",
    "--text-heading-1-weight": "600",
    "--text-heading-2-weight": "600",
    "--text-heading-3-weight": "600",
  },
  localTokens: {
    // Water running.
    "--rb-signal": signal,
    "--rb-signal-soft": signalSoft,
    // The rail's graphite and the darker inset page panel beside it.
    "--rb-chrome": rail,
    "--rb-frame": page,
    "--rb-frame-line": line,
    // A rail row hovered or current: the next step up from the rail.
    "--rb-rail-accent": ["#ffffff", "#1e2228"],
    // Sub-navigation: group headings, page links and selection.
    "--rb-subnav-hover": ["#f7f7f5", "#111317"],
    "--rb-subnav-current": surface3,
    "--rb-subnav-marker": ink,
    "--rb-subnav-heading": ink,
    "--rb-subnav-tracking": "0.08em",
    "--rb-subnav-indent": "0.5rem",
    "--rb-subnav-group-gap": "1rem",
    "--rb-toolbar-control-height": "2.25rem",
    "--rb-toolbar-date-width": "15rem",
    // Darkroom's sizes for its chrome: a 232px sidebar, 66px folded, a 52px
    // head and top bar, readable navigation and supporting text.
    "--rb-rail-width": "14.5rem",
    "--rb-rail-folded": "4.125rem",
    "--rb-bar-height": "3.25rem",
    "--rb-text-nav": "0.875rem",
    "--rb-text-brand": "0.9375rem",
    "--rb-text-micro": "0.75rem",
    "--rb-copy-width": "68ch",
    "--rb-heading-width": "44rem",
    "--rb-control-height": "2.25rem",
    // The week: one column a day, a lane a program.
    "--rb-week-lane": "1.75rem",
    "--rb-week-track": surface2,
  },
  components: {
    "app-shell-sidenav": {
      base: {
        backgroundColor: "var(--rb-chrome)",
        borderInlineEnd: "none",
      },
    },
    // Water running wears the signal blue; nothing else does.
    "status-dot": {
      "variant:accent": { backgroundColor: "var(--rb-signal)", color: "var(--rb-signal)" },
    },
    // Panels are told apart by their hairline, not a shadow.
    card: {
      base: {
        boxShadow: "none",
        transitionProperty: "border-color, background-color",
        transitionDuration: "var(--duration-fast)",
        transitionTimingFunction: "var(--ease-standard)",
      },
    },
    button: {
      base: {
        transitionProperty: "background-color, border-color, color, box-shadow, transform",
        transitionDuration: "var(--duration-fast-min)",
        transitionTimingFunction: "var(--ease-standard)",
      },
    },
    "table-row": {
      base: {
        height: "calc(var(--spacing-10) + var(--spacing-4))",
        transitionProperty: "background-color",
        transitionDuration: "var(--duration-fast-min)",
        transitionTimingFunction: "var(--ease-standard)",
      },
    },
    "segmented-control-item": {
      base: {
        transitionProperty: "background-color, color",
        transitionDuration: "var(--duration-fast)",
        transitionTimingFunction: "var(--ease-standard)",
      },
    },
    link: {
      base: {
        transitionProperty: "color, text-decoration-color",
        transitionDuration: "var(--duration-fast-min)",
        transitionTimingFunction: "var(--ease-standard)",
      },
    },
  },
});
