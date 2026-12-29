import type { JsonObject, Value } from "./json.ts";
import { CliError } from "./util/exceptions.ts";
import { isDict, isList } from "./util/values.ts";

export type PluginReservations = {
  plugins: ReadonlySet<string>;
  programs: ReadonlyMap<string, string>;
};

const DEFAULT_OFFICIAL_PLUGINS: readonly string[] = ["cli", "apple-passwords"];
const DEFAULT_RESERVED_PROGRAMS: ReadonlyArray<readonly [string, string]> = [["ardia", "cli"]];

export function defaultReservations(): PluginReservations {
  return {
    plugins: new Set(DEFAULT_OFFICIAL_PLUGINS),
    programs: new Map(DEFAULT_RESERVED_PROGRAMS),
  };
}

export function officialFlagProblems(
  official: boolean,
  alwaysOn: boolean,
  autoInstall: boolean,
  isOfficial: boolean,
  allowOfficial: boolean,
): string[] {
  const problems: string[] = [];
  if (official && !isOfficial) {
    problems.push(allowOfficial ? "official is only for plugins Ardia's catalog lists" : "official is only for Ardia's official plugins");
  }
  if (alwaysOn && !isOfficial) {
    problems.push("alwaysOn is only for Ardia's official plugins");
  }
  if (autoInstall && !isOfficial) {
    problems.push("autoInstall is only for Ardia's official plugins");
  }
  return problems;
}

export function reservationsOf(rules: JsonObject): PluginReservations {
  const plugins = new Set(DEFAULT_OFFICIAL_PLUGINS);
  const programs = new Map(DEFAULT_RESERVED_PROGRAMS);
  const listed = rules.get("officialPlugins");
  if (listed !== undefined) {
    if (!isList(listed)) throw new CliError("plugin schema rules entry must be a list", 1, "invalid_value");
    for (const name of listed as Value[]) {
      if (typeof name === "string") plugins.add(name);
    }
  }
  const extra = rules.get("reservedPrograms");
  if (extra !== undefined) {
    if (!isDict(extra)) throw new CliError("plugin schema rules entry must be a JSON object", 1, "invalid_value");
    for (const [program, owner] of extra) {
      if (typeof owner !== "string") throw new CliError("plugin schema reservedPrograms entry must be a string", 1, "invalid_value");
      programs.set(program, owner);
      plugins.add(owner);
    }
  }
  return { plugins, programs };
}
