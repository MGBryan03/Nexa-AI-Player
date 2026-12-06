import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import path from "node:path";
// Separate browser-only target: never changes the Lovable TanStack Start SSR build.
export default defineConfig({
  root: path.resolve(import.meta.dirname, "desktop"),
  plugins: [react(), tailwindcss()],
  define: { "import.meta.env.VITE_NEXA_DESKTOP": JSON.stringify("true") },
  resolve: {
    alias: { "@": path.resolve(import.meta.dirname, "src") },
    dedupe: ["react", "react-dom", "@tanstack/react-router"],
  },
  publicDir: path.resolve(import.meta.dirname, "public"),
  server: { host: "127.0.0.1", port: 1420, strictPort: true, fs: { allow: [import.meta.dirname] } },
  preview: { host: "127.0.0.1", port: 1421, strictPort: true },
  build: {
    outDir: path.resolve(import.meta.dirname, "dist-desktop"),
    emptyOutDir: true,
    target: "es2022",
  },
});
