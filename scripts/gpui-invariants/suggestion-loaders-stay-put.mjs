import assert from "node:assert/strict";
import { test } from "node:test";
import { read, withoutComments } from "../lib/gpui-source.mjs";

const LOADERS = ["engine/chromium/src/chrome/browser/ardia/ac_search_suggest.cc", "engine/ardiacore-linux/src/ardia/linux/ac_linux_suggest.cc"];

for (const path of LOADERS) {
  test(`${path} only asks the HTTPS address it was given (#17773)`, () => {
    const code = withoutComments(read(path));
    const loaders = code.match(/SimpleURLLoader::Create\(/g)?.length;
    assert.ok(loaders > 0, "it loads suggestions");
    assert.equal(code.match(/->redirect_mode\s*=\s*network::mojom::RedirectMode::kError;/g)?.length, loaders, "a redirect could lead what is typed to the person's own computer or network");
    assert.match(code, /!\w+\.is_valid\(\)\s*\|\|\s*!\w+\.SchemeIs\(url::kHttpsScheme\)/, "typed text only travels encrypted");
    assert.doesNotMatch(code, /SchemeIsHTTPOrHTTPS/);
  });
}
