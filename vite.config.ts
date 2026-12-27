import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

// Desktop app (Tauri). Tauri expects the fixed port 1420; `npm run dev:mock`
// runs the same UI in a normal browser against the in-memory mock backend.
// The hosted web app has its own config: vite.web.config.ts.
export const alias = { "@quire/ui": fileURLToPath(new URL("./frontend/ui/src", import.meta.url)) };

/** The app and its detached PDF window. */
export const pages = (app: "desktop" | "web") => ({
  input: Object.fromEntries(
    ["index", "pdf"].map((name) => [name, fileURLToPath(new URL(`./frontend/${app}/${name}.html`, import.meta.url))]),
  ),
});

export default defineConfig({
  root: "frontend/desktop",
  clearScreen: false,
  resolve: { alias },
  server: { port: 1420, strictPort: true },
  build: { outDir: "../../dist", emptyOutDir: true, target: "es2022", rollupOptions: pages("desktop") },
  worker: { format: "es" },
  test: {
    root: ".",
    include: ["frontend/*/src/**/*.test.ts"],
    environment: "jsdom",
  },
});
