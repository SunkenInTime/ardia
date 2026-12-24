import rawBench from "./bench.json";
import { computerUse } from "./computerUse";
import { isOutdatedByTabProcesses } from "./tabProcesses";

type RawEntry = {
  name: string;
  version?: string | null;
  chromium?: string | null;
  median: number | null;
  min?: number | null;
  max?: number | null;
  n?: number | null;
};

type RawRow = {
  id: string;
  label: string;
  unit: string;
  lowerIsBetter: boolean;
  browsers: Record<string, RawEntry>;
};

export type CompareRow = {
  id: string;
  label: string;
  unit: string;
  lowerIsBetter: boolean;
  ardia: number;
  rival: number | null;
  ardiaWins: boolean;
  deltaText: string;
  ardiaText: string;
  rivalText: string;
  runs: number;
};

const fmtNum = (n: number) => {
  const decimals = Math.abs(n) >= 100 ? 0 : Math.abs(n) >= 1 ? 1 : 2;
  return n.toLocaleString("en-US", { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
};

export const fmtMetric = (n: number, unit: string) => (unit === "%" ? `${fmtNum(n)}%` : `${fmtNum(n)} ${unit}`);

function deltaLabel(ardia: number, rival: number, unit: string, lowerIsBetter: boolean, label: string) {
  const ardiaBetter = lowerIsBetter ? ardia < rival : ardia > rival;
  const ratio = ardiaBetter
    ? lowerIsBetter
      ? rival / ardia
      : ardia / rival
    : lowerIsBetter
      ? ardia / rival
      : rival / ardia;
  const lower = `${label} ${unit}`.toLowerCase();
  const isPower = /power|energy/.test(lower) || /^m?w$/i.test(unit);
  const isWake = /wake/.test(lower);
  const isCpu = /cpu/.test(lower) || unit === "%";
  const isMem = /mem|ram|rss|footprint/.test(lower) || /^[kmg]i?b$/i.test(unit);
  const speed = !isPower && !isWake && !isCpu && !isMem && (!lowerIsBetter || /^(ms|s|sec|µs|us)$/i.test(unit));
  const noun = isPower ? "power" : isWake ? "wakeups" : isCpu ? "CPU" : isMem ? "memory" : speed ? "faster" : "lower";
  if (ratio >= 1.5) {
    const mult = ratio >= 10 ? Math.round(ratio).toString() : (Math.floor(ratio * 10 + 1e-9) / 10).toFixed(1).replace(/\.0$/, "");
    if (speed) return ardiaBetter ? `${mult}× faster` : `${mult}× slower`;
    return ardiaBetter ? `${mult}× less ${noun}` : `${mult}× more ${noun}`;
  }
  const pct = Math.round((speed ? ratio - 1 : 1 - 1 / ratio) * 100);
  if (pct < 1) return "Dead even";
  if (speed) return ardiaBetter ? `${pct}% faster` : `${pct}% slower`;
  return ardiaBetter ? `${pct}% less ${noun}` : `${pct}% more ${noun}`;
}

export function compareAgainst(rivalKey: "dia" | "helium" | "chrome"): {
  date: string;
  machine: string;
  ardiaVersion: string;
  rivalName: string;
  rivalVersion: string;
  rows: CompareRow[];
  wins: number;
  total: number;
} {
  const rowsData = rawBench.rows as unknown as RawRow[];
  const m = rawBench.machine;
  const machine = `${m.model}, ${m.chip}, ${m.ram}, macOS ${m.macOS}`;
  const browsers = rawBench.browsers as Record<string, { name: string; version: string; chromium: string }>;
  const ardiaMeta = browsers.ardia;
  const rivalMeta = browsers[rivalKey];
  const rows: CompareRow[] = [];

  for (const row of rowsData) {
    const a = row.browsers.ardia;
    const r = row.browsers[rivalKey];
    if (!a || typeof a.median !== "number") continue;
    if (!r) continue;
    if (isOutdatedByTabProcesses(row.id, a.version ?? ardiaMeta.version)) continue;
    if (typeof r.median !== "number") {
      rows.push({
        id: row.id,
        label: row.label,
        unit: row.unit,
        lowerIsBetter: row.lowerIsBetter,
        ardia: a.median,
        rival: null,
        ardiaWins: true,
        deltaText: `${rivalMeta.name} did not complete`,
        ardiaText: fmtMetric(a.median, row.unit),
        rivalText: "—",
        runs: a.n ?? 0,
      });
      continue;
    }
    const ardiaWins = row.lowerIsBetter ? a.median <= r.median : a.median >= r.median;
    rows.push({
      id: row.id,
      label: row.label,
      unit: row.unit,
      lowerIsBetter: row.lowerIsBetter,
      ardia: a.median,
      rival: r.median,
      ardiaWins,
      deltaText: deltaLabel(a.median, r.median, row.unit, row.lowerIsBetter, row.label),
      ardiaText: fmtMetric(a.median, row.unit),
      rivalText: fmtMetric(r.median, row.unit),
      runs: Math.min(a.n ?? 0, r.n ?? 0),
    });
  }

  return {
    date: rawBench.date,
    machine,
    ardiaVersion: `Ardia ${ardiaMeta.version} (Chromium ${ardiaMeta.chromium})`,
    rivalName: rivalMeta.name,
    rivalVersion: `${rivalMeta.name} ${rivalMeta.version} (Chromium ${rivalMeta.chromium})`,
    rows,
    wins: rows.filter((r) => r.ardiaWins).length,
    total: rows.length,
  };
}

export function agentBenchSummary() {
  return computerUse.charts.map((chart) => {
    const ardia = chart.series.find((s) => s.side === "ardia")!;
    const aside = chart.series.find((s) => s.side === "aside")!;
    const opencode = chart.series.find((s) => s.side === "opencode")!;
    return {
      agent: chart.agent,
      ardia: ardia.total,
      aside: aside.total,
      opencode: opencode.total,
    };
  });
}

export const benchHeadlineRow = (id: string) => {
  const rowsData = rawBench.rows as unknown as RawRow[];
  return rowsData.find((r) => r.id === id);
};
