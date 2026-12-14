import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The server listens here in development; the Vite dev server forwards the
// four paths the client talks to, so the page and the API share one origin.
// `ASTER_WEB_DEV_SERVER` points the proxy somewhere else (a test server).
const SERVER = (globalThis as unknown as { process: { env: Record<string, string | undefined> } }).process.env.ASTER_WEB_DEV_SERVER ?? "http://127.0.0.1:8787";

export default defineConfig({
  plugins: [react()],
  server: {
    // The server refuses a Host header that does not name it, so the proxy
    // sends the server's own (`changeOrigin`). The Origin header still says
    // where the page came from: start the server with
    // `--allow-origin http://localhost:5173`.
    proxy: {
      "/ws": { target: SERVER, ws: true, changeOrigin: true },
      "/rpc": { target: SERVER, changeOrigin: true },
      "/api": { target: SERVER, changeOrigin: true },
      "/mcp": { target: SERVER, changeOrigin: true },
    },
  },
  build: { outDir: "dist", sourcemap: false },
  test: { environment: "node", include: ["src/**/*.test.{ts,tsx}"] },
});
