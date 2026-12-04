import { fileURLToPath, URL } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const local = (path: string) => fileURLToPath(new URL(path, import.meta.url));

export default defineConfig({
  root: local("./src/front"),
  plugins: [react()],
  resolve: {
    alias: {
      "dualcontext_domain/common": local("./src/contracts/common/index.ts"),
      "dualcontext_domain/front": local("./src/contracts/front/index.ts"),
    },
  },
  css: { postcss: local(".") },
  build: {
    outDir: local("./dist"),
    assetsDir: "workspace-assets",
    emptyOutDir: true,
  },
});
