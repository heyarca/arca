import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig(({ mode }) => ({
  plugins: [react(), {
    name: "arca-e2e-entry",
    transformIndexHtml: {
      order: "pre",
      handler() {
        if (mode === "e2e") {
          return [{ tag: "script", attrs: { type: "module", src: "/e2e/init.ts" }, injectTo: "head" }];
        }
      },
    },
  }],
  build: { outDir: mode === "e2e" ? "dist/e2e" : "dist/release" },
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));
