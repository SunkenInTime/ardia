import assert from "node:assert/strict";
import { once } from "node:events";
import { createConnection } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { CONTROL_PROTOCOL, SOCKET_NAME } from "../../../../../scripts/dev/agent/film-flow-lib.mjs";
import { CHROME_PRESETS, kitchen, studio, editorial } from "../workspaces.mjs";
import { apply } from "./cli-tabs.mjs";

export default {
  spaces: [kitchen, studio, editorial],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.4,
  clipAlt: "Switching to Pantry Index triggers a tab activation event. A listener pins the selected recipe reference to the sidebar.",
  async setup({ instance, call, sleep }) {
    for (const tab of ["pantry", "bread"]) {
      await call("activate_tab", { tab });
      await sleep(580);
    }
    return { socketPath: join(instance.data, SOCKET_NAME) };
  },
  async act({ call, socketPath, move, sleep, width, sidebar }) {
    const socket = createConnection(socketPath);
    const lines = createInterface({ input: socket });
    const messages = lines[Symbol.asyncIterator]();
    const read = async () => {
      const { value, done } = await messages.next();
      assert.ok(!done, "Event stream closed");
      return JSON.parse(value);
    };
    const request = async (id, method, params) => {
      socket.write(JSON.stringify({ id, method, params }) + "\n");
      const reply = await read();
      assert.equal(reply.id, id);
      assert.ok(reply.result, JSON.stringify(reply.error));
      return reply.result;
    };
    try {
      socket.setTimeout(3500, () => socket.destroy());
      await once(socket, "connect");
      await request(1, "hello", { protocol: CONTROL_PROTOCOL });
      const subscribed = await request(2, "subscribe", { events: ["tab.activated"] });
      assert.equal(subscribed.ok, true);
      await move(width - sidebar - 174, 516);
      await sleep(530);
      await move(width - 116, 312, 670);
      await call("activate_tab", { tab: "pantry" });
      const event = await read();
      assert.equal(event.event, "tab.activated");
      assert.equal(event.data.tabId, "pantry");
      await sleep(740);
      await apply(call, { op: "tab.pin", tabs: [event.data.tabId], as: "row" });
      await move(width - 102, 208, 700);
      assert.equal((await call("tabs.get", { tab: event.data.tabId })).pinned, "row");
      await sleep(1060);
      await move(width - sidebar - 174, 516, 610);
      await sleep(610);
    } finally {
      lines.close();
      socket.destroy();
    }
  },
};
