import { list, kill } from "ardia/process";
import { fired } from "ardia/shortcuts";

fired.on((event: { command: string }) => {
  if (event.command !== "opencode-sidechat.stop") return;
  for (const running of list()) kill(running.id, "term").catch(() => {});
});
