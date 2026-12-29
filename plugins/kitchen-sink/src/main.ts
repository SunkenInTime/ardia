import { message, connected, reply, broadcast } from "ardia/extensions";
import { apply } from "ardia/theme";
import { command } from "ardia/chrome";
import { answerFor, nextTheme, SINK_THEME } from "./sink";
import type { BridgeMessage } from "./sink";

let theme: string | null = SINK_THEME;

message.on((event: BridgeMessage) => {
  if (event.requestId === null) return;
  try {
    reply(event.client, event.requestId, answerFor(event));
  } catch {}
});

connected.on(() => {
  try {
    broadcast("highlight", { color: "#ff6b35" });
  } catch {}
});

command.on((event: { command: string }) => {
  if (event.command === "kitchen-sink.theme") {
    theme = nextTheme(theme);
    apply(theme);
  } else if (event.command === "kitchen-sink.ping") {
    broadcast("ping", { at: Date.now() });
  }
});
