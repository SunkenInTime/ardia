import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { statSync } from "node:fs";
import { basename } from "node:path";

function distance(frame, reference) {
  return frame.reduce((sum, pixel, j) => sum + Math.abs(pixel - reference[j]), 0) / frame.length;
}

function decode(file, filter) {
  return execFileSync("ffmpeg", [
    "-v", "error", "-xerror", "-i", file, "-vf", filter, "-f", "rawvideo", "-pix_fmt", "gray", "-",
  ], { maxBuffer: 3 * 1024 * 1024 });
}

const tileRegions = {
  peek: { width: 175, top: 65, height: 48 },
  "split-view": { width: 185, top: 42, height: 38, dragGlowStart: 180 },
  spaces: { width: 170, top: 65, height: 80, rowsBelow: 70 },
};

export function verificationOptions(name, scene = {}) {
  const right = (scene.settings?.sidebarSide ?? scene.chrome?.sidebarSide) === "right";
  const horizontal = (scene.settings?.tabLayout ?? scene.chrome?.tabLayout) === "horizontal";
  const {
    tileCheck = scene.captureWindow || right || horizontal ? "skip" : name === "spaces" ? "switch" : "static", peekCuts = name === "peek",
    durationMin = 3, durationMax = 10, minMotion = 2.5,
  } = scene;
  assert.ok(["static", "switch", "skip"].includes(tileCheck), `Invalid tileCheck: ${tileCheck}`);
  assert.ok(Number.isFinite(durationMin) && Number.isFinite(durationMax) && durationMin > 0 && durationMax >= durationMin, "Invalid duration range");
  if (scene.poster !== undefined) assert.ok(scene.poster < durationMax, "Poster time must be before the maximum duration");
  assert.ok(Number.isFinite(minMotion) && minMotion >= 0, "Invalid minMotion");
  return { tileCheck, peekCuts, durationMin, durationMax, minMotion };
}

function regionFor(name, mode) {
  if (mode === "switch") return tileRegions.spaces;
  return name === "split-view" ? tileRegions[name] : tileRegions.peek;
}

function spaceSwitches(name, frames, tileBytes) {
  const switches = [];
  for (let i = 1; i < frames.length; i++) {
    let changed = 0;
    for (let j = tileBytes; j < frames[i].length; j++) {
      if (Math.abs(frames[i][j] - frames[i - 1][j]) > 24) changed++;
    }
    if (changed < 300) continue;
    const last = switches.at(-1);
    if (last && i <= last.end + 2) last.end = i;
    else switches.push({ start: i, end: i });
  }
  if (name === "spaces") assert.equal(switches.length, 3, "Expected three Space switches below Top Apps");
  else assert.ok(switches.length, "Expected a Space switch below Top Apps");
  for (const { start, end } of switches) {
    assert.ok(end - start >= 2 && end - start <= 12, `Unexpected Space transition at frames ${start}–${end}`);
  }
  return switches;
}

export function checkTiles(name, pixels, mode = verificationOptions(name).tileCheck) {
  if (mode === "skip") return [];
  const { width, height, top, rowsBelow = 0, dragGlowStart = Infinity } = regionFor(name, mode);
  const stride = width * 3;
  const size = stride * (height + rowsBelow);
  assert.ok(pixels.length >= 2 * size && pixels.length % size === 0, `${name}: incomplete Top Apps frames`);
  const frames = Array.from({ length: pixels.length / size }, (_, i) => pixels.subarray(i * size, (i + 1) * size));
  const switches = rowsBelow ? spaceSwitches(name, frames, stride * height) : [];
  for (let i = 1; i < frames.length; i++) {
    if (switches.some(({ start, end }) => i >= start && i <= end)) continue;
    const before = frames[i - 1];
    const after = frames[i];
    const columns = new Int16Array(stride);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < stride; x++) {
        const j = y * stride + x;
        const delta = after[j] - before[j];
        const limit = x >= (dragGlowStart - 6) * 3 ? 6 : 4;
        if (Math.abs(delta) > limit) {
          assert.fail(`${name}: Top Apps flash on frame ${i} at (${6 + Math.floor(x / 3)}, ${top + y}), ${"RGB"[x % 3]} changed by ${delta}`);
        }
        columns[x] += delta;
        if (y >= 16) columns[x] -= after[j - 16 * stride] - before[j - 16 * stride];
        const band = x >= 3 ? columns[x] - columns[x - 3] : 0;
        if (y >= 15 && Math.abs(band) >= 16 * 3) {
          assert.fail(`${name}: Top Apps vertical band on frame ${i} at x=${6 + Math.floor(x / 3)}, ${"RGB"[x % 3]} edge shifted by ${band / 16}`);
        }
      }
    }
  }
  return switches.map(({ end }) => end);
}

export function verifyTiles(file, edit = "", mode) {
  const name = basename(file).split(".")[0];
  mode ??= verificationOptions(name).tileCheck;
  if (mode === "skip") return [];
  const region = regionFor(name, mode);
  const { width, top, height, rowsBelow = 0 } = region;
  const crop = `format=rgb24,crop=${width}:${height + rowsBelow}:6:${top}`;
  const scale = file.endsWith(".mov") ? "scale=1120:700:flags=lanczos," : "";
  const pixels = execFileSync("ffmpeg", [
    "-v", "error", "-xerror", "-i", file, "-vf", edit + scale + crop, "-fps_mode", "passthrough",
    "-enc_time_base", "filter", "-f", "rawvideo", "-pix_fmt", "rgb24", "-",
  ], { maxBuffer: 40 * 1024 * 1024 });
  return checkTiles(name, pixels, mode);
}

const area = 96 * 60;
const page = full => full.subarray(2 * 96, 56 * 96).filter((_, j) => j % 96 >= 17 && j % 96 < 94);

function peekStates(frames) {
  const middle = Math.floor(frames.length / 2);
  const guide = frames.at(-1);
  const card = frames[middle];
  assert.ok(distance(card, guide) > 5, "Peek never opened");
  return frames.map(frame => distance(frame, guide) < 3 ? "G" : distance(frame, card) < 3 ? "C" : "A").join("");
}

export function peekCuts(raw) {
  const pixels = decode(raw, "fps=30,scale=96:60");
  const frames = Array.from({ length: pixels.length / area }, (_, i) => page(pixels.subarray(i * area, (i + 1) * area)));
  return isolatedPeekCuts(frames);
}

export function isolatedPeekCuts(frames) {
  const glitches = peekStates(frames).matchAll(/(?<=CC)A(?=CC|GG)/g);
  return Array.from(glitches, ({ index }) => [(index - 0.5) / 30, (index + 0.5) / 30]);
}

export function checkFrames(file, pixels, scene = {}) {
  const video = file.endsWith(".mp4");
  const options = verificationOptions(basename(file, ".mp4"), scene);
  const light = (scene.settings?.appearance ?? scene.chrome?.appearance) === "light";
  if (video && options.tileCheck !== "skip") {
    const sidebar = index => pixels.subarray(index * area, index * area + 21 * 96).filter((_, j) => j % 96 < 15);
    assert.ok(distance(sidebar(0), sidebar(4)) < 1, `${file}: stale sidebar at start`);
  }
  const frames = [];
  let motion = 0;
  assert.ok(pixels.length >= area && pixels.length % area === 0, `${file}: incomplete frames`);
  for (let i = 0; i < pixels.length; i += area) {
    const full = pixels.subarray(i, i + area);
    const edges = [full.subarray(0, 96), full.subarray(-96), full.filter((_, j) => j % 96 === 0), full.filter((_, j) => j % 96 === 95)];
    assert.ok(edges.every(edge => Math.max(...edge) > 12), `${file}: black edge on frame ${i / area}`);
    const frame = page(full);
    assert.ok(Math.max(...frame) - Math.min(...frame) > 40, `${file}: blank page on frame ${i / area}`);
    const whiteLimit = light || options.tileCheck === "skip" ? 0.98 : 0.1;
    assert.ok(frame.filter(pixel => pixel > 220).length < frame.length * whiteLimit, `${file}: white flash on frame ${i / area}`);
    frames.push(frame);
    motion = Math.max(motion, distance(frame, frames[0]), distance(full, pixels.subarray(0, area)));
  }
  if (video && options.peekCuts) {
    assert.match(peekStates(frames), /^G+A{5,15}C+G+$/, "Expected one animated Peek opening and a clean close");
  }
  if (video) assert.ok(motion >= options.minMotion, `${file}: motion ${motion} below ${options.minMotion}`);
}

export function verify(video, poster, scene = {}, result = {}) {
  const options = verificationOptions(basename(video, ".mp4"), scene);
  result.bytes = statSync(video).size;
  result.posterBytes = statSync(poster).size;
  for (const [file, codec] of [[video, "h264"], [poster, "webp"]]) {
    const { streams } = JSON.parse(execFileSync("ffprobe", ["-v", "error", "-show_streams", "-of", "json", file]));
    assert.equal(streams.length, 1, file);
    const [stream] = streams;
    assert.equal(stream.codec_name, codec);
    assert.equal(stream.width, 1120);
    assert.equal(stream.height, 700);
    const bytes = file === video ? result.bytes : result.posterBytes;
    if (file === video) {
      assert.equal(stream.pix_fmt, "yuv420p");
      assert.equal(stream.avg_frame_rate, "30/1");
      result.duration = Number(stream.duration);
      assert.ok(result.duration >= options.durationMin && result.duration <= options.durationMax, `Unexpected duration: ${stream.duration}s`);
      assert.ok(bytes < 1500000, `${bytes} bytes`);
    }
    console.log(basename(file), bytes, "bytes", stream.duration ?? "");
    const pixels = decode(file, "scale=96:60");
    if (file === video && options.tileCheck !== "skip") verifyTiles(file, "", options.tileCheck);
    checkFrames(file, pixels, scene);
  }
  return result;
}
