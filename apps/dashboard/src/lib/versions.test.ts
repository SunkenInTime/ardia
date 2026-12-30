import assert from "node:assert/strict";
import { test } from "node:test";
import { isEligibleStableVersion, isPublishedVersion, isReleaseVersion, isStableRelease, newestVersion, selectStableVersions } from "./versions.ts";

test("the newest affected version is chosen by version order, not by recency or text order", () => {
  assert.equal(newestVersion(["0.2.9", "0.2.10", "0.2.40"]), "0.2.40");
  assert.equal(newestVersion(["0.2.45", "0.2.40"]), "0.2.45");
  assert.equal(newestVersion(["0.2.45-nightly.3", "0.2.45"]), "0.2.45");
  assert.equal(newestVersion(["", "0.2.1"]), "0.2.1");
  assert.equal(newestVersion([]), "");
  assert.equal(newestVersion(null), "");
  assert.equal(newestVersion(["0.2.45-dev", "0.2.44", "unknown"]), "0.2.44");
});

test("selectStableVersions excludes unshipped local dev versions when published tags are known", () => {
  const rows = [
    { version: "0.3.0", nightly: false, launches: 80, users: 15 },
    { version: "0.2.53-nightly.5", nightly: true, launches: 90, users: 40 },
    { version: "0.2.53", nightly: false, launches: 40, users: 8 },
    { version: "0.2.52", nightly: false, launches: 200, users: 90 },
    { version: "0.2.51", nightly: false, launches: 10, users: 5 },
  ];
  const published = new Set(["0.2.53", "0.2.53-nightly.5", "0.2.52", "0.2.51"]);
  assert.deepEqual(
    selectStableVersions(rows, published).map((r) => r.version),
    ["0.2.53", "0.2.52"],
  );
  assert.deepEqual(
    selectStableVersions(rows, new Set(["0.3.0", "0.2.53"])).map((r) => r.version),
    ["0.3.0", "0.2.53"],
  );
});

test("selectStableVersions falls back to a minimum user threshold when published tags are unavailable", () => {
  const rows = [
    { version: "0.3.0", nightly: false, launches: 60, users: 2 },
    { version: "0.2.53", nightly: false, launches: 400, users: 120 },
    { version: "0.2.52", nightly: false, launches: 350, users: 100 },
  ];
  assert.deepEqual(
    selectStableVersions(rows, []).map((r) => r.version),
    ["0.2.53", "0.2.52"],
  );
});

test("release and published version predicates handle 1.x releases and empty tag sets", () => {
  assert.equal(isStableRelease("1.0.0"), true);
  assert.equal(isStableRelease("0.2.53-nightly.1"), false);
  assert.equal(isReleaseVersion("1.0.0-nightly.1"), true);
  assert.equal(isReleaseVersion("unknown"), false);
  assert.equal(isPublishedVersion("0.3.0", new Set(["0.2.53"])), false);
  assert.equal(isPublishedVersion("0.2.53", new Set(["0.2.53"])), true);
  assert.equal(isPublishedVersion("0.2.53", []), true);
  assert.equal(isEligibleStableVersion("0.3.0", 2, []), false);
  assert.equal(isEligibleStableVersion("0.2.53", 10, []), true);
  assert.equal(isEligibleStableVersion("0.2.53", 2, new Set(["0.2.53"])), true);
  assert.equal(isEligibleStableVersion("0.3.0", 50, new Set(["0.2.53"])), false);
});
