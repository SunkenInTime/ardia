import assert from "node:assert/strict";
import { test } from "node:test";
import { checkFrames, checkTiles, isolatedPeekCuts, verificationOptions, verifyTiles } from "./verify.mjs";

test("Peek preserves the Genie and removes only isolated flashes after the card settles", () => {
  const guide = [50, 60];
  const card = [20, 30];
  const partial = [40, 40];
  const opening = [guide, guide, partial, partial, partial, card, card];
  const hold = Array(12).fill(card);
  const end = [guide, guide, guide];
  assert.deepEqual(isolatedPeekCuts([...opening, ...hold, ...end]), []);
  assert.deepEqual(isolatedPeekCuts([...opening, partial, ...hold, partial, ...end]), [
    [6.5 / 30, 7.5 / 30], [19.5 / 30, 20.5 / 30],
  ]);
  assert.deepEqual(isolatedPeekCuts([...opening, ...hold, partial, partial, ...end]), []);
});

test("Top Apps detects an eight-pixel seam and isolated RGB flashes at full resolution", () => {
  const size = 175 * 48 * 3;
  const pixels = Buffer.alloc(size * 3, 100);
  pixels[size + 2] += 4;
  assert.deepEqual(checkTiles("peek", pixels), []);
  for (let y = 10; y < 35; y++) {
    const offset = size + (y * 175 + 84 - 6) * 3;
    pixels.fill(97, offset, offset + 8 * 3);
  }
  assert.throws(() => checkTiles("peek", pixels), /vertical band on frame 1 at x=84/);
  pixels.fill(100);
  pixels[size + (20 * 175 + 140 - 6) * 3 + 2] += 7;
  assert.throws(() => checkTiles("peek", pixels), /flash on frame 1 at \(140, 85\), B/);
});

test("only motion below Top Apps identifies the three Space switches", () => {
  const size = 170 * 150 * 3;
  const frames = Array.from({ length: 24 }, (_, i) => {
    const phase = i % 8;
    return Buffer.alloc(size, phase < 3 ? phase * 40 : 0);
  });
  assert.deepEqual(checkTiles("spaces", Buffer.concat(frames)), [3, 11, 19]);
  frames[14][170 * 70 * 3] = 12;
  assert.throws(() => checkTiles("spaces", Buffer.concat(frames)), /flash on frame 14/);
});

test("scene verification defaults and explicit overrides apply to every slug", () => {
  assert.deepEqual(verificationOptions("toast"), {
    tileCheck: "static", peekCuts: false, durationMin: 3, durationMax: 10, minMotion: 2.5,
  });
  assert.equal(verificationOptions("peek").peekCuts, true);
  assert.equal(verificationOptions("peek", { peekCuts: false }).peekCuts, false);
  assert.equal(verificationOptions("spaces").tileCheck, "switch");
  assert.equal(verificationOptions("spaces", { tileCheck: "static" }).tileCheck, "static");
  assert.equal(verificationOptions("other", { captureWindow: "little" }).tileCheck, "skip");
  assert.equal(verificationOptions("other", { chrome: { sidebarSide: "right" } }).tileCheck, "skip");
  assert.equal(verificationOptions("other", { settings: { tabLayout: "horizontal" } }).tileCheck, "skip");
  const custom = { durationMin: 1, durationMax: 2, minMotion: 0, tileCheck: "skip", peekCuts: false };
  assert.deepEqual(verificationOptions("spaces", custom), custom);
  for (const invalid of [{ tileCheck: "none" }, { durationMin: 9, durationMax: 5 }, { minMotion: -1 }, { durationMax: NaN }]) {
    assert.throws(() => verificationOptions("scene", invalid));
  }
});

test("new slugs check static tiles, accept a single switch, or skip decoding entirely", () => {
  const pixels = Buffer.alloc(175 * 48 * 3 * 2);
  pixels[0] = 9;
  assert.throws(() => checkTiles("new", pixels), /flash/);
  assert.deepEqual(checkTiles("spaces", pixels, "skip"), []);
  assert.deepEqual(verifyTiles("absent.mov", "", "skip"), []);
  const frames = [0, 40, 80, 0, 0].map(value => Buffer.alloc(170 * 150 * 3, value));
  assert.deepEqual(checkTiles("profile-switcher", Buffer.concat(frames), "switch"), [3]);
  assert.throws(() => checkTiles("spaces", Buffer.concat(frames)), /three Space switches/);
});

test("micro clips can measure sidebar-only changes without accepting blank frames", () => {
  const frame = Buffer.alloc(96 * 60, 45);
  frame.fill(170, 96 * 20, 96 * 24);
  const frames = Array.from({ length: 6 }, () => Buffer.from(frame));
  frames.at(-1).fill(145, 96 * 40, 96 * 40 + 12);
  const pixels = Buffer.concat(frames);
  assert.throws(() => checkFrames("hover.mp4", pixels), /motion/);
  checkFrames("hover.mp4", pixels, { minMotion: 0.1 });
  assert.throws(() => checkFrames("hover.mp4", pixels, { minMotion: 0.3 }), /motion/);
  const light = Buffer.from(frame);
  light.fill(245, 96 * 10, 96 * 45);
  checkFrames("light.webp", light, { settings: { appearance: "light" } });
  assert.throws(() => checkFrames("dark.webp", light), /white flash/);
  assert.throws(() => checkFrames("blank.webp", Buffer.alloc(frame.length, 245), { tileCheck: "skip" }), /blank page/);
});
