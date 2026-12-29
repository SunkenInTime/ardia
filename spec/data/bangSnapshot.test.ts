import assert from "node:assert/strict";
import { test } from "node:test";
import { bangSnapshot, bangSnapshotJson } from "./bangSnapshot.ts";

test("a lone surrogate in a bang name becomes U+FFFD, so Rust can read the snapshot", () => {
  const snapshot = bangSnapshot("gh\tGitHub\tgithub.com/search?q={s}\nrk\tRakuten \ud83d\trakuten.co.jp/{s}", "\"tag\"", "2026-12-11T00:00:00.000Z");
  assert.equal(snapshot.unicode, "rk\tRakuten \ufffd\trakuten.co.jp/{s}");
  assert.doesNotMatch(bangSnapshotJson(snapshot), /\\ud[89a-f]/i);
  assert.equal(JSON.parse(bangSnapshotJson(snapshot)).unicode, snapshot.unicode);
});

test("valid Unicode, including astral characters, is kept and split from the ASCII rows in order", () => {
  const slim = ["ют\tYouTube\tyoutube.com/results?search_query={s}", "gh\tGitHub\tgithub.com/search?q={s}", "emo\tEmoji 😀\temojipedia.org/search/?q={s}", "w\tWikipedia\twikipedia.org/w/index.php?search={s}"].join("\n");
  assert.deepEqual(bangSnapshot(slim, "\"e\"", "t"), {
    etag: "\"e\"",
    generatedAt: "t",
    ascii: "gh\tGitHub\tgithub.com/search?q={s}\nw\tWikipedia\twikipedia.org/w/index.php?search={s}",
    unicode: "ют\tYouTube\tyoutube.com/results?search_query={s}\nemo\tEmoji 😀\temojipedia.org/search/?q={s}",
  });
});
