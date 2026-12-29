param(
  [switch]$Watch,
  [switch]$SkipBuild,
  [switch]$Rebundle,
  [switch]$NoLaunch,
  [switch]$Background,
  [switch]$NoHotTokens,
  [string]$CargoProfile = "dev-fast",
  [string]$Out = "",
  [string]$DataDir = "",
  [switch]$Help
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false

$usage = @'
Usage: scripts/build/windows/dev-run.ps1 [options]

Builds the dev Ardia for Windows and runs it from a persistent app folder, <target>\dev-app\Ardia, that is
assembled once per engine and then only has ArdiaApp.dll swapped:
  cold (no folder, or its key is stale): fetches the prebuilt engine pinned in engine/windows/prebuilt.json
       into <target>\dev-engine (one per pin) and assembles it with assemble.ps1 -TestBuild
  warm (every run): builds app-host, quits the dev Ardia running from that folder, copies the new
       ardia_app_host.dll over ArdiaApp.dll and starts it again on a scratch profile
The key changes with the engine pin and with assemble.ps1, layout.ps1, launcher-identity.ps1 or
Ardia.ico, or with -Rebundle.

Dev builds start with ARDIA_HOT_RELOAD=1, so a dev-tokens.json saved in the profile folder restyles the running
app (colors, spacing, radii, glass, motion and layout tokens) without a rebuild.

Options:
  -Watch              Keep running: rebuild, swap and relaunch whenever a .rs, .toml or asset file under
                      crates\ or third_party\ is saved; a failed build leaves the running app alone
  -SkipBuild          Swap in the ArdiaApp.dll that's already built
  -Rebundle           Assemble the app folder again even when its key is current
  -NoLaunch           Stop once the app folder is current
  -Background         Launch hidden, without taking focus (ARDIA_BACKGROUND=1)
  -NoHotTokens        Don't set ARDIA_HOT_RELOAD=1
  -CargoProfile <p>   Cargo profile (default: dev-fast)
  -Out <dir>          Keep the app folder in <dir>\Ardia (default: <target>\dev-app)
  -DataDir <dir>      Profile folder (default: <target>\dev-profile); never a live profile
  -Help               Print this help

Environment:
  CARGO_TARGET_DIR    Where cargo builds (default: target)
'@

if ($Help) {
  Write-Output $usage
  exit 0
}

function Say([string]$text) { [Console]::Error.WriteLine("dev-run: $text") }

$repo = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
. (Join-Path $PSScriptRoot "layout.ps1")

function Resolve-Full([string]$path, [string]$base) {
  if (-not [System.IO.Path]::IsPathRooted($path)) { $path = Join-Path $base $path }
  return [System.IO.Path]::GetFullPath($path).TrimEnd('\')
}

$targetDir = if ($env:CARGO_TARGET_DIR) { Resolve-Full $env:CARGO_TARGET_DIR $repo } else { Join-Path $repo "target" }
$Out = if ($Out) { Resolve-Full $Out (Get-Location).Path } else { Join-Path $targetDir "dev-app" }
$DataDir = if ($DataDir) { Resolve-Full $DataDir (Get-Location).Path } else { Join-Path $targetDir "dev-profile" }
$app = Join-Path $Out "Ardia"
$launcher = Join-Path $app $GpuiLayout.Launcher
$appDll = Join-Path $app $GpuiLayout.AppLibrary
$keyFile = Join-Path $Out ".dev-app-key"
$dllFile = Join-Path $Out ".dev-app-dll"
if ((Test-Path -LiteralPath $app) -and -not (Test-Path -LiteralPath (Join-Path $app $GpuiLayout.TestMarker) -PathType Leaf)) {
  throw "'$app' isn't a dev build, so it stays; pick another folder with -Out"
}

$arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
switch ($arch) {
  "X64" { $cpu = "x64" }
  "Arm64" { $cpu = "arm64" }
  default { throw "dev-run builds for x64 or ARM64 Windows, not $arch" }
}
$profileFolder = if ($CargoProfile -eq "dev") { "debug" } else { $CargoProfile }
$builtDll = Join-Path $targetDir "$profileFolder\ardia_app_host.dll"

$prebuilt = Get-Content -LiteralPath (Join-Path $repo "engine\windows\prebuilt.json") -Raw | ConvertFrom-Json
if (-not $prebuilt.key -or -not $prebuilt.$cpu) { throw "engine/windows/prebuilt.json names no $cpu engine" }
$engineCache = Join-Path $targetDir "dev-engine"
$engineDir = Join-Path $engineCache ("{0}-{1}" -f $prebuilt.key.Substring(0, 12), $cpu)

function Get-AppKey {
  $inputs = @(
    (Join-Path $PSScriptRoot "assemble.ps1"),
    (Join-Path $PSScriptRoot "layout.ps1"),
    (Join-Path $PSScriptRoot "launcher-identity.ps1"),
    (Join-Path $repo "engine\windows\inputs\Ardia.ico")
  )
  $hashes = foreach ($file in $inputs) { (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.Substring(0, 16) }
  return "$($prebuilt.key):${cpu}:$($hashes -join ':')"
}

function Test-DataDirSafe([string]$path) {
  $live = @(
    (Join-Path $env:LOCALAPPDATA "Ardia"),
    (Join-Path $env:LOCALAPPDATA "Ardia WebUI"),
    (Join-Path $env:APPDATA "Ardia"),
    [Environment]::GetFolderPath("MyDocuments"),
    [Environment]::GetFolderPath("Desktop"),
    (Join-Path $env:USERPROFILE "Downloads")
  )
  foreach ($root in $live) {
    if (-not $root) { continue }
    $root = [System.IO.Path]::GetFullPath($root).TrimEnd('\')
    if ($path -ieq $root -or $path.StartsWith("$root\", [System.StringComparison]::OrdinalIgnoreCase)) {
      throw "$path looks like live user data; pick a scratch folder such as $(Join-Path $targetDir 'dev-profile')"
    }
  }
}

function Get-DevProcesses {
  $prefix = "$app\"
  return @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
    $path = $_.Path
    $path -and $path.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)
  })
}

function Send-EndSession([int[]]$ids) {
  if (-not ("ArdiaDevQuit" -as [type])) {
    Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class ArdiaDevQuit {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint msg, IntPtr w, IntPtr l);
  public static int Post(int[] pids) {
    var wanted = new HashSet<uint>();
    foreach (var pid in pids) wanted.Add((uint)pid);
    int posted = 0;
    IntPtr window = IntPtr.Zero;
    while ((window = FindWindowExW(IntPtr.Zero, window, "GpuiFast::PlatformWindow", null)) != IntPtr.Zero) {
      uint owner;
      GetWindowThreadProcessId(window, out owner);
      if (wanted.Contains(owner) && PostMessageW(window, 0x0016, (IntPtr)1, IntPtr.Zero)) posted++;
    }
    return posted;
  }
}
"@
  }
  return [ArdiaDevQuit]::Post($ids)
}

function Stop-DevArdia {
  $running = Get-DevProcesses
  if (-not $running.Count) { return }
  Say "quitting the running dev Ardia ($(($running | Select-Object -ExpandProperty Id) -join ', '))"
  if ((Send-EndSession ([int[]]($running | Select-Object -ExpandProperty Id))) -gt 0) {
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-DevProcesses).Count -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 50 }
  }
  $left = Get-DevProcesses
  if ($left.Count) {
    Say "the dev Ardia didn't quit; ending it"
    $left | Stop-Process -Force -ErrorAction SilentlyContinue
    $deadline = (Get-Date).AddSeconds(5)
    while ((Get-DevProcesses).Count -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 50 }
  }
  if ((Get-DevProcesses).Count) { throw "the dev Ardia in $app didn't quit; close it, then run again" }
}

function Get-Engine {
  if (Test-Path -LiteralPath (Join-Path $engineDir $GpuiLayout.EngineLauncher) -PathType Leaf) { return }
  New-Item -ItemType Directory -Force -Path $engineCache | Out-Null
  Get-ChildItem -LiteralPath $engineCache -Directory | Where-Object { $_.FullName -ne $engineDir } |
    Remove-Item -Recurse -Force
  $partial = "$engineDir.partial"
  if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Recurse -Force }
  Say "fetching the $cpu engine $($prebuilt.release) once"
  & (Join-Path $PSScriptRoot "fetch-engine.ps1") -Cpu $cpu -Out $partial
  Rename-Item -LiteralPath $partial -NewName (Split-Path -Leaf $engineDir)
}

function Invoke-Build {
  $cargo = @("build", "-p", "app-host", "--profile", $CargoProfile, "--manifest-path", (Join-Path $repo "Cargo.toml"),
    "--config", "profile.$CargoProfile.split-debuginfo='packed'")
  $previousTarget = $env:CARGO_TARGET_DIR
  $env:CARGO_TARGET_DIR = $targetDir
  try {
    $started = Get-Date
    & cargo @cargo | Out-Host
    $code = $LASTEXITCODE
  } finally {
    $env:CARGO_TARGET_DIR = $previousTarget
  }
  if ($code -ne 0) { return $false }
  Say ("built app-host ($CargoProfile) in {0:N1} s" -f ((Get-Date) - $started).TotalSeconds)
  return $true
}

function Update-App {
  if (-not (Test-Path -LiteralPath $builtDll -PathType Leaf)) { throw "$builtDll isn't built; drop -SkipBuild" }
  $wantedKey = Get-AppKey
  $currentKey = if (Test-Path -LiteralPath $keyFile) { (Get-Content -LiteralPath $keyFile -Raw).Trim() } else { "" }
  if ($Rebundle -or $currentKey -ne $wantedKey -or -not (Test-Path -LiteralPath $launcher -PathType Leaf)) {
    Get-Engine
    $partial = "$app.partial"
    if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Recurse -Force }
    Say "assembling $app once"
    & (Join-Path $PSScriptRoot "assemble.ps1") -Engine $engineDir -AppDll $builtDll -Out $partial -TestBuild -LauncherName $GpuiLayout.Launcher | Out-Null
    Stop-DevArdia
    if (Test-Path -LiteralPath $keyFile) { Remove-Item -LiteralPath $keyFile -Force }
    Remove-GpuiTestCopy $app
    Rename-Item -LiteralPath $partial -NewName (Split-Path -Leaf $app)
    [System.IO.File]::WriteAllText($keyFile, $wantedKey)
    if (Test-Path -LiteralPath $dllFile) { Remove-Item -LiteralPath $dllFile -Force }
    $script:Rebundle = $false
  }
  $built = Get-Item -LiteralPath $builtDll
  $stamp = "$($built.Length):$($built.LastWriteTimeUtc.Ticks)"
  $swapped = if (Test-Path -LiteralPath $dllFile) { (Get-Content -LiteralPath $dllFile -Raw).Trim() } else { "" }
  if ($swapped -eq $stamp -and (Test-Path -LiteralPath $appDll -PathType Leaf)) { return }
  Stop-DevArdia
  $staged = "$appDll.swap"
  Copy-Item -LiteralPath $builtDll -Destination $staged -Force
  Move-Item -LiteralPath $staged -Destination $appDll -Force
  [System.IO.File]::WriteAllText($dllFile, $stamp)
}

function Start-DevArdia {
  Test-DataDirSafe $DataDir
  New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
  Stop-DevArdia
  $names = @("ARDIA_DATA_DIR", "ARDIA_BACKGROUND", "ARDIA_HOT_RELOAD")
  $saved = @{}
  foreach ($name in $names) { $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process") }
  try {
    [Environment]::SetEnvironmentVariable("ARDIA_DATA_DIR", $DataDir, "Process")
    [Environment]::SetEnvironmentVariable("ARDIA_BACKGROUND", $(if ($Background) { "1" } else { $null }), "Process")
    [Environment]::SetEnvironmentVariable("ARDIA_HOT_RELOAD", $(if ($NoHotTokens) { $null } else { "1" }), "Process")
    $process = Start-Process -FilePath $launcher -ArgumentList "--no-first-run" -WorkingDirectory $app -PassThru
  } finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $saved[$name], "Process") }
  }
  if ($process.WaitForExit(1000)) { throw "Ardia closed right after it started, with exit code $($process.ExitCode)" }
  $tokens = if ($NoHotTokens) { "" } else { "; save $(Join-Path $DataDir 'dev-tokens.json') to restyle it live" }
  Say "Ardia is running (pid $($process.Id)) on $DataDir$tokens"
}

function Invoke-Cycle([bool]$build) {
  if ($build -and -not (Invoke-Build)) { return $false }
  Update-App
  if (-not $NoLaunch) { Start-DevArdia }
  return $true
}

if (-not $Watch) {
  if (-not (Invoke-Cycle (-not $SkipBuild))) { exit 1 }
  exit 0
}

$watched = @("crates", "third_party") | ForEach-Object { Join-Path $repo $_ } | Where-Object { Test-Path -LiteralPath $_ }
$pattern = '\.(rs|toml|json|js|mjs|html|tsv|svg|png|jpg|avif|webp|wgsl|hlsl|ttf|otf)$'
$sources = [System.Collections.Generic.List[string]]::new()
$watchers = foreach ($folder in $watched) {
  $watcher = [System.IO.FileSystemWatcher]::new($folder)
  $watcher.IncludeSubdirectories = $true
  $watcher.NotifyFilter = [System.IO.NotifyFilters]'FileName, LastWrite'
  foreach ($kind in "Changed", "Created", "Renamed", "Deleted") {
    $id = "ardia-dev-run-$([guid]::NewGuid().ToString('N'))"
    Register-ObjectEvent -InputObject $watcher -EventName $kind -SourceIdentifier $id | Out-Null
    $sources.Add($id)
  }
  $watcher.EnableRaisingEvents = $true
  $watcher
}

function Read-Changes([bool]$wait) {
  $changed = $false
  $next = if ($wait) { Wait-Event -Timeout 1 } else { Get-Event | Select-Object -First 1 }
  while ($next) {
    if ($sources.Contains($next.SourceIdentifier)) {
      $path = $next.SourceEventArgs.FullPath
      if ($path -match $pattern -and $path -notmatch '\\(target|\.git|node_modules)\\') { $changed = $true }
    }
    Remove-Event -EventIdentifier $next.EventIdentifier
    $next = Get-Event | Select-Object -First 1
  }
  return $changed
}

try {
  $null = Invoke-Cycle (-not $SkipBuild)
  Say "watching $($watched -join ' and '); press Ctrl-C to stop (the app keeps running)"
  while ($true) {
    if (-not (Read-Changes $true)) { continue }
    $deadline = (Get-Date).AddMilliseconds(150)
    while ((Get-Date) -lt $deadline) {
      if (Read-Changes $false) { $deadline = (Get-Date).AddMilliseconds(150) }
      Start-Sleep -Milliseconds 20
    }
    if (-not (Invoke-Cycle $true)) { Say "build failed; the running app is unchanged, waiting for the next save" }
  }
} finally {
  foreach ($id in $sources) { Unregister-Event -SourceIdentifier $id -ErrorAction SilentlyContinue }
  foreach ($watcher in $watchers) { $watcher.Dispose() }
}
