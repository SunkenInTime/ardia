import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { releaseNote } from "./release-note.mjs";
import "./scratch-git.mjs";

const notesDir = new URL("../../apps/site/src/content/release-notes/", import.meta.url).pathname;
const note = (frontmatter) => {
  const path = join(mkdtempSync(join(tmpdir(), "ac-note-")), "0.0.1.md");
  writeFileSync(path, `---\n${frontmatter}\n---\n\n## Fixed\n`);
  return path;
};

test("every release note's frontmatter reads", () => {
  for (const name of readdirSync(notesDir).filter((n) => /^\d.*\.md$/.test(n))) {
    const { date, headline } = releaseNote(join(notesDir, name));
    assert.match(date, /^\d{4}-\d{2}-\d{2}$/, name);
    assert.ok(headline, name);
  }
});

test("a quoted headline loses its quotes, as YAML reads it", () => {
  assert.equal(releaseNote(note('date: 2026-01-01\nheadline: "Tabs: they nap now."')).headline, "Tabs: they nap now.");
  assert.equal(releaseNote(note("date: 2026-01-01\nheadline: 'It''s fine.'")).headline, "It's fine.");
});

test("a value YAML would read differently, an unknown key or a missing film is refused", () => {
  assert.throws(() => releaseNote(note("date: 2026-01-01\nheadline: Tabs: they nap now.")), /quote this value/);
  assert.throws(() => releaseNote(note("date: 2026-01-01\nheadline: x\nchannel: nightly")), /unknown key channel/);
  assert.throws(() => releaseNote(note("date: 2026-01-01\nheadline: x\nvideo: no-such-film")), /no apps\/site\/public\/release-videos/);
  assert.equal(releaseNote(note("date: 2026-01-01\nheadline: x\nvideo: no-such-film"), { checkVideo: false }).video, "no-such-film");
  assert.throws(() => releaseNote(note("date: 2026-01-01\nheadline: x\nvideo: Bad_Name"), { checkVideo: false }), /video is a file name/);
});

test("a release video excluded by sparse checkout passes via git ls-tree, while a deleted or absent video still fails", (t) => {
  const repo = mkdtempSync(join(tmpdir(), "ac-note-sparse-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@e", "-c", "commit.gpgsign=false", ...args], { cwd: repo, encoding: "utf8" });
  git("init", "-q", "-b", "main");
  mkdirSync(join(repo, "apps/site/public/release-videos"), { recursive: true });
  writeFileSync(join(repo, "apps/site/public/release-videos/kept-film.mp4"), "x");
  writeFileSync(join(repo, "apps/site/public/release-videos/deleted-film.mp4"), "y");
  git("add", ".");
  git("commit", "-q", "-m", "seed");
  git("update-index", "--skip-worktree", "apps/site/public/release-videos/kept-film.mp4");
  rmSync(join(repo, "apps/site/public/release-videos/kept-film.mp4"));
  rmSync(join(repo, "apps/site/public/release-videos/deleted-film.mp4"));
  const keptNote = join(repo, "kept.md");
  const deletedNote = join(repo, "deleted.md");
  const missingNote = join(repo, "missing.md");
  writeFileSync(keptNote, "---\ndate: 2026-01-01\nheadline: Sparse ok\nvideo: kept-film\n---\n\n## Fixed\n");
  writeFileSync(deletedNote, "---\ndate: 2026-01-01\nheadline: Deleted\nvideo: deleted-film\n---\n\n## Fixed\n");
  writeFileSync(missingNote, "---\ndate: 2026-01-01\nheadline: Missing\nvideo: absent-film\n---\n\n## Fixed\n");
  assert.equal(releaseNote(keptNote, { repoRoot: repo }).video, "kept-film");
  assert.throws(() => releaseNote(deletedNote, { repoRoot: repo }), /no apps\/site\/public\/release-videos\/deleted-film\.mp4/);
  assert.throws(() => releaseNote(missingNote, { repoRoot: repo }), /no apps\/site\/public\/release-videos\/absent-film\.mp4/);
});
