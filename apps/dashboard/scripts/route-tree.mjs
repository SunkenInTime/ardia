import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const root = fileURLToPath(new URL("..", import.meta.url));
const server = await createServer({ root, logLevel: "warn", server: { middlewareMode: true, watch: null, ws: false } });
await server.close();
if (!existsSync(new URL("../src/routeTree.gen.ts", import.meta.url))) {
  console.error("Vite started without writing src/routeTree.gen.ts, so the routes have no types.");
  process.exit(1);
}
