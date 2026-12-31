import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { dumpDom, dumpEnd, QUIET_CHROME_FLAGS } from "../engine/tests/headless-dom.mjs";
import { CHROMIUM, CHROMIUM_MISSING } from "./lib/test-chromium.mjs";

const STYLES = new URL("../apps/site/src/styles/", import.meta.url);
const PAGE = readFileSync(new URL("../apps/site/src/pages/downloads.astro", import.meta.url), "utf8");
const SCOPE = "data-astro-cid-test";
const COMPOUND = /(?:\[[^\]]*\]|\((?:[^()]|\([^()]*\))*\)|[^\s,>+~([])+/g;

const scopeLikeAstro = (css) =>
  css.replace(/[^{};]+(?=\{)/g, (prelude) =>
    prelude.trim().startsWith("@")
      ? prelude
      : prelude.replace(COMPOUND, (compound) => (compound.startsWith(":global(") ? compound.slice(":global(".length, -1) : compound.replace(/^[^:[]*/, `$&[${SCOPE}]`))));

const pageCss = scopeLikeAstro(/<style>([\s\S]*)<\/style>/.exec(PAGE)[1]);
const card = (os) => new RegExp(`<li [^>]*data-platform="${os}">[\\s\\S]*?</li>`).exec(PAGE)[0]
  .replace(/data-track-channel=\{[^}]*\}/g, 'data-track-channel="nightly"')
  .replace(/<(\w+)/g, `<$1 ${SCOPE}`);

const look = ({ backgroundColor, boxShadow, color }) => {
  if (/^rgb\(/.test(backgroundColor) && boxShadow === "none" && color !== backgroundColor) return "filled";
  if (backgroundColor === "rgba(0, 0, 0, 0)" && boxShadow !== "none") return "outlined";
  return `background ${backgroundColor}, shadow ${boxShadow}, text ${color}`;
};

const BUTTONS = { windows: [".win-x64-btn", ".win-arm-btn"], linux: [".linux-x64-btn", ".linux-arm-btn"] };

async function buttonLooks(os, arch) {
  const directory = mkdtempSync(join(tmpdir(), "ardia-download-buttons-"));
  try {
    const end = dumpEnd();
    const path = join(directory, "page.html");
    writeFileSync(path, `<!doctype html><html data-look="ink" data-os="${os}" data-arch="${arch}"><meta charset="utf-8">
<link rel="stylesheet" href="${new URL("global.css", STYLES)}"><link rel="stylesheet" href="${new URL("theme.css", STYLES)}"><style>${pageCss}</style>
<body><main>${card(os)}</main><pre id="out"></pre><script>
addEventListener("load", () => {
  document.getElementById("out").textContent = JSON.stringify(${JSON.stringify(BUTTONS[os])}.map((button) => {
    const { backgroundColor, boxShadow, color } = getComputedStyle(document.querySelector(button));
    return { backgroundColor, boxShadow, color };
  }));
  ${end.script}
});
</script>`);
    const profile = join(directory, "profile");
    const dom = await dumpDom(CHROMIUM, ["--headless", "--disable-gpu", ...QUIET_CHROME_FLAGS, `--user-data-dir=${profile}`, "--dump-dom", `file://${path}`], { marker: end.marker, profile });
    const [x64, arm64] = JSON.parse(/<pre id="out">(.*?)<\/pre>/.exec(dom)[1]).map(look);
    return { x64, arm64 };
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

describe("the nightly buttons on the downloads page (#15860)", { skip: CHROMIUM_MISSING, concurrency: 4 }, () => {
  for (const os of Object.keys(BUTTONS)) {
    test(`an x64 visitor on ${os} sees x64 filled and Arm64 outlined`, async () => {
      assert.deepEqual(await buttonLooks(os, "x86"), { x64: "filled", arm64: "outlined" });
    });
    test(`an Arm64 visitor on ${os} sees Arm64 filled and x64 outlined`, async () => {
      assert.deepEqual(await buttonLooks(os, "arm"), { x64: "outlined", arm64: "filled" });
    });
  }
});
