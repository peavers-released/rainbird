import { createContext, useCallback, useContext, useEffect, useState } from "react";
import { flushSync } from "react-dom";

export type Preference = "dark" | "light" | "system";
type ColorMode = "light" | "dark";
const KEY = "rainbird.color-mode";

/** Dark until the reader picks otherwise; a choice is remembered per browser. */
const read = (): Preference => {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "system" ? v : "dark";
  } catch {
    return "dark";
  }
};

const systemDark = () => window.matchMedia("(prefers-color-scheme: dark)").matches;

/** The reader's choice, and what is on screen because of it. */
export function useColorMode() {
  const [preference, setPref] = useState<Preference>(read);
  const [system, setSystem] = useState(systemDark);
  useEffect(() => {
    const query = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => setSystem(query.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);
  const mode: ColorMode = preference === "system" ? (system ? "dark" : "light") : preference;
  const dark = mode === "dark";
  useEffect(() => {
    document.documentElement.style.colorScheme = mode;
  }, [mode]);

  const setPreference = useCallback((next: Preference) => {
    try {
      localStorage.setItem(KEY, next);
    } catch {
      // Private mode: the choice lasts for this page only.
    }
    // The page cross-fades between modes where the browser can; shell.css
    // times it and drops it under Reduce Motion.
    const swap = () => flushSync(() => setPref(next));
    if (document.startViewTransition && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      document.startViewTransition(swap);
    } else {
      swap();
    }
  }, []);
  const toggle = useCallback(() => setPreference(dark ? "light" : "dark"), [dark, setPreference]);

  return { mode, dark, preference, setPreference, toggle };
}

export type ColorModeState = ReturnType<typeof useColorMode>;
export const ColorModeContext = createContext<ColorModeState | null>(null);
export function useColorModeContext(): ColorModeState {
  const value = useContext(ColorModeContext);
  if (!value) throw new Error("useColorModeContext needs the ColorModeContext provider");
  return value;
}
