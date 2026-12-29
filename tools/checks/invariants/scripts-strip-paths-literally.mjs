import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const PATH_IN_SED = /\bsed\b[^|\n]*"[^"\n]*\bs[|#,/][^"\n]*\$\{?(?:repo|root|tree|REPO|ROOT|PWD|HOME)\b/;

test("scripts never put a checkout path into a sed expression (#17883)", () => {
  for (const line of ['sed "s|^$root/||"', 'sed -n "s|^Formatting $repo/||p" log', 'sed -e "s#^${PWD}/##"']) assert.match(line, PATH_IN_SED);
  for (const line of ["sed 's|^$root/||'", 'without_root "$root"', 'sed "s/a/b/" "$root/file"']) assert.doesNotMatch(line, PATH_IN_SED);
  const files = execFileSync("git", ["ls-files", "-z", "--", "*.sh", "scripts/dev/agent/*", ".github/*.yml"], { cwd: root, encoding: "utf8" }).split("\0").filter(Boolean);
  const found = files.filter((path) => !path.endsWith(".mjs") && read(path).split("\n").some((line) => PATH_IN_SED.test(line)));
  assert.deepEqual(found, [], "a path holding the delimiter breaks sed: use without_root from scripts/lib/rust-format.sh");
});
