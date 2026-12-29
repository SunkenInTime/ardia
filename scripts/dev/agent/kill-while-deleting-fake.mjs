#!/usr/bin/env node
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as wait } from "node:timers/promises";

const faults = (process.env.FAKE_ARDIA ?? "").split(",");
const data = process.env.ARDIA_DATA_DIR;
const chromium = join(data, "Chromium");
const file = join(data, "session.json");
const state = JSON.parse(readFileSync(file, "utf8"));
const deletionAsked = join(data, "deletion-asked");
if (existsSync(deletionAsked)) {
  if (faults.includes("loses-history") && state.profiles.gone) rmSync(join(chromium, "Profile gone", "History"), { force: true });
  if (faults.includes("loses-container") && state.profiles.guest) state.profiles.guest.containers = [];
}
const tabs = [];
let open = 1;
let saves = 0;

const folderOf = (id) => join(chromium, `Profile ${state.profiles[id]?.dataId ?? id}`);
const boxOf = (folder, box) => join(folder, "Storage", "ext", `ardia-container-${box}`, "def");
function database(folder, name, sql, run) {
  mkdirSync(folder, { recursive: true });
  const made = new DatabaseSync(join(folder, name));
  made.exec(sql);
  run(made);
  made.close();
}
async function save() {
  const staged = join(data, `.session.json.${process.pid}.${saves += 1}.tmp`);
  writeFileSync(staged, JSON.stringify(state));
  await wait(40);
  renameSync(staged, file);
}
async function removeFolder(folder) {
  if (!existsSync(folder)) return;
  for (const one of readdirSync(folder, { recursive: true, withFileTypes: true }).filter((entry) => entry.isDirectory() && entry.parentPath.endsWith("Made up"))) {
    rmSync(join(one.parentPath, one.name), { recursive: true, force: true });
    await wait(5);
  }
  await wait(40);
  rmSync(folder, { recursive: true, force: true });
}
async function removeNoted() {
  for (const note of [...(state.profileDataToDelete ?? [])]) {
    const folder = join(chromium, `Profile ${note.data}`);
    if (note.wholeFolder) await removeFolder(folder);
    else for (const box of note.containers) {
      rmSync(join(boxOf(folder, box), "Cookies"), { force: true });
      await wait(120);
    }
    state.profileDataToDelete = state.profileDataToDelete.filter((one) => one !== note);
    await save();
  }
}
async function remove(id) {
  writeFileSync(deletionAsked, "");
  if (faults.includes("saves-first")) {
    const { [id]: gone, ...profiles } = state.profiles;
    const note = { profile: id, data: gone.dataId ?? id, name: gone.name, wholeFolder: !gone.dataId, containers: gone.containers.map((box) => box.id) };
    Object.assign(state, { profiles, closedWindows: [], profileDataToDelete: [note] });
    await save();
    writeFileSync(join(data, "dialog.json"), "{}");
    await wait(100_000);
  }
  writeFileSync(join(data, "dialog.json"), "{}");
  if (readFileSync(join(data, "dialog.json.pick"), "utf8") !== "confirm") return { deleted: false };
  const { dataId, containers } = state.profiles[id];
  const note = { profile: id, data: dataId ?? id, name: state.profiles[id].name, wholeFolder: !dataId, containers: containers.map((box) => box.id) };
  await wait(80);
  if (faults.includes("data-first")) {
    const folder = folderOf(id);
    if (dataId) for (const box of note.containers) rmSync(join(boxOf(folder, box), "Cookies"), { force: true });
    else await removeFolder(folder);
    await wait(200);
  }
  if (faults.includes("neighbour")) writeFileSync(join(folderOf("neighbour"), "touched"), "");
  delete state.profiles[id];
  state.closedWindows = [];
  if (!faults.includes("forgets")) state.profileDataToDelete = [...(state.profileDataToDelete ?? []), note];
  if (faults.includes("keeps-name")) writeFileSync(join(data, "names.json"), note.name);
  await save();
  await wait(faults.includes("forgets") ? 100_000 : 40);
  await removeNoted();
  return { deleted: true };
}

const STARTING = { code: "failed", message: "Ardia didn't answer in time; the request may still run." };
let starting = true;

const methods = {
  hello: () => {
    if (starting) {
      starting = false;
      throw STARTING;
    }
    return { app: "Ardia" };
  },
  status: () => ({ started: true, windows: open }),
  "profiles.list": () => Object.values(state.profiles).map(({ id, name }) => ({ id, name })),
  "windows.create": async ({ profile, url, container }) => {
    const page = await fetch(url);
    const folder = folderOf(profile);
    const cookie = page.headers.get("set-cookie").split("=")[0];
    database(container ? boxOf(folder, container) : folder, "Cookies", "create table if not exists cookies (name text)", (made) => made.prepare("insert into cookies values (?)").run(cookie));
    database(folder, "History", "create table if not exists urls (url text)", (made) => made.prepare("insert into urls values (?)").run(url));
    tabs.push({ url, title: new URL(url).pathname.slice(1), loading: false });
    open += 1;
    return { id: `w${open}` };
  },
  list_tabs: () => tabs,
  "windows.close": () => { open -= 1; return {}; },
  "profiles.delete": ({ profile }) => remove(profile),
};

const path = join(data, "ArdiaControl.sock");
rmSync(path, { force: true });
net.createServer((socket) => {
  socket.on("error", () => {});
  let text = "";
  socket.on("data", (chunk) => {
    const lines = (text + chunk).split("\n");
    text = lines.pop();
    for (const line of lines) {
      const { id, method, params } = JSON.parse(line);
      if (method === "quit") {
        writeFileSync(file, JSON.stringify(state));
        if (faults.includes("crashes") && data.includes("/restarts/")) process.kill(process.pid, "SIGKILL");
        process.exit(0);
      }
      new Promise((done) => done(methods[method](params))).then(
        (result) => socket.write(`${JSON.stringify({ id, result })}\n`),
        (problem) => {
          if (problem !== STARTING) throw problem;
          socket.write(`${JSON.stringify({ id, error: STARTING })}\n`);
        },
      );
    }
  });
}).listen(path);
if (faults.includes("opens-neighbour") && existsSync(folderOf("neighbour"))) writeFileSync(join(folderOf("neighbour"), "LOG"), String(process.pid));
if (existsSync(chromium)) removeNoted();
