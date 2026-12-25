import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The SPA is served by pdf0-server under /app, with the API on the same origin.
// In dev, proxy /v1 (and the raw/page byte routes) to the local server on :8099.
export default defineConfig({
  base: "/app/",
  plugins: [react()],
  server: {
    proxy: {
      "/v1": "http://127.0.0.1:8099",
      "/enter": "http://127.0.0.1:8099",
    },
  },
  build: { outDir: "dist", assetsDir: "assets", emptyOutDir: true },
});
