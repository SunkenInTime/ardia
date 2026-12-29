import { cases, outcomeOf } from "./early-exit-cases.ts";

const fromTimer = (work: () => Promise<string>) => new Promise<string>((resolve) => setTimeout(() => resolve(outcomeOf(work)), 0));
const outcomes: [string, string][] = [];
for (const [name, work] of cases) outcomes.push([name, await fromTimer(work)]);
console.log(JSON.stringify(outcomes));
process.exit(0);
