import { defineConfig } from "vite";

// Tauri loads dist/ in builds and the dev server on 127.0.0.1:47260 in development
// (this project's port block is 47260-47269).
export default defineConfig({
  clearScreen: false,
  server: { host: "127.0.0.1", port: 47260, strictPort: true },
  build: {
    outDir: "dist",
    target: "chrome120",
    cssTarget: "chrome120",
    sourcemap: false,
    assetsInlineLimit: 0,
    reportCompressedSize: true,
  },
});
