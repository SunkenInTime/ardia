import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const pickHost = join(dirname(fileURLToPath(import.meta.url)), "pick-host");
const scratch = mkdtempSync(join(tmpdir(), "pick-host-test-"));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const stubs = join(scratch, "bin");
mkdirSync(stubs);
const stub = (name, body) => {
  writeFileSync(join(stubs, name), `#!/bin/bash\n${body}\n`);
  chmodSync(join(stubs, name), 0o755);
};
stub(
  "ssh",
  String.raw`if [[ $1 == -G ]]; then echo "hostname 192.0.2.250"; exit 0; fi
for arg; do host=$probe; probe=$arg; done
[[ -n $STUB_PROBED ]] && echo "$host" >> "$STUB_PROBED"
sleep 0.5
STUB_HOST=$host exec bash -c "$probe"`,
);
stub("uptime", "echo '10:00  up 1 day, 2 users, load averages: 1.00 1.00 1.00'");
stub("df", String.raw`printf 'Filesystem 1G-blocks Used Available Capacity Mounted\n/dev/disk3s5 1000 500 400 50%% /\n'`);
stub("sysctl", "echo 10");
stub("pmset", `echo "Now drawing from 'AC Power'"`);
stub(
  "scutil",
  String.raw`echo 'IPv4 network interface information'
if [[ " $STUB_NO_IPV4 " == *" $STUB_HOST "* ]]; then echo '   No IPv4 states found'; else echo '     en0 : flags      : 0x5 (IPv4,DNS)'; fi
echo 'REACH : flags 0x00000002 (Reachable)'`,
);
writeFileSync(join(stubs, "timeout"), "#!/bin/bash\nshift\nexec \"$@\"\n");
chmodSync(join(stubs, "timeout"), 0o755);

const run = (reservations, extra = {}) =>
  new Promise((resolve) => {
    const env = { ...process.env, PATH: `${stubs}:${process.env.PATH}`, PICK_HOSTS: "h1 h2", PICK_HOST_RESERVATIONS: reservations, ...extra };
    for (const [name, value] of Object.entries(env)) if (value === undefined) delete env[name];
    const child = spawn(pickHost, [], { env });
    let out = "";
    child.stdout.on("data", (chunk) => (out += chunk));
    child.on("close", (status) => resolve({ status, host: out.trim() }));
  });

test("two callers started together on one Mac reserve different hosts", async () => {
  const reservations = join(scratch, "reservations");
  const picks = await Promise.all([run(reservations), run(reservations)]);
  assert.deepEqual(picks.map((p) => p.status), [0, 0]);
  assert.deepEqual(picks.map((p) => p.host).sort(), ["h1", "h2"]);
  assert.deepEqual(readFileSync(reservations, "utf8").trim().split("\n").map((line) => line.split(" ")[0]).sort(), ["h1", "h2"]);
});

test("a host whose IPv4 dropped is skipped even when it is the least loaded", async () => {
  const pick = await run(join(scratch, "reservations-ipv4"), { STUB_NO_IPV4: "h1" });
  assert.equal(pick.status, 0);
  assert.equal(pick.host, "h2");
});

test("the default candidates probe mbp1, then the mini2 workhorse, then mini", async () => {
  const probed = join(scratch, "probed");
  const pick = await run(join(scratch, "reservations-default"), { PICK_HOSTS: undefined, STUB_PROBED: probed });
  assert.equal(pick.status, 0);
  assert.equal(pick.host, "mbp1");
  assert.deepEqual(readFileSync(probed, "utf8").trim().split("\n"), ["mbp1", "mini2", "mini"]);
});
