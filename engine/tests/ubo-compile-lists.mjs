import assert from "node:assert/strict";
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
  browser: inertExcept({ webRequest: {}, publicSuffix: undefined }),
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

async function checkEasyPrivacyFixes(compiled) {
  const { default: engine } = await import(packaged("js/static-net-filtering.js"));
  const { CompiledListReader } = await import(packaged("js/static-filtering-io.js"));
  const { FilteringContext } = await import(packaged("js/filtering-context.js"));
  const { default: publicSuffixes } = await import(packaged("lib/publicsuffixlist/publicsuffixlist.js"));
  publicSuffixes.parse(readFileSync(packaged("assets/thirdparties/publicsuffix.org/list/effective_tld_names.dat"), "utf8"), (name) => new URL(`http://${name}`).hostname);
  engine.reset();
  engine.fromCompiled(new CompiledListReader(compiled));
  engine.freeze();
  function blocked(url, type = "xmlhttprequest", page = "https://x.com/home") {
    const context = new FilteringContext();
    context.setDocOriginFromURL(page);
    context.setURL(url);
    context.setType(type);
    return engine.matchRequest(context) === 1;
  }
  for (const prefix of ["https://x.com/i/api/1.1/", "https://x.com/1.1/"]) {
    const url = prefix + "graphql/app_context.json";
    assert.equal(blocked(url), false, url);
    assert.equal(blocked(url + "?variables=1"), false, url);
    assert.equal(blocked(url + "/extra"), true, url);
    assert.equal(blocked(url, "script"), true, url);
    assert.equal(blocked(url, "xmlhttprequest", "https://example.org/"), true, url);
    for (const path of ["graphql/error_log.json", "graphql/user_flow.json", "jot/client_event.json"]) {
      assert.equal(blocked(prefix + path), true, prefix + path);
    }
  }
  const watching = "https://www.hotstar.com/in/shows/1";
  for (const path of ["v2/events", "v2/heartbeat"]) {
    const url = "https://bifrost-api.hotstar.com/" + path;
    assert.equal(blocked(url, "xmlhttprequest", watching), false, url);
    assert.equal(blocked(url, "ping", watching), false, url);
    assert.equal(blocked(url, "xmlhttprequest", "https://example.org/"), true, url);
    assert.equal(blocked(url, "script", watching), true, url);
  }
  for (const url of ["https://logs.hotstar.com/event", "https://www.hotstar.com/v1/track", "https://www.hotstar.com/v1/identify"]) {
    assert.equal(blocked(url, "xmlhttprequest", watching), true, url);
  }
  const frame = "https://geo.ddc.venmo.com/interstitial/";
  const challenge = "https://ct.ddc.venmo.com.fpc.datadome.co/";
  assert.equal(blocked(challenge, "script", frame), false, challenge);
  assert.equal(blocked(challenge, "script", "https://example.org/"), true);
  assert.equal(blocked(challenge, "script", "https://venmo.com/"), true);
  assert.equal(blocked(challenge, "ping", frame), true);
  assert.equal(blocked("https://js.datadome.co/tags.js", "script", frame), true);
  const assets = "https://static.ddc.venmo.com.fpc.datadome.co/";
  for (const type of ["stylesheet", "image", "font"]) {
    assert.equal(blocked(assets, type, frame), false, type);
    assert.equal(blocked(assets, type, "https://example.org/"), true, type);
  }
  assert.equal(blocked(assets, "script", frame), true);
  assert.equal(blocked(assets, "xmlhttprequest", frame), true);
}

let easyPrivacy;
const digest = createHash("sha256");
const lists = [];
for (const [assetKey, { content, contentURL }] of Object.entries(JSON.parse(readFileSync(packaged("assets/assets.json"), "utf8")))) {
  if (content !== "filters") continue;
  const file = [contentURL].flat().find((url) => !/^https?:/.test(url) && existsSync(packaged(url)));
  if (file === undefined) continue;
  const compiled = µb.compileFilters(readFileSync(packaged(file), "utf8"), { assetKey, trustedSource: µb.isTrustedList(assetKey) });
  if (assetKey === "easyprivacy") easyPrivacy = compiled;
  digest.update(`${assetKey}\n${compiled}\n`);
  lists.push(assetKey);
}
await checkEasyPrivacyFixes(easyPrivacy);
const result = JSON.stringify({ compiledMagic: µb.systemSettings.compiledMagic, lists, digest: digest.digest("hex") });
process.stdout.write(result, () => process.exit(0));
