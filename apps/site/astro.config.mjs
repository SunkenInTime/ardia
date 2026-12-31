import { defineConfig } from "astro/config";
import { createHash } from "node:crypto";
import { createReadStream, existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { constants, gunzipSync, gzipSync } from "node:zlib";

function demoWasmProxy() {
  const releaseBase = "https://github.com/ardia-browser/ardia/releases/download/web-demo-v1/";
  const demoDir = fileURLToPath(new URL("./public/demo/", import.meta.url));
  const localDir = fileURLToPath(new URL("../../target/ardia-web-demo/", import.meta.url));
  const indexHtml = readFileSync(join(demoDir, "index.html"), "utf8");
  const wasmName = indexHtml.match(/WASM_PATH\s*=\s*"\.\/(ardia_web_demo_bg\.[0-9a-f]{8}\.wasm)"/)?.[1];
  const expectedIntegrity = indexHtml.match(/WASM_INTEGRITY\s*=\s*"(sha256-[A-Za-z0-9+/=]+)"/)?.[1];
  let cachedGz = null;
  let cachedRaw = null;
  const attach = (middlewares) => {
    if (!wasmName || !expectedIntegrity) return;
    middlewares.use(async (req, res, next) => {
      const rawUrl = req.url ?? "";
      const qAt = rawUrl.indexOf("?");
      const path = qAt >= 0 ? rawUrl.slice(0, qAt) : rawUrl;
      const query = qAt >= 0 ? rawUrl.slice(qAt) : "";
      if (path === "/demo") {
        res.statusCode = 302;
        res.setHeader("Location", `/demo/${query}`);
        res.end();
        return;
      }
      if (path === "/demo/") {
        const params = new URLSearchParams(query);
        const local = join(localDir, params.has("candidate") ? "candidate.html" : "active.html");
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(readFileSync(!params.has("release") && existsSync(local) ? local : join(demoDir, "index.html")));
        return;
      }
      const asset = path.match(/^\/demo\/local\/(ardia_web_demo(?:_bg)?\.[0-9a-f]{8}\.(wasm|js))$/);
      if (asset) {
        const file = join(localDir, asset[1]);
        if (!existsSync(file)) return next();
        res.setHeader("Content-Type", asset[2] === "wasm" ? "application/wasm" : "text/javascript");
        createReadStream(file).on("error", next).pipe(res);
        return;
      }
      if (path !== `/demo/${wasmName}`) return next();
      if (existsSync(join(demoDir, wasmName))) return next();
      try {
        if (!cachedGz || !cachedRaw) {
          const upstream = await fetch(`${releaseBase}${wasmName}.gz`);
          if (!upstream.ok) {
            res.statusCode = upstream.status;
            res.end();
            return;
          }
          const gz = Buffer.from(await upstream.arrayBuffer());
          const raw = gunzipSync(gz);
          const actual = `sha256-${createHash("sha256").update(raw).digest("base64")}`;
          if (actual !== expectedIntegrity) {
            res.statusCode = 502;
            res.end("demo wasm integrity mismatch");
            return;
          }
          cachedGz = gz;
          cachedRaw = raw;
        }
        const acceptsGzip = /\bgzip\b/i.test(String(req.headers["accept-encoding"] ?? ""));
        res.setHeader("Content-Type", "application/wasm");
        res.setHeader("Vary", "Accept-Encoding");
        res.setHeader("Cache-Control", "public, max-age=31536000, immutable");
        if (acceptsGzip) {
          res.setHeader("Content-Encoding", "gzip");
          res.end(cachedGz);
        } else {
          res.end(cachedRaw);
        }
      } catch (err) {
        res.statusCode = 502;
        res.end(String(err));
      }
    });
  };
  return {
    name: "ardia:demo-wasm-proxy",
    async configureServer(server) {
      const renderer = new URL("./scripts/demo-renderer.mjs", import.meta.url);
      renderer.searchParams.set("mtime", String(statSync(renderer).mtimeMs));
      const { attachBrowser } = await import(renderer.href);
      attachBrowser(server.httpServer);
      attach(server.middlewares);
    },
  };
}

function featureClipsProxy() {
  const releaseBase = "https://github.com/ardia-browser/ardia/releases/download/feature-clips-v1/";
  const clipsDir = fileURLToPath(new URL("./public/feature-clips/", import.meta.url));
  return {
    name: "ardia:feature-clips-proxy",
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        const rawUrl = req.url ?? "";
        const path = rawUrl.split("?")[0];
        const match = path.match(/^\/feature-clips\/([a-z0-9-]+\.(mp4|webp))$/);
        if (!match) return next();
        const [, file, ext] = match;
        if (existsSync(join(clipsDir, file))) return next();
        try {
          const headers = req.headers.range ? { range: String(req.headers.range) } : undefined;
          const upstream = await fetch(`${releaseBase}${file}`, { headers });
          const contentRange = upstream.headers.get("content-range");
          if (contentRange) res.setHeader("content-range", contentRange);
          if (!upstream.ok && upstream.status !== 206) {
            res.statusCode = upstream.status;
            res.end();
            return;
          }
          res.statusCode = upstream.status;
          res.setHeader("Content-Type", ext === "mp4" ? "video/mp4" : "image/webp");
          res.setHeader("Accept-Ranges", "bytes");
          const contentLength = upstream.headers.get("content-length");
          if (contentLength) res.setHeader("content-length", contentLength);
          res.setHeader("Cache-Control", "public, max-age=86400");
          res.end(Buffer.from(await upstream.arrayBuffer()));
        } catch (err) {
          res.statusCode = 502;
          res.end(String(err));
        }
      });
    },
  };
}

function dist() {
  const compressible = /\.(html|css|js|mjs|json|svg|xml|txt)$/;
  const walk = (dir) =>
    readdirSync(dir).flatMap((name) => {
      const path = join(dir, name);
      return statSync(path).isDirectory() ? walk(path) : [path];
    });
  return {
    name: "ardia:dist",
    hooks: {
      "astro:build:done": ({ dir, logger }) => {
        let files = 0;
        for (const path of walk(fileURLToPath(dir)).filter((p) => compressible.test(p))) {
          const raw = readFileSync(path);
          const gz = gzipSync(raw, { level: constants.Z_BEST_COMPRESSION, memLevel: 9 });
          if (gz.length > raw.length * 0.95) continue;
          writeFileSync(`${path}.gz`, gz);
          files++;
        }
        logger.info(`gzipped ${files} files`);
      },
    },
  };
}

export default defineConfig({
  site: process.env.SITE_URL ?? "https://ardia.dev",
  output: "static",
  trailingSlash: "ignore",
  build: { inlineStylesheets: "auto", assets: "_assets" },
  image: { responsiveStyles: false, domains: ["avatars.githubusercontent.com"] },
  devToolbar: { enabled: false },
  vite: { plugins: [demoWasmProxy(), featureClipsProxy()] },
  integrations: [dist()],
});
