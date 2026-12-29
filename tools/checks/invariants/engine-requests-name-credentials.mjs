import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { test } from "node:test";
import { readCode, root, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const SOURCES = ["engine/**/*.{cc,mm,h}", "engine/windows/src/**/*.{cc,h}"];
const count = (code, pattern) => code.match(pattern)?.length ?? 0;

test("C++ block comments close at the first terminator even after a wildcard", () => {
  const source = "/* Accept /foo/* paths */\nauto request = std::make_unique<network::ResourceRequest>();";
  assert.ok(withoutComments(source, "example.cc").includes("auto request"));
  assert.ok(!withoutComments(source, "example.rs").includes("auto request"));
});

test("every request our engine code makes says whether it sends cookies", () => {
  const asking = [];
  for (const path of globSync(SOURCES, { cwd: root }).map((file) => file.replaceAll("\\", "/")).filter((file) => !/\/tests?\//.test(file))) {
    const code = readCode(path);
    const requests = count(code, /make_unique<network::ResourceRequest>\(\)/g);
    if (!requests) continue;
    asking.push(path);
    assert.equal(count(code, /->credentials_mode\s*=/g), requests, `${path}: Chromium sends the profile's cookies when a request doesn't set credentials_mode`);
  }
  assert.ok(asking.length >= 10, "it finds the requests");
});

test("search suggestions send cookies only when the app asks for them", () => {
  const code = readCode("engine/chromium/src/chrome/browser/ardia/ac_search_suggest.cc");
  assert.match(code, /credentials_mode\s*=\s*cookies\s*\?\s*network::mojom::CredentialsMode::kInclude\s*:\s*network::mojom::CredentialsMode::kOmitBug_775438_Workaround;/);
  assert.match(code, /call\.Bool\("cookies"\)/);
});
