import { realWorldBench as bench } from "./realWorldBench";

export type Tool = "ardia" | "aside" | "ego";

const toolOf = (name: string): Tool => (name.startsWith("Ardia") ? "ardia" : name.startsWith("Aside") ? "aside" : "ego");
const shortModel = (model: string) => model.replace(/^(?:GPT-|Gemini )(\S+) (\S+)/, "$2 $1");
const atLeast = (lowerBound: boolean) => (lowerBound ? "≥" : "");

export const liveTasks = bench.tasks;
export const matchups = bench.runs.map(({ protocol, model, results }) => {
  const tools = results.map((r) => ({
    name: r.name,
    tool: toolOf(r.name),
    passes: r.passes,
    score: r.score,
    scoreText: `${r.score.toFixed(1)}%`,
    tokens: r.tokens,
    tokensText: `${atLeast(r.lowerBound)}${r.tokens / 1000}k`,
    totalText: `${atLeast(r.lowerBound)}${((r.tokens * r.passes) / 1e6).toFixed(2)}M`,
    timeText: "medianSeconds" in r ? `${r.medianSeconds} s` : "Not reported",
  }));
  return { protocol, model, shortModel: shortModel(model), brand: model.startsWith("GPT") ? ("codex" as const) : ("antigravity" as const), tools };
});

const [, cli] = bench.runs;
const [ardiaCli, egoLite] = cli.results;
export const cliOverlap = [
  { label: "Both finished", count: cli.sharedPasses },
  { label: "Only Ardia finished", count: ardiaCli.passes - cli.sharedPasses },
  { label: "Only Ego Lite finished", count: egoLite.passes - cli.sharedPasses },
  { label: "Neither finished", count: bench.tasks - ardiaCli.passes - egoLite.passes + cli.sharedPasses },
];
