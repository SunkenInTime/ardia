import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { registerHooks } from "node:module";

const ENGINE_ENV = ["chromium", "ipaddress", "native_css_has", "ublock", "webext"];

const ext = new URL(process.argv[2]);
const packaged = (path) => new URL(path.replace(/^\//, ""), ext);
const inert = () =>
  new Proxy(function () {}, {
    get: (_, key) => (key === "then" ? undefined : key === Symbol.toPrimitive ? () => "" : inert()),
    apply: inert,
    construct: inert,
  });
const inertExcept = (known) => new Proxy(known, { get: (_, key) => (key in known ? known[key] : inert()) });

registerHooks({
  resolve: (specifier, context, next) => next(specifier.startsWith("/js/") ? packaged(specifier).href : specifier, context),
});
Object.assign(globalThis, {
  self: globalThis,
  window: globalThis,
  Element: class {},
  XPathResult: {},
  chrome: inert(),
  browser: inertExcept({ webRequest: {} }),
  document: inertExcept({ title: "uBlock Origin Background Page", createExpression: () => ({ evaluate() {} }) }),
  fetch: async (path) => new Response(readFileSync(packaged(path))),
  vAPI: inertExcept({
    canWASM: false,
    localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
    webextFlavor: { major: 150, soup: new Set(ENGINE_ENV), env: ENGINE_ENV },
  }),
});

await import(packaged("js/storage.js"));
const { default: µb } = await import(packaged("js/background.js"));
const { redirectEngine } = await import(packaged("js/redirect-engine.js"));
await redirectEngine.loadBuiltinResources(async (url) => ({ url, content: "" }));

const digest = createHash("sha256");
const lists = [];
for (const [assetKey, { content, contentURL }] of Object.entries(JSON.parse(readFileSync(packaged("assets/assets.json"), "utf8")))) {
  if (content !== "filters") continue;
  const file = [contentURL].flat().find((url) => !/^https?:/.test(url) && existsSync(packaged(url)));
  if (file === undefined) continue;
  const compiled = µb.compileFilters(readFileSync(packaged(file), "utf8"), { assetKey, trustedSource: µb.isTrustedList(assetKey) });
  digest.update(`${assetKey}\n${compiled}\n`);
  lists.push(assetKey);
}
const result = JSON.stringify({ compiledMagic: µb.systemSettings.compiledMagic, lists, digest: digest.digest("hex") });
process.stdout.write(result, () => process.exit(0));
