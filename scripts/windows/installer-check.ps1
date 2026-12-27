param(
  [Parameter(Mandatory = $true)][string]$Setup,
  [ValidateSet("all", "1", "2", "3", "4", "5", "6", "7")][string[]]$Shard = "all",
  [ValidateRange(1000, 30000)][int]$WaitLimitMs = 30000
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "gpui-layout.ps1")

$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{47A92F18-32B0-4548-A1EF-72C217FE1836}_is1"
$folder = Join-Path $env:LOCALAPPDATA "Programs\Ardia"
$shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "Ardia.lnk"
$appUserModelId = $GpuiLayout.AppUserModelId
$progIds = "ArdiaHTM", "ArdiaPDF"
$client = "HKCU:\Software\Clients\StartMenuInternet\Ardia"
$capabilities = "Software\Clients\StartMenuInternet\Ardia\Capabilities"
$registered = "HKCU:\Software\RegisteredApplications"
$fileTypes = [ordered]@{ ".htm" = "ArdiaHTM"; ".html" = "ArdiaHTM"; ".pdf" = "ArdiaPDF"; ".shtml" = "ArdiaHTM"; ".svg" = "ArdiaHTM"; ".webp" = "ArdiaHTM"; ".xht" = "ArdiaHTM"; ".xhtml" = "ArdiaHTM" }
$loginItems = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$loginApprovals = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
$unrelatedLoginItem = "Ardia installer-check unrelated"

function Test-InShard([string]$part) { return $Shard -contains "all" -or $Shard -contains $part }

function Default-Value([string]$key) {
  $item = Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
  if ($item) { return $item.GetValue("") }
  return $null
}

function Browser-Leftovers {
  $left = @()
  foreach ($progId in $progIds) {
    if (Test-Path -LiteralPath "HKCU:\Software\Classes\$progId") { $left += "the ProgID $progId" }
  }
  if (Test-Path -LiteralPath $client) { $left += "StartMenuInternet\Ardia" }
  if ($null -ne (Get-ItemProperty -LiteralPath $registered -ErrorAction SilentlyContinue).Ardia) { $left += "RegisteredApplications\Ardia" }
  foreach ($type in $fileTypes.Keys) {
    $list = Get-Item -LiteralPath "HKCU:\Software\Classes\$type\OpenWithProgids" -ErrorAction SilentlyContinue
    if ($list -and ($list.GetValueNames() -contains $fileTypes[$type])) { $left += "$type OpenWithProgids $($fileTypes[$type])" }
  }
  return ,$left
}

function Read-RegistryValue([string]$key, [string]$name) {
  $item = Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
  if (-not $item -or -not ($item.GetValueNames() -contains $name)) { return $null }
  return @{ Kind = $item.GetValueKind($name); Data = $item.GetValue($name, $null, "DoNotExpandEnvironmentNames") }
}

function Write-RegistryValue([string]$key, [string]$name, $kind, $data) {
  if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key -Force | Out-Null }
  New-ItemProperty -LiteralPath $key -Name $name -PropertyType $kind -Value $data -Force | Out-Null
}

function Restore-RegistryValue([string]$key, [string]$name, $saved) {
  if ($null -eq $saved) { Remove-ItemProperty -LiteralPath $key -Name $name -ErrorAction SilentlyContinue; return }
  Write-RegistryValue $key $name $saved.Kind $saved.Data
}

function Invoke-Quietly([string]$program, [string]$what) {
  $elapsed = [Diagnostics.Stopwatch]::StartNew()
  $run = Start-Process -FilePath $program -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait -PassThru
  Write-Host "installer-check: $what took $($elapsed.ElapsedMilliseconds) ms"
  if ($run.ExitCode -ne 0) { throw "$what exited with $($run.ExitCode)" }
}

function Stop-InstalledCopy {
  $deadline = (Get-Date).AddSeconds(30)
  do {
    $running = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$folder\", [StringComparison]::OrdinalIgnoreCase) })
    foreach ($process in $running) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
  } while ($running.Count -and (Get-Date) -lt $deadline)
  if ($running.Count) { throw "the reopened Ardia didn't stop: $($running.Name -join ', ')" }
}

function Get-InstalledArdia([switch]$Main) {
  $path = (Join-Path $folder "Ardia.exe").Replace("\", "\\").Replace("'", "\'")
  $query = "ExecutablePath = '$path'"
  if ($Main) { $query += " AND NOT CommandLine LIKE '%Ardia.exe`" --type=[a-z]%' AND NOT CommandLine LIKE '%Ardia.exe --type=[a-z]%'" }
  return @(Get-CimInstance -ClassName Win32_Process -Filter $query)
}

function Invoke-Update([string]$installer, [bool]$ardiaRuns) {
  $data = Join-Path ([System.IO.Path]::GetTempPath()) "ardia-installer-check-$([guid]::NewGuid().ToString('N'))"
  $saved = @{ ARDIA_DATA_DIR = $env:ARDIA_DATA_DIR; ARDIA_BACKGROUND = $env:ARDIA_BACKGROUND }
  New-Item -ItemType Directory -Path $data | Out-Null
  $log = "$data.log"
  try {
    $env:ARDIA_DATA_DIR = $data
    $env:ARDIA_BACKGROUND = "1"
    if ($ardiaRuns) {
      $ardia = Start-Process -FilePath (Join-Path $folder "Ardia.exe") -ArgumentList "--single-argument", "https://ardia.invalid/?q=--type=text" -PassThru
      $deadline = (Get-Date).AddSeconds(60)
      while (-not (Get-ChildItem -LiteralPath $data) -and -not $ardia.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
      if ($ardia.HasExited -or -not (Get-ChildItem -LiteralPath $data)) { throw "Ardia didn't start for the update check" }
      while ((Get-InstalledArdia).Count -lt 2 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
      $main = @(Get-InstalledArdia -Main)
      if ((Get-InstalledArdia).Count -lt 2 -or $main.Count -ne 1 -or $main[0].ProcessId -ne $ardia.Id) { throw "one main Ardia and its helpers should run, but these count as main: $($main.CommandLine -join ' | ')" }
    }
    $arguments = @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/relaunch=1", "/LOG=`"$log`"")
    if ($WaitLimitMs -ne 30000) { $arguments += "/waitlimit=$WaitLimitMs" }
    $run = Start-Process -FilePath $installer -ArgumentList $arguments -PassThru
    $null = $run.Handle
    if (-not $run.WaitForExit(300000)) { $run.Kill(); throw "the update didn't end in 5 minutes" }
    if ($ardiaRuns -and $ardia.HasExited) { throw "the update closed the running Ardia" }
    $said = Get-Content -LiteralPath $log -Raw
    $waited = if ($said -match "for (\d+) ms, so the update stops") { [int]$Matches[1] } else { 0 }
    $opened = if ($said.Contains("Ardia opens again on the version it had")) { "again" } elseif ($said.Contains("Ardia still runs, so it is not opened again")) { "it still runs" } else { "as installed" }
    if ($opened -eq "again") {
      $deadline = (Get-Date).AddSeconds(60)
      while (((Get-InstalledArdia).Count -lt 2 -or -not (Get-ChildItem -LiteralPath $data)) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
      $main = @(Get-InstalledArdia -Main)
      if ($main.Count -ne 1 -or (Get-InstalledArdia).Count -lt 2 -or -not (Get-ChildItem -LiteralPath $data)) { throw "Setup said that it opened Ardia again, but the installed Ardia doesn't run on the test's data folder: $($main.Count) main processes" }
      if (([regex]::Matches($said, "Ardia opens again on the version it had")).Count -ne 1) { throw "Setup opened Ardia more than once" }
    }
    return @{ Code = $run.ExitCode; Opened = $opened; Waited = $waited }
  } finally {
    foreach ($name in $saved.Keys) { if ($null -eq $saved[$name]) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue } else { Set-Item "Env:$name" $saved[$name] } }
    Stop-InstalledCopy
    Remove-Item -LiteralPath $data, $log -Recurse -Force -ErrorAction SilentlyContinue
  }
}

function Check-UpdateWhileFilesAreOpen([string]$installer) {
  $launcher = Join-Path $folder "Ardia.exe"
  $stamp = [DateTime]::new(2001, 2, 3, 4, 5, 6, [DateTimeKind]::Utc)
  $load = @'
$load = Add-Type -PassThru -Name Load -Namespace InstallerCheck -MemberDefinition '[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadLibraryExW(string name, IntPtr unused, uint flags);'
if ($load::LoadLibraryExW($env:ARDIA_CHECK_LAUNCHER, [IntPtr]::Zero, 1) -eq [IntPtr]::Zero) { exit 3 }
'@
  $cases = @(
    @{ Shard = "2"; Who = "a program keeps Ardia.exe from being replaced"; Installs = $false; Code = 7; Opened = "again"; Hold = '$held = [System.IO.File]::Open($env:ARDIA_CHECK_LAUNCHER, "Open", "Read", "Read")' }
    @{ Shard = "7"; Who = "a scanner reads Ardia.exe"; Installs = $true; Code = 0; Opened = "as installed"; Hold = '$held = [System.IO.File]::Open($env:ARDIA_CHECK_LAUNCHER, "Open", "Read", "Read, Delete")' }
    @{ Shard = "3"; Who = "another program has Ardia.exe loaded"; Installs = $false; Code = 7; Opened = "again"; Hold = $load }
    @{ Shard = "4"; Who = "Ardia itself still runs"; Installs = $false; Code = 7; Opened = "it still runs"; ArdiaRuns = $true; Hold = "" }
  )
  $cases = @($cases | Where-Object { Test-InShard $_.Shard })
  if (-not $cases.Count) { return }
  foreach ($case in $cases) {
    $ready = Join-Path ([System.IO.Path]::GetTempPath()) "ardia-installer-check-$([guid]::NewGuid().ToString('N')).ready"
    $longer = [System.IO.File]::Open($launcher, "Append")
    $longer.WriteByte(0)
    $longer.Dispose()
    [System.IO.File]::SetLastWriteTimeUtc($launcher, $stamp)
    $env:ARDIA_CHECK_LAUNCHER = $launcher
    $env:ARDIA_CHECK_READY = $ready
    $script = "`$ErrorActionPreference = 'Stop'`n$($case.Hold)`n[System.IO.File]::WriteAllText(`$env:ARDIA_CHECK_READY, 'ready')`nStart-Sleep 300"
    $holder = Start-Process pwsh -ArgumentList "-NoProfile", "-EncodedCommand", ([Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($script))) -PassThru -WindowStyle Hidden
    try {
      $deadline = (Get-Date).AddSeconds(60)
      while (-not (Test-Path -LiteralPath $ready) -and -not $holder.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
      if (-not (Test-Path -LiteralPath $ready)) { throw "the test couldn't set up '$($case.Who)'" }
      $update = Invoke-Update $installer ([bool]$case.ArdiaRuns)
      $code = $update.Code
      $replaced = [System.IO.File]::GetLastWriteTimeUtc($launcher) -ne $stamp
      if ($code -ne $case.Code -or $replaced -ne $case.Installs) { throw "while $($case.Who), the update exited with $code and replaced Ardia.exe: $replaced" }
      if (-not $case.Installs -and $update.Waited -lt $WaitLimitMs) { throw "while $($case.Who), the update gave up after $($update.Waited) ms instead of waiting $WaitLimitMs ms" }
      if ($update.Opened -ne $case.Opened) { throw "while $($case.Who), the update opened Ardia '$($update.Opened)', expected '$($case.Opened)'" }
      if ($holder.HasExited) { throw "while $($case.Who), the update closed that program" }
      Write-Host "installer-check: while $($case.Who), the update exits with $code, replaced: $replaced, Ardia opens: $($update.Opened), and leaves that program running, after waiting $($update.Waited) ms"
    } finally {
      if (-not $holder.HasExited) { $holder.Kill(); $holder.WaitForExit() }
      Remove-Item Env:ARDIA_CHECK_LAUNCHER, Env:ARDIA_CHECK_READY, $ready -ErrorAction SilentlyContinue
    }
  }
  if (-not $cases[-1].Installs) { Invoke-Quietly $installer "the install after the update checks" }
}

if (-not (Test-Path -LiteralPath $Setup -PathType Leaf)) { throw "'$Setup' does not exist" }
if ((Test-Path -LiteralPath $entry) -or (Test-Path -LiteralPath $folder)) { throw "Ardia is already installed for this user" }
if (Test-Path -LiteralPath $shortcut) { throw "a Start Menu shortcut is already at $shortcut, and the uninstall would remove it" }
$before = Browser-Leftovers
if ($before.Count) { throw "Ardia's browser registration is already here before the install: $($before -join ', ')" }

if (Test-InShard "6") { & (Join-Path $PSScriptRoot "installer\blocked.test.ps1") }
if (Test-InShard "1") { & (Join-Path $PSScriptRoot "installer\swap.test.ps1") }

$seededExe = Join-Path $folder "Ardia.exe"
$loginSeed = @{ Retired = "Ardia WebUI"; RetiredCommand = "`"$seededExe`" --ardia-shell=webui"; Item = "Ardia" }
$loginSeed.ExtraName = "Ardia installer-check extra arguments"
$loginSeed.ExtraCommand = "`"$seededExe`" --start-maximized"
$loginSeed.UnrelatedCommand = "`"$(Join-Path $env:WINDIR "System32\notepad.exe")`" --ardia-shell=webui"
$loginSeed.Approval = [byte[]](3, 0, 0, 0, 16, 32, 48, 64, 80, 96, 112, 128)
$loginSeed.OrphanApproval = [byte[]](2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
$loginSeed.Runs = @($loginSeed.Retired, $loginSeed.Item, $loginSeed.ExtraName, $unrelatedLoginItem)
$loginSeed.Approvals = @($loginSeed.Retired, $loginSeed.Item)
$loginSeed.SavedRuns = @{}
foreach ($name in $loginSeed.Runs) { $loginSeed.SavedRuns[$name] = Read-RegistryValue $loginItems $name }
$loginSeed.SavedApprovals = @{}
foreach ($name in $loginSeed.Approvals) { $loginSeed.SavedApprovals[$name] = Read-RegistryValue $loginApprovals $name }

$installedByCheck = $false
try {
  Remove-ItemProperty -LiteralPath $loginItems -Name $loginSeed.Item -ErrorAction SilentlyContinue
  Write-RegistryValue $loginApprovals $loginSeed.Item Binary $loginSeed.OrphanApproval
  Write-RegistryValue $loginItems $loginSeed.Retired String $loginSeed.RetiredCommand
  Write-RegistryValue $loginItems $loginSeed.ExtraName String $loginSeed.ExtraCommand
  Write-RegistryValue $loginItems $unrelatedLoginItem String $loginSeed.UnrelatedCommand
  Write-RegistryValue $loginApprovals $loginSeed.Retired Binary $loginSeed.Approval

  $installedByCheck = $true
  Invoke-Quietly (Resolve-Path -LiteralPath $Setup).Path "the installer"
  $shipped = Get-GpuiInstalledFiles
  $missing = @($shipped | Where-Object { -not (Test-Path -LiteralPath (Join-Path $folder $_) -PathType Leaf) })
  if ($missing.Count) { throw "the install in $folder lacks $($missing -join ', ')" }
  if (Get-ChildItem -LiteralPath $folder -Recurse -File -Force -Filter "Ardia.test-build" | Select-Object -First 1) { throw "the install in $folder carries an Ardia.test-build marker" }
  $layoutProblems = Get-GpuiLayoutProblems $folder
  if ($layoutProblems.Count) { throw "the GPUI install in $folder is wrong: $($layoutProblems -join '; ')" }
  if (-not (Test-Path -LiteralPath $shortcut -PathType Leaf)) { throw "no Start Menu shortcut at $shortcut" }
  $installed = Get-ItemProperty -LiteralPath $entry
  if ($installed.DisplayName -ne "Ardia") { throw "the uninstall entry is named '$($installed.DisplayName)'" }
  $displayIcon = ($installed.DisplayIcon -split ",")[0].Trim('"')
  if (-not $displayIcon -or -not (Test-Path -LiteralPath $displayIcon -PathType Leaf)) { throw "the uninstall entry's icon '$($installed.DisplayIcon)' is not a file" }
  $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
  $linkIcon = ($link.IconLocation -split ",")[0]
  if (-not $linkIcon -or -not (Test-Path -LiteralPath $linkIcon -PathType Leaf)) { throw "the Start Menu shortcut's icon '$($link.IconLocation)' is not a file" }
  $linkId = (New-Object -ComObject Shell.Application).NameSpace((Split-Path -Parent $shortcut)).ParseName((Split-Path -Leaf $shortcut)).ExtendedProperty("System.AppUserModel.ID")
  if ($linkId -ne $appUserModelId) { throw "the Start Menu shortcut's AppUserModelID is '$linkId', not $appUserModelId" }
  $installedLauncher = Join-Path $folder "Ardia.exe"
  if (-not $link.TargetPath -or -not (Test-Path -LiteralPath $link.TargetPath -PathType Leaf) -or -not [string]::Equals([System.IO.Path]::GetFullPath($link.TargetPath), [System.IO.Path]::GetFullPath($installedLauncher), [StringComparison]::OrdinalIgnoreCase) -or (Get-FileHash -LiteralPath $link.TargetPath).Hash -ne (Get-FileHash -LiteralPath $installedLauncher).Hash) { throw "the Start Menu shortcut opens '$($link.TargetPath)', not the installed $installedLauncher" }
  if ($link.Arguments -ne "") { throw "the Start Menu shortcut passes '$($link.Arguments)', expected empty arguments for GPUI" }
  & (Join-Path $PSScriptRoot "launcher-identity.ps1") -Icon $displayIcon -To $installedLauncher -Check
  if ($LASTEXITCODE -ne 0) { throw "the installed Ardia.exe does not carry Ardia's icon and name" }
  Write-Host "installer-check: GPUI shortcut has Ardia's icon, AppUserModelID $linkId and no WebUI switch; uninstall icon is $displayIcon"

  $exe = $installedLauncher
  $expectedDoc = "`"$exe`" --single-argument %1"
  $expectedOpen = "`"$exe`""
  foreach ($progId in $progIds) {
    $class = "HKCU:\Software\Classes\$progId"
    $command = Default-Value "$class\shell\open\command"
    if ($command -ne $expectedDoc) { throw "$progId's open command is '$command', not '$expectedDoc'" }
    if ((Default-Value "$class\DefaultIcon") -ne "$exe,0") { throw "$progId's icon is '$(Default-Value "$class\DefaultIcon")'" }
    if ((Get-ItemProperty -LiteralPath "$class\Application").ApplicationName -ne "Ardia") { throw "$progId's application name is not Ardia" }
  }
  if ((Get-ItemProperty -LiteralPath $registered).Ardia -ne $capabilities) { throw "RegisteredApplications\Ardia is '$((Get-ItemProperty -LiteralPath $registered).Ardia)', not $capabilities" }
  $caps = Get-ItemProperty -LiteralPath "HKCU:\$capabilities"
  if ($caps.ApplicationName -ne "Ardia" -or $caps.ApplicationIcon -ne "$exe,0") { throw "the Capabilities name or icon is wrong" }
  foreach ($scheme in "http", "https") {
    $handler = (Get-ItemProperty -LiteralPath "HKCU:\$capabilities\URLAssociations").$scheme
    if ($handler -ne "ArdiaHTM") { throw "URLAssociations\$scheme is '$handler', not ArdiaHTM" }
  }
  foreach ($type in $fileTypes.Keys) {
    $progId = $fileTypes[$type]
    $handler = (Get-ItemProperty -LiteralPath "HKCU:\$capabilities\FileAssociations").$type
    if ($handler -ne $progId) { throw "FileAssociations\$type is '$handler', not $progId" }
    if (-not ((Get-Item -LiteralPath "HKCU:\Software\Classes\$type\OpenWithProgids").GetValueNames() -contains $progId)) { throw "$type does not offer $progId in Open with" }
  }
  if ((Get-ItemProperty -LiteralPath "HKCU:\$capabilities\StartMenu").StartMenuInternet -ne "Ardia") { throw "Capabilities\StartMenu does not name StartMenuInternet\Ardia" }
  if ((Default-Value "$client\shell\open\command") -ne $expectedOpen) { throw "StartMenuInternet\Ardia's open command is '$(Default-Value "$client\shell\open\command")'" }
  Write-Host "installer-check: Ardia is registered as a browser and a PDF app: $($progIds -join ' and ') open $command"

  if ($null -ne (Read-RegistryValue $loginItems $loginSeed.Retired)) { throw "the install left the $($loginSeed.Retired) login item" }
  $item = (Read-RegistryValue $loginItems $loginSeed.Item).Data
  if ($item -ne $expectedOpen) { throw "the $($loginSeed.Item) login item is '$item', not '$expectedOpen'" }
  $approval = Read-RegistryValue $loginApprovals $loginSeed.Item
  if (-not $approval -or $approval.Kind -ne [Microsoft.Win32.RegistryValueKind]::Binary -or (($approval.Data | ForEach-Object { $_ }) -join ",") -ne ($loginSeed.Approval -join ",")) { throw "StartupApproved\Run\$($loginSeed.Item) does not carry the approval of $($loginSeed.Retired)" }
  if ($null -ne (Read-RegistryValue $loginApprovals $loginSeed.Retired)) { throw "the install left StartupApproved\Run\$($loginSeed.Retired)" }
  $extra = (Read-RegistryValue $loginItems $loginSeed.ExtraName).Data
  if ($extra -ne $loginSeed.ExtraCommand) { throw "a login item with its own arguments became '$extra'" }
  $unrelated = (Read-RegistryValue $loginItems $unrelatedLoginItem).Data
  if ($unrelated -ne $loginSeed.UnrelatedCommand) { throw "an unrelated login item became '$unrelated'" }
  Write-Host "installer-check: migrated $($loginSeed.Retired) login item to $($loginSeed.Item) ($expectedOpen)"

  $count = @(Get-ChildItem -LiteralPath $folder -Recurse -File).Count
  Write-Host "installer-check: installed Ardia $($installed.DisplayVersion), $count files in $folder"

  if (Test-InShard "1") {
    $verifier = Join-Path (Split-Path -Parent $PSScriptRoot) "verify-packaged-features.mjs"
    $featuresOut = Join-Path ([System.IO.Path]::GetTempPath()) "ardia-installed-features"
    $featureTime = [Diagnostics.Stopwatch]::StartNew()
    & node $verifier --app $folder --platform windows --only updates.configured --expect-updates configured --out $featuresOut | ForEach-Object { Write-Host $_ }
    if ($LASTEXITCODE -ne 0) { throw "the installed copy's Settings › Updates isn't set up (packaged feature check updates.configured, $featuresOut)" }
    Write-Host "installer-check: installed launch, feature verification and shutdown took $($featureTime.ElapsedMilliseconds) ms"
    $quitDeadline = (Get-Date).AddSeconds(30)
    do {
      $running = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($folder, [StringComparison]::OrdinalIgnoreCase) })
      if (-not $running.Count -or (Get-Date) -ge $quitDeadline) { break }
      Start-Sleep -Milliseconds 100
    } while ($true)
    if ($running.Count) { throw "Ardia processes from $folder still run after the feature check: $(($running | ForEach-Object { "$($_.Name) $($_.Id)" }) -join ', ')" }
    Write-Host "installer-check: the installed copy's Settings › Updates is set up"
  }

  if (Test-InShard "5") {
    $manifest = Join-Path $folder $GpuiLayout.Manifest
    $previous = [System.IO.File]::ReadAllLines($manifest)
    if ($previous.Length -gt 1) {
      $previous[0], $previous[-1] = $previous[-1], $previous[0]
      [System.IO.File]::WriteAllLines($manifest, $previous, [System.Text.Encoding]::UTF8)
    }
    $legacyAsset = "ardia-ui\locked-asset.js"
    $legacyPath = Join-Path $folder $legacyAsset
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $legacyPath) | Out-Null
    [System.IO.File]::WriteAllText($legacyPath, "legacy")
    [System.IO.File]::WriteAllText((Join-Path $folder "ardia-webui-files.txt"), "$legacyAsset`r`n", (New-Object System.Text.UTF8Encoding $true))
    $lock = [System.IO.File]::Open($legacyPath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::None)
    try {
      Invoke-Quietly (Resolve-Path -LiteralPath $Setup).Path "the upgrade over a locked legacy asset"
    } finally {
      $lock.Dispose()
    }
    if (-not (Test-Path -LiteralPath $legacyPath -PathType Leaf)) { throw "the upgrade removed $legacyAsset while it was locked" }
    foreach ($path in $previous) {
      if (-not [System.IO.File]::Exists([System.IO.Path]::Combine($folder, $path))) { throw "the upgrade removed a file still in the package: $path" }
    }
    $owned = @(Get-Content -LiteralPath $manifest | ForEach-Object { $_.Trim() })
    $pending = @((Get-ItemProperty -LiteralPath "HKCU:\Software\Ardia\PendingOwnFiles" -ErrorAction SilentlyContinue).($folder.ToLowerInvariant()))
    if (-not ($owned -contains $legacyAsset) -and -not ($pending -contains $legacyAsset)) { throw "the upgrade lost the retry record for the locked $legacyAsset" }
    if (Test-Path -LiteralPath (Join-Path $folder "ardia-webui-files.txt")) { throw "the upgrade recorded $legacyAsset but kept ardia-webui-files.txt" }
    Invoke-Quietly (Resolve-Path -LiteralPath $Setup).Path "the upgrade after the legacy asset unlocked"
    if (Test-Path -LiteralPath $legacyPath) { throw "the next upgrade didn't remove $legacyAsset once it unlocked" }
    if (Test-Path -LiteralPath (Join-Path $folder "ardia-ui")) { throw "the next upgrade left the emptied ardia-ui folder" }
    Write-Host "installer-check: a locked legacy asset keeps its retry record and goes with the next upgrade"
  }

  Check-UpdateWhileFilesAreOpen (Resolve-Path -LiteralPath $Setup).Path

  Invoke-Quietly (Join-Path $folder "unins000.exe") "the uninstaller"
  $deadline = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $deadline -and ((Test-Path -LiteralPath $folder) -or (Test-Path -LiteralPath $entry))) { Start-Sleep -Milliseconds 100 }
  if (Test-Path -LiteralPath $folder) { throw "the uninstaller left $(@(Get-ChildItem -LiteralPath $folder -Recurse -File).Count) files in $folder" }
  if (Test-Path -LiteralPath $entry) { throw "the uninstaller left its uninstall entry" }
  if (Test-Path -LiteralPath $shortcut) { throw "the uninstaller left the Start Menu shortcut" }
  if ($null -ne (Read-RegistryValue $loginItems $loginSeed.Item)) { throw "the uninstaller left the $($loginSeed.Item) login item" }
  if ($null -ne (Read-RegistryValue $loginApprovals $loginSeed.Item)) { throw "the uninstaller left StartupApproved\Run\$($loginSeed.Item)" }
  if ((Read-RegistryValue $loginItems $unrelatedLoginItem).Data -ne $loginSeed.UnrelatedCommand) { throw "the uninstaller changed an unrelated login item" }
  $after = Browser-Leftovers
  if ($after.Count) { throw "the uninstaller left Ardia's browser registration: $($after -join ', ')" }
  $installedByCheck = $false
  Write-Host "installer-check: uninstalled, nothing left in $folder"
} finally {
  $uninstaller = Join-Path $folder "unins000.exe"
  if ($installedByCheck -and (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
    try { Invoke-Quietly $uninstaller "the uninstaller" } catch { Write-Warning "installer-check: cleanup uninstall failed: $($_.Exception.Message)" }
  }
  $restoreFailures = @()
  foreach ($name in $loginSeed.Runs) {
    try { Restore-RegistryValue $loginItems $name $loginSeed.SavedRuns[$name] } catch { $restoreFailures += "Run\$name`: $($_.Exception.Message)" }
  }
  foreach ($name in $loginSeed.Approvals) {
    try { Restore-RegistryValue $loginApprovals $name $loginSeed.SavedApprovals[$name] } catch { $restoreFailures += "StartupApproved\Run\$name`: $($_.Exception.Message)" }
  }
  if ($restoreFailures.Count) { Write-Warning "installer-check: could not restore $($restoreFailures -join '; ')" }
}
