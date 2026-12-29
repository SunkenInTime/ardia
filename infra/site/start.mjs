import { spawn } from "node:child_process";

for (const signal of ["SIGTERM", "SIGINT", "SIGQUIT"]) process.on(signal, () => stop(0));

const [entrypoint, ...args] = process.argv.slice(2);
const nginx = spawn(entrypoint, args, { stdio: "inherit" });
const server = spawn(process.execPath, ["server.mjs", "--host", "127.0.0.1", "--port", "4319"], {
  stdio: "inherit",
  uid: process.getuid() || 65534,
  gid: process.getgid() || 65534,
});

let stopping = false;
function stop(code) {
  if (stopping) return;
  stopping = true;
  process.exitCode = code;
  nginx.kill(code ? "SIGTERM" : "SIGQUIT");
  server.kill("SIGTERM");
  setTimeout(() => {
    nginx.kill("SIGKILL");
    server.kill("SIGKILL");
  }, 5000).unref();
}

for (const child of [nginx, server]) {
  child.on("error", (error) => {
    console.error(error);
    stop(1);
  });
  child.once("exit", () => stop(1));
}
