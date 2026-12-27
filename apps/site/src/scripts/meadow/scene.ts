import { GpuClock, Scaler } from "./budget";
import { BayHunt, drawIceberg } from "./iceberg";
import { farBankDepth, lakeContact, placeBay, placeLake, type Lake } from "./lake";
import { LakeIce } from "./ice";
import { skatePosition, skateTrail } from "./skater";
import { GiftButtons } from "./gift-buttons";
import { HolidayProp } from "./holiday";
import { GrassBrush } from "./brush";
import { ColorProbe, TextTones } from "./legibility";
import { DAY_MOVE_MS, DEFAULT_TIMING, easeInOutSine, HERO_TIMING, sunriseElapsed, sunriseProgress } from "./clock";
import { CYCLE_SECONDS, CYCLE_STOPS, cycleDelta, dayAt, MOON_RANGE, SUN_RANGE, SUNRISE_FROM, SUNRISE_TO, wrapCycle } from "./cycle";
import { type Daylight, daylightAt } from "./daylight";
import { bindTexture, createFramebuffer, createTexture, type Program, ProgramBatch } from "./gl";
import {
  CAMERA_HEIGHT,
  directionFrom,
  framingFor,
  winterFraming,
  type Framing,
  GRASS_FAR,
  GRASS_NEAR,
  GRASS_ROOT_WIDTH,
  GRASS_SEGMENTS,
  moonPath,
  SHADOW_AZIMUTHS,
  sunPath,
} from "./layout";
import { invert, lookFrom, type Mat4, multiply, perspective, transformPoint } from "./matrix";
import { CreeperCharge } from "./creeper";
import { FramePacer, restsWhenIdle } from "./pacing";
import { type KeepOut, meadowHeight, MOB_CONTACTS, MOB_CUBE, MOB_CUBE_VERTICES, MOB_FLOATS, MOB_PART_LIMIT, MOB_PX, Mobs, winterCast } from "./mobs";
import { PARTICLE_STRIDE, Particles } from "./particles";
import { SHADERS } from "./shaders";
import { PolarLandscape } from "./polar-landscape";
import { Wanderer } from "./wanderer";
import type { Snowfall } from "./snow";
import { SnowSurface } from "./snow-surface";
import { WetPaint } from "./smear";
import { DirtyTiles, MovedParts, Refresh, sameView, type Spans, Spot, TILE } from "./repaint";
import { STROKE_CORNERS, strokeOrder } from "./strokes";
import { terrainIndices, terrainInset } from "./terrain";

export interface MeadowOptions {
  canvas: HTMLCanvasElement;
  hero: HTMLElement;
  reducedMotion: boolean;
  onFirstFrame: () => void;
  winter?: boolean;
  hunt?: BayHunt;
  flakes?: Snowfall;
  contained?: boolean;
  opening?: [from: number, to: number];
  siteHero?: boolean;
  creeperCharge?: boolean;
  onCreeperBoom?: () => void;
  restWhenUnfocused?: boolean;
}

export interface Meadow {
  measureText(): void;
  dispose(): void;
  travelTo(cycle: number): void;
}

interface Tier {
  phone: boolean;
  dprCap: number;
  pixelBudget: number;
  blades: number;
  bakeSize: [number, number];
  gridSize: [number, number];
  brushRadius: number;
}

const inkLook = () => document.documentElement.dataset.look === "ink";

type ProgramName = "bakeHeight" | "bakeAux" | "land" | "bed" | "terrain" | "sky" | "grass" | "paint" | "strokes" | "bare" | "light" | "reveal" | "ground" | "probe" | "cells" | "mist" | "blades" | "bladeState";
type DeferredProgramName = "mob" | "particles";
type Phase = "compile" | "bake" | "live" | "failed";
type DayMode = "sunrise" | "cycle" | "drag" | "settle" | "rest";
type Body = "sun" | "moon";

interface DragState {
  body: Body;
  pointerId: number;
  touch: boolean;
  lastX: number;
  lastY: number;
  phase: number;
  cycle: number;
}

interface StaticGpu {
  emptyVao: WebGLVertexArrayObject;
  grassVao: WebGLVertexArrayObject;
  terrainVao: WebGLVertexArrayObject;
  particleVao: WebGLVertexArrayObject;
  particleBuffer: WebGLBuffer;
  terrainIndexCount: number;
  terrainInset: number;
  terrainFraming?: Framing;
  heightTex: WebGLTexture;
  materialTex: WebGLTexture;
  auxTex: WebGLTexture;
  horizonTex: WebGLTexture;
  bakeFramebuffer: WebGLFramebuffer;
  auxFramebuffer: WebGLFramebuffer;
  brushTex: WebGLTexture;
  spanVao: WebGLVertexArrayObject;
  spanBuffer: WebGLBuffer;
  strokeVao: WebGLVertexArrayObject;
  strokeBuffer: WebGLBuffer;
  smearTex: WebGLTexture | null;
}

interface Gpu extends StaticGpu {
  programs: Record<ProgramName, Program>;
}

interface MobGpu {
  program: Program;
  vao: WebGLVertexArrayObject;
  buffer: WebGLBuffer;
}

interface TerrainRead {
  texture: WebGLTexture;
  framebuffer: WebGLFramebuffer;
  buffer: WebGLBuffer;
  sync: WebGLSync;
}

interface CellTable {
  canvasWidth: number;
  canvasHeight: number;
  dpr: number;
  columns: number;
  rows: number;
  shape: WebGLTexture;
  stroke: WebGLTexture;
  framebuffer: WebGLFramebuffer;
  strokeColor: WebGLTexture;
  strokeRelief: WebGLTexture;
  depth: WebGLRenderbuffer;
  strokeFramebuffer: WebGLFramebuffer;
  verified: boolean;
}

interface FloatTable {
  textures: WebGLTexture[];
  framebuffer: WebGLFramebuffer;
  verified: boolean;
  drawn: boolean;
}

interface BladeTable extends FloatTable {
  columns: number;
  rows: number;
  area: [number, number, number, number];
}

interface GroundTable extends FloatTable {
  shape: [hillScale: number, lake: Lake | null, bay: Lake | null];
}

interface Targets {
  width: number;
  height: number;
  sceneColor: WebGLTexture;
  sceneFlow: WebGLTexture;
  depth: WebGLRenderbuffer;
  sceneFramebuffer: WebGLFramebuffer;
  land: WebGLTexture;
  landFlow: WebGLTexture;
  landDepth: WebGLRenderbuffer;
  landFramebuffer: WebGLFramebuffer;
  flakes: WebGLTexture | null;
  flakeFramebuffer: WebGLFramebuffer | null;
  paint: WebGLTexture;
  paintFramebuffer: WebGLFramebuffer;
}

const BAKE_STRIPS = 4;
const BAKE_BUDGET_MS = 8;
const BRUSH_COLUMNS = 84;
const BRUSH_ROWS = 30;
const SMEAR_COLUMNS = 64;
const SMEAR_ROWS = 40;
const PAINT_SCALE = 0.62;
const WIND_DIR = normalize2(1, 0.32);
const STACKED_HORIZON_SCREEN = 0.69;
const SHARE_ROW_SLACK = 8;
const TAP_PX = 10;
const DRAG_THRESHOLD_PX = 5;
const AMBIENT_FRAME_MS = 1000 / 30;
const FRAME_LEAD_MS = 6;
const LATE_FRAME_MS = 5;
const BUSY_FRAME_MS = 1000 / 60;
const MIST_UNIT = 6;
const BLADE_ROOT_UNIT = 7;
const BLADE_SHAPE_UNIT = 8;
const STROKE_COLOR_UNIT = 9;
const STROKE_RELIEF_UNIT = 10;
const GROUND_UNIT = 11;
const LAND_UNIT = 12;
const LAND_FLOW_UNIT = 13;
const BLADE_STATE_UNIT = 16;
const BLADE_STATE_NAMES = ["uBladePlace", "uBladeBend", "uBladeLook", "uBladeTint"];
const MAX_HELD_FRAMES = 2;
const ACTIVE_HOLD_MS = 700;
const CYCLE_RAMP_SECONDS = 2.5;
const DRAG_FOLLOW = 18;
const BODY_HIT_PX = 46;
const BODY_UP = degrees(-1.5);
const DRAG_SEARCH_STEPS = 24;
const DRAG_SUN_SPAN_PX = 480;
const DAY_PHASE_SHARE = 0.75;
const DRAG_VERTICAL_WEIGHT = 0.45;
const DRAG_TANGENT_EPS = 0.004;
const SKY_DARK_NIGHT = 0.4;
const PROBE_INTERVAL_MS = 1000;
const TITLE_MIST_SECONDS = 1.2;
const MOVING_PROBE_INTERVAL_MS = 400;
const FIREFLY_TEXT_REACH = 48;
const SUN_MIN_RED = 200;
const SUN_MAX_BLUE_SHARE = 0.45;
const MOON_MIN_SUM = 520;
const MOB_COMPILE_AFTER_FRAMES = 2;
const STROKE_CELL_PX = 16;
const RELIEF_PER_CSS_PX = 0.55;
const CELL_MARGIN = 7;
const KEEP_OUT_TITLE = '[data-meadow-keep-out="title"]';
const DOWNLOAD_ROW = '[data-meadow-keep-out="row"]';
const KEEP_OUT_COPY = '[data-meadow-keep-out="copy"]';
const TERRAIN_READ_SIZE: [number, number] = [384, 768];
const INTERACTIVE = "a, button, input, textarea, select, label, summary, [data-download-picker], [data-send-panel], [data-floe]";
const SLIVER_PX = 48;
const LOOK_REST = 0.004;
const SOFT_MS = 100;
const TRACK_REFRESH_MS = 100;
const GRASS_EDGE_PX = 30;
const RIPPLE_SECONDS = 1.7;
const TRAIL_REACH = 0.06;
const NO_LAND = [0, 0, 0, 0];
const FAR_DEPTH = [1];
const SHADED = 1;
const COVERED = 3;
function degrees(value: number) {
  return (value * Math.PI) / 180;
}
const mix = (a: number, b: number, t: number) => a + (b - a) * t;

function normalize2(x: number, y: number): [number, number] {
  const length = Math.hypot(x, y);
  return [x / length, y / length];
}

function pickTier(): Tier {
  const coarse = matchMedia("(pointer: coarse)").matches;
  const phone = coarse && Math.min(screen.width, screen.height) < 700;
  if (phone) return { phone, dprCap: 2, pixelBudget: 1.1e6, blades: 30000, bakeSize: [512, 1024], gridSize: [300, 380], brushRadius: 96 };
  return { phone, dprCap: 1.6, pixelBudget: 2.4e6, blades: 80000, bakeSize: [768, 1536], gridSize: [520, 600], brushRadius: 130 };
}

export function createMeadow(options: MeadowOptions): Meadow | null {
  const { canvas, hero, reducedMotion, siteHero } = options;
  const timing = siteHero ? HERO_TIMING : DEFAULT_TIMING;
  const gl = canvas.getContext("webgl2", {
    antialias: false,
    alpha: false,
    depth: false,
    stencil: false,
    premultipliedAlpha: false,
    preserveDrawingBuffer: false,
  });
  if (!gl) return null;

  const tier = pickTier();
  if (options.winter) tier.blades = Math.round(tier.blades * 0.026);
  const brush = new GrassBrush(BRUSH_COLUMNS, BRUSH_ROWS);
  const snow = options.winter ? new SnowSurface() : null;
  const wet = snow ? null : new WetPaint(SMEAR_COLUMNS, SMEAR_ROWS);
  const particles = new Particles();
  const flakes = options.flakes;
  const ledge = flakes && hero.querySelector<SVGSVGElement>("[data-drift]");
  const cap = ledge?.querySelector("path");
  const spill = ledge?.querySelector("[data-spill]");
  const pointer = { x: 0, y: 0, active: false, touch: false, downX: 0, downY: 0, downAt: 0, down: false, drag: null as Body | null, lastX: 0, lastY: 0 };
  const windOn = !reducedMotion;
  const look = { x: 0, y: 0, aimX: 0, aimY: 0, settled: true };
  const [openFrom, openTo] = options.opening ?? [SUNRISE_FROM, SUNRISE_TO];
  const startCycle = reducedMotion ? openTo : openFrom;
  const day = { c: startCycle, target: startCycle, mode: (reducedMotion ? "rest" : "sunrise") as DayMode, from: 0, to: 0, start: 0, ramp: 0 };
  const bodies = { sun: { x: -999, y: -999, up: false }, moon: { x: -999, y: -999, up: false }, radius: 40 };
  const projection: Mat4 = new Float32Array(16);
  const view: Mat4 = new Float32Array(16);
  const viewProjection: Mat4 = new Float32Array(16);
  const inverseViewProjection: Mat4 = new Float32Array(16);
  let phase: Phase = "compile";
  let batch: ProgramBatch<ProgramName> | null = null;
  let staticGpu: StaticGpu | null = null;
  let gpu: Gpu | null = null;
  let targets: Targets | null = null;
  let cellTable: CellTable | null = null;
  let mistTable: FloatTable | null = null;
  let bladeTable: BladeTable | null = null;
  let bladeState: FloatTable | null = null;
  let groundTable: GroundTable | null = null;
  let landShape: GroundTable["shape"] | null = null;
  const landView: Mat4 = new Float32Array(16);
  let strokeSlots = new Uint16Array(0);
  let someSlots = new Uint16Array(0);
  let strokeTiles = new Uint16Array(0);
  const tiles = new DirtyTiles();
  const moved = new MovedParts();
  const refresh = new Refresh();
  const spots = { sun: new Spot(), moon: new Spot() };
  let grassTiles: Uint8Array | null = null;
  const wholeSpan = new Uint16Array(4);
  let softAt = -Infinity;
  let skatedAt = NaN;
  let cellTablesOff = !gl.getExtension("EXT_color_buffer_float");
  let cellTablesProven = false;
  let searchBatch: ProgramBatch<"search"> | null = null;
  let searchProgram: Program | null = null;
  const maxTableSize = gl.getParameter(gl.MAX_TEXTURE_SIZE) as number;
  let bakeStrip = 0;
  let raf = 0;
  let ambientTimer = 0;
  let paused = false;
  const pacer = new FramePacer();
  let activeUntil = 0;
  let previousFrameBusy = false;
  let lost = false;
  let heroVisible = true;
  let windowFocused = !options.restWhenUnfocused || document.hasFocus();
  let firstFrameSent = false;
  let lastNow = 0;
  let frameLead = FRAME_LEAD_MS;
  let leastLead = 0;
  let sceneTime = 0;
  const skipReveal = reducedMotion || "__poster" in window;
  let paintRevealStart = -1;
  let paintReveal = skipReveal ? 1 : 0;
  let clock = new GpuClock(gl);
  const scaler = new Scaler();
  let inFlight: WebGLSync | null = null;
  let heldFrames = 0;
  let brushUploaded = false;
  let smearUploaded = false;
  let needsRender = true;
  const frameFor = snow ? winterFraming : framingFor;
  let framing: Framing = frameFor(1.6);
  const titleVeil = { left: 0, top: 0, right: 0, bottom: 0 };
  let titleMist = 0;
  const bar = document.querySelector<HTMLElement>("[data-bar]");
  const tones = new TextTones(hero, reducedMotion, (tone) => {
    hero.dataset.sky = tone;
    if (bar) bar.dataset.sky = tone;
  });
  let probe: ColorProbe | null = null;
  let tonesFromScene = false;
  let lastProbeAt = -Infinity;
  let probedCycle = -1;
  let sunSeen = true;
  let moonSeen = true;
  let stack = { clear: 0, horizon: 0 };
  let cssWidth = 1;
  let cssHeight = 1;
  let heroDocLeft = 0;
  let heroDocTop = 0;
  let scrollTop = window.scrollY;
  let scrollLeft = window.scrollX;
  let scrollStale = false;
  let scrollQuietAt = 0;
  let viewProj: Mat4 | null = null;
  let eye: [number, number, number] = [0, CAMERA_HEIGHT, 0];
  let grassTopCss = 0;
  let cursor = "";
  let pendingDrag: DragState | null = null;
  let activeDrag: DragState | null = null;
  let globalDragStyled = false;
  let savedRootCursor = "";
  let savedRootUserSelect = "";
  let lake: Lake | null = null;
  let bay: Lake | null = null;
  let landscape: PolarLandscape | undefined;
  let walker: Wanderer | undefined;
  let lakeTime = 0;
  const chase = options.hunt ?? new BayHunt();
  const floe = options.winter && !reducedMotion ? hero.querySelector<HTMLElement>("[data-floe]") : null;
  let floeX = NaN;
  let floeY = NaN;
  if (floe) floe.onclick = () => {
    chase.tip();
    floe.hidden = true;
    markActive();
  };
  const ice = new LakeIce();
  const bladesTrail = new Float32Array(24);
  let sealTarget: { x: number; y: number; radius: number } | null = null;
  let waterTap = -10;
  let snowTime = 0;
  let ripple = { x: 0, z: 0, start: -10 };
  let holiday: HolidayProp[] = [];
  let gifts: GiftButtons | undefined;
  const mobs = new Mobs(reducedMotion, options.winter, siteHero);
  if (snow) mobs.setSnowProbe((x, z) => snow.crosses(x, meadowHeight(x, z), z, snowTime));
  const charge = options.creeperCharge && !reducedMotion ? new CreeperCharge(hero, () => options.onCreeperBoom?.()) : null;
  let mobBatch: ProgramBatch<DeferredProgramName> | null = null;
  let mobGpu: MobGpu | null = null;
  let particleProgram: Program | null = null;
  let mobsOff = false;
  let mobFraming: Framing | null = null;
  let mobWidth = 0;
  let downloads: KeepOut[] = [];
  let framesSinceFirst = 0;
  let terrainRead: TerrainRead | null = null;
  let terrainReady = false;
  if (import.meta.env.DEV) {
    Object.assign(window, {
      __meadowMobs: mobs,
      __meadowFlakes: flakes,
      __meadowHunt: chase,
      __meadowIce: ice,
      __meadowScaler: scaler,
      __meadowDay: day,
      __meadowBodies: bodies,
      __meadowPointer: pointer,
      __meadowReplayReveal: () => {
        paintRevealStart = performance.now();
        paintReveal = 0;
        needsRender = true;
        wake();
      },
    });
  }

  const fail = (error: unknown) => {
    phase = "failed";
    gifts?.sync();
    if (floe) floe.hidden = true;
    canvas.dataset.meadow = "failed";
    console.warn(error);
  };

  const startSearch = () => {
    searchBatch = new ProgramBatch(gl, { search: [SHADERS.lightVs, SHADERS.finalFs] });
  };

  const searchStrokes = () => {
    if (searchProgram) return searchProgram;
    if (!searchBatch) startSearch();
    searchProgram = searchBatch!.finish().search;
    searchBatch = null;
    return searchProgram;
  };

  const startCompile = () => {
    try {
      batch = new ProgramBatch<ProgramName>(gl, {
        bakeHeight: [SHADERS.fullscreenVs, SHADERS.bakeHeightFs],
        bakeAux: [SHADERS.fullscreenVs, SHADERS.bakeAuxFs],
        land: [SHADERS.terrainVs, SHADERS.landFs],
        bed: [SHADERS.spanVs, SHADERS.bedFs],
        terrain: [SHADERS.spanVs, SHADERS.terrainFs],
        sky: [SHADERS.spanVs, SHADERS.skyFs],
        grass: [SHADERS.grassVs, SHADERS.grassFs],
        paint: [SHADERS.spanVs, SHADERS.paintFs],
        strokes: [SHADERS.strokeVs, SHADERS.strokeFs],
        bare: [SHADERS.spanVs, SHADERS.bareFs],
        light: [SHADERS.lightVs, SHADERS.lightFs],
        reveal: [SHADERS.lightVs, SHADERS.revealFs],
        ground: [SHADERS.fullscreenVs, SHADERS.groundFs],
        probe: [SHADERS.fullscreenVs, SHADERS.probeFs],
        cells: [SHADERS.fullscreenVs, SHADERS.cellFs],
        mist: [SHADERS.fullscreenVs, SHADERS.mistFs],
        blades: [SHADERS.fullscreenVs, SHADERS.bladeFs],
        bladeState: [SHADERS.fullscreenVs, SHADERS.bladeStateFs],
      });
      searchProgram = null;
      searchBatch = null;
      if (cellTablesOff) startSearch();
      staticGpu = buildStaticGpu();
      phase = "compile";
    } catch (error) {
      fail(error);
    }
  };

  const buildStaticGpu = (): StaticGpu => {
    const emptyVao = gl.createVertexArray()!;

    const bladeVertices: number[] = [];
    for (let segment = 0; segment < GRASS_SEGMENTS; segment++) bladeVertices.push(segment, -1, segment, 1);
    bladeVertices.push(GRASS_SEGMENTS, 0);
    const grassVao = gl.createVertexArray()!;
    gl.bindVertexArray(grassVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(bladeVertices), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

    const [columns, rows] = tier.gridSize;
    const uv = new Float32Array((columns + 1) * (rows + 1) * 2);
    for (let row = 0; row <= rows; row++) {
      const v = 1 - (1 - row / rows) ** 1.5;
      for (let col = 0; col <= columns; col++) {
        const index = (row * (columns + 1) + col) * 2;
        uv[index] = col / columns;
        uv[index + 1] = v;
      }
    }
    const terrainVao = gl.createVertexArray()!;
    gl.bindVertexArray(terrainVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, uv, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());

    const particleVao = gl.createVertexArray()!;
    gl.bindVertexArray(particleVao);
    const particleBuffer = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, particleBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, Math.max(particles.data.byteLength, flakes?.data.byteLength ?? 0), gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, PARTICLE_STRIDE, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, PARTICLE_STRIDE, 16);
    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 1, gl.FLOAT, false, PARTICLE_STRIDE, 32);
    const spanVao = gl.createVertexArray()!;
    gl.bindVertexArray(spanVao);
    const spanBuffer = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, spanBuffer);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribIPointer(0, 4, gl.UNSIGNED_SHORT, 0, 0);
    gl.vertexAttribDivisor(0, 1);
    const strokeVao = gl.createVertexArray()!;
    gl.bindVertexArray(strokeVao);
    const strokeBuffer = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, strokeBuffer);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribIPointer(0, 2, gl.UNSIGNED_SHORT, 0, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.bindVertexArray(null);

    const [bakeWidth, bakeHeight] = tier.bakeSize;
    const heightTex = createTexture(gl, bakeWidth, bakeHeight);
    const materialTex = createTexture(gl, bakeWidth, bakeHeight);
    const auxTex = createTexture(gl, bakeWidth, bakeHeight);
    const horizonTex = createTexture(gl, bakeWidth, bakeHeight);
    const bakeFramebuffer = createFramebuffer(gl, [heightTex, materialTex]);
    const auxFramebuffer = createFramebuffer(gl, [auxTex, horizonTex]);
    const brushTex = createTexture(gl, BRUSH_COLUMNS, BRUSH_ROWS, gl.RGBA16F, gl.RGBA, gl.FLOAT);
    const smearTex = wet ? createTexture(gl, SMEAR_COLUMNS, SMEAR_ROWS, gl.RG16F, gl.RG, gl.FLOAT) : null;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);

    return {
      emptyVao,
      grassVao,
      terrainVao,
      particleVao,
      particleBuffer,
      terrainIndexCount: 0,
      terrainInset: Infinity,
      heightTex,
      materialTex,
      auxTex,
      horizonTex,
      bakeFramebuffer,
      auxFramebuffer,
      brushTex,
      spanVao,
      spanBuffer,
      strokeVao,
      strokeBuffer,
      smearTex,
    };
  };

  const buildGpu = (programs: Record<ProgramName, Program>): Gpu => ({
    programs,
    ...(staticGpu ?? buildStaticGpu()),
  });

  const startMobs = () => {
    try {
      mobBatch = new ProgramBatch<DeferredProgramName>(gl, {
        mob: [SHADERS.mobVs, SHADERS.mobFs],
        particles: [SHADERS.particleVs, SHADERS.particleFs],
      });
    } catch (error) {
      mobsOff = true;
      console.warn(error);
    }
  };

  const startTerrainRead = (g: Gpu) => {
    const [width, height] = TERRAIN_READ_SIZE;
    const [bakeWidth, bakeHeight] = tier.bakeSize;
    const texture = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, width, height);
    const framebuffer = gl.createFramebuffer()!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, g.bakeFramebuffer);
    gl.readBuffer(gl.COLOR_ATTACHMENT0);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, framebuffer);
    gl.blitFramebuffer(0, 0, bakeWidth, bakeHeight, 0, 0, width, height, gl.COLOR_BUFFER_BIT, gl.NEAREST);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, framebuffer);
    const buffer = gl.createBuffer()!;
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, buffer);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, width * height * 4, gl.STREAM_READ);
    gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, 0);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    terrainRead = { texture, framebuffer, buffer, sync: gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0)! };
    gl.flush();
  };

  const pollTerrainRead = (read: TerrainRead) => {
    if (gl.getSyncParameter(read.sync, gl.SYNC_STATUS) !== gl.SIGNALED) return;
    const [width, height] = TERRAIN_READ_SIZE;
    const pixels = new Uint8Array(width * height * 4);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, read.buffer);
    gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, pixels);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    gl.deleteSync(read.sync);
    gl.deleteTexture(read.texture);
    gl.deleteFramebuffer(read.framebuffer);
    gl.deleteBuffer(read.buffer);
    terrainRead = null;
    terrainReady = true;
    mobs.setTerrain(pixels, width, height);
    needsRender = true;
  };

  const finishMobs = (pending: ProgramBatch<DeferredProgramName>) => {
    mobBatch = null;
    try {
      const deferred = pending.finish();
      const program = deferred.mob;
      particleProgram = deferred.particles;
      const vao = gl.createVertexArray()!;
      gl.bindVertexArray(vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, MOB_CUBE, gl.STATIC_DRAW);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 24, 0);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 24, 12);
      const buffer = gl.createBuffer()!;
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, mobs.data.byteLength, gl.DYNAMIC_DRAW);
      for (let slot = 0; slot < MOB_FLOATS / 4; slot++) {
        gl.enableVertexAttribArray(2 + slot);
        gl.vertexAttribPointer(2 + slot, 4, gl.FLOAT, false, MOB_FLOATS * 4, slot * 16);
        gl.vertexAttribDivisor(2 + slot, 1);
      }
      gl.bindVertexArray(null);
      mobGpu = { program, vao, buffer };
      needsRender = true;
    } catch (error) {
      mobsOff = true;
      console.warn(error);
    }
  };

  const bakeStep = (g: Gpu) => {
    const [width, height] = tier.bakeSize;
    const stripHeight = Math.ceil(height / BAKE_STRIPS);
    const strip = bakeStrip % BAKE_STRIPS;
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);
    gl.bindVertexArray(g.emptyVao);
    gl.viewport(0, 0, width, height);
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(0, strip * stripHeight, width, stripHeight);
    if (bakeStrip < BAKE_STRIPS) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, g.bakeFramebuffer);
      g.programs.bakeHeight.use().vec2("uBakeSize", width, height);
    } else {
      gl.bindFramebuffer(gl.FRAMEBUFFER, g.auxFramebuffer);
      bindTexture(gl, 0, g.heightTex);
      g.programs.bakeAux
        .use()
        .int("uHeightTex", 0)
        .vec4("uAzimuths", SHADOW_AZIMUTHS[0], SHADOW_AZIMUTHS[1], SHADOW_AZIMUTHS[2], SHADOW_AZIMUTHS[3]);
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.disable(gl.SCISSOR_TEST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    bakeStrip++;
    return bakeStrip >= BAKE_STRIPS * 2;
  };

  const releaseTable = (table: FloatTable | null) => {
    if (!table) return;
    for (const texture of table.textures) gl.deleteTexture(texture);
    gl.deleteFramebuffer(table.framebuffer);
  };

  const releaseTargets = () => {
    probe?.dispose();
    probe = null;
    releaseTable(mistTable);
    mistTable = null;
    if (!targets) return;
    gl.deleteTexture(targets.sceneColor);
    gl.deleteTexture(targets.sceneFlow);
    gl.deleteTexture(targets.paint);
    gl.deleteRenderbuffer(targets.depth);
    gl.deleteFramebuffer(targets.sceneFramebuffer);
    gl.deleteTexture(targets.land);
    gl.deleteTexture(targets.landFlow);
    gl.deleteRenderbuffer(targets.landDepth);
    gl.deleteFramebuffer(targets.landFramebuffer);
    gl.deleteTexture(targets.flakes);
    gl.deleteFramebuffer(targets.flakeFramebuffer);
    gl.deleteFramebuffer(targets.paintFramebuffer);
    targets = null;
  };

  const ensureSize = () => {
    const budgetDpr = Math.sqrt(tier.pixelBudget / Math.max(1, cssWidth * cssHeight));
    const dpr = Math.min(window.devicePixelRatio || 1, tier.dprCap, budgetDpr) * scaler.scale;
    const width = Math.max(1, Math.round(cssWidth * dpr));
    const height = Math.max(1, Math.round(cssHeight * dpr));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
      framing = frameFor(width / height, stack.clear, stack.horizon);
      particles.resize(cssWidth, cssHeight);
      refresh.forget();
      needsRender = true;
    }
    const paintWidth = Math.max(1, Math.round(width * PAINT_SCALE));
    const paintHeight = Math.max(1, Math.round(height * PAINT_SCALE));
    if (targets && targets.width === paintWidth && targets.height === paintHeight) return;
    releaseTargets();
    const sceneColor = createTexture(gl, paintWidth, paintHeight);
    const sceneFlow = createTexture(gl, paintWidth, paintHeight);
    const sceneFramebuffer = createFramebuffer(gl, [sceneColor, sceneFlow]);
    const depth = gl.createRenderbuffer()!;
    gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH24_STENCIL8, paintWidth, paintHeight);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_STENCIL_ATTACHMENT, gl.RENDERBUFFER, depth);
    const land = storageTexture(paintWidth, paintHeight, gl.RG32UI);
    const landFlow = storageTexture(paintWidth, paintHeight, gl.RGBA8);
    const landFramebuffer = createFramebuffer(gl, [land, landFlow]);
    const landDepth = gl.createRenderbuffer()!;
    gl.bindRenderbuffer(gl.RENDERBUFFER, landDepth);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, paintWidth, paintHeight);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, landDepth);
    const flakeTexture = flakes ? createTexture(gl, paintWidth, paintHeight) : null;
    const flakeFramebuffer = flakeTexture && createFramebuffer(gl, [flakeTexture]);
    if (flakeFramebuffer) gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_STENCIL_ATTACHMENT, gl.RENDERBUFFER, depth);
    const paint = createTexture(gl, paintWidth, paintHeight);
    const paintFramebuffer = createFramebuffer(gl, [paint]);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    targets = { width: paintWidth, height: paintHeight, sceneColor, sceneFlow, depth, sceneFramebuffer, land, landFlow, landDepth, landFramebuffer, flakes: flakeTexture, flakeFramebuffer, paint, paintFramebuffer };
    landShape = null;
    refresh.forget();
    mistTable = createFloatTable(paintWidth, paintHeight, [gl.R32F]);
    if (gpu) probe = new ColorProbe(gl, gpu.programs.probe, paintWidth, paintHeight);
    probedCycle = -1;
  };

  const releaseCellTable = () => {
    if (!cellTable) return;
    gl.deleteTexture(cellTable.shape);
    gl.deleteTexture(cellTable.stroke);
    gl.deleteFramebuffer(cellTable.framebuffer);
    gl.deleteTexture(cellTable.strokeColor);
    gl.deleteTexture(cellTable.strokeRelief);
    gl.deleteRenderbuffer(cellTable.depth);
    gl.deleteFramebuffer(cellTable.strokeFramebuffer);
    cellTable = null;
  };

  const storageTexture = (width: number, height: number, format: number) => {
    const texture = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, width, height);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    return texture;
  };

  const createFloatTable = (width: number, height: number, formats: number[]): FloatTable | null => {
    if (cellTablesOff || width > maxTableSize || height > maxTableSize) return null;
    const textures = formats.map((format) => storageTexture(width, height, format));
    const framebuffer = createFramebuffer(gl, textures);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return { textures, framebuffer, verified: false, drawn: false };
  };

  const framebufferComplete = (framebuffer: WebGLFramebuffer) => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
    const complete = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return complete;
  };

  const verifyTable = (table: FloatTable | null) => {
    if (!table || table.verified) return true;
    table.verified = framebufferComplete(table.framebuffer);
    return table.verified;
  };

  const ensureBladeTable = (columns: number, rows: number, area: BladeTable["area"]) => {
    const same =
      bladeTable &&
      bladeTable.columns === columns &&
      bladeTable.rows === rows &&
      bladeTable.area.every((value, i) => value === area[i]);
    if (same) return bladeTable!.drawn ? bladeTable : null;
    releaseTable(bladeTable);
    const table = createFloatTable(columns, rows, [gl.RGBA32F, gl.RGBA32F]);
    bladeTable = table && { ...table, columns, rows, area };
    releaseTable(bladeState);
    bladeState = createFloatTable(columns, rows, [gl.RGBA32F, gl.RGBA32F, gl.RGBA16F, gl.RGBA16F]);
    return null;
  };

  const ensureGroundTable = () => {
    const shape: GroundTable["shape"] = [framing.hillScale, lake, bay];
    if (groundTable?.shape.every((part, i) => part === shape[i])) return;
    if (groundTable) {
      groundTable.shape = shape;
      groundTable.drawn = false;
      return;
    }
    const [columns, rows] = tier.gridSize;
    const table = createFloatTable(columns + 1, rows + 1, [gl.R32F]);
    groundTable = table && { ...table, shape };
  };

  const drawTables = (g: Gpu, t: Targets, area: BladeTable["area"]) => {
    if (groundTable?.verified && !groundTable.drawn) {
      const [columns, rows] = tier.gridSize;
      gl.bindFramebuffer(gl.FRAMEBUFFER, groundTable.framebuffer);
      gl.viewport(0, 0, columns + 1, rows + 1);
      bindTexture(gl, 0, g.heightTex);
      applyLake(g.programs.ground.use())
        .int("uWinter", snow ? 1 : 0)
        .int("uHeightTex", 0)
        .float("uHillScale", framing.hillScale)
        .vec2("uGroundGrid", columns, rows);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      groundTable.drawn = true;
    }
    if (mistTable?.verified && !mistTable.drawn) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, mistTable.framebuffer);
      gl.viewport(0, 0, t.width, t.height);
      g.programs.mist.use().vec2("uTargetSize", t.width, t.height);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      mistTable.drawn = true;
    }
    if (bladeTable?.verified && !bladeTable.drawn) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, bladeTable.framebuffer);
      gl.viewport(0, 0, bladeTable.columns, bladeTable.rows);
      g.programs.blades
        .use()
        .vec2("uGrid", bladeTable.columns, bladeTable.rows)
        .vec4("uGrassArea", area[0], area[1], area[2], area[3]);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      bladeTable.drawn = true;
    }
  };

  const cellTablePending = () => !!cellTable && !cellTable.verified;

  const dropFence = () => {
    if (inFlight) gl.deleteSync(inFlight);
    inFlight = null;
  };

  const ensureCellTable = (dpr: number) => {
    if (cellTablesOff) return null;
    const { width, height } = canvas;
    const trusted = cellTablesProven && Math.max(width, height) <= maxTableSize;
    if (cellTable && cellTable.canvasWidth === width && cellTable.canvasHeight === height && cellTable.dpr === dpr) {
      return cellTable.verified || trusted ? cellTable : null;
    }
    releaseCellTable();
    dropFence();
    const cellSize = STROKE_CELL_PX * dpr;
    const columns = Math.ceil(width / cellSize) + CELL_MARGIN * 2 + 1;
    const rows = Math.ceil(height / cellSize) + CELL_MARGIN * 2 + 1;
    const shape = storageTexture(columns, rows, gl.RGBA32F);
    const stroke = storageTexture(columns, rows, gl.RGBA32F);
    const framebuffer = createFramebuffer(gl, [shape, stroke]);
    const strokeColor = storageTexture(width, height, gl.RGB10_A2);
    const strokeRelief = storageTexture(width, height, gl.R32F);
    const strokeFramebuffer = createFramebuffer(gl, [strokeColor, strokeRelief]);
    const depth = gl.createRenderbuffer()!;
    gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH24_STENCIL8, width, height);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_STENCIL_ATTACHMENT, gl.RENDERBUFFER, depth);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    strokeSlots = strokeOrder(columns, rows, -CELL_MARGIN);
    someSlots = new Uint16Array(strokeSlots.length);
    strokeTiles = new Uint16Array(0);
    refresh.forget();
    cellTable = { canvasWidth: width, canvasHeight: height, dpr, columns, rows, shape, stroke, framebuffer, strokeColor, strokeRelief, depth, strokeFramebuffer, verified: false };
    return trusted ? cellTable : null;
  };

  const verifyTables = () => {
    verifyCellTable();
    const mistReady = verifyTable(mistTable);
    const fieldReady = [bladeTable, bladeState, groundTable].every((table) => verifyTable(table));
    if (mistReady && fieldReady) return;
    releaseTable(mistTable);
    releaseTable(bladeTable);
    releaseTable(bladeState);
    releaseTable(groundTable);
    mistTable = null;
    bladeTable = null;
    bladeState = null;
    groundTable = null;
    cellTablesOff = true;
    releaseCellTable();
  };

  const verifyCellTable = () => {
    if (!cellTable || cellTable.verified) return;
    const { framebuffer, strokeFramebuffer } = cellTable;
    if ([framebuffer, strokeFramebuffer].every((target) => framebufferComplete(target))) {
      cellTable.verified = true;
      cellTablesProven = true;
      needsRender = true;
      return;
    }
    releaseCellTable();
    cellTablesOff = true;
  };

  const grassArea = (aspect: number) => {
    const tanHalfH = Math.tan(framing.verticalFov / 2) * aspect;
    return { near: GRASS_NEAR, far: GRASS_FAR, rootWidth: GRASS_ROOT_WIDTH, slope: tanHalfH * 1.08 + 0.1 };
  };

  const project = (x: number, y: number, z: number) => {
    if (!viewProj) return null;
    const w = viewProj[3] * x + viewProj[7] * y + viewProj[11] * z + viewProj[15];
    if (w <= 0) return null;
    const ndcX = (viewProj[0] * x + viewProj[4] * y + viewProj[8] * z + viewProj[12]) / w;
    const ndcY = (viewProj[1] * x + viewProj[5] * y + viewProj[9] * z + viewProj[13]) / w;
    return { x: (ndcX * 0.5 + 0.5) * cssWidth, y: (0.5 - ndcY * 0.5) * cssHeight, ndcX, ndcY };
  };

  const projectDirection = (dir: [number, number, number]) => project(eye[0] + dir[0] * 1e4, eye[1] + dir[1] * 1e4, eye[2] + dir[2] * 1e4);

  const bodyPoint = (cycle: number, body: Body) => {
    const { p, moon } = dayAt(cycle);
    if (body === "sun") {
      const sun = sunPath(p, framing.sunPeak, framing.sunCeiling, framing.sunSweep);
      return projectDirection(directionFrom(sun.azimuth, sun.elevation));
    }
    const path = moonPath(moon, framing);
    return projectDirection(directionFrom(path.azimuth, path.elevation));
  };

  const unwrapForBody = (cycle: number, body: Body) => {
    const [from, to] = body === "sun" ? SUN_RANGE : MOON_RANGE;
    const wrapped = wrapCycle(cycle);
    let best = Math.min(to, Math.max(from, wrapped));
    let bestDist = Math.abs(best - wrapped);
    for (const offset of [-1, 0, 1]) {
      const candidate = wrapped + offset;
      if (candidate >= from && candidate <= to) return candidate;
      const clamped = Math.min(to, Math.max(from, candidate));
      const dist = Math.abs(clamped - candidate);
      if (dist < bestDist) {
        bestDist = dist;
        best = clamped;
      }
    }
    return best;
  };

  const cycleForX = (targetX: number, body: Body, fallback: number) => {
    const [from, to] = body === "sun" ? SUN_RANGE : MOON_RANGE;
    const startPoint = bodyPoint(from, body);
    const endPoint = bodyPoint(to, body);
    if (!startPoint || !endPoint) return fallback;
    const decreasing = startPoint.x >= endPoint.x;
    if (decreasing ? targetX >= startPoint.x : targetX <= startPoint.x) return from;
    if (decreasing ? targetX <= endPoint.x : targetX >= endPoint.x) return to;
    let low = from;
    let high = to;
    for (let i = 0; i < DRAG_SEARCH_STEPS; i++) {
      const mid = (low + high) / 2;
      const point = bodyPoint(mid, body);
      if (!point) return fallback;
      if (decreasing ? point.x > targetX : point.x < targetX) low = mid;
      else high = mid;
    }
    return (low + high) / 2;
  };

  const hitBody = (x: number, y: number): Body | null => {
    let hit: Body | null = null;
    let nearest = Math.max(BODY_HIT_PX, bodies.radius * 1.7);
    for (const name of ["sun", "moon"] as const) {
      const body = bodies[name];
      if (!body.up) continue;
      const distance = Math.hypot(x - body.x, y - body.y);
      if (distance < nearest) {
        nearest = distance;
        hit = name;
      }
    }
    return hit;
  };

  const setCursor = (next: string) => {
    if (next === cursor) return;
    cursor = next;
    if (next) hero.dataset.cursor = next;
    else delete hero.dataset.cursor;
  };

  const applyGlobalDragStyles = () => {
    if (globalDragStyled) return;
    const root = document.documentElement;
    savedRootCursor = root.style.cursor;
    savedRootUserSelect = root.style.userSelect;
    root.style.cursor = "grabbing";
    root.style.userSelect = "none";
    globalDragStyled = true;
  };

  const clearGlobalDragStyles = () => {
    if (!globalDragStyled) return;
    const root = document.documentElement;
    root.style.cursor = savedRootCursor;
    root.style.userSelect = savedRootUserSelect;
    globalDragStyled = false;
  };

  const releaseCapture = (pointerId: number) => {
    try {
      if (hero.hasPointerCapture(pointerId)) hero.releasePointerCapture(pointerId);
    } catch {}
  };

  const requestProbeNow = () => {
    lastProbeAt = -Infinity;
    probedCycle = -1;
    needsRender = true;
  };

  const resumeCycle = () => {
    const next: DayMode = reducedMotion ? "rest" : "cycle";
    if (day.mode !== next) {
      day.mode = next;
      requestProbeNow();
    }
    day.ramp = 0;
  };

  const dragSlopeY = (cycle: number, body: Body) => {
    const [from, to] = body === "sun" ? SUN_RANGE : MOON_RANGE;
    const a = bodyPoint(Math.max(from, cycle - DRAG_TANGENT_EPS), body);
    const b = bodyPoint(Math.min(to, cycle + DRAG_TANGENT_EPS), body);
    if (!a || !b) return 0;
    const dx = a.x - b.x;
    const dy = a.y - b.y;
    const length = Math.hypot(dx, dy);
    if (length < 1e-3) return 0;
    return (dx >= 0 ? dy : -dy) / length;
  };

  const phaseForCycle = (cycle: number) => {
    const c = wrapCycle(cycle);
    if (c >= SUN_RANGE[1]) return DAY_PHASE_SHARE + ((c - SUN_RANGE[1]) / (1 - SUN_RANGE[1])) * (1 - DAY_PHASE_SHARE);
    const startPoint = bodyPoint(SUN_RANGE[0], "sun");
    const endPoint = bodyPoint(SUN_RANGE[1], "sun");
    const current = bodyPoint(c, "sun");
    if (!startPoint || !endPoint || !current) return (c / SUN_RANGE[1]) * DAY_PHASE_SHARE;
    const span = startPoint.x - endPoint.x;
    if (Math.abs(span) < 1e-3) return (c / SUN_RANGE[1]) * DAY_PHASE_SHARE;
    const t = Math.min(1, Math.max(0, (startPoint.x - current.x) / span));
    return t * DAY_PHASE_SHARE;
  };

  const cycleForPhase = (phase: number, fallback: number) => {
    const u = wrapCycle(phase);
    if (u >= DAY_PHASE_SHARE) return wrapCycle(mix(SUN_RANGE[1], 1, (u - DAY_PHASE_SHARE) / (1 - DAY_PHASE_SHARE)));
    const startPoint = bodyPoint(SUN_RANGE[0], "sun");
    const endPoint = bodyPoint(SUN_RANGE[1], "sun");
    if (!startPoint || !endPoint) return fallback;
    const targetX = mix(startPoint.x, endPoint.x, u / DAY_PHASE_SHARE);
    return wrapCycle(cycleForX(targetX, "sun", fallback));
  };

  const stepDrag = (drag: DragState, x: number, y: number) => {
    const dx = x - drag.lastX;
    const dy = y - drag.lastY;
    drag.lastX = x;
    drag.lastY = y;
    const startPoint = bodyPoint(SUN_RANGE[0], "sun");
    const endPoint = bodyPoint(SUN_RANGE[1], "sun");
    if (!startPoint || !endPoint) return drag.cycle;
    const sunSpan = Math.abs(startPoint.x - endPoint.x);
    const dayDragPx = Math.max(1, Math.min(sunSpan, DRAG_SUN_SPAN_PX));
    const loopDragPx = dayDragPx / DAY_PHASE_SHARE;
    const current = wrapCycle(drag.cycle);
    const activeBody: Body = current >= SUN_RANGE[1] ? "moon" : "sun";
    const ty = dragSlopeY(unwrapForBody(current, activeBody), activeBody);
    const stepX = dx + dy * ty * DRAG_VERTICAL_WEIGHT;
    const direction = startPoint.x >= endPoint.x ? -1 : 1;
    drag.phase = wrapCycle(drag.phase + (stepX * direction) / loopDragPx);
    drag.cycle = cycleForPhase(drag.phase, current);
    return drag.cycle;
  };

  const beginPendingDrag = (body: Body, pointerId: number, touch: boolean, x: number, y: number) => {
    const current = wrapCycle(day.c);
    pendingDrag = {
      body,
      pointerId,
      touch,
      lastX: x,
      lastY: y,
      phase: phaseForCycle(current),
      cycle: current,
    };
    if (!touch) {
      try {
        hero.setPointerCapture(pointerId);
      } catch {}
    }
  };

  const commitDrag = (x: number, y: number) => {
    if (!pendingDrag) return;
    activeDrag = pendingDrag;
    pendingDrag = null;
    probeEpoch += 1;
    pointer.drag = activeDrag.body;
    day.mode = "drag";
    const next = stepDrag(activeDrag, x, y);
    day.target = wrapCycle(next);
    day.c = day.target;
    needsRender = true;
    if (!activeDrag.touch) {
      applyGlobalDragStyles();
      setCursor("grabbing");
    }
    markActive();
  };

  const moveActiveDrag = (x: number, y: number) => {
    if (!activeDrag) return;
    const next = stepDrag(activeDrag, x, y);
    day.target = wrapCycle(next);
    needsRender = true;
    markActive();
  };

  const finishDrag = (x: number, y: number, allowTap: boolean, blockedTarget: boolean) => {
    if (activeDrag) {
      if (!activeDrag.touch) releaseCapture(activeDrag.pointerId);
      activeDrag = null;
      pointer.drag = null;
      clearGlobalDragStyles();
      resumeCycle();
      setCursor(!pointer.touch && inHero(x, y) && !blockedTarget && hitBody(x, y) ? "grab" : "");
      markActive();
      return true;
    }
    if (pendingDrag) {
      if (!pendingDrag.touch) releaseCapture(pendingDrag.pointerId);
      pendingDrag = null;
      clearGlobalDragStyles();
      if (allowTap) advanceToNextStop();
      setCursor(!pointer.touch && inHero(x, y) && !blockedTarget && hitBody(x, y) ? "grab" : "");
      markActive();
      return true;
    }
    return false;
  };

  const advanceToNextStop = () => {
    let delta = 1;
    for (const stop of CYCLE_STOPS) {
      const ahead = wrapCycle(stop - day.c);
      if (ahead > 0.01 && ahead < delta) delta = ahead;
    }
    if (reducedMotion) {
      day.c = day.target = wrapCycle(day.c + delta);
      day.mode = "rest";
      requestProbeNow();
      return;
    }
    day.mode = "settle";
    day.from = day.c;
    day.to = day.c + delta;
    day.start = performance.now();
  };

  const travelTo = (cycle: number) => {
    const delta = wrapCycle(cycle - day.c);
    if (reducedMotion) {
      day.c = day.target = wrapCycle(cycle);
      day.mode = "rest";
      requestProbeNow();
    } else if (delta > 1e-4) {
      day.mode = "settle";
      day.from = day.c;
      day.to = day.c + delta;
      day.start = performance.now();
    }
    wake();
  };

  const updateDay = (now: number, dt: number) => {
    if (day.mode === "sunrise") {
      const elapsed = siteHero ? sceneTime * 1000 : sunriseElapsed(now);
      day.c = day.target = mix(openFrom, openTo, sunriseProgress(elapsed, timing));
      if (elapsed > timing.sunriseHoldMs + timing.sunriseMs) resumeCycle();
      return;
    }
    if (day.mode === "settle") {
      const t = (now - day.start) / DAY_MOVE_MS;
      day.c = day.target = wrapCycle(mix(day.from, day.to, easeInOutSine(t)));
      if (t >= 1) resumeCycle();
      return;
    }
    if (day.mode === "cycle") {
      day.ramp = Math.min(1, day.ramp + dt / CYCLE_RAMP_SECONDS);
      const advance = (easeInOutSine(day.ramp) * dt * timing.cycleRate) / CYCLE_SECONDS;
      day.target = wrapCycle(day.target + advance);
      day.c = wrapCycle(day.c + advance);
      return;
    }
    if (day.mode === "drag") {
      day.c = day.target;
      return;
    }
    const lag = cycleDelta(day.c, day.target);
    day.c = Math.abs(lag) < 1e-5 ? day.target : wrapCycle(day.c + lag * (1 - Math.exp(-dt * DRAG_FOLLOW)));
  };

  const isBusy = (now: number) => {
    if (charge?.busy || (windowFocused && (mobs.familyMoving || ice.opening > 0))) return true;
    if (needsRender || cellTablePending() || paintReveal < 1 || (!mobGpu && !mobsOff) || terrainRead || (!siteHero && day.mode === "sunrise") || day.mode === "drag" || day.mode === "settle") return true;
    if (Math.abs(cycleDelta(day.c, day.target)) > 1e-4) return true;
    if (Math.abs(tones.mist - titleMist) > 0.002) return true;
    if (mobGpu && (mobs.searching || holiday.some((prop) => prop.moving))) return true;
    if (reducedMotion) return !!probe && (probe.pending || probedCycle !== day.c);
    return now < activeUntil || !look.settled || !brush.settled || (wet && !wet.settled) || particles.busy;
  };

  const fireflyShade = (x: number, y: number) => tones.shadeAt(x, y, FIREFLY_TEXT_REACH);

  let probedSunX = -999;
  let probedSunY = -999;
  let probedMoonX = -999;
  let probedMoonY = -999;
  let probedRadius = 0;
  let probeEpoch = 0;
  let capturedEpoch = 0;

  const captureProbe = (now: number, t: Targets) => {
    if (!probe || probe.pending || day.mode === "drag" || now < scrollQuietAt) return;
    const moving = day.mode === "settle" || day.mode === "sunrise";
    if (reducedMotion ? probedCycle === day.c : now - lastProbeAt < (moving ? MOVING_PROBE_INTERVAL_MS : PROBE_INTERVAL_MS)) return;
    probe.capture(t.paint);
    lastProbeAt = now;
    probedCycle = day.c;
    probedSunX = bodies.sun.x;
    probedSunY = bodies.sun.y;
    probedMoonX = bodies.moon.x;
    probedMoonY = bodies.moon.y;
    probedRadius = bodies.radius;
    capturedEpoch = probeEpoch;
  };

  const readProbe = () => {
    if (!probe?.poll()) return;
    if (capturedEpoch !== probeEpoch) return;
    tones.decide(probe.pixels, probe.width, probe.height, cssWidth, cssHeight);
    tonesFromScene = true;
    const prevSun = sunSeen;
    const prevMoon = moonSeen;
    const sun = probe.colorAt(probedSunX, probedSunY, probedRadius * 0.45, cssWidth, cssHeight, true);
    const moon = probe.colorAt(probedMoonX, probedMoonY, probedRadius * 0.8, cssWidth, cssHeight);
    sunSeen = !!sun && sun[0] >= SUN_MIN_RED && sun[2] <= sun[0] * SUN_MAX_BLUE_SHARE;
    moonSeen = !!moon && moon[0] + moon[1] + moon[2] >= MOON_MIN_SUM;
    if (sunSeen !== prevSun || moonSeen !== prevMoon) needsRender = true;
  };

  function readScroll() {
    if (!scrollStale) return;
    scrollStale = false;
    scrollTop = window.scrollY;
    scrollLeft = window.scrollX;
  }

  const applyLake = (program: Program) => {
    if (!snow) return program;
    program.vec4("uLake", lake?.x ?? 0, lake?.z ?? 0, lake?.rx ?? 0, lake?.rz ?? 0).vec3("uLakePlane", [lake?.y ?? 0, lake?.skew ?? 0, lake?.incline ?? 0]);
    program.vec4("uBay", bay?.x ?? 0, bay?.z ?? 0, bay?.rx ?? 0, bay?.rz ?? 0).vec2("uBayPlane", bay?.y ?? 0, bay?.skew ?? 0);
    return program;
  };

  const applyContacts = (program: Program) =>
    program
      .vec4s("uMobs", mobs.contacts, mobs.contactCount)
      .int("uMobCount", mobGpu ? mobs.contactCount : 0)
      .vec2("uMobShadow", mobs.shadow[0], mobs.shadow[1]);

  const applySurface = (program: Program, width: number, height: number, dpr: number) =>
    program
      .int("uWinter", snow ? 1 : 0)
      .int("uPaint", 0)
      .int("uFlow", 1)
      .vec2("uResolution", width, height)
      .float("uDpr", dpr);

  const applyMist = (program: Program) => {
    const ready = !!mistTable?.drawn;
    if (ready) bindTexture(gl, MIST_UNIT, mistTable!.textures[0]);
    return program.int("uMistTable", ready ? 1 : 0).int("uMistTex", MIST_UNIT);
  };

  const applyShared = (program: Program, light: Daylight, skySpan: number) => {
    const feather = 64;
    return program
      .vec2("uVeilFeather", feather / cssWidth, feather / cssHeight)
      .vec4("uTitleVeil", titleVeil.left / cssWidth, 1 - titleVeil.bottom / cssHeight, titleVeil.right / cssWidth, 1 - titleVeil.top / cssHeight)
      .float("uTitleMist", titleMist)
      .vec2("uTargetSize", targets?.width ?? 1, targets?.height ?? 1)
      .vec3("uSunDir", light.sunDir)
      .vec3("uKeyDir", light.keyDir)
      .vec3("uKeyColor", light.keyColor)
      .float("uKeyElev", light.keyElevation)
      .vec4("uShadowMix", ...light.shadowMix)
      .vec3("uMoonDir", light.moonDir)
      .vec3("uCamPos", eye)
      .vec3("uSkyHorizon", light.skyHorizon)
      .vec3("uSkyLow", light.skyLow)
      .vec3("uSkyMid", light.skyMid)
      .vec3("uSkyTop", light.skyTop)
      .vec3("uGlow", light.glow)
      .float("uSkySpan", skySpan)
      .float("uAmbient", light.ambient)
      .float("uHaze", light.haze)
      .float("uMist", light.mist)
      .float("uNight", light.night)
      .int("uInk", inkLook() ? 1 : 0)
      .float("uTime", sceneTime * timing.windRate);
  };

  const drawSpans = (g: Gpu, program: Program, some: Spans | false) => {
    program.vec2("uSpanTile", TILE / cssWidth, TILE / cssHeight);
    gl.bindVertexArray(g.spanVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, g.spanBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, some ? some.data.subarray(0, some.count * 4) : wholeSpan, gl.DYNAMIC_DRAW);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, some ? some.count : 1);
    gl.bindVertexArray(g.emptyVao);
  };

  const drawLand = (g: Gpu, t: Targets, viewProj: Mat4, inverseViewProj: Mat4) => {
    const table = groundTable?.drawn ? groundTable : null;
    const shape = table?.shape ?? null;
    if (shape && landShape === shape && sameView(viewProj, landView)) return;
    landShape = shape;
    landView.set(viewProj);
    grassTiles = null;
    gl.bindFramebuffer(gl.FRAMEBUFFER, t.landFramebuffer);
    gl.viewport(0, 0, t.width, t.height);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LESS);
    gl.depthMask(true);
    gl.clearBufferuiv(gl.COLOR, 0, NO_LAND);
    gl.clearBufferfv(gl.DEPTH, 0, FAR_DEPTH);
    bindTexture(gl, 0, g.heightTex);
    bindTexture(gl, 1, g.materialTex);
    if (table) bindTexture(gl, GROUND_UNIT, table.textures[0]);
    applyLake(g.programs.land.use())
      .int("uWinter", snow ? 1 : 0)
      .int("uHeightTex", 0)
      .int("uMaterialTex", 1)
      .int("uGroundTable", table ? 1 : 0)
      .int("uGround", GROUND_UNIT)
      .float("uHillScale", framing.hillScale)
      .vec2("uTargetSize", t.width, t.height)
      .vec3("uCamPos", eye)
      .mat4("uViewProj", viewProj)
      .mat4("uInvViewProj", inverseViewProj);
    gl.bindVertexArray(g.terrainVao);
    const [gridWidth, gridHeight] = tier.gridSize;
    const inset = tier.phone ? terrainInset(gridWidth, inverseViewProj, eye) : 0;
    if (inset < g.terrainInset || (framing !== g.terrainFraming && inset !== g.terrainInset)) {
      const indices = terrainIndices(gridWidth, gridHeight, inset);
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
      g.terrainIndexCount = indices.length;
      g.terrainInset = inset;
    }
    g.terrainFraming = framing;
    gl.drawElements(gl.TRIANGLE_STRIP, g.terrainIndexCount, gl.UNSIGNED_INT, 0);

    gl.invalidateFramebuffer(gl.FRAMEBUFFER, [gl.DEPTH_ATTACHMENT]);
    gl.disable(gl.DEPTH_TEST);
    gl.bindVertexArray(g.emptyVao);
  };

  const placeStrokes = (cells: CellTable) => {
    const height = cells.canvasHeight / cells.dpr;
    strokeTiles = new Uint16Array(strokeSlots.length / 2);
    for (let i = 0; i < strokeTiles.length; i++) {
      const x = (strokeSlots[i * 2] - CELL_MARGIN + 0.5) * STROKE_CELL_PX;
      const y = height - (strokeSlots[i * 2 + 1] - CELL_MARGIN + 0.5) * STROKE_CELL_PX;
      strokeTiles[i] = tiles.tileAt(x, y);
    }
  };

  const markTrail = (rink: Lake) => {
    for (let i = 0; i < bladesTrail.length; i += 2) {
      const dz = bladesTrail[i + 1] * rink.rz;
      const x = rink.x + bladesTrail[i] * rink.rx + dz * (rink.skew ?? 0);
      const reach = TRAIL_REACH * rink.rx;
      markBox([-reach, reach].flatMap((side) => [-reach, reach].map((away) => project(x + side, rink.y + (rink.incline ?? 0) * Math.max(0, dz - 0.5 * rink.rz), Math.max(0.3, rink.z + dz + away)))));
    }
  };

  const markBasin = (basin: Lake, reach: number, far = reach) => {
    const left = basin.x - basin.rx * reach - basin.rz * Math.abs(basin.skew ?? 0);
    const right = basin.x + basin.rx * reach + basin.rz * Math.abs(basin.skew ?? 0);
    const depth = basin.rz * far;
    markBox([[left, basin.z - basin.rz * reach], [right, basin.z - basin.rz * reach], [left, basin.z + depth], [right, basin.z + depth]].map(([x, z]) => project(x, basin.y, Math.max(0.3, z))));
  };

  const markBox = (points: ReturnType<typeof project>[]) => {
    const seen = points.filter((point) => point !== null);
    if (!seen.length) return;
    tiles.mark(Math.min(...seen.map(({ x }) => x)), Math.min(...seen.map(({ y }) => y)), Math.max(...seen.map(({ x }) => x)), Math.max(...seen.map(({ y }) => y)));
  };

  const markGrass = () => {
    const edge = project(0, mobs.ground(0, GRASS_FAR), GRASS_FAR);
    tiles.mark(0, (edge?.y ?? 0) - GRASS_EDGE_PX, cssWidth, cssHeight);
  };

  const planRepaint = (busy: boolean, now: number, light: Daylight, mobParts: number, hunt: ReturnType<BayHunt["advance"]> | null, tanHalfV: number) => {
    const ground = (x: number, z: number) => mobs.ground(x, z);
    const focal = cssHeight / 2 / tanHalfV;
    const changed = tiles.resize(cssWidth, cssHeight);
    wholeSpan[2] = tiles.columns;
    wholeSpan[3] = tiles.rows;
    if (changed) {
      grassTiles = null;
      strokeTiles = new Uint16Array(0);
    }
    const tracks = snow?.strength(now) ?? 0;
    const still = !!viewProj && !!landShape && landShape === groundTable?.shape && sameView(viewProj, landView);
    const calm = !busy && still && !changed && paintReveal >= 1 && !charge && !!cellTable?.verified && !cellTablesOff && !(wet && !wet.settled) && (day.mode === "cycle" || day.mode === "rest");
    if (!calm || refresh.due(light, now, tracks > 0 ? TRACK_REFRESH_MS : Infinity)) {
      refresh.done(light, now);
      moved.keep(mobs.data, mobParts, mobs.contacts, mobs.contactCount, mobs.shadow);
      spots.sun.keep(bodies.sun);
      spots.moon.keep(bodies.moon);
      softAt = now;
      skatedAt = ice.skateTime;
      return false;
    }
    if (!grassTiles) {
      tiles.begin();
      markGrass();
      grassTiles = tiles.copy();
    }
    tiles.begin();
    moved.mark(tiles, mobs.data, mobParts, mobs.contacts, mobs.contactCount, mobs.shadow, viewProj!, focal, project, ground);
    spots.sun.mark(tiles, bodies.sun, bodies.radius * 1.15 + 2);
    spots.moon.mark(tiles, bodies.moon, bodies.radius);
    const soft = now - softAt >= SOFT_MS - 8;
    if (bay && (soft || (hunt && (hunt.swimming > 0 || hunt.surfacing > 0)))) markBasin(bay, 1.3);
    if (lake && (ice.stress > 0 || lakeTime - ripple.start < RIPPLE_SECONDS)) markBasin(lake, 1.15, 1.15 * farBankDepth);
    else if (lake && ice.skateTime !== skatedAt) {
      markTrail(lake);
      skateTrail(ice.skateTime, lake, bladesTrail, ice.jump);
      markTrail(lake);
    }
    if (soft || !snow) tiles.markTiles(grassTiles);
    if (soft) softAt = now;
    skatedAt = ice.skateTime;
    tiles.finish();
    return true;
  };

  const drawParticles = (g: Gpu, data: Float32Array, count: number) => {
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.bindVertexArray(g.particleVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, g.particleBuffer);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, data, 0, (count * PARTICLE_STRIDE) / 4);
    gl.drawArrays(gl.POINTS, 0, count);
    gl.disable(gl.BLEND);
  };

  const render = (now: number, dt: number, busy: boolean) => {
    if (!gpu || !targets) return;
    const g = gpu;
    const t = targets;
    const { programs } = g;
    const { width, height } = canvas;
    const aspect = width / height;
    const dpr = width / cssWidth;
    if (paintReveal < 1 && hero.dataset.meadow === "ready") {
      if (paintRevealStart < 0) paintRevealStart = now;
      paintReveal = Math.min(1, Math.max(0, (now - paintRevealStart) / timing.revealMs));
    }
    const revealAt = paintReveal;
    updateDay(now, dt);
    readScroll();
    const scroll = reducedMotion || options.contained ? 0 : Math.min(1, Math.max(0, scrollTop / cssHeight));

    if (!pointer.drag && !pendingDrag) {
      const hovering = !reducedMotion && pointer.active && !pointer.touch;
      const reach = siteHero ? 0.56 : 1;
      const targetX = reach * Math.max(-1, Math.min(1, hovering ? (pointer.x / cssWidth) * 2 - 1 : 0));
      const targetY = reach * Math.max(-1, Math.min(1, hovering ? 1 - (pointer.y / cssHeight) * 2 : 0));
      const follow = 1 - Math.exp(-dt * (hovering || !siteHero ? 4 : 2.8));
      look.aimX += (targetX - look.aimX) * (siteHero ? follow : 1);
      look.aimY += (targetY - look.aimY) * (siteHero ? follow : 1);
      look.x += (look.aimX - look.x) * follow;
      look.y += (look.aimY - look.y) * follow;
      look.settled = Math.abs(targetX - look.x) + Math.abs(targetY - look.y) < 0.03;
      if (Math.abs(targetX - look.x) + Math.abs(targetY - look.y) + Math.abs(targetX - look.aimX) + Math.abs(targetY - look.aimY) < LOOK_REST) {
        look.x = look.aimX = targetX;
        look.y = look.aimY = targetY;
      }
    }

    eye = [look.x * (snow ? Math.min(0.165, aspect * 0.11) : 0.22), CAMERA_HEIGHT + look.y * 0.05 + scroll * 0.85, -scroll * 0.6];
    let yaw = framing.yaw - look.x * degrees(0.75);
    let pitch = framing.pitch + look.y * degrees(0.45) - scroll * degrees(4);
    if (charge) {
      const shake = charge.shakeAt(now);
      eye[0] += shake.x;
      eye[1] += shake.y;
      yaw += shake.yaw;
      pitch += shake.pitch;
    }
    perspective(framing.verticalFov, aspect, 0.2, 40000, projection);
    viewProj = multiply(projection, lookFrom(eye, yaw, pitch, view), viewProjection);
    const inverseViewProj = invert(viewProj, inverseViewProjection);
    const tanHalfV = Math.tan(framing.verticalFov / 2);
    const area = grassArea(aspect);
    const { p, moon } = dayAt(day.c);
    const light = daylightAt(p, framing, moon, options.winter, inkLook());
    const skySpan = Math.max(0.15, Math.sin(pitch + framing.verticalFov / 2));
    const pixelAngle = (2 * tanHalfV) / t.height;

    const sunPoint = projectDirection(light.sunDir);
    const moonPoint = projectDirection(light.moonDir);
    bodies.radius = ((framing.sunRadius / tanHalfV) * cssHeight) / 2;
    bodies.sun.x = sunPoint ? sunPoint.x : -999;
    bodies.sun.y = sunPoint ? sunPoint.y : -999;
    bodies.sun.up = !!sunPoint && sunSeen && light.sunElevation > BODY_UP && light.night < 0.6;
    bodies.moon.x = moonPoint ? moonPoint.x : -999;
    bodies.moon.y = moonPoint ? moonPoint.y : -999;
    bodies.moon.up = !!moonPoint && moonSeen && light.moonElevation > BODY_UP && light.night > 0.3;
    let mobParts = 0;
    if ((mobGpu || snow) && (framing !== mobFraming || cssWidth !== mobWidth)) {
      mobs.layout(framing, aspect, cssWidth, cssHeight);
      if (snow) {
        lake = placeLake(mobs, cssWidth, cssHeight, holiday.length > 0, downloads);
        bay = placeBay(mobs, cssWidth, cssHeight);
        if (floe && bay) {
          const span = Math.max(48, Math.round(0.7 * bay.rx / bay.unit / (1 + 0.42 * bay.rz / bay.z)));
          floe.style.width = span + "px";
          floe.style.height = Math.max(44, Math.round(span * 0.67)) + "px";
        }
        landscape = new PolarLandscape(mobs, cssWidth, cssHeight, framing, holiday.length > 0, downloads);
        walker = new Wanderer(mobs, cssWidth, cssHeight, walker?.elapsed, holiday.length > 0);
        mobs.setBay(bay);
        mobs.setLake(lake);
      }
      mobFraming = framing;
      mobWidth = cssWidth;
    }
    const motion = reducedMotion || !mobGpu ? 0 : dt;
    if (snow) {
      snowTime = now;
      lakeTime += motion;
      ice.advance(motion);
    }
    const hunt = bay && chase.advance(motion * chase.ambientRate(Math.max(0, 1 - (lakeTime - waterTap) / 1.25)));
    if (floe && !chase.tipped) {
      sealTarget = null;
      if (bay && hunt && hunt.swimming > 0.1) {
        const dz = hunt.seal[1] * bay.rz;
        const at = project(bay.x + hunt.seal[0] * bay.rx + (bay.skew ?? 0) * dz, bay.y + 0.044 * bay.rx, bay.z + dz);
        if (at) sealTarget = { x: at.x, y: at.y, radius: Math.max(18, 0.19 * bay.rx / bay.unit) };
      }
      const center = bay && mobGpu && project(bay.x + 0.28 * bay.rx + 0.42 * bay.rz * (bay.skew ?? 0), bay.y, bay.z + 0.42 * bay.rz);
      if (floe.hidden !== !center) floe.hidden = !center;
      if (center && (floeX !== Math.round(center.x) || floeY !== Math.round(center.y))) {
        floeX = Math.round(center.x);
        floeY = Math.round(center.y);
        floe.style.transform = `translate(${floeX}px, ${floeY}px) translate(-50%, -75%)`;
      }
    }
    if (mobGpu) {
      const deliveryTime = gifts?.advance(motion, reducedMotion);
      const cast = snow ? winterCast(lakeTime, deliveryTime, reducedMotion) : undefined;
      if (lake) mobs.setDaylight(p, light.night, lakeTime * timing.wildlifeRate);
      mobs.step(motion, light.night, timing.wildlifeRate, cast?.family);
      walker?.step(mobs, motion * timing.wildlifeRate, cast?.walker);
      const powder = flakes?.powder;
      powder?.begin(mobs, motion);
      mobParts = Math.min(MOB_PART_LIMIT, mobs.fill(light.keyDir, Math.max(light.keyColor[0], light.keyColor[1], light.keyColor[2])));
      powder?.surface("adult", mobs.adultParts.crown);
      powder?.surface("chick", mobs.chickParts.crown);
      powder?.surface("walker", mobs.walkerParts.crown);
      if (lake) mobParts = ice.draw(mobs, mobParts, lake, light.night, powder);
      if (bay && hunt) mobParts = drawIceberg(mobs, mobParts, bay, lakeTime * timing.windRate, hunt, powder);
      if (landscape) mobParts = landscape.draw(mobs, mobParts, deliveryTime ?? lakeTime, powder, reducedMotion, gifts, cast?.sky);
      gifts?.sync();
      for (const prop of holiday) mobParts = prop.draw(mobs, mobParts, project, dt, reducedMotion, powder);
      if (flakes) mobParts = flakes.powder.coat(mobs, mobParts, flakes.intensity);
    }
    let creeperParts = 0;
    if (charge) {
      const chargeView = { eye, width: cssWidth, height: cssHeight, tanHalfWide: tanHalfV * aspect, project };
      creeperParts = charge.update(now, chargeView, !!mobGpu, particles, light.night);
      if (charge.contact && mobs.contactCount < MOB_CONTACTS) {
        mobs.contacts.set(charge.contact, mobs.contactCount * 4);
        mobs.contactCount++;
      }
    }
    const grassEdge = project(0, 0, GRASS_FAR * 0.75);
    grassTopCss = grassEdge ? grassEdge.y : cssHeight * 0.7;

    if (day.mode === "drag") {
      const midLum = 0.2126 * light.skyMid[0] + 0.7152 * light.skyMid[1] + 0.0722 * light.skyMid[2];
      const lowLum = 0.2126 * light.skyLow[0] + 0.7152 * light.skyLow[1] + 0.0722 * light.skyLow[2];
      tones.estimate(Math.min(midLum, lowLum), Math.max(midLum, lowLum));
    } else if (!tonesFromScene) {
      tones.fallback(light.night > SKY_DARK_NIGHT ? "dark" : "light");
    }
    titleMist = reducedMotion ? tones.mist : titleMist + (tones.mist - titleMist) * (1 - Math.exp(-dt / TITLE_MIST_SECONDS));


    if (!reducedMotion) {
      const touch = { u: 0, v: 0, active: false };
      if (pointer.active && !pointer.drag) {
        const ndcX = (pointer.x / cssWidth) * 2 - 1;
        const ndcY = 1 - (pointer.y / cssHeight) * 2;
        const near = transformPoint(inverseViewProj, ndcX, ndcY, -1);
        const far = transformPoint(inverseViewProj, ndcX, ndcY, 1);
        const dirY = far[1] - near[1];
        if (dirY < 0) {
          const along = (0.24 - near[1]) / dirY;
          const hitX = near[0] + (far[0] - near[0]) * along;
          const hitZ = near[2] + (far[2] - near[2]) * along;
          if (hitZ > area.near * 0.6 && hitZ < area.far) {
            touch.u = (hitX / (area.rootWidth + hitZ * area.slope) + 1) / 2;
            touch.v = (1 / hitZ - 1 / area.near) / (1 / area.far - 1 / area.near);
            touch.active = touch.u > -0.2 && touch.u < 1.2;
          }
        }
      }
      const focal = cssHeight / 2 / tanHalfV;
      const pointerSpeed = dt > 0 ? Math.hypot(pointer.x - pointer.lastX, pointer.y - pointer.lastY) / dt : 0;
      pointer.lastX = pointer.x;
      pointer.lastY = pointer.y;
      if (touch.active && !options.winter) particles.sparkle(Math.min(dt, 1 / 30), pointer.x, pointer.y, pointerSpeed, light.night);
      const brushWidth = (cssWidth * area.slope) / (tanHalfV * aspect);
      const brushHeight = focal * (CAMERA_HEIGHT - 0.24) * (1 / area.near - 1 / area.far);
      const step = Math.min(dt, 1 / 30);
      const substeps = Math.min(4, Math.max(1, Math.ceil(dt * 60 - 0.01)));
      if (touch.active || !brush.resting) {
        for (let i = 0; i < substeps; i++) brush.step(Math.min(dt, 1 / 15) / substeps, touch, brushWidth, brushHeight, tier.brushRadius);
      }
      if (!brush.resting || !brushUploaded) {
        gl.bindTexture(gl.TEXTURE_2D, g.brushTex);
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, BRUSH_COLUMNS, BRUSH_ROWS, gl.RGBA, gl.FLOAT, brush.field);
        brushUploaded = brush.resting;
      }
      if (wet) {
        const smearing = pointer.active && !pointer.drag;
        if (smearing || !wet.settled) wet.step(step, { x: pointer.x, y: pointer.y, active: smearing }, cssWidth, cssHeight, tier.phone ? 70 : 90);
        if (!wet.settled || !smearUploaded) {
          gl.bindTexture(gl.TEXTURE_2D, g.smearTex);
          gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, SMEAR_COLUMNS, SMEAR_ROWS, gl.RG, gl.FLOAT, wet.field);
          smearUploaded = wet.settled;
        }
      }
      particles.step(step, light.night, { x: pointer.x, y: pointer.y, active: pointer.active }, timing.windRate);
    } else if (!brushUploaded) {
      gl.bindTexture(gl.TEXTURE_2D, g.brushTex);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, BRUSH_COLUMNS, BRUSH_ROWS, gl.RGBA, gl.FLOAT, brush.field);
      brushUploaded = true;
    }

    const bandHeight = Math.min(t.height * 0.7, (t.height / 2 / tanHalfV) * CAMERA_HEIGHT * (1 / area.near - 1 / area.far) * 0.45);
    const columns = Math.max(8, Math.round(Math.sqrt((tier.blades * t.width) / Math.max(1, bandHeight))));
    const bladeCount = tier.phone ? tier.blades : tier.blades * Math.min(1.3, Math.max(0.5, (cssWidth * cssHeight) / (1440 * 900)));
    const rows = Math.max(8, Math.round(bladeCount / columns));
    const bladeArea: BladeTable["area"] = [area.near, area.far, area.rootWidth, area.slope];
    const bladesTable = ensureBladeTable(columns, rows, bladeArea);
    ensureGroundTable();
    const partial = planRepaint(busy, now, light, mobParts, hunt, tanHalfV);
    if (busy && !reducedMotion) clock.start();
    gl.disable(gl.BLEND);
    gl.disable(gl.DEPTH_TEST);
    gl.bindVertexArray(g.emptyVao);
    drawTables(g, t, bladeArea);
    if (bladesTable) {
      bindTexture(gl, BLADE_ROOT_UNIT, bladesTable.textures[0]);
      bindTexture(gl, BLADE_SHAPE_UNIT, bladesTable.textures[1]);
    }
    const applyBlades = (program: Program) => {
      applyLake(applyContacts(program));
      snow?.bind(gl, program, reducedMotion ? 0 : now);
      return program
        .int("uWinter", options.winter ? 1 : 0)
        .int("uBladeTable", bladesTable ? 1 : 0)
        .int("uBladeRoots", BLADE_ROOT_UNIT)
        .int("uBladeShapes", BLADE_SHAPE_UNIT)
        .vec2("uGrid", columns, rows)
        .vec4("uGrassArea", area.near, area.far, area.rootWidth, area.slope)
        .float("uWind", windOn ? 1 : 0)
        .vec2("uWindDir", WIND_DIR[0], WIND_DIR[1])
        .float("uPixelAngle", pixelAngle)
        .int("uBrushTex", 0)
        .int("uHorizonTex", 1);
    };
    const swaying = bladesTable && bladeState?.verified ? bladeState : null;
    if (swaying) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, swaying.framebuffer);
      gl.viewport(0, 0, columns, rows);
      bindTexture(gl, 0, g.brushTex);
      bindTexture(gl, 1, g.horizonTex);
      applyBlades(applyShared(programs.bladeState.use(), light, skySpan));
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }
    drawLand(g, t, viewProj, inverseViewProj);
    bindTexture(gl, LAND_UNIT, t.land);
    bindTexture(gl, LAND_FLOW_UNIT, t.landFlow);

    gl.bindFramebuffer(gl.FRAMEBUFFER, t.sceneFramebuffer);
    gl.viewport(0, 0, t.width, t.height);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.STENCIL_TEST);
    gl.stencilMask(0xff);
    gl.clearStencil(0);
    gl.clear(gl.STENCIL_BUFFER_BIT);
    gl.depthMask(true);
    gl.depthFunc(gl.ALWAYS);
    gl.stencilFunc(gl.ALWAYS, SHADED, 0xff);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
    gl.colorMask(false, false, false, false);
    programs.bed.use()
      .int("uLand", LAND_UNIT)
      .mat4("uViewProj", viewProj)
      .mat4("uInvViewProj", inverseViewProj)
      .vec3("uCamPos", eye);
    drawSpans(g, programs.bed, partial && tiles.scene);
    gl.colorMask(true, true, true, true);
    gl.depthFunc(gl.LESS);
    gl.stencilFunc(gl.EQUAL, COVERED, SHADED);

    bindTexture(gl, 0, g.brushTex);
    bindTexture(gl, 1, g.horizonTex);
    const grass = applyBlades(applyMist(applyShared(programs.grass.use(), light, skySpan)))
      .int("uBladeState", swaying ? 1 : 0)
      .mat4("uViewProj", viewProj);
    if (swaying) {
      BLADE_STATE_NAMES.forEach((name, i) => {
        bindTexture(gl, BLADE_STATE_UNIT + i, swaying.textures[i]!);
        grass.int(name, BLADE_STATE_UNIT + i);
      });
    }
    gl.bindVertexArray(g.grassVao);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, GRASS_SEGMENTS * 2 + 1, columns * rows);

    if (mobGpu && mobParts > 0) {
      bindTexture(gl, 2, g.heightTex);
      applyShared(mobGpu.program.use(), light, skySpan)
        .int("uWinter", options.winter ? 1 : 0)
        .mat4("uViewProj", viewProj)
        .int("uHorizonTex", 1)
        .int("uHeightTex", 2)
        .float("uHillScale", framing.hillScale)
        .float("uPx", MOB_PX);
      gl.bindVertexArray(mobGpu.vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, mobGpu.buffer);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, mobs.data, 0, mobParts * MOB_FLOATS);
      gl.drawArraysInstanced(gl.TRIANGLES, 0, MOB_CUBE_VERTICES, mobParts);
    }

    gl.stencilFunc(gl.EQUAL, SHADED, 0xff);
    gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
    gl.disable(gl.DEPTH_TEST);
    bindTexture(gl, 0, g.heightTex);
    bindTexture(gl, 1, g.materialTex);
    bindTexture(gl, 2, g.auxTex);
    bindTexture(gl, 3, g.horizonTex);
    const terrain = applyMist(applyShared(programs.terrain.use(), light, skySpan));
    if (options.winter) applyContacts(terrain);
    applyLake(terrain);
    if (lake) {
      const [sx, sz] = skatePosition(ice.skateTime, lake);
      skateTrail(ice.skateTime, lake, bladesTrail, ice.jump);
      terrain.vec4s("uSkateTrail[0]", bladesTrail, 6);
      terrain.vec4("uWildlife", sx, sz, hunt?.orca[0] ?? 0, hunt?.orca[1] ?? 0)
        .vec4("uFracture", ice.x, ice.z, ice.stress, ice.opening)
        .vec2("uPlume", hunt?.reach ?? 0, hunt?.concentration ?? 0)
        .vec4("uSeal", hunt?.seal[0] ?? 0, hunt?.seal[1] ?? 0, hunt?.swimming ?? 0, hunt?.surfacing ?? 0)
        .vec4("uRipple", ripple.x, ripple.z, lakeTime - ripple.start, lakeTime * timing.windRate);
      if (walker) {
        terrain.vec4("uWalk", walker.start, walker.end, walker.from, walker.to)
          .vec4("uSteps", walker.z, walker.stride, walker.fade, walker.curve);
      }
    }
    snow?.bind(gl, terrain, reducedMotion ? 0 : now);
    terrain
      .int("uWinter", options.winter ? 1 : 0)
      .int("uHeightTex", 0)
      .int("uMaterialTex", 1)
      .int("uAuxTex", 2)
      .int("uHorizonTex", 3)
      .float("uGrassFar", area.far)
      .int("uLand", LAND_UNIT)
      .int("uLandFlow", LAND_FLOW_UNIT)
      .mat4("uInvViewProj", inverseViewProj);
    drawSpans(g, terrain, partial && tiles.scene);

    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.depthMask(false);
    const sky = applyShared(programs.sky.use(), light, skySpan)
      .mat4("uInvViewProj", inverseViewProj)
      .float("uSunRadius", framing.sunRadius)
      .vec2("uSunNdc", sunPoint ? sunPoint.ndcX : 0, sunPoint ? sunPoint.ndcY : 2)
      .float("uSunDiscNdc", bodies.radius / (cssHeight / 2))
      .float("uAspect", aspect);
    drawSpans(g, sky, partial && tiles.scene);
    gl.disable(gl.STENCIL_TEST);
    gl.depthMask(true);
    if (charge && mobGpu && creeperParts > 0) {
      gl.depthFunc(gl.LESS);
      if (charge.near) gl.clear(gl.DEPTH_BUFFER_BIT);
      bindTexture(gl, 1, g.horizonTex);
      bindTexture(gl, 2, g.heightTex);
      applyShared(mobGpu.program.use(), light, skySpan)
        .mat4("uViewProj", viewProj)
        .int("uHorizonTex", 1)
        .int("uHeightTex", 2)
        .float("uHillScale", framing.hillScale)
        .float("uPx", MOB_PX);
      gl.bindVertexArray(mobGpu.vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, mobGpu.buffer);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, charge.data, 0, creeperParts * MOB_FLOATS);
      gl.drawArraysInstanced(gl.TRIANGLES, 0, MOB_CUBE_VERTICES, creeperParts);
    }
    gl.disable(gl.DEPTH_TEST);

    gl.bindFramebuffer(gl.FRAMEBUFFER, t.paintFramebuffer);
    bindTexture(gl, 0, t.sceneColor);
    bindTexture(gl, 1, t.sceneFlow);
    const painting = programs.paint
      .use()
      .int("uScene", 0)
      .int("uFlow", 1)
      .vec2("uTexel", 1 / t.width, 1 / t.height)
      .float("uRadius", 2.3 * (t.width / cssWidth));
    drawSpans(g, painting, partial && tiles.paint);
    let snowfall = false;
    if (flakes && particleProgram && t.flakeFramebuffer) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, t.flakeFramebuffer);
      const count = flakes.step(dt, framing, {
        view: viewProj, inverse: inverseViewProj, eye, project, lake, bay,
        width: cssWidth, height: cssHeight, scale: t.width / cssWidth,
      });
      if (flakes.powder.spill) spill?.setAttribute("d", flakes.powder.spill);
      else if (spill?.hasAttribute("d")) spill.removeAttribute("d");
      if (flakes.drift.changed) cap?.setAttribute("d", flakes.drift.path());
      if (count) {
        snowfall = true;
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.depthMask(false);
        gl.enable(gl.DEPTH_TEST);
        particleProgram.use()
          .mat4("uViewProj", viewProj)
          .vec3("uSky", light.skyLow)
          .vec3("uKey", light.keyColor)
          .vec3("uLightDir", light.keyDir)
          .float("uNight", light.night);
        drawParticles(g, flakes.data, count);
        gl.disable(gl.DEPTH_TEST);
        gl.depthMask(true);
        gl.bindVertexArray(g.emptyVao);
      }
    }
    captureProbe(now, t);

    const cells = ensureCellTable(dpr);
    if (cells) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, cells.framebuffer);
      gl.viewport(0, 0, cells.columns, cells.rows);
      bindTexture(gl, 1, t.sceneFlow);
      programs.cells
        .use()
        .int("uFlow", 1)
        .vec2("uResolution", width, height)
        .float("uDpr", dpr)
        .vec2("uCellOrigin", -CELL_MARGIN, -CELL_MARGIN);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      bindTexture(gl, 4, cells.shape);
      bindTexture(gl, 5, cells.stroke);
    }

    const smearing = !!wet && !wet.settled;
    const searching = cellTablesOff;
    bindTexture(gl, 0, t.paint);
    bindTexture(gl, 1, t.sceneFlow);
    if (cells && !searching) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, cells.strokeFramebuffer);
      gl.viewport(0, 0, width, height);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.STENCIL_TEST);
      gl.clear(gl.STENCIL_BUFFER_BIT);
      gl.depthFunc(gl.ALWAYS);
      gl.stencilFunc(gl.ALWAYS, SHADED, 0xff);
      gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
      drawSpans(g, applySurface(programs.bare.use(), width, height, dpr), partial && tiles.output);
      gl.depthFunc(gl.LESS);
      gl.stencilFunc(gl.EQUAL, SHADED, 0xff);
      gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
      applySurface(programs.strokes.use(), width, height, dpr)
        .int("uCellShape", 4)
        .int("uCellStroke", 5)
        .vec2("uCellOrigin", -CELL_MARGIN, -CELL_MARGIN);
      gl.bindVertexArray(g.strokeVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, g.strokeBuffer);
      if (!partial && !strokeTiles.length) placeStrokes(cells);
      const slots = partial ? tiles.strokes(strokeTiles, strokeSlots, someSlots) : strokeSlots;
      gl.bufferData(gl.ARRAY_BUFFER, slots, gl.DYNAMIC_DRAW);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, STROKE_CORNERS, slots.length / 2);
      gl.bindVertexArray(g.emptyVao);
      gl.disable(gl.STENCIL_TEST);
      gl.disable(gl.DEPTH_TEST);
      gl.invalidateFramebuffer(gl.FRAMEBUFFER, [gl.DEPTH_STENCIL_ATTACHMENT]);
      bindTexture(gl, STROKE_COLOR_UNIT, cells.strokeColor);
      bindTexture(gl, STROKE_RELIEF_UNIT, cells.strokeRelief);
    }

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, width, height);
    if (g.smearTex) bindTexture(gl, 2, g.smearTex);
    if (snowfall) bindTexture(gl, 2, t.flakes!);
    bindTexture(gl, 3, g.horizonTex);
    const moonShare = Math.min(1, Math.max(0, (light.night - 0.35) / 0.3));
    const handover = moonShare * moonShare * (3 - 2 * moonShare);
    const angleToward = (point: { x: number; y: number } | null) => (point ? Math.atan2(cssHeight / 2 - point.y, point.x - cssWidth / 2) : Math.PI / 2);
    const sunAngle = angleToward(sunPoint);
    const turn = Math.atan2(Math.sin(angleToward(moonPoint) - sunAngle), Math.cos(angleToward(moonPoint) - sunAngle));
    const lightAngle = sunAngle + turn * handover;
    const lightDir = [Math.cos(lightAngle) * 0.62, Math.sin(lightAngle) * 0.62, 0.78];
    const specColor = [mix(1, 0.45, handover), mix(0.9, 0.55, handover), mix(0.72, 0.75, handover)];
    const revealing = revealAt < 1 || !cells || smearing;
    const finish = searching ? searchStrokes() : revealing ? programs.reveal : programs.light;
    applySurface(applyShared(finish.use(), light, skySpan), width, height, dpr)
      .int("uFlakes", snowfall ? 2 : 0)
      .int("uSnowfall", snowfall ? 1 : 0)
      .int("uHorizonTex", 3)
      .vec3("uLight", lightDir)
      .vec3("uSpecColor", specColor)
      .vec2("uSunPx", bodies.sun.x * dpr, (cssHeight - bodies.sun.y) * dpr)
      .vec2("uMoonPx", moonPoint ? moonPoint.x * dpr : -9999, moonPoint ? (cssHeight - moonPoint.y) * dpr : -9999)
      .float("uSunRadiusPx", bodies.radius * dpr)
      .float("uRelief", RELIEF_PER_CSS_PX)
      .float("uReveal", revealAt);
    if (searching) {
      finish
        .int("uSmear", g.smearTex ? 2 : 0)
        .int("uCellShape", 4)
        .int("uCellStroke", 5)
        .int("uCellTable", cells ? 1 : 0)
        .vec2("uCellOrigin", -CELL_MARGIN, -CELL_MARGIN)
        .ivec2("uCellCount", cells?.columns ?? 0, cells?.rows ?? 0);
    } else {
      if (revealing) finish.int("uSmear", g.smearTex ? 2 : 0);
      finish.int("uStrokeColor", STROKE_COLOR_UNIT).int("uStrokeRelief", STROKE_RELIEF_UNIT).int("uStroked", cells ? 1 : 0);
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    if (!reducedMotion && paintReveal >= 0.8 && particleProgram) {
      const count = particles.fill(dpr, light.night, fireflyShade);
      if (count > 0) {
        particleProgram.use().vec2("uResolution", width, height);
        drawParticles(g, particles.data, count);
      }
    }
    clock.stop();
    gl.bindVertexArray(null);

    if (!firstFrameSent && (!skipReveal || cells || cellTablesOff)) {
      firstFrameSent = true;
      canvas.dataset.meadow = "ready";
      charge?.begin(now);
      options.onFirstFrame();
    }
  };

  const frame = (now: number) => {
    raf = 0;
    if (lost || phase === "failed") return;
    try {
      const sliceStart = performance.now();
      if (phase === "compile" && batch?.ready) {
        const programs = batch.finish();
        batch = null;
        gpu = buildGpu(programs);
        staticGpu = null;
        phase = "bake";
        bakeStrip = 0;
      }
      if (phase === "bake" && gpu) {
        while (phase === "bake") {
          if (bakeStep(gpu)) {
            phase = "live";
            lastNow = now;
            break;
          }
          if (performance.now() - sliceStart >= BAKE_BUDGET_MS) break;
        }
      }
      if (phase === "live" && (firstFrameSent || performance.now() - sliceStart < BAKE_BUDGET_MS)) {
        if (day.mode !== "drag") readProbe();
        const busy = isBusy(now);
        const interval = busy ? BUSY_FRAME_MS : AMBIENT_FRAME_MS;
        if (!busy && !pacer.due(now, interval)) frameLead = Math.max(leastLead, frameLead - 1);
        else if (!busy && frameLead < FRAME_LEAD_MS && now - lastNow > interval + LATE_FRAME_MS) frameLead = leastLead = Math.min(FRAME_LEAD_MS, frameLead + 2);
        if (pacer.due(now, interval) && !gpuBehind()) renderLive(now, interval, busy);
      }
    } catch (error) {
      fail(error);
      return;
    }
    schedule();
  };

  const renderLive = (now: number, interval: number, busy: boolean) => {
    const dt = Math.min(0.1, Math.max(0, (now - lastNow) / 1000));
    lastNow = now;
    if (windOn && firstFrameSent) sceneTime += dt;
    ensureSize();
    const started = performance.now();
    render(now, dt, busy);
    needsRender = false;
    pacer.rendered(now, interval);
    if (terrainRead) pollTerrainRead(terrainRead);
    if (mobBatch?.ready) finishMobs(mobBatch);
    else if (!mobBatch && !mobGpu && !mobsOff && firstFrameSent && ++framesSinceFirst > MOB_COMPILE_AFTER_FRAMES) {
      startMobs();
      if (gpu && !terrainRead && !terrainReady) startTerrainRead(gpu);
    }
    inFlight ??= gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    if (!reducedMotion) {
      if (clock.available) clock.collect((ms) => scaler.gpu(ms, now));
      else if (busy && previousFrameBusy && dt > 0) scaler.frame(dt * 1000, performance.now() - started, now);
    }
    previousFrameBusy = busy;
  };

  const gpuBehind = () => {
    if (!inFlight) return false;
    const drained = gl.getSyncParameter(inFlight, gl.SYNC_STATUS) === gl.SIGNALED;
    if (!drained && heldFrames < MAX_HELD_FRAMES) {
      heldFrames++;
      return true;
    }
    heldFrames = 0;
    if (!drained && cellTablePending()) return false;
    dropFence();
    if (drained) verifyTables();
    return false;
  };

  const pause = () => {
    paused = true;
    previousFrameBusy = false;
  };

  const schedule = () => {
    if (raf || ambientTimer || lost || phase === "failed") return;
    if (document.hidden) return pause();
    if (phase === "live") {
      if (!heroVisible) return pause();
      const now = performance.now();
      if (!isBusy(now)) {
        if (!windowFocused && document.hasFocus()) windowFocused = true;
        if (restsWhenIdle({ reducedMotion, windowFocused, scrollPending: scrollStale })) return pause();
        const wait = Math.max(pacer.slot, lastNow) + AMBIENT_FRAME_MS - now - frameLead;
        if (wait > 0) {
          previousFrameBusy = false;
          ambientTimer = window.setTimeout(() => {
            ambientTimer = 0;
            schedule();
          }, Math.round(wait));
          return;
        }
      }
    }
    raf = requestAnimationFrame(frame);
  };

  function wake() {
    if (paused) {
      paused = false;
      lastNow = performance.now();
    }
    if (ambientTimer) {
      clearTimeout(ambientTimer);
      ambientTimer = 0;
    }
    schedule();
  }

  const markActive = () => {
    activeUntil = performance.now() + ACTIVE_HOLD_MS;
    wake();
  };

  const localPoint = (clientX: number, clientY: number) => {
    readScroll();
    if (document.documentElement.hasAttribute("data-takeover")) {
      const rect = canvas.getBoundingClientRect();
      return { x: (clientX - rect.left) * cssWidth / rect.width, y: (clientY - rect.top) * cssHeight / rect.height };
    }
    return { x: clientX - (heroDocLeft - scrollLeft), y: clientY - (heroDocTop - scrollTop) };
  };
  const isInteractive = (target: EventTarget | null) => target instanceof Element && !!target.closest(INTERACTIVE);
  const isCopy = (target: EventTarget | null) => target instanceof Element && !!target.closest(snow ? ".hero-head" : ".hero-text");
  const isBlocked = (target: EventTarget | null) => isInteractive(target) || (target instanceof Element && !!bar?.contains(target));
  const isTap = (x: number, y: number) => Math.hypot(x - pointer.downX, y - pointer.downY) < TAP_PX && performance.now() - pointer.downAt < 400;
  const findTouch = (list: TouchList, id: number) => {
    for (let i = 0; i < list.length; i++) {
      if (list[i].identifier === id) return list[i];
    }
    return null;
  };
  const nightNow = () => {
    const { p, moon } = dayAt(day.c);
    return daylightAt(p, framing, moon).night;
  };
  const inHero = (x: number, y: number) => y >= 0 && y <= cssHeight && x >= 0 && x <= cssWidth;

  const tapLake = (x: number, y: number) => {
    if (!lake || reducedMotion || !viewProj || !inHero(x, y)) return;
    if (sealTarget && !chase.tipped && Math.hypot(x - sealTarget.x, y - sealTarget.y) <= sealTarget.radius) {
      floe?.click();
      return;
    }
    const ray = transformPoint(inverseViewProjection, 2 * x / cssWidth - 1, 1 - 2 * y / cssHeight, -1);
    const hit = lakeContact(lake, eye, ray);
    if (hit) ice.tap(hit.x, hit.z);
  };

  const pressSnow = (x: number, y: number) => {
    if (!snow || !viewProj || !inHero(x, y)) return snow?.lift();
    const ray = transformPoint(inverseViewProjection, 2 * x / cssWidth - 1, 1 - 2 * y / cssHeight, -1);
    const water = bay && lakeContact(bay, eye, ray);
    const contact = water || (lake && lakeContact(lake, eye, ray));
    const surface = water ? bay : lake;
    if (contact && surface) {
      snow.lift();
      if (!reducedMotion && lakeTime - ripple.start > 0.22) {
        if (water) waterTap = lakeTime;
        const dz = contact.z * surface.rz;
        ripple = { x: surface.x + contact.x * surface.rx + (surface.skew ?? 0) * dz, z: surface.z + dz, start: lakeTime };
      }
    } else {
      snow.press(x, y, cssWidth, cssHeight, eye, viewProj, inverseViewProjection, mobs, reducedMotion ? 0 : performance.now());
    }
    needsRender = true;
    wake();
  };
  const onPointerDown = (event: PointerEvent) => {
    if (event.target === floe && event.button === 0) event.preventDefault();
    if (event.pointerType === "touch" || event.button !== 0 || isBlocked(event.target)) return;
    const { x, y } = localPoint(event.clientX, event.clientY);
    if (!inHero(x, y)) return;
    Object.assign(pointer, { x, y, active: true, touch: false, down: true, downX: x, downY: y, downAt: performance.now() });
    const body = hitBody(x, y);
    if (body) {
      event.preventDefault();
      beginPendingDrag(body, event.pointerId, false, x, y);
    } else if (isCopy(event.target)) {
      pointer.down = false;
      return;
    } else if (snow) {
      snow.lift();
      pressSnow(x, y);
    }
    markActive();
  };
  const onPointerMove = (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    const { x, y } = localPoint(event.clientX, event.clientY);
    const inside = inHero(x, y);
    const wasActive = pointer.active;
    Object.assign(pointer, { x, y, active: inside, touch: false });
    if (activeDrag && !activeDrag.touch) {
      if (activeDrag.pointerId === event.pointerId) moveActiveDrag(x, y);
      return;
    }
    if (pendingDrag && !pendingDrag.touch) {
      if (pendingDrag.pointerId === event.pointerId && Math.hypot(x - pointer.downX, y - pointer.downY) >= DRAG_THRESHOLD_PX) commitDrag(x, y);
      return;
    }
    if (inside && !event.buttons && event.isPrimary && !isBlocked(event.target)) flakes?.stir(x, y, event.timeStamp);
    if (snow && pointer.down) {
      if (!(event.buttons & 1)) pointer.down = false;
      if (pointer.down && !isBlocked(event.target) && !isCopy(event.target)) pressSnow(x, y);
      else snow.lift();
    }
    if (inside || wasActive) markActive();
    if (!inside || isBlocked(event.target)) setCursor("");
    else if (hitBody(x, y)) setCursor("grab");
    else if (!reducedMotion && y > grassTopCss) setCursor("brush");
    else setCursor("");
  };
  const onPointerUp = (event: PointerEvent) => {
    snow?.lift();
    if (event.pointerType === "touch") return;
    const { x, y } = localPoint(event.clientX, event.clientY);
    const dragSession = activeDrag ?? pendingDrag;
    if (dragSession && !dragSession.touch) {
      if (dragSession.pointerId === event.pointerId) {
        finishDrag(x, y, true, isBlocked(event.target));
        pointer.down = false;
      }
      return;
    }
    if (!reducedMotion && pointer.down && isTap(x, y) && !isBlocked(event.target)) {
      if (snow) tapLake(x, y);
      else particles.burst(x, y, nightNow());
    }
    pointer.down = false;
    markActive();
  };
  const onPointerCancel = (event: PointerEvent) => {
    snow?.lift();
    if (event.pointerType === "touch") return;
    const dragSession = activeDrag ?? pendingDrag;
    if (dragSession && !dragSession.touch && dragSession.pointerId === event.pointerId) {
      finishDrag(pointer.x, pointer.y, false, true);
    }
    pointer.down = false;
  };
  const onLostPointerCapture = (event: PointerEvent) => {
    snow?.lift();
    const dragSession = activeDrag ?? pendingDrag;
    if (dragSession && !dragSession.touch && dragSession.pointerId === event.pointerId) {
      finishDrag(pointer.x, pointer.y, false, true);
      pointer.down = false;
    }
  };
  const onPointerLeave = () => {
    snow?.lift();
    pointer.active = false;
    if (activeDrag || pendingDrag) return;
    setCursor("");
    markActive();
  };
  const onWindowBlur = () => {
    snow?.lift();
    delete hero.dataset.brushing;
    windowFocused = !options.restWhenUnfocused;
    pointer.active = false;
    pointer.down = false;
    if (activeDrag || pendingDrag) finishDrag(pointer.x, pointer.y, false, true);
    setCursor("");
    markActive();
  };
  const onTouchStart = (event: TouchEvent) => {
    snow?.lift();
    const touch = event.touches[0];
    if (!touch || event.touches.length > 1) {
      pointer.down = false;
      delete hero.dataset.brushing;
      if ((activeDrag ?? pendingDrag)?.touch) finishDrag(pointer.x, pointer.y, false, true);
      return;
    }
    const { x, y } = localPoint(touch.clientX, touch.clientY);
    Object.assign(pointer, { x, y, active: true, touch: true, down: true, downX: x, downY: y, downAt: performance.now() });
    markActive();
    if (isBlocked(event.target) || (snow && isCopy(event.target))) {
      pointer.down = false;
      return;
    }
    const body = hitBody(x, y);
    if (body) {
      event.preventDefault();
      beginPendingDrag(body, touch.identifier, true, x, y);
    } else if (!snow && !reducedMotion && y > grassTopCss) {
      hero.dataset.brushing = "";
    }
  };
  const onTouchMove = (event: TouchEvent) => {
    const dragSession = activeDrag ?? pendingDrag;
    const touch = dragSession?.touch ? findTouch(event.touches, dragSession.pointerId) : event.touches[0];
    if (!touch) return;
    const { x, y } = localPoint(touch.clientX, touch.clientY);
    Object.assign(pointer, { x, y, active: true, touch: true });
    if (activeDrag?.touch) {
      event.preventDefault();
      moveActiveDrag(x, y);
      return;
    }
    if (pendingDrag?.touch) {
      event.preventDefault();
      if (Math.hypot(x - pointer.downX, y - pointer.downY) >= DRAG_THRESHOLD_PX) commitDrag(x, y);
      return;
    }
    if (snow && pointer.down && event.touches.length === 1) {
      const dx = Math.abs(x - pointer.downX);
      const dy = Math.abs(y - pointer.downY);
      if (!hero.hasAttribute("data-brushing")) {
        if (dx + dy < DRAG_THRESHOLD_PX) return;
        if (dy > dx || !event.cancelable) {
          pointer.down = false;
          snow.lift();
          return;
        }
        hero.dataset.brushing = "";
        pressSnow(pointer.downX, pointer.downY);
      }
      if (event.cancelable) event.preventDefault();
      pressSnow(x, y);
    }
    markActive();
  };
  const onTouchEnd = (event: TouchEvent) => {
    if (snow && pointer.down && !activeDrag && !pendingDrag && !hero.hasAttribute("data-brushing") && isTap(pointer.x, pointer.y)) {
      tapLake(pointer.downX, pointer.downY);
      pressSnow(pointer.downX, pointer.downY);
    }
    snow?.lift();
    delete hero.dataset.brushing;
    const dragSession = activeDrag ?? pendingDrag;
    if (dragSession?.touch) {
      const ended = findTouch(event.changedTouches, dragSession.pointerId);
      if (ended || event.touches.length === 0) {
        const point = ended ? localPoint(ended.clientX, ended.clientY) : { x: pointer.x, y: pointer.y };
        finishDrag(point.x, point.y, true, false);
        pointer.down = false;
        pointer.active = false;
      }
      return;
    }
    if (!options.winter && !reducedMotion && pointer.down && isTap(pointer.x, pointer.y) && !isBlocked(event.target)) particles.burst(pointer.x, pointer.y, nightNow());
    pointer.down = false;
    pointer.active = false;
    markActive();
  };
  const onTouchCancel = () => {
    snow?.lift();
    delete hero.dataset.brushing;
    if ((activeDrag ?? pendingDrag)?.touch) finishDrag(pointer.x, pointer.y, false, true);
    pointer.down = false;
    pointer.active = false;
    markActive();
  };
  const onWindowFocus = () => {
    windowFocused = true;
    wake();
  };
  const onScroll = () => {
    scrollStale = true;
    scrollQuietAt = performance.now() + 180;
    if (!reducedMotion && heroVisible && paused) wake();
  };
  const onVisibility = () => {
    if (!document.hidden) return wake();
    cancelAnimationFrame(raf);
    raf = 0;
    clearTimeout(ambientTimer);
    ambientTimer = 0;
    pause();
  };
  const onLost = (event: Event) => {
    event.preventDefault();
    lost = true;
    gifts?.sync();
    if (floe) floe.hidden = true;
    snow?.dispose(gl);
    cancelAnimationFrame(raf);
    raf = 0;
    clearTimeout(ambientTimer);
    ambientTimer = 0;
    gpu = null;
    staticGpu = null;
    targets = null;
    cellTable = null;
    mistTable = null;
    bladeTable = null;
    bladeState = null;
    groundTable = null;
    probe = null;
    batch = null;
    mobGpu = null;
    mobBatch = null;
    particleProgram = null;
    terrainRead = null;
    terrainReady = false;
    framesSinceFirst = 0;
    inFlight = null;
    heldFrames = 0;
    charge?.abort(performance.now());
  };
  const onRestored = () => {
    lost = false;
    cellTablesOff = !gl.getExtension("EXT_color_buffer_float");
    cellTablesProven = false;
    clock = new GpuClock(gl);
    bakeStrip = 0;
    brushUploaded = false;
    smearUploaded = false;
    needsRender = true;
    startCompile();
    wake();
  };

  const textBlock = hero.querySelector<HTMLElement>(".hero-text");
  const untransformedBox = (element: HTMLElement) => {
    let left = 0;
    let top = 0;
    let node: HTMLElement | null = element;
    while (node && node !== hero) {
      left += node.offsetLeft;
      top += node.offsetTop;
      node = node.offsetParent as HTMLElement | null;
    }
    return { left, top, right: left + element.offsetWidth, bottom: top + element.offsetHeight };
  };
  const measureHero = () => {
    const rect = hero.getBoundingClientRect();
    scrollTop = window.scrollY;
    scrollLeft = window.scrollX;
    heroDocTop = rect.top + scrollTop;
    heroDocLeft = rect.left + scrollLeft;
    cssWidth = Math.max(1, canvas.clientWidth);
    cssHeight = Math.max(1, canvas.clientHeight);
  };
  const measureText = () => {
    const heroHeight = canvas.offsetHeight;
    if (!textBlock || heroHeight <= 0) return;
    tones.measure();
    if (flakes && ledge) {
      const box = ledge.getBoundingClientRect();
      const origin = canvas.getBoundingClientRect();
      flakes.ledge(box.left - origin.left, box.top - origin.top, box.width, ledge.parentElement?.offsetHeight ?? 0);
    }
    const lines = [...hero.querySelectorAll<HTMLElement>(".hero-title .line > span")].filter((element) => !!element.offsetParent).map(untransformedBox);
    if (lines.length) {
      titleVeil.left = Math.min(...lines.map((box) => box.left));
      titleVeil.top = Math.min(...lines.map((box) => box.top));
      titleVeil.right = Math.max(...lines.map((box) => box.right));
      titleVeil.bottom = Math.max(...lines.map((box) => box.bottom));
    }
    const boxesOf = (selector: string): KeepOut[] =>
      [...hero.querySelectorAll<HTMLElement>(selector)].filter((element) => !!element.offsetParent && element.offsetWidth > 0).map(untransformedBox);
    downloads = boxesOf(DOWNLOAD_ROW);
    const copy = [...boxesOf(KEEP_OUT_COPY), ...downloads];
    const column = copy.length ? { left: 0, top: Math.min(...copy.map((box) => box.top)), right: Math.max(...copy.map((box) => box.right)), bottom: heroHeight } : null;
    const headBlock = hero.querySelector<HTMLElement>(".hero-head") ?? textBlock;
    const blockBottom = untransformedBox(headBlock).bottom;
    const shareRow = headBlock.querySelector<HTMLElement>(".send-more");
    const shareBottom = shareRow?.offsetParent ? untransformedBox(shareRow).bottom : 0;
    const clearEdge = shareBottom && blockBottom - shareBottom <= SHARE_ROW_SLACK ? shareBottom - SHARE_ROW_SLACK : blockBottom;
    const firstScreen = options.contained ? heroHeight : Math.min(heroHeight, window.innerHeight - Math.max(0, heroDocTop));
    const fold = { left: -Infinity, top: firstScreen, right: Infinity, bottom: Infinity };
    if (snow) mobFraming = null;
    if (!hero.querySelector("[data-delivery]")) gifts = undefined;
    else gifts ??= new GiftButtons([...hero.querySelectorAll<HTMLButtonElement>("[data-delivery]")], project);
    holiday = [...hero.querySelectorAll<HTMLButtonElement>("[data-surprise]")].map((button) => new HolidayProp(button, untransformedBox(button)));
    mobs.setKeepOut([...boxesOf(KEEP_OUT_TITLE), ...copy, fold], column);
    const next = { clear: clearEdge / heroHeight, horizon: (firstScreen * STACKED_HORIZON_SCREEN) / heroHeight };
    if (Math.abs(next.clear - stack.clear) < 0.002 && Math.abs(next.horizon - stack.horizon) < 0.002) return;
    stack = next;
    framing = frameFor(canvas.width / Math.max(1, canvas.height), stack.clear, stack.horizon);
  };
  let visibilityObserver: IntersectionObserver | null = null;
  let coveredTop = -1;
  const observeVisibility = () => {
    const covered = Math.round((bar?.offsetHeight ?? 0) + SLIVER_PX);
    if (covered === coveredTop) return;
    coveredTop = covered;
    visibilityObserver?.disconnect();
    visibilityObserver = new IntersectionObserver(
      (entries) => {
        heroVisible = entries[entries.length - 1].isIntersecting;
        if (heroVisible) {
          wake();
        } else {
          cancelAnimationFrame(raf);
          raf = 0;
          clearTimeout(ambientTimer);
          ambientTimer = 0;
          pause();
        }
      },
      { rootMargin: `-${covered}px 0px 0px 0px` },
    );
    visibilityObserver.observe(hero);
  };
  const resizeObserver = new ResizeObserver(() => {
    measureHero();
    measureText();
    observeVisibility();
    needsRender = true;
    wake();
  });

  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);
  document.addEventListener("visibilitychange", onVisibility);
  resizeObserver.observe(canvas);
  if (textBlock) resizeObserver.observe(textBlock);
  if (ledge) resizeObserver.observe(ledge);
  observeVisibility();
  const onSurprise = (event: Event) => {
    if (!(event.target instanceof Element)) return;
    if (event.target.closest("[data-delivery]")) gifts?.hold();
    else if (!event.target.closest("[data-surprise]")) return;
    needsRender = true;
    markActive();
  };
  const listeners: [EventTarget, string, EventListener, AddEventListenerOptions][] = [
    [window, "scroll", onScroll, { passive: true }],
    [hero, "click", onSurprise, { passive: true }],
    [window, "pointerdown", onPointerDown as EventListener, { passive: false }],
    [window, "pointermove", onPointerMove as EventListener, { passive: true }],
    [window, "pointerup", onPointerUp as EventListener, { passive: true }],
    [window, "pointercancel", onPointerCancel as EventListener, { passive: true }],
    [hero, "lostpointercapture", onLostPointerCapture as EventListener, { passive: true }],
    [window, "blur", onWindowBlur, { passive: true }],
    [window, "focus", onWindowFocus, { passive: true }],
    [document.documentElement, "pointerleave", onPointerLeave, { passive: true }],
    [hero, "touchstart", onTouchStart as EventListener, { passive: false }],
    [hero, "touchmove", onTouchMove as EventListener, { passive: false }],
    [hero, "touchend", onTouchEnd as EventListener, { passive: true }],
    [hero, "touchcancel", onTouchCancel as EventListener, { passive: true }],
  ];
  for (const [target, type, listener, opts] of listeners) target.addEventListener(type, listener, opts);

  measureHero();
  measureText();
  startCompile();
  wake();

  return {
    travelTo,
    measureText() {
      measureText();
      needsRender = true;
      wake();
    },
    dispose() {
      gifts?.sync();
      if (floe) {
        floe.hidden = true;
        floe.onclick = null;
      }
      cancelAnimationFrame(raf);
      raf = 0;
      clearTimeout(ambientTimer);
      ambientTimer = 0;
      phase = "failed";
      if (activeDrag && !activeDrag.touch) releaseCapture(activeDrag.pointerId);
      if (pendingDrag && !pendingDrag.touch) releaseCapture(pendingDrag.pointerId);
      activeDrag = null;
      pendingDrag = null;
      pointer.drag = null;
      clearGlobalDragStyles();
      setCursor("");
      resizeObserver.disconnect();
      visibilityObserver?.disconnect();
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      document.removeEventListener("visibilitychange", onVisibility);
      for (const [target, type, listener] of listeners) target.removeEventListener(type, listener);
      delete hero.dataset.brushing;
      cap?.removeAttribute("d");
      spill?.removeAttribute("d");
      snow?.dispose(gl);
      charge?.dispose();
      tones.reset();
      releaseTargets();
      releaseCellTable();
      releaseTable(bladeTable);
      bladeTable = null;
      releaseTable(bladeState);
      bladeState = null;
      releaseTable(groundTable);
      groundTable = null;
      if (inFlight) gl.deleteSync(inFlight);
      inFlight = null;
    },
  };
}
