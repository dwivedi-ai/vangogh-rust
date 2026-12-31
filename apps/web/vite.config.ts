/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";
import { breakpoints, designRem, editorMetrics } from "../../packages/ui/src/theme/metrics.ts";
import react from "@vitejs/plugin-react";
import { jsx, jsxs } from "react/jsx-runtime";

const SERVER = process.env.VANGOGH_SERVER_URL ?? "http://127.0.0.1:7410";

export default defineConfig(({ command }) => ({
  // Resolve shared breakpoint names after PostCSS has expanded nested @imports.
  css: {
    postcss: {
      plugins: [{
        postcssPlugin: "web:breakpoints",
        AtRule(rule: { name: string; params: string }) {
          if (rule.name !== "media" && rule.name !== "container") return;
          rule.params = rule.params.replace(/((?:min|max)-(?:width|height):\s*)--([a-z-]+)(?=\))/g,
            (_, prefix, key: string) => {
              if (!Object.hasOwn(breakpoints, key)) throw new Error("Unknown breakpoint " + key);
              return prefix + designRem(breakpoints[key as keyof typeof breakpoints]);
            });
        },
      }],
    },
  },
  plugins: [
    {
      name: "web:theme-metrics",
      enforce: "pre",
      transform(code, id) {
        if (!id.endsWith("/styles/editor.css")) return;
        const declarations = Object.entries(editorMetrics).map(([name, value]) =>
          `--ui-editor-${name}: ${designRem(value)};`).join("\n");
        return code + "\n:root { " + declarations + " }";
      },
    },
    react({ jsxImportSource: command === "build" ? "@web" : "react" }),
    {
      name: "web:react-bindings",
      // Use short, stable ESM bindings only for our TypeScript sources.
      // Leave React itself and the dependencies that require it untouched.
      apply: "build",
      enforce: "pre",
      resolveId: {
        filter: { id: /^react$/ },
        handler(_, importer) {
          if (importer && /\.tsx?$/.test(importer) && !importer.includes("/node_modules/")) {
            return fileURLToPath(new URL("./scripts/react-bindings.mjs", import.meta.url));
          }
        },
      },
    },
  ],
  // The package's browser entry is a self-contained UMD build. Keep SVG clipping
  // lazy and use its native module so the bundler can optimize the dependencies.
  resolve: {
    alias: [
      {
        find: "@web/jsx-runtime",
        // React can expose the same factory for single and multiple children in production.
        replacement: fileURLToPath(new URL(
          command === "build" && process.env.NODE_ENV === "production" && jsx === jsxs
            ? "./scripts/jsx-shared.ts"
            : "./scripts/jsx-runtime.ts",
          import.meta.url,
        )),
      },
      { find: /^polygon-clipping$/, replacement: "polygon-clipping/dist/polygon-clipping.esm.js" },
    ],
  },
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      "/api": { target: SERVER, changeOrigin: false, ws: true },
    },
  },
  build: {
    target: "es2022",
    sourcemap: true,
    license: true,
    // scripts/bundle-size.sh reads it to tell the initial load from lazy chunks.
    manifest: true,
    rolldownOptions: {
      // Keep unused UI and icon metadata out of both entry and editor chunks.
      // A discarded property read must remain pure (e.g. no getter-triggered layout).
      treeshake: { propertyReadSideEffects: false },
      optimization: { inlineConst: true },
      output: {
        // Cache the framework separately from app code. React is shared by both groups.
        // Icons stay with the features that use them so Home doesn't fetch the editor's set.
        codeSplitting: {
          groups: [
            { name: "vendor-react", test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 3 },
            { name: "vendor", test: /node_modules[\\/](@tanstack|@radix-ui|@floating-ui|react-remove-scroll[^\\/]*|aria-hidden|zustand)[\\/]/ },
          ],
        },
      },
    },
  },
  test: {
    // Reuse jsdom workers while isolating each file. Recycle workers as their heaps grow.
    pool: "vmThreads",
    maxWorkers: 2,
    vmMemoryLimit: "256MB",
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["./src/test-setup.ts"],
    // Only ends a hang (the default is 5 s).
    testTimeout: 60_000,
    hookTimeout: 60_000,
  },
}));
