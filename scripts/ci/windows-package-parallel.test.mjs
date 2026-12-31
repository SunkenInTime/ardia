import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { isAlive } from "../lib/pid.mjs";
import { STUCK } from "../lib/stuck.mjs";
import { workflows } from "./workflows.mjs";

const { package: packaging, sign } = workflows["_os-windows"].jobs;
const fetchStep = packaging.steps.find(({ run }) => run?.includes("fetch-engine.ps1"));
const packageStep = packaging.steps.find(({ name }) => name === "Assemble and create installers");
const RUNNER = "scripts/build/windows/side-by-side.ps1";
const root = fileURLToPath(new URL("../../", import.meta.url));
const pwsh = { skip: spawnSync("pwsh", ["-v"]).error && "needs pwsh" };

const meet = (name) => `
Set-Content "${name}-$Cpu.here" ""
$other = if ($Cpu -eq "x64") { "arm64" } else { "x64" }
$until = (Get-Date).AddSeconds(60)
while (-not (Test-Path "${name}-$other.here")) {
  if ((Get-Date) -gt $until) { throw "$Cpu ran alone" }
  Start-Sleep -Milliseconds 50
}
`;
const STUBS = {
  "fetch-engine": `param($Cpu, $Out)\n${meet("fetch")}\nNew-Item -ItemType Directory $Out | Out-Null\nSet-Content "$Out/chrome.exe" "$Cpu $env:GH_TOKEN"`,
  assemble: `param($Engine, $AppDll, $UpdateVerify, $UboDir, [switch]$Shippable, $Version, $Build, $Out)
$Cpu = $Engine -replace "engine-", ""
${meet("assemble")}
if ($UboDir -ne "ubo dir" -or $AppDll -ne "$Cpu/ardia_app_host.dll" -or -not $Shippable) { throw "wrong arguments" }
New-Item -ItemType Directory $Out | Out-Null
[ordered]@{ version = $Version; build = [int]$Build; cpu = $Cpu } | ConvertTo-Json -Compress | Set-Content "$Out/Ardia.build.json"`,
  "make-installer": `param($Source, $Out, $Cpu, $Version)
New-Item -ItemType Directory $Out | Out-Null
Set-Content "$Out/Ardia-Setup-$Cpu.exe" "$Cpu setup"
Write-Host "$Cpu says hello"`,
  "release-files": `param($Installer, $Identity, $Cpu, $AppDll, $AppPdb, $VerifierExe, $VerifierPdb, $Out)
if ($Cpu -eq "x64") { while (-not (Test-Path "arm64.done")) { Start-Sleep -Milliseconds 50 } }
New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item $Identity "$Out/Ardia.build.json" -Force
Copy-Item "$Installer/Ardia-Setup-$Cpu.exe" "$Out/Ardia-1.0.0-windows-$Cpu-setup.exe"
Set-Content "$Cpu.done" ""`,
};

function runStep(t, step, broken = {}) {
  const dir = mkdtempSync(join(tmpdir(), "windows-package-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const write = (path, text) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), text);
  };
  for (const [name, body] of Object.entries({ ...STUBS, ...broken })) write(`scripts/build/windows/${name}.ps1`, body);
  for (const path of [RUNNER, "scripts/ci/windows-script.ps1"]) {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    copyFileSync(join(root, path), join(dir, path));
  }
  write("version.env", "ARDIA_VERSION=1.0.0\nARDIA_BUILD=42\n");
  write("step.ps1", `$ErrorActionPreference = 'stop'\n${step.run}\nif ((Test-Path -LiteralPath variable:\\LASTEXITCODE)) { exit $LASTEXITCODE }\n`);
  const result = spawnSync("pwsh", ["-NoProfile", "-Command", ". ./step.ps1"], {
    cwd: dir, encoding: "utf8", timeout: STUCK, env: { ...process.env, VERSION: "1.0.0", UBO: "ubo dir", GH_TOKEN: "token" },
  });
  return { ...result, dir, output: result.stdout + result.stderr };
}

test("unsigned Windows packaging uses 16 vCPUs on Blacksmith without secrets, and signing stays on GitHub", () => {
  assert.equal(packaging["runs-on"], "blacksmith-16vcpu-windows-2025");
  assert.doesNotMatch(JSON.stringify(packaging), /secrets\./);
  assert.equal(sign["runs-on"], "ubuntu-24.04");
  assert.match(JSON.stringify(sign), /secrets\.LINUX_UPDATE_ED_PRIVATE_KEY/);
});

test("both CPUs' engines and installers go through the parallel runner", () => {
  for (const [step, scripts] of [[fetchStep, ["fetch-engine"]], [packageStep, ["assemble", "make-installer", "release-files"]]]) {
    const [, body] = step.run.match(/foreach \(\$cpu in "x64","arm64"\) \{\n\s+\$\w+\[\$cpu\] = \{([\s\S]*?)\}\n[\s\S]*side-by-side\.ps1 -ByCpu/);
    for (const script of scripts) assert.ok(body.includes(script), script);
  }
});

test("each CPU packages into its own folders, and only the finished step fills the artifact", () => {
  const [parallel, merge] = packageStep.run.split(`${RUNNER} -ByCpu $package\n`);
  const outputs = [...parallel.matchAll(/-Out (\S+)/g)].map(([, out]) => out);
  assert.deepEqual(outputs, ['"app-$cpu"', '"installer-$cpu"', '"release-$cpu"']);
  assert.match(merge, /foreach \(\$cpu in "x64","arm64"\) \{ Copy-Item -Path "release-\$cpu\/\*" -Destination windows -Force \}/);
  const upload = packaging.steps.at(-1);
  assert.deepEqual([upload.with.name, upload.with.path], ["unsigned-windows-packages", "windows"]);
});

test("both engines download at the same time", pwsh, (t) => {
  const { status, output, dir } = runStep(t, fetchStep);
  assert.equal(status, 0, output);
  for (const cpu of ["x64", "arm64"]) assert.equal(readFileSync(join(dir, `engine-${cpu}/chrome.exe`), "utf8").trim(), `${cpu} token`);
});

test("both CPUs package at the same time and the artifact matches the serial one whichever ends first", pwsh, (t) => {
  const { status, output, dir } = runStep(t, packageStep);
  assert.equal(status, 0, output);
  assert.deepEqual(readdirSync(join(dir, "windows")).sort(), ["Ardia-1.0.0-windows-arm64-setup.exe", "Ardia-1.0.0-windows-x64-setup.exe", "Ardia.build.json"]);
  assert.deepEqual(JSON.parse(readFileSync(join(dir, "windows/Ardia.build.json"), "utf8")), { version: "1.0.0", build: 42, cpu: "arm64" });
  for (const cpu of ["x64", "arm64"]) assert.match(output, new RegExp(`::group::${cpu} ended after \\d+s with exit 0\\r?\\n[\\s\\S]*?${cpu} says hello\\r?\\n::endgroup::`));
  assert.doesNotMatch(output, /::error::/);
});

for (const [failing, other] of [["x64", "arm64"], ["arm64", "x64"]])
  test(`a failed ${failing} package fails the step, stops ${other} and shows both logs`, pwsh, (t) => {
    const { status, output, dir } = runStep(t, packageStep, {
      "make-installer": `param($Source, $Out, $Cpu, $Version)
Write-Host "$Cpu says hello"
Set-Content "$Cpu.ready" ""
if ($Cpu -eq "${other}") { Start-Sleep -Seconds 600 }
while (-not (Test-Path "${other}.ready")) { Start-Sleep -Milliseconds 50 }
throw "ISCC exited with 2"`,
    });
    assert.equal(status, 1, output);
    assert.match(output, new RegExp(`::group::${failing} ended after \\d+s with exit 1\\r?\\n${failing} says hello[\\s\\S]*?ISCC exited with 2`));
    assert.match(output, new RegExp(`::group::${other} was stopped after \\d+s\\r?\\n${other} says hello`));
    assert.match(output, new RegExp(`::error::${failing} failed with exit 1`));
    assert.ok(!existsSync(join(dir, "windows")));
  });

test("a script that only sets an exit code still fails the step", pwsh, (t) => {
  const { status, output } = runStep(t, packageStep, { "release-files": "param($Cpu)\nexit 7" });
  assert.equal(status, 1, output);
  assert.match(output, /::error::(?:x64|arm64) failed with exit 7/);
});

test("two missing Inno Setups are installed one after the other", pwsh, (t) => {
  const source = readFileSync(join(root, "scripts/build/windows/make-installer.ps1"), "utf8").replaceAll("\r\n", "\n");
  const install = source.match(/^function Install-Compiler[\s\S]*?^\}$/m)[0];
  const { status, output } = runStep(t, packageStep, {
    assemble: "",
    "release-files": "param($Out)\nNew-Item -ItemType Directory $Out | Out-Null\nSet-Content \"$Out/done\" \"\"",
    "make-installer": `param($Source, $Out, $Cpu, $Version)
$ErrorActionPreference = "Stop"
$compiler = @{ Version = "6"; Url = "none"; Sha256 = "aa" }
function Invoke-WebRequest {}
function Get-FileHash { @{ Hash = "AA" } }
function Start-Process {
  $busy = [System.IO.File]::Open("$PWD/busy", "CreateNew")
  Start-Sleep -Seconds 1
  $busy.Dispose()
  Remove-Item "$PWD/busy"
  @{ ExitCode = 0 }
}
${install}
${meet("install")}
Install-Compiler "inno-$Cpu" "."
Write-Host "$Cpu installed Inno Setup"`,
  });
  assert.equal(status, 0, output);
  for (const cpu of ["x64", "arm64"]) assert.match(output, new RegExp(`${cpu} installed Inno Setup`));
});

const HANG = `$hang = [ordered]@{}
foreach ($cpu in "x64","arm64") {
  $hang[$cpu] = {
    Write-Host "$cpu says hello"
    Set-Content "$cpu.pid" $PID
    Set-Content "$cpu.ready" ""
    Start-Sleep -Seconds 600
  }
}
function Wait-Ready { foreach ($cpu in $args) { while (-not (Test-Path "$cpu.ready")) { Start-Sleep -Milliseconds 50 } } }
`;
const stopped = (dir, cpu) => assert.equal(isAlive(Number(readFileSync(join(dir, `${cpu}.pid`), "utf8"))), false, `${cpu} still runs`);

test("a hang ends at the deadline, stops both CPUs and shows both logs", pwsh, (t) => {
  const { status, output, dir } = runStep(t, { run: `${HANG}
$watch = [powershell]::Create().AddScript({ param($dir) foreach ($cpu in "x64","arm64") { while (-not (Test-Path "$dir/$cpu.ready")) { Start-Sleep -Milliseconds 50 } } }).AddArgument("$PWD")
${RUNNER} -ByCpu $hang -Deadline $watch.InvokeAsync()` });
  assert.equal(status, 1, output);
  for (const cpu of ["x64", "arm64"]) {
    assert.match(output, new RegExp(`::group::${cpu} was stopped after \\d+s\\r?\\n${cpu} says hello`));
    stopped(dir, cpu);
  }
  assert.match(output, /::error::x64 and arm64 did not end within 30 minutes/);
});

test("the deadline follows TimeoutMinutes", pwsh, (t) => {
  const { status, output } = runStep(t, { run: `${HANG}\n${RUNNER} -ByCpu $hang -TimeoutMinutes 0` });
  assert.equal(status, 1, output);
  assert.match(output, /::error::x64 and arm64 did not end within 0 minutes/);
});

for (const [name, kill, result] of [
  ["", "", "was stopped after \\d+s"],
  [" and stopping the first reports an error", '$first | Add-Member -Force ScriptMethod Kill { $this.PSBase.Kill($true); $this.PSBase.WaitForExit(); throw "access denied" }', "could not be stopped: .*access denied.*"],
])
  test(`the first CPU's log is shown when the second can't start${name}`, pwsh, (t) => {
    const { status, output, dir } = runStep(t, { run: `${HANG}
function Start-Process {
  if (Test-Path "started") { Wait-Ready "x64"; throw "no second process" }
  Set-Content "started" ""
  $first = Microsoft.PowerShell.Management\\Start-Process @args
  ${kill}
  $first
}
${RUNNER} -ByCpu $hang` });
    assert.equal(status, 1, output);
    assert.match(output, new RegExp(`::group::x64 ${result}\\r?\\nx64 says hello\\r?\\n::endgroup::`));
    assert.match(output, /no second process/);
    stopped(dir, "x64");
  });
