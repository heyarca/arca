// Dev server for the Memory → Notes fixture: the shared fixtures import vitest, so alias it to a stub.
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
export default defineConfig({
  plugins: [react()],
  resolve: { alias: { vitest: fileURLToPath(new URL("./vitest-stub.ts", import.meta.url)) } },
  server: { host: "127.0.0.1", port: 1432, strictPort: true },
});
