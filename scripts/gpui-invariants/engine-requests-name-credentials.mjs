import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { test } from "node:test";
import { read, root, withoutComments } from "../lib/gpui-source.mjs";

const SOURCES = ["engine/**/*.{cc,mm,h}", "scripts/windows/engine/src/**/*.{cc,h}"];
const count = (code, pattern) => code.match(pattern)?.length ?? 0;

test("every request our engine code makes says whether it sends cookies", () => {
  const asking = [];
  for (const path of globSync(SOURCES, { cwd: root }).map((file) => file.replaceAll("\\", "/")).filter((file) => !/\/tests?\//.test(file))) {
    const code = withoutComments(read(path));
    const requests = count(code, /make_unique<network::ResourceRequest>\(\)/g);
    if (!requests) continue;
    asking.push(path);
    assert.equal(count(code, /->credentials_mode\s*=/g), requests, `${path}: Chromium sends the profile's cookies when a request doesn't set credentials_mode`);
  }
  assert.ok(asking.length >= 10, "it finds the requests");
});

test("search suggestions send cookies only when the app asks for them", () => {
  const code = withoutComments(read("engine/chromium/src/chrome/browser/ardia/ac_search_suggest.cc"));
  assert.match(code, /credentials_mode\s*=\s*cookies\s*\?\s*network::mojom::CredentialsMode::kInclude\s*:\s*network::mojom::CredentialsMode::kOmitBug_775438_Workaround;/);
  assert.match(code, /call\.Bool\("cookies"\)/);
});
