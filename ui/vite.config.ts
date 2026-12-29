import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { resolve } from "node:path";

// Multi-page app: one Vite project, one page per UI surface.
// output.html is served to browsers by the LAN server, not by the app.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: "es2022",
    rollupOptions: {
      input: {
        operator: resolve(__dirname, "operator.html"),
        display: resolve(__dirname, "display.html"),
        editor: resolve(__dirname, "editor.html"),
        output: resolve(__dirname, "output.html"),
      },
    },
  },
});
