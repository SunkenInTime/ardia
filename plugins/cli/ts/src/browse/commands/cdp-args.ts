import type { Flags } from "./parse.ts";

export const CDP_METHOD = /^[A-Z][A-Za-z0-9]*\.[a-z][A-Za-z0-9]*$/u;
export const CDP_USAGE =
  "cdp <Domain.method> [--params <json>|-] [--param k=v | k:=json] [--target browser|<tab>] [--cdp-session <sessionId>] [--timeout 30s]";
export const CDP_SUBCOMMANDS = ["events", "wait", "session", "reset"] as const;
export type CdpSubcommand = "call" | (typeof CDP_SUBCOMMANDS)[number];
export const CDP_SUBCOMMAND_USAGE: Readonly<Record<CdpSubcommand, string>> = {
  call: CDP_USAGE,
  events: "cdp events [--target browser|<tab>] [--cdp-session <sessionId>] [--match <pattern>] [--limit 100] [--since <seq>] [--clear]",
  wait: "cdp wait <Domain.event|Domain.*> [--target browser|<tab>] [--cdp-session <sessionId>] [--since <seq>] [--timeout 10s]",
  session: "cdp session [--target browser|<tab>]",
  reset: "cdp reset [--target browser|<tab>]",
};
export const CDP_SUBCOMMAND_FLAGS: Readonly<Record<CdpSubcommand, Flags>> = {
  call: { "--params": "value", "--param": "multi", "--target": "value", "--cdp-session": "value", "--timeout": "value" },
  events: { "--target": "value", "--cdp-session": "value", "--match": "value", "--limit": "value", "--since": "value", "--clear": "bool" },
  wait: { "--target": "value", "--cdp-session": "value", "--since": "value", "--timeout": "value" },
  session: { "--target": "value" },
  reset: { "--target": "value" },
};
export const CDP_FLAGS: Flags = Object.assign({}, ...Object.values(CDP_SUBCOMMAND_FLAGS)) as Flags;

export const LISTENING_CDP: ReadonlySet<CdpSubcommand> = new Set(["events", "wait", "session"]);

function subcommandNamed(token: string | undefined): CdpSubcommand {
  return token !== undefined && (CDP_SUBCOMMANDS as readonly string[]).includes(token) ? (token as CdpSubcommand) : "call";
}

export function cdpSubcommand(argv: readonly string[]): CdpSubcommand {
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index] as string;
    if (token === "--") return subcommandNamed(argv[index + 1]);
    if (token.startsWith("-")) {
      const name = token.includes("=") ? token.slice(0, token.indexOf("=")) : token;
      if (CDP_FLAGS[name] !== undefined && CDP_FLAGS[name] !== "bool" && !token.includes("=")) index += 1;
      continue;
    }
    return subcommandNamed(token);
  }
  return "call";
}

export function missingOperand(argv: readonly string[]): string | null {
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index] as string;
    if (token === "--") return null;
    if (!token.startsWith("--") || token.includes("=") || CDP_FLAGS[token] === undefined || CDP_FLAGS[token] === "bool") continue;
    const operand = argv[index + 1];
    if (operand === undefined) return token;
    const operandName = operand.includes("=") ? operand.slice(0, operand.indexOf("=")) : operand;
    if (operand.startsWith("--") && (CDP_FLAGS[operandName] !== undefined || token === "--match")) return token;
    index += 1;
  }
  return null;
}

export function listensOnly(argv: readonly string[]): boolean {
  return LISTENING_CDP.has(cdpSubcommand(argv));
}
