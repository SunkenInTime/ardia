import { JOB_ARGUMENT } from "./flush-argument.ts";

if (process.argv[2] === JOB_ARGUMENT) {
  const { runJobCommand } = await import("./proc/job-command.ts");
  process.exitCode = await runJobCommand(process.argv[3], process.argv.slice(4));
} else await import("./main.ts");
