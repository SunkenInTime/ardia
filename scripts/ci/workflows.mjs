import { readFileSync, readdirSync } from "node:fs";
import { requirePackage } from "../lib/packages.cjs";

const { parse } = requirePackage("yaml");
const directory = new URL("../../.github/workflows/", import.meta.url);
export const readYaml = (path) => parse(readFileSync(new URL(path, directory), "utf8"), { merge: true });
export const workflows = Object.fromEntries(
  readdirSync(directory).filter((file) => /\.ya?ml$/.test(file)).map((file) => [file.replace(/\.ya?ml$/, ""), readYaml(file)]),
);
export const jobs = Object.entries(workflows).flatMap(([name, workflow]) =>
  Object.entries(workflow.jobs).map(([id, job]) => ({ name, id, job })),
);
