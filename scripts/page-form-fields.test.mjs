import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { dumpDom, dumpEnd, QUIET_CHROME_FLAGS } from "../packages/ardiacore/tests/headless-dom.mjs";
import { CHROMIUM, CHROMIUM_MISSING } from "./lib/test-chromium.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const install = read("../crates/ardia-app/assets/reader/install.js");
const readability = read("../crates/ardia-app/assets/reader/readability.js");
const drag = read("../crates/ardia-app/assets/page-header-drag.js").replace("__X__", "0.5").replace("__Y__", "0.03").replace("__ANY_SITE__", "true");
const capture = read("../crates/ardia-app/assets/capture/target.js");

const PARAGRAPH = `<p>${"A rather long sentence of an article, with a comma or two, and with something in it to read. ".repeat(12)}</p>`;
const picture = (id, more = "") => `<p><img id="${id}" ${more} alt="A picture" src="https://pictures.invalid/a.png" width="300" height="200"></p>`;
const IN_A_FORM = `<form style="display:block;padding:60px"><img alt="" width="4" height="4"><article><h1>An article</h1>${PARAGRAPH.repeat(6)}</article></form>`;

const readerCode = `(() => {
  delete window[Symbol.for("ardia.reader")];
  ${install}
  const reader = window[Symbol.for("ardia.reader")];
  const { active } = reader.toggle(${readability}, { dark: false, size: 1, font: "serif" });
  const shown = reader.scroller;
  const found = { active, sentences: shown?.textContent.split("A rather long sentence").length - 1, targets: ["title", "action", "own"].filter((id) => shown?.querySelector('img[id="' + id + '"]')) };
  reader.hide();
  return found;
})()`;
const captureCode = `(() => {
  let found = null;
  const post = (kind, json) => (found = JSON.parse(json));
  const paragraph = document.querySelector("p").getBoundingClientRect();
  (${capture})(500, paragraph.top + paragraph.height / 2, 1);
  return found.candidates.length > 0 && found.best >= 0;
})()`;

const CASES = {
  "Reader opens the article": { html: IN_A_FORM, sources: [install, readability], code: readerCode, gives: { active: true, sentences: 72, targets: [] } },
  "Reader opens an article that is the form itself": {
    html: `<form><h1>An article</h1>${PARAGRAPH.repeat(6)}</form>`,
    sources: [install, readability],
    code: readerCode,
    gives: { active: true, sentences: 72, targets: [] },
  },
  "Reader keeps what a link in the article points to, in a form or not": {
    html: `<article><h1>An article</h1>${PARAGRAPH.repeat(3)}${picture("title")}${picture("own", 'data-ardia-id="other"')}<form data-ardia-id="other">${PARAGRAPH.repeat(3)}${picture("action")}</form></article>`,
    names: ["method", "removeAttribute"],
    code: readerCode,
    gives: { active: true, sentences: 72, targets: ["title", "action", "own"] },
  },
  "the page's blank top drags the window": { html: IN_A_FORM, sources: [drag], code: `!!${drag}`, gives: true },
  "a capture offers the block under the pointer": { html: IN_A_FORM, sources: [capture], code: captureCode, gives: true },
  "a capture ends on a form with a field named parentElement": { html: IN_A_FORM, names: ["parentElement"], code: captureCode, gives: true },
};

async function outcomes({ html, sources, code, names = [...new Set(sources.flatMap((source) => [...source.matchAll(/[."](\w+)/g)].map(([, name]) => name)))] }) {
  assert.ok(names.length > 0);
  const directory = mkdtempSync(join(tmpdir(), "ardia-form-fields-"));
  const end = dumpEnd();
  const page = join(directory, "page.html");
  writeFileSync(page, `<!doctype html><html><head><meta charset="utf-8"><title>An article</title></head><body style="margin:0">
${html}
<script>
const form = document.querySelector("form");
const run = () => { try { return ${code}; } catch (error) { return String(error); } };
const report = [run()];
for (const name of ${JSON.stringify(names)}) HTMLElement.prototype.insertAdjacentHTML.call(form, "beforeend", '<input type="hidden" name="' + name + '">');
report.push(run());
document.body.append(Object.assign(document.createElement("pre"), { id: "report", textContent: "R" + "EPORT" + btoa(JSON.stringify(report)) + "END" }));
${end.script}
</script></body></html>`);
  try {
    const profile = join(directory, "profile");
    const dom = await dumpDom(CHROMIUM, ["--headless=new", "--no-sandbox", "--disable-gpu", "--window-size=1000,800", ...QUIET_CHROME_FLAGS, `--user-data-dir=${profile}`, "--dump-dom", `file://${page}`], { marker: end.marker, profile, timeoutMs: 20_000 });
    return JSON.parse(Buffer.from(dom.match(/REPORT([\w+/=]+)END/)[1], "base64").toString());
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

describe("a form's fields can't take the place of what Ardia's page scripts call (#19002)", { skip: CHROMIUM_MISSING, concurrency: 3 }, () => {
  for (const [name, script] of Object.entries(CASES)) {
    test(name, async () => {
      const [plain, named] = await outcomes(script);
      assert.deepEqual(plain, script.gives, "without such fields");
      assert.deepEqual(named, script.gives, "with fields named after everything the script uses");
    });
  }
});
