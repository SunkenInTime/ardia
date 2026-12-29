import raw from "./bench.json";
import { loadColor } from "./loadColor";
import { isOutdatedByTabProcesses, isStillAhead } from "./tabProcesses";

export type Browser = "ardia" | "helium" | "dia";
export type Reading = { browser: Browser; name: string; value: number; ratio: number };
export type Part = { id: "memory" | "cpu" | "screen" | "power"; readings: Record<Browser, Reading>; holds: boolean };

export const browsers: { id: Browser; name: string }[] = [
  { id: "ardia", name: "Ardia" },
  { id: "helium", name: "Helium" },
  { id: "dia", name: "Dia" },
];

const rows = raw.rows as { id: string; browsers: Record<string, { median: number | null; version?: string | null }> }[];

function part(id: Part["id"], row: string): Part {
  const found = rows.find((candidate) => candidate.id === row);
  const value = (browser: Browser) => {
    const median = found?.browsers[browser]?.median;
    if (typeof median !== "number") throw new Error(`bench.json has no ${browser} figure for ${row}`);
    return median;
  };
  const ours = value("ardia");
  const readings = Object.fromEntries(
    browsers.map(({ id: browser, name }) => [browser, { browser, name, value: value(browser), ratio: value(browser) / ours }]),
  ) as Part["readings"];
  const rivals = browsers.filter(({ id: browser }) => browser !== "ardia").map(({ id: browser }) => readings[browser].ratio);
  return { id, readings, holds: !isOutdatedByTabProcesses(row, found?.browsers.ardia?.version ?? raw.browsers.ardia.version) && isStillAhead(rivals) };
}

export const memory = part("memory", "memory-20");
export const cpu = part("cpu", "idle-wakeups-20");
export const screen = part("screen", "launch-window");
export const power = part("power", "power-video");

export const times = (ratio: number) => {
  const floored = ratio >= 10 ? Math.floor(ratio) : Math.floor(ratio * 10 + 1e-9) / 10;
  return `${floored}×`;
};
export const chip = 64;
export const chips = 16;
export const contacts = 49;

export type Fill = { share: number; color: string };

export const chipFills = (mebibytes: number): Fill[] =>
  Array.from({ length: chips }, (_, n) => ({
    share: Math.min(1, Math.max(0, mebibytes / chip - n)),
    color: loadColor(n / (chips - 1)),
  }));

type Machine = { model: string; chip: string };
const machineName = ({ model, chip }: Machine) => `${chip.replace("Apple ", "")} ${model.replace(/\s*\(.*\)$/, "")}`;
export const mac = machineName(raw.machine);

type PowerRow = { machine: Machine; browsers: Record<Browser, { version: string; min: number; max: number; measured: string }> };
const powerRow = (raw.rows as { id: string }[]).find(({ id }) => id === "power-video") as unknown as PowerRow;
export const spark = 20;
export const leastDrain = Math.floor(powerRow.browsers.dia.min / powerRow.browsers.ardia.max);
export const powerNote = {
  mac: machineName(powerRow.machine),
  month: new Date(`${powerRow.browsers.ardia.measured}T12:00:00Z`).toLocaleDateString("en-US", { month: "long", timeZone: "UTC" }),
  versions: browsers.map(({ id, name }) => `${name} ${powerRow.browsers[id].version}`).join(", "),
};
