import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const loadsPages = (type) => /\.(?:loadsPages|clearsWebsiteData)\b/.test(type);
const quoted = /\/\*|\/\/[^\n]*|(#*)"""[\s\S]*?"""\1|(#+)"[\s\S]*?"\2|"(?:\\\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)|\\.|[^"\\\n])*"/g;
const endOf = (code, at, open, close) => {
  for (let depth = 1; depth && at < code.length;) {
    const step = code.startsWith(open, at) ? 1 : code.startsWith(close, at) ? -1 : 0;
    depth += step;
    at += step ? open.length : 1;
  }
  return at;
};
const codeOnly = (code) => {
  let clean = "", at = 0;
  for (let found; (found = quoted.exec(code));) {
    const end = found[0] === "/*" ? endOf(code, quoted.lastIndex, "/*", "*/") : quoted.lastIndex;
    clean += code.slice(at, found.index) + code.slice(found.index, end).replace(/[^\n]/g, " ");
    at = quoted.lastIndex = end;
  }
  return clean + code.slice(at);
};
const made = /(?:\b(\w+)(?:\s*:\s*[\w.?!]+)?\s*=\s*(?:try\s+)?)?(\bwindow\.show\(\s*(?:try\s+)?)?(?:\bWKWebView(?:\.init)?\(|\b(?!window\b|Self\b)\w+\.show\(|\b(\w+)\.makeLive\()/g;
const loadsItself = (type, body, page, start, end) => {
  const loaded = (code, isGiven) => [...code.matchAll(/\bload\w*\(/g)].some(({ 0: load, index }) => isGiven(index + load.length, endOf(code, index + load.length, "(", ")")));
  if (/^[?!]?\s*\.(?:load\w*|startDownload)\(/.test(body.slice(endOf(body, end, "(", ")")))) return true;
  if (loaded(body, (from, to) => from <= start && end <= to)) return true;
  const users = /@Test\b/.test(body) ? body : type;
  return Boolean(page) && (new RegExp(`\\b${page}[?!]?(?:\\.webView[?!]?)?\\s*\\.(?:load\\w*|startDownload)\\(`).test(users)
    || loaded(users, (from, to) => new RegExp(`\\b${page}\\b(?!\\s*:)`).test(users.slice(from, to))));
};
const unhosted = (code) => codeOnly(code).split(/^\}\s*$/m).flatMap((type) => type.split(/^ {2}\}/m).flatMap((body) =>
  [...body.matchAll(made)].flatMap(({ 0: call, 1: assigned, 2: shown, 3: live, index }) => {
    const end = index + call.length, page = live ?? assigned;
    if (shown || !(loadsPages(type) || loadsItself(type, body, page, index, end))) return [];
    const next = body.slice(end).split(/\bawait\b/, 1)[0];
    return page && new RegExp(`\\bwindow\\.show\\(\\s*${page}\\s*\\)`).test(next) ? [] : [call.trim()];
  })));

test("every page an iPhone runtime test loads is in a window, so WebKit doesn't suspend it (#18473)", () => {
  const files = execFileSync("git", ["-C", root, "ls-files", "-z", "--", "apps/ios/ArdiaRuntime/Tests/*.swift"], { encoding: "utf8" }).split("\0").filter(Boolean);
  assert.ok(files.filter((path) => loadsPages(read(path))).length >= 8);
  const found = files.flatMap((path) => unhosted(read(path)).map((call) => `${path}: ${call}`));
  assert.deepEqual(found, [], "show it in a PageWindow named window before the next await: WebKit may suspend a page outside a window on a busy Mac, and its load then never ends");
});

test("the window check tells a page in a window from one outside it", () => {
  const suite = (...lines) => `@Suite("a", .serialized, .loadsPages)\nstruct A {\n  @Test func b() async throws {\n${lines.map((line) => `    ${line}\n`).join("")}  }\n}\n`;
  for (const lines of [
    ["let view = WKWebView(frame: .zero, configuration: configuration)"],
    ["let view = WKWebView()", "try window.show(other)"],
    ["let view = WKWebView()", "try await load(view)", "try window.show(view)"],
    ["let view = WKWebView()", "// try window.show(view)", "try await load(view)"],
    ["let view = WKWebView()", "/* a /* b */ try window.show(view) */", "try await load(view)"],
    ["let view = WKWebView()", "try window.show(", "  other", ")"],
    ["web.show(opened)"],
    ["let tab = web.show(opened)", "try await load(tab)", "try window.show(tab)"],
    ["tab.makeLive()", "tab.load(page)"],
    ["tab.makeLive()", "try window.show(tab)", "try await load(tab)", "tab.unload()", "tab.makeLive()"],
  ]) assert.equal(unhosted(suite(...lines)).length, 1, lines.join("\n"));
  for (const lines of [
    ["let view = try window.show(WKWebView(frame: .zero, configuration: configuration))"],
    ["let view = WKWebView(frame: .zero, configuration: configuration)", "try window.show(view)", "try await load(view)"],
    ["let view = WKWebView()", "try window.show(", "  view", ")", "try await load(view)"],
    ["let view: WKWebView = WKWebView()", "try window.show(view)", "try await load(view)"],
    ["let tab = try window.show(web.show(opened))"],
    ["let tab = web.show(opened)", "// await the load", "try window.show(tab)", "try await load(tab)"],
    ["let tab = web.show(opened)", "/* await", "the load */", "try window.show(tab)", "try await load(tab)"],
    ["let tab = web.show(opened)", "/* a /* b */ await", "*/", "try window.show(tab)", "try await load(tab)"],
    ["let tab = web.show(opened)", 'log("/*")', "// /*", "try window.show(tab)", "try await load(tab)"],
    ['let tab = web.show(opened)', 'log("await \\(name(of: "the load"))")', 'log(#"await "it""#)', 'try window.show(tab)', 'try await load(tab)'],
    ['let tab = web.show(opened)', 'let page = """', '  await "it"', '  """', 'try window.show(tab)', 'try await load(tab)'],
    ['let code = "WKWebView()"', "// web.show(opened)"],
    ["let opened = try #require(model.selectedTab), tab = web.show(opened)", "let window = try PageWindow()", "try window.show(tab)"],
    ["tab.makeLive()", "let window = try PageWindow()", "try window.show(tab)", "try await load(tab)"],
    ["try Self.show(address, html, in: view)"],
  ]) assert.deepEqual(unhosted(suite(...lines)), [], lines.join("\n"));
  const plain = (...lines) => suite(...lines).replace(", .loadsPages", "");
  for (const lines of [
    ["let view = WKWebView()"],
    ["let view = WKWebView()", "try pairings.load()", "view.layoutIfNeeded()"],
    ["let tab = web.show(opened)", "try pairings.load()", "tab.expandBar()"],
    ["tab.makeLive()", "try pairings.load()"],
  ]) assert.deepEqual(unhosted(plain(...lines)), [], `loads no page: ${lines.join("\n")}`);
  for (const lines of [["let download = await WKWebView().startDownload(using: request)"], ["try await load(page, into: WKWebView())"]]) {
    assert.equal(unhosted(plain(...lines)).length, 1, lines.join("\n"));
  }
  for (const [page, create] of [["view", "let view = WKWebView()"], ["tab", "let tab = web.show(opened)"], ["tab", "tab.makeLive()"]]) {
    for (const load of [`${page}.load(request)`, `${page}.loadHTMLString(html, baseURL: nil)`, `try await load(${page}, host: name(of: site))`, `try await load(html, into: ${page})`]) {
      assert.equal(unhosted(plain(create, load, "try await wait()")).length, 1, `${create}\n${load}`);
      assert.deepEqual(unhosted(plain(create, `try window.show(${page})`, load, "try await wait()")), [], `${create}\n${load}`);
    }
  }
  const helper = (...shown) => `struct A {\n  static func browse(_ steps: (WebTab) async throws -> Void) async throws {\n    tab.makeLive()\n${shown.join("")}    try await steps(tab)\n  }\n\n  @Test func b() async throws {\n    try await Self.browse { tab in tab.load(page) }\n  }\n}\n`;
  assert.equal(unhosted(helper()).length, 1, "a helper's tab is loaded by the tests that use it");
  assert.deepEqual(unhosted(helper("    try window.show(tab)\n")), []);
  const layout = "\n  @Test func c() throws {\n    tab.makeLive()\n    tab.expandBar()\n  }\n}\n";
  assert.deepEqual(unhosted(helper("    try window.show(tab)\n").replace(/\}\n$/, layout)), [], "another test's load says nothing about a layout test");
});
