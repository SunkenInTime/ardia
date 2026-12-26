import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { dumpDom, dumpEnd, QUIET_CHROME_FLAGS } from "../packages/ardiacore/tests/headless-dom.mjs";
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
const windowsCard = /<li [^>]*data-platform="windows">[\s\S]*?<\/li>/.exec(PAGE)[0]
  .replace(/data-track-channel=\{[^}]*\}/g, 'data-track-channel="nightly"')
  .replace(/<(\w+)/g, `<$1 ${SCOPE}`);

const look = ({ backgroundColor, boxShadow, color }) => {
  if (/^rgb\(/.test(backgroundColor) && boxShadow === "none" && color !== backgroundColor) return "filled";
  if (backgroundColor === "rgba(0, 0, 0, 0)" && boxShadow !== "none") return "outlined";
  return `background ${backgroundColor}, shadow ${boxShadow}, text ${color}`;
};

async function buttonLooks(arch) {
  const directory = mkdtempSync(join(tmpdir(), "ardia-download-buttons-"));
  try {
    const end = dumpEnd();
    const path = join(directory, "page.html");
    writeFileSync(path, `<!doctype html><html data-look="ink" data-os="windows" data-arch="${arch}"><meta charset="utf-8">
<link rel="stylesheet" href="${new URL("global.css", STYLES)}"><link rel="stylesheet" href="${new URL("theme.css", STYLES)}"><style>${pageCss}</style>
<body><main>${windowsCard}</main><pre id="out"></pre><script>
addEventListener("load", () => {
  document.getElementById("out").textContent = JSON.stringify([".win-x64-btn", ".win-arm-btn"].map((button) => {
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

describe("the Windows nightly buttons on the downloads page (#15860)", { skip: CHROMIUM_MISSING, concurrency: 2 }, () => {
  test("an x64 visitor sees x64 filled and Arm64 outlined", async () => {
    assert.deepEqual(await buttonLooks("x86"), { x64: "filled", arm64: "outlined" });
  });
  test("an Arm64 visitor sees Arm64 filled and x64 outlined", async () => {
    assert.deepEqual(await buttonLooks("arm"), { x64: "outlined", arm64: "filled" });
  });
});
