import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../../../scripts/lib/gpui-source.mjs";

const versionIn = (path, name) => {
  const value = new RegExp(`\\bconst ${name}(?:: u64)? = (\\d+);`).exec(read(path))?.[1];
  assert.ok(value, `${path} declares ${name}`);
  return Number(value);
};

test("the app and the ardia command in this repo accept each other's control protocol", () => {
  const app = "crates/app/src/control_protocol.rs";
  const cli = "plugins/cli/ts/src/protocol.ts";
  assert.ok(versionIn(cli, "PROTOCOL") >= versionIn(app, "MIN_CLIENT_PROTOCOL"), "the app refuses this command: raise PROTOCOL in protocol.ts with it");
  assert.ok(versionIn(app, "PROTOCOL") >= versionIn(cli, "MIN_APP_PROTOCOL"), "the command refuses this app: raise PROTOCOL in control_protocol.rs with it");
});
