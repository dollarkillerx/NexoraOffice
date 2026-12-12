import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The server listens here in development; the Vite dev server forwards the
// four paths the client talks to, so the page and the API share one origin.
const SERVER = "http://127.0.0.1:8787";

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/ws": { target: SERVER, ws: true },
      "/rpc": SERVER,
      "/api": SERVER,
      "/mcp": SERVER,
    },
  },
  build: { outDir: "dist", sourcemap: false },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
