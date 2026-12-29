import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { quietClosedFolds } from "./foldVideo.ts";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

function fold(open: boolean, video: { controls: boolean } | null) {
  const target = new EventTarget();
  return Object.assign(target, {
    open,
    querySelector: () => video,
    toggle(next: boolean) {
      this.open = next;
      target.dispatchEvent(new Event("toggle"));
    },
  });
}
const quiet = (...folds: ReturnType<typeof fold>[]) => quietClosedFolds(folds as unknown as HTMLDetailsElement[]);

test("a release video has controls only while its fold is open", () => {
  const video = { controls: true };
  const entry = fold(false, video);
  quiet(entry);
  assert.equal(video.controls, false);
  entry.toggle(true);
  assert.equal(video.controls, true);
  entry.toggle(false);
  assert.equal(video.controls, false);
});

test("a fold opened by the page address keeps its video controls", () => {
  const video = { controls: true };
  quiet(fold(true, video));
  assert.equal(video.controls, true);
});

test("a fold without a video does not stop the ones after it", () => {
  const video = { controls: true };
  quiet(fold(false, null), fold(false, video));
  assert.equal(video.controls, false);
});

test("release folds run the script and videos keep controls without it", () => {
  const entry = read("../components/changelog/ReleaseEntry.astro");
  assert.match(entry, /<details data-fold>/);
  assert.match(entry, /quietClosedFolds\(document\.querySelectorAll<HTMLDetailsElement>\("\[data-fold\]"\)\)/);
  assert.match(read("../components/NotesBody.astro"), /<video[^>]*\scontrols\s/);
});
