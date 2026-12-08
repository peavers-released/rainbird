import type { ReactNode } from "react";
import { BrowserRouter, Navigate, Route, Routes } from "react-router";
import { LinkProvider } from "@astryxdesign/core/Link";
import { Theme } from "@astryxdesign/core/theme";
import { LiveProvider, useLive } from "./data";
import { Failed, Waiting } from "./kit/kit";
import Home from "./screens/Home";
import RunEdit from "./screens/RunEdit";
import Schedules, { NewSchedule, SchedulePage } from "./screens/Schedules";
import Setup from "./screens/Setup";
import Zones from "./screens/Zones";
import About from "./screens/settings/About";
import Agents from "./screens/settings/Agents";
import Appearance from "./screens/settings/Appearance";
import Connection from "./screens/settings/Connection";
import RainSensor from "./screens/settings/RainSensor";
import WaterRestrictions from "./screens/settings/WaterRestrictions";
import { ColorModeContext, useColorMode } from "./shell/colorMode";
import { RouterLink } from "./shell/RouterLink";
import { Shell } from "./shell/Shell";
import { rainbirdTheme } from "./theme/rainbird.js";

/** Until a controller is set up, the app is its setup page. */
function Gate({ children }: { children: ReactNode }) {
  const { settings, refreshSettings, refreshStatus, refreshSchedule } = useLive();
  if (settings.state === "loading") return <Waiting label="Starting" />;
  if (settings.state === "failed") return <Failed what="the app's settings" error={settings.error} retry={() => void refreshSettings()} />;
  if (!settings.data.controller.set_up) {
    return (
      <Setup
        settings={settings.data}
        onDone={() => {
          void refreshSettings();
          void refreshStatus();
          void refreshSchedule();
        }}
      />
    );
  }
  return <>{children}</>;
}

export default function App() {
  const colorMode = useColorMode();
  return (
    <Theme theme={rainbirdTheme} mode={colorMode.mode}>
      <ColorModeContext.Provider value={colorMode}>
        <BrowserRouter>
          <LinkProvider component={RouterLink}>
            <LiveProvider>
              <Gate>
                <Shell>
                  <Routes>
                    <Route path="/" element={<Home />} />
                    <Route path="/zones" element={<Zones />} />
                    <Route path="/schedules" element={<Schedules />} />
                    <Route path="/schedules/new" element={<NewSchedule />} />
                    <Route path="/schedules/:schedule" element={<SchedulePage />} />
                    <Route path="/schedules/:schedule/runs/:id" element={<RunEdit />} />
                    <Route path="/schedule/*" element={<Navigate to="/schedules" replace />} />
                    <Route path="/restrictions" element={<Navigate to="/settings/restrictions" replace />} />
                    <Route path="/settings" element={<Navigate to="/settings/controller" replace />} />
                    <Route path="/settings/controller" element={<Connection />} />
                    <Route path="/settings/rain" element={<RainSensor />} />
                    <Route path="/settings/restrictions" element={<WaterRestrictions />} />
                    <Route path="/settings/appearance" element={<Appearance />} />
                    <Route path="/settings/agents" element={<Agents />} />
                    <Route path="/settings/about" element={<About />} />
                    <Route path="*" element={<Navigate to="/" replace />} />
                  </Routes>
                </Shell>
              </Gate>
            </LiveProvider>
          </LinkProvider>
        </BrowserRouter>
      </ColorModeContext.Provider>
    </Theme>
  );
}
