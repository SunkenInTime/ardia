import assert from "node:assert/strict";
import { test } from "node:test";
import { DirtyTiles, MovedParts, sameView, type Spans, TILE } from "./meadow/repaint.ts";
import { strokeOrder } from "./meadow/strokes.ts";

const COLUMNS = 24;
const ROWS = 16;

function covered({ data, count }: Spans) {
  const tiles = new Set<number>();
  for (let i = 0; i < count; i++) {
    const [left, top, right, bottom] = data.subarray(i * 4, i * 4 + 4);
    for (let y = top; y < bottom; y++) {
      for (let x = left; x < right; x++) {
        assert.equal(tiles.has(y * COLUMNS + x), false, "a tile is painted once");
        tiles.add(y * COLUMNS + x);
      }
    }
  }
  return tiles;
}

function within(from: Set<number>, reach: number) {
  const tiles = new Set<number>();
  for (const tile of from) {
    const x = tile % COLUMNS;
    const y = Math.floor(tile / COLUMNS);
    for (let row = Math.max(0, y - reach); row <= Math.min(ROWS - 1, y + reach); row++) {
      for (let col = Math.max(0, x - reach); col <= Math.min(COLUMNS - 1, x + reach); col++) tiles.add(row * COLUMNS + col);
    }
  }
  return tiles;
}

function marked(...boxes: [number, number, number, number][]) {
  const tiles = new DirtyTiles();
  tiles.resize(COLUMNS * TILE, ROWS * TILE);
  tiles.begin();
  for (const box of boxes) tiles.mark(...box);
  tiles.finish();
  return tiles;
}

test("each pass repaints everything the pass before it can reach, once", () => {
  const boxes: [number, number, number, number][][] = [
    [[0, 0, 1, 1]],
    [[COLUMNS * TILE - 1, ROWS * TILE - 1, 9999, 9999]],
    [[40, 40, 90, 60], [70, 50, 130, 110]],
    [[-50, 100, 9999, 101]],
    [[33, 20, 34, 200], [100, 20, 101, 200], [150, 90, 151, 91]],
  ];
  for (const set of boxes) {
    const tiles = marked(...set);
    const scene = covered(tiles.scene);
    assert.ok(scene.size > 0);
    assert.deepEqual([...covered(tiles.paint)].sort((a, b) => a - b), [...within(scene, 1)].sort((a, b) => a - b));
    assert.deepEqual([...covered(tiles.output)].sort((a, b) => a - b), [...within(scene, 3)].sort((a, b) => a - b));
  }
});

test("a box off the canvas repaints nothing", () => {
  const tiles = marked([-90, -90, -10, -10], [9000, 9000, 9100, 9100]);
  assert.equal(tiles.scene.count + tiles.paint.count + tiles.output.count, 0);
});

test("strokes near a repainted tile are redrawn in their original order", () => {
  const tiles = marked([100, 100, 101, 101]);
  const slots = strokeOrder(COLUMNS, ROWS, 0);
  const tileOf = Uint16Array.from({ length: COLUMNS * ROWS }, (_, i) => slots[i * 2 + 1] * COLUMNS + slots[i * 2]);
  const redrawn = tiles.strokes(tileOf, slots, new Uint16Array(slots.length));
  const near = within(covered(tiles.output), 3);
  const expected = [...tileOf.keys()].filter((i) => near.has(tileOf[i])).flatMap((i) => [slots[i * 2], slots[i * 2 + 1]]);
  assert.deepEqual([...redrawn], expected);
});

test("every stroke cell is drawn exactly once", () => {
  const slots = strokeOrder(COLUMNS, ROWS, -2);
  const cells = new Set(Array.from({ length: slots.length / 2 }, (_, i) => slots[i * 2 + 1] * COLUMNS + slots[i * 2]));
  assert.equal(cells.size, COLUMNS * ROWS);
});

test("a camera that moves at all forces a full repaint", () => {
  const still = Float32Array.from({ length: 16 }, (_, i) => i * 0.7);
  assert.equal(sameView(still, still.slice()), true);
  for (let i = 0; i < 16; i++) {
    const moved = still.slice();
    moved[i] += 1e-3;
    assert.equal(sameView(still, moved), false);
  }
});

test("a shadow that turns repaints where it was and where it is now, once", () => {
  const moved = new MovedParts();
  const parts = new Float32Array(0);
  const contacts = Float32Array.of(12, 8, 0.5, 1);
  const view = new Float32Array(16);
  const project = (x: number, _: number, z: number) => ({ x: x * TILE, y: z * TILE });
  const repaint = (shadow: Float32Array) => {
    const tiles = new DirtyTiles();
    tiles.resize(COLUMNS * TILE, ROWS * TILE);
    tiles.begin();
    moved.mark(tiles, parts, 0, contacts, 1, shadow, view, 1, project, () => 0);
    tiles.finish();
    return covered(tiles.scene);
  };
  const west = Float32Array.of(-3, 0);
  const east = Float32Array.of(3, 0);
  moved.keep(parts, 0, contacts, 1, west);
  assert.equal(repaint(west).size, 0);
  const turned = repaint(east);
  for (const shadow of [west, east]) assert.ok(turned.has(8 * COLUMNS + Math.floor(12 + shadow[0] * 0.5 * 4.5)));
  assert.equal(repaint(east).size, 0);
});
