import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const sources = () => rust(app).map((path) => [path, production(read(path))]);

test("every program on the Windows control pipe goes through the doorbell's admission (#8065)", () => {
  const pipe = production(read(`${app}/ipc_pipe.rs`));
  const serve = functionBody(pipe, "serve");
  const admitted = serve.indexOf(".admit_control_peer(connection, &pipe, &shared.stop)");
  assert.ok(admitted >= 0 && admitted < serve.indexOf("serve_connection("), "nothing is served before it is admitted");
  assert.match(serve, /if let Err\(refused\) = admitted \{[\s\S]*?return settled\(\);\s*\}/);
  const loop = functionBody(pipe, "serve_connection");
  assert.match(loop, /pipe\.lease\([\s\S]*control_time_left\(connection\)/, "reads and writes both ask how long the approval has left");
  assert.match(loop, /control_may_run\(connection\)[\s\S]*match read_line\(&mut reader, &mut line\) \{\s*Ok\(true\) if !may_run\(\) => return,/, "a line sent after an approval ended is never run");
});

test("only the doorbell's admission lets a control connection in, on every system (#8065)", () => {
  const callers = sources().filter(([, text]) => /\.register_live\(/.test(text)).map(([path]) => path);
  assert.deepEqual(callers, [`${app}/control_doorbell/admission.rs`]);
  for (const [path, text] of sources()) assert.doesNotMatch(text, /admit_same_user_peer/, path);
});

test("Windows identifies a pipe client by the file it runs, never by the stub (#8065)", () => {
  assert.match(read(`${app}/platform/windows.rs`), /#\[path = "\.\.\/control_peer\/windows\.rs"\]\s*pub\(crate\) mod control_peer;/);
  const peer = production(read(`${app}/control_peer/windows.rs`));
  assert.match(functionBody(peer, "peer_token"), /GetNamedPipeClientProcessId\(/);
  assert.match(functionBody(production(read(`${app}/control_doorbell/admission/windows.rs`)), "own_launch"), /launch_only: true/, "a file put at Ardia's own path can only open links");
  assert.match(read(`${app}/platform/windows.rs`), /#\[path = "\.\.\/ipc\/platform\/linux\.rs"\]\s*pub\(crate\) mod ipc_launch;/);
  const pinned = functionBody(peer, "pinned_image");
  assert.match(pinned, /is_really_at\(&file, &path\)/, "a swapped folder can't lend its file");
  assert.match(pinned, /!on_a_local_drive\(&path\)\s*\{\s*return None;[\s\S]*\.open\(&path\)/, "a stalled share never holds up the quit");
  assert.match(pinned, /\.share_mode\(FILE_SHARE_READ\)/, "nobody can replace the file while it is hashed");
  assert.equal(pinned.match(/process_image\(pid\)/g)?.length, 2, "the process still names that file once it is open");
  assert.match(functionBody(peer, "resolve"), /pinned_image\(pid\)[\s\S]*fingerprint\([\s\S]*if !alive\(token\) \{\s*return ControlPeer::unknown/);
  assert.match(functionBody(production(read(`${app}/control_doorbell/transport/peers/windows.rs`)), "identify"), /peer_token\(pipe\)\?[\s\S]*resolve\(&token/);
});
