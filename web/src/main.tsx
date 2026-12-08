import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
// Self-hosted faces: the app loads nothing from a third party.
import "@fontsource-variable/inter/opsz.css";
import "@fontsource/geist-mono/400.css";
import "@fontsource/geist-mono/500.css";
import "@astryxdesign/core/reset.css";
import "@astryxdesign/core/astryx.css";
import "./theme/rainbird.css";
import "./kit/shell.css";
import App from "./App";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
