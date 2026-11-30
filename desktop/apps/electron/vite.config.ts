import react from "@vitejs/plugin-react";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const here = dirname(fileURLToPath(import.meta.url));

// The React UI is the shared @arca/desktop source; only the shell around it is
// Electron-specific. The alias mirrors the tsconfig path mapping.
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: { "@arca/desktop/src": resolve(here, "../desktop/src") },
  },
  // Relative asset URLs, so the packaged app loads the build from file://.
  base: "./",
  build: { outDir: "dist/renderer", emptyOutDir: true },
  server: {
    host: "127.0.0.1",
    port: 1421,
    strictPort: true,
  },
});
