import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `npm run dev` serves the UI on :5173 and proxies /api to the API on :8080,
// which keeps one origin, as nginx does in the cluster: the API refuses
// cross-site writes.
export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    proxy: {
      "/api": { target: process.env.RAINBIRD_API ?? "http://localhost:8080", changeOrigin: false },
    },
  },
  build: { chunkSizeWarningLimit: 2000 },
  test: { environment: "node" },
} as import("vite").UserConfig);
