// Builds demo.html (README screenshots, invented library, no backend) into dist-demo/.
// Used by scripts/screenshots.sh; never part of the app.
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  base: "./",
  build: {
    outDir: "dist-demo",
    target: "esnext",
    rollupOptions: { input: "demo.html" },
  },
});
