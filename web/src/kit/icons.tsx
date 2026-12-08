import type React from "react";

/** The app's mark: the favicon, a drop of water between two arcs of spray. */
export function Mark({ size = 24 }: { size?: number }) {
  return <img src="/favicon.svg" width={size} height={size} alt="" />;
}

/*
 * The sidebar's glyphs: 24×24, stroked at 1.75, round caps, currentColor, so
 * they sit on a line of text at any size.
 */
function Glyph({ children }: { children: React.ReactNode }) {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {children}
    </svg>
  );
}

export const IconOverview = () => (
  <Glyph>
    <rect x="3" y="3" width="7" height="7" rx="1.5" />
    <rect x="14" y="3" width="7" height="7" rx="1.5" />
    <rect x="3" y="14" width="7" height="7" rx="1.5" />
    <rect x="14" y="14" width="7" height="7" rx="1.5" />
  </Glyph>
);

/** A sprinkler head throwing water either side. */
export const IconZones = () => (
  <Glyph>
    <path d="M12 21v-7" />
    <path d="M9 21h6" />
    <path d="M12 11a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z" />
    <path d="M7.5 7.5A6 6 0 0 0 6 11.5M16.5 7.5A6 6 0 0 1 18 11.5" />
    <path d="M4.5 4.5A10 10 0 0 0 2.5 10M19.5 4.5a10 10 0 0 1 2 5.5" />
  </Glyph>
);

export const IconSchedule = () => (
  <Glyph>
    <rect x="3" y="4.5" width="18" height="16" rx="2" />
    <path d="M3 9.5h18M8 2.5v4M16 2.5v4" />
    <path d="M7.5 14h3M13.5 14h3M7.5 17.5h3" />
  </Glyph>
);

/** A drop with a rule through it: what the water utility allows. */
export const IconSettings = () => (
  <Glyph>
    <circle cx="12" cy="12" r="3" />
    <path d="M12 2.5v2.5M12 19v2.5M4.4 4.4l1.8 1.8M17.8 17.8l1.8 1.8M2.5 12H5M19 12h2.5M4.4 19.6l1.8-1.8M17.8 6.2l1.8-1.8" />
  </Glyph>
);

export const IconMore = () => (
  <Glyph>
    <path d="M5 12h.01M12 12h.01M19 12h.01" />
  </Glyph>
);

/** A panel with its rail: shows or hides the rail. */
export const IconSidebar = () => (
  <Glyph>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    <path d="M9 4v16" />
  </Glyph>
);

export function SunIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
    </svg>
  );
}

export function MoonIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z" />
    </svg>
  );
}
