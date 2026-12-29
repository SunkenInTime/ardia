import { type Command, serveCommand } from "./cli-command.ts";

export async function serve(command: Command): Promise<number> {
  if (command.group === "config") {
    const { runConfig } = await import("./config-cli.ts");
    return serveCommand(command, (args, io) => runConfig(command.verb, args, io));
  }
  if (command.group === "theme") {
    const { runTheme } = await import("./theme-cli.ts");
    return serveCommand(command, (args, io) => runTheme(command.verb, args, io));
  }
  const { runPlugins } = await import("./plugins-cli.ts");
  return serveCommand(command, (args, io) => runPlugins(command.verb, args, io));
}
