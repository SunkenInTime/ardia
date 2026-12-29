import { defineConfig } from "vite";

export default defineConfig({
  publicDir: false,
  ssr: { noExternal: true },
  build: {
    ssr: "server.mjs",
    outDir: "bundle",
    rolldownOptions: { output: { entryFileNames: "server.mjs" } },
  },
});
