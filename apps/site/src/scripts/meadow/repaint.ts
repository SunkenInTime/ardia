import type { Daylight } from "./daylight.ts";
import type { Mat4 } from "./matrix.ts";
import { MOB_CONTACTS, MOB_FLOATS, MOB_PART_LIMIT, MOB_PX } from "./mobs.ts";

export const TILE = 16;
const STROKE_TILES = 2;
const BRUSH_TILES = 1;
const STROKE_REACH_TILES = 3;
const PLACE_FLOATS = 16;
const PLACE_SLACK = 5e-4;
const COLOR_SLACK = 2 / 255;
const LEAST_REFRESH_MS = 300;
const DRIFT_LEVELS = 1;
const BODY_SLACK_PX = 0.2;

export type Project = (x: number, y: number, z: number) => { x: number; y: number } | null;

export interface Spans {
  readonly data: Uint16Array;
  count: number;
}

const spans = (tiles: number): Spans => ({ data: new Uint16Array(tiles * 4), count: 0 });

export class DirtyTiles {
  columns = 0;
  rows = 0;
  private touched = new Uint8Array(0);
  private grown = new Uint8Array(0);
  private scratch = new Uint8Array(0);
  output = spans(0);
  paint = spans(0);
  scene = spans(0);

  resize(width: number, height: number) {
    const columns = Math.ceil(width / TILE);
    const rows = Math.ceil(height / TILE);
    if (columns === this.columns && rows === this.rows) return false;
    this.columns = columns;
    this.rows = rows;
    const tiles = columns * rows;
    this.touched = new Uint8Array(tiles);
    this.grown = new Uint8Array(tiles);
    this.scratch = new Uint8Array(tiles);
    this.output = spans(tiles);
    this.paint = spans(tiles);
    this.scene = spans(tiles);
    return true;
  }

  begin() {
    this.touched.fill(0);
  }

  mark(left: number, top: number, right: number, bottom: number) {
    const x0 = Math.max(0, Math.floor(left / TILE));
    const x1 = Math.min(this.columns, Math.ceil(right / TILE));
    const y0 = Math.max(0, Math.floor(top / TILE));
    const y1 = Math.min(this.rows, Math.ceil(bottom / TILE));
    if (x0 >= x1) return;
    for (let y = y0; y < y1; y++) this.touched.fill(1, y * this.columns + x0, y * this.columns + x1);
  }

  copy() {
    return this.touched.slice();
  }

  markTiles(marked: Uint8Array) {
    for (let i = 0; i < marked.length; i++) if (marked[i]) this.touched[i] = 1;
  }

  tileAt(x: number, y: number) {
    const col = Math.max(0, Math.min(this.columns - 1, Math.floor(x / TILE)));
    const row = Math.max(0, Math.min(this.rows - 1, Math.floor(y / TILE)));
    return row * this.columns + col;
  }

  strokes(tileOf: Uint16Array, slots: Uint16Array, into: Uint16Array) {
    this.scratch.set(this.grown);
    this.grow(this.scratch, STROKE_REACH_TILES);
    const { grown } = this;
    let count = 0;
    for (let i = 0; i < tileOf.length; i++) {
      if (!grown[tileOf[i]]) continue;
      into[count++] = slots[i * 2];
      into[count++] = slots[i * 2 + 1];
    }
    return into.subarray(0, count);
  }

  finish() {
    this.collect(this.touched, this.scene);
    this.grow(this.touched, BRUSH_TILES);
    this.collect(this.grown, this.paint);
    this.scratch.set(this.grown);
    this.grow(this.scratch, STROKE_TILES);
    this.collect(this.grown, this.output);
  }

  private grow(from: Uint8Array, by: number) {
    const { columns, rows, grown } = this;
    grown.fill(0);
    for (let y = 0; y < rows; y++) {
      const row = y * columns;
      const top = Math.max(0, y - by);
      const bottom = Math.min(rows - 1, y + by);
      for (let x = 0; x < columns; x++) {
        if (!from[row + x]) continue;
        let end = x + 1;
        while (end < columns && from[row + end]) end++;
        const x0 = Math.max(0, x - by);
        const x1 = Math.min(columns, end + by);
        for (let at = top; at <= bottom; at++) grown.fill(1, at * columns + x0, at * columns + x1);
        x = end;
      }
    }
  }

  private collect(from: Uint8Array, into: Spans) {
    const { columns, rows } = this;
    let count = 0;
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < columns; x++) {
        if (!from[y * columns + x]) continue;
        let end = x + 1;
        while (end < columns && from[y * columns + end]) end++;
        into.data[count * 4] = x;
        into.data[count * 4 + 1] = y;
        into.data[count * 4 + 2] = end;
        into.data[count * 4 + 3] = y + 1;
        count++;
        x = end;
      }
    }
    into.count = count;
  }
}

export class MovedParts {
  private readonly parts = new Float32Array(MOB_PART_LIMIT * MOB_FLOATS);
  private count = 0;
  private readonly contacts = new Float32Array(MOB_CONTACTS * 4);
  private contactCount = 0;
  private readonly shadow = new Float32Array(2);

  keep(parts: Float32Array, count: number, contacts: Float32Array, contactCount: number, shadow: Float32Array) {
    this.parts.set(parts.subarray(0, count * MOB_FLOATS));
    this.count = count;
    this.contacts.set(contacts.subarray(0, contactCount * 4));
    this.contactCount = contactCount;
    this.shadow.set(shadow);
  }

  mark(tiles: DirtyTiles, parts: Float32Array, count: number, contacts: Float32Array, contactCount: number, shadow: Float32Array, view: Mat4, focal: number, project: Project, ground: (x: number, z: number) => number) {
    for (let i = 0; i < Math.max(count, this.count); i++) {
      const at = i * MOB_FLOATS;
      if (i < count && i < this.count && !this.differs(parts, at)) continue;
      if (i < this.count) this.markPart(tiles, this.parts, at, view, focal, project, ground);
      if (i < count) this.markPart(tiles, parts, at, view, focal, project, ground);
      this.parts.set(parts.subarray(at, at + MOB_FLOATS), at);
    }
    this.count = count;
    const turned = Math.hypot(shadow[0] - this.shadow[0], shadow[1] - this.shadow[1]) > PLACE_SLACK;
    for (let i = 0; i < Math.max(contactCount, this.contactCount); i++) {
      const at = i * 4;
      let moved = turned || i >= contactCount || i >= this.contactCount;
      for (let k = at; k < at + 4 && !moved; k++) moved = Math.abs(contacts[k] - this.contacts[k]) > PLACE_SLACK;
      if (!moved) continue;
      if (i < this.contactCount) this.markContact(tiles, this.contacts, at, this.shadow, project, ground);
      if (i < contactCount) this.markContact(tiles, contacts, at, shadow, project, ground);
      this.contacts.set(contacts.subarray(at, at + 4), at);
    }
    this.contactCount = contactCount;
    if (turned) this.shadow.set(shadow);
  }

  private differs(parts: Float32Array, at: number) {
    for (let k = 0; k < MOB_FLOATS; k++) {
      const slack = k < 4 ? PLACE_SLACK : k < PLACE_FLOATS ? PLACE_SLACK / MOB_PX : COLOR_SLACK;
      if (Math.abs(parts[at + k] - this.parts[at + k]) > (k === 2 || k === 7 || k === 11 || k === 15 ? PLACE_SLACK * 4 : slack)) return true;
    }
    return false;
  }

  private markPart(tiles: DirtyTiles, parts: Float32Array, at: number, view: Mat4, focal: number, project: Project, ground: (x: number, z: number) => number) {
    const turn = (angle: number, a: number, b: number): [number, number] => [Math.cos(angle) * a - Math.sin(angle) * b, Math.sin(angle) * a + Math.cos(angle) * b];
    const rootX = parts[at];
    const rootZ = parts[at + 1];
    let [x, y] = turn(parts[at + 15], parts[at + 8], parts[at + 9]);
    let z = parts[at + 10];
    [y, z] = turn(parts[at + 11], y, z);
    [z, x] = turn(parts[at + 7], z, x);
    x += parts[at + 4];
    y += parts[at + 5];
    z += parts[at + 6];
    [z, x] = turn(parts[at + 2], z, x);
    const worldX = rootX + x * MOB_PX;
    const worldY = ground(rootX, rootZ) - 0.02 + parts[at + 3] + y * MOB_PX;
    const worldZ = rootZ + z * MOB_PX;
    const center = project(worldX, worldY, worldZ);
    if (!center) return;
    const depth = view[3] * worldX + view[7] * worldY + view[11] * worldZ + view[15];
    const radius = Math.min(4000, 0.5 * Math.hypot(parts[at + 12], parts[at + 13], parts[at + 14]) * MOB_PX * focal / Math.max(0.05, depth)) + 1;
    tiles.mark(center.x - radius, center.y - radius, center.x + radius, center.y + radius);
  }

  private markContact(tiles: DirtyTiles, contacts: Float32Array, at: number, shadow: Float32Array, project: Project, ground: (x: number, z: number) => number) {
    const x = contacts[at];
    const z = contacts[at + 1];
    const reach = contacts[at + 2];
    markGround(tiles, x, z, reach * 2.4, project, ground);
    markGround(tiles, x + shadow[0] * reach * 4.5, z + shadow[1] * reach * 4.5, reach, project, ground);
  }
}

function markGround(tiles: DirtyTiles, x: number, z: number, reach: number, project: Project, ground: (x: number, z: number) => number) {
  let left = Infinity;
  let top = Infinity;
  let right = -Infinity;
  let bottom = -Infinity;
  for (let corner = 0; corner < 4; corner++) {
    const atX = x + (corner & 1 ? reach : -reach);
    const atZ = Math.max(0.3, z + (corner & 2 ? reach : -reach));
    const point = project(atX, ground(atX, atZ), atZ);
    if (!point) continue;
    left = Math.min(left, point.x);
    right = Math.max(right, point.x);
    top = Math.min(top, point.y);
    bottom = Math.max(bottom, point.y);
  }
  if (left <= right) tiles.mark(left, top, right, bottom);
}

const encoded = (value: number) => Math.max(0, value) ** (1 / 2.2) * 255;

export class Refresh {
  private readonly shades = new Float64Array(20);
  private readonly next = new Float64Array(20);
  private at = -Infinity;

  due(light: Daylight, now: number, most: number) {
    this.read(light);
    if (now - this.at >= Math.min(most, LEAST_REFRESH_MS)) return true;
    return this.next.some((shade, i) => Math.abs(shade - this.shades[i]) > DRIFT_LEVELS);
  }

  done(light: Daylight, now: number) {
    this.read(light);
    this.shades.set(this.next);
    this.at = now;
  }

  forget() {
    this.at = -Infinity;
  }

  private read(light: Daylight) {
    let i = 0;
    for (const color of [light.skyHorizon, light.skyLow, light.skyMid, light.skyTop, light.glow]) for (const value of color) this.next[i++] = encoded(value);
    for (const value of light.keyColor) this.next[i++] = encoded(value * 0.38);
    this.next[i++] = light.ambient * 255;
    this.next[i] = light.night * 255;
  }
}

export class Spot {
  private last = { x: NaN, y: NaN };

  keep({ x, y }: { x: number; y: number }) {
    this.last = { x, y };
  }

  mark(tiles: DirtyTiles, body: { x: number; y: number; up: boolean }, radius: number) {
    if (!body.up || Math.hypot(body.x - this.last.x, body.y - this.last.y) <= BODY_SLACK_PX) return;
    for (const { x, y } of [this.last, body]) if (!Number.isNaN(x)) tiles.mark(x - radius, y - radius, x + radius, y + radius);
    this.keep(body);
  }
}

export function sameView(a: Mat4, b: Mat4) {
  for (let i = 0; i < 16; i++) if (Math.abs(a[i] - b[i]) > 1e-7 * Math.max(1, Math.abs(a[i]))) return false;
  return true;
}
