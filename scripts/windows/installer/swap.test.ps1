$ErrorActionPreference = "Stop"
$windows = Split-Path -Parent $PSScriptRoot
. (Join-Path $windows "gpui-layout.ps1")
. (Join-Path $windows "inno-compiler.ps1")

$folder = Join-Path $env:LOCALAPPDATA "Programs\Ardia"
$staging = Join-Path $folder "Ardia.update"
$ready = Join-Path $staging "ready"
$list = Join-Path $ready "ardia-ready-files.txt"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{47A92F18-32B0-4548-A1EF-72C217FE1836}_is1"
foreach ($item in "Ardia", "Ardia WebUI") {
  if ((Get-Item -LiteralPath "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).Property -contains $item) { throw "the login item '$item' exists, and the uninstaller in this test could remove it" }
}
if ((Test-Path -LiteralPath $folder) -or (Test-Path -LiteralPath $entry)) { throw "Ardia is already installed for this user" }

$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("ardia-swap-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $scratch | Out-Null

function Invoke-Compiler([string[]]$arguments) {
  & $iscc @arguments
  if ($LASTEXITCODE -ne 0) { throw "ISCC exited with $LASTEXITCODE" }
}

function New-Setup([string]$name, [string[]]$files, [string]$script, [string[]]$extra = @()) {
  $source = Join-Path $scratch "source-$name"
  foreach ($file in $files) {
    $path = Join-Path $source $file
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    $text = [System.Text.Encoding]::ASCII.GetBytes("$(if ($name -in "old", "late") { $name } else { "new" }) $file")
    $library = if ($file -in "ArdiaApp.dll", "chrome.dll") { [System.IO.File]::ReadAllBytes((Join-Path $env:SystemRoot "System32\version.dll")) } else { [byte[]]::new(0) }
    [System.IO.File]::WriteAllBytes($path, [byte[]]($library + $text))
  }
  Copy-Item -LiteralPath $program -Destination (Join-Path $source "Ardia.exe")
  $uninstall = Join-Path $scratch "uninstall-$name.iss"
  Write-UninstallList $source $uninstall
  $manifest = Join-Path $scratch "manifest-$name.txt"
  Write-GpuiManifest $source $manifest
  $retired = Join-Path $scratch "retired-shell.txt"
  Write-RetiredLegacyList $retired
  $kept = Join-Path $scratch "kept-files.txt"
  Write-KeptFileList $kept
  $variant = Join-Path $scratch "$name.iss"
  [System.IO.File]::WriteAllText($variant, $script)
  Invoke-Compiler (@("/Q", "/DSource=$source", "/DOut=$scratch", "/DCpu=$name", "/DAllowed=x64compatible", "/DVersion=$(if ($name -eq "old") { 1 } else { 2 })", "/DIcon=$(Join-Path $windows "engine\inputs\Ardia.ico")", "/DShellManifest=$manifest", "/DUninstallList=$uninstall", "/DRetiredList=$retired", "/DKeptList=$kept", "/DCompressionLevel=none", "/DSolidCompressionMode=no", "/DNoLzmaThreads") + $extra + $variant)
  return Join-Path $scratch "Ardia-Setup-$name.exe"
}

function Invoke-Setup([string]$setup, [string[]]$extra = @("/NOCLOSEAPPLICATIONS")) {
  $script:log = Join-Path $scratch "$([guid]::NewGuid().ToString('N')).log"
  $run = Start-Process -FilePath $setup -ArgumentList (@("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$log`"") + $extra) -Wait -PassThru
  return $run.ExitCode
}

function Get-Said {
  return @(Get-Content -LiteralPath $log | Where-Object { $_ -match "Update: |Abort|Rolling back|xception|error|Installation process|exit code" } | Select-Object -Last 15) -join "`n"
}

function Get-Installed {
  $all = @{}
  if (Test-Path -LiteralPath $folder) {
    Get-ChildItem -LiteralPath $folder -Recurse -File -Force | Where-Object { $_.Name -notlike "unins*" -and $_.Name -notlike "is-*.tmp" -and $_.Name -ne "reopened.txt" } | ForEach-Object {
      $all[$_.FullName.Substring($folder.Length + 1)] = (Get-FileHash -LiteralPath $_.FullName).Hash
    }
  }
  return $all
}

function Get-With([hashtable]$files, [string]$name) {
  $more = $files.Clone()
  $more[$name] = (Get-FileHash -LiteralPath (Join-Path $folder $name)).Hash
  return $more
}

function Assert-Same([hashtable]$expected, [string]$what, [hashtable]$found = (Get-Installed)) {
  $wrong = @(@($expected.Keys) + @($found.Keys) | Sort-Object -Unique | Where-Object { $expected[$_] -ne $found[$_] })
  if ($wrong.Count) { throw "$what`: these files differ: $($wrong -join ', ')`n$(Get-Said)" }
}

function Assert-Equal($found, $expected, [string]$what) {
  if ($found -ne $expected) { throw "$what is '$found', expected '$expected'`n$(Get-Said)" }
}

function Assert-Prepared([string]$setup, [hashtable]$installed, [string]$cpu, [string]$what) {
  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt"), "$setup.blocked" -ErrorAction SilentlyContinue
  $registered = Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion
  Assert-Equal (Invoke-Setup $setup "/relaunch=1", "/prepare=1") 7 "the exit code of $what"
  $found = Get-Installed
  foreach ($name in @($found.Keys | Where-Object { $_ -like "Ardia.update\ready\*" })) { $found.Remove($name) }
  Assert-Same $installed $what $found
  Assert-Equal (Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion) $registered "the registered version after $what"
  if ((Test-Path -LiteralPath (Join-Path $folder "reopened.txt")) -or (Test-Path -LiteralPath "$setup.blocked")) { throw "$what opens Ardia or leaves a note" }
  $stamp = if (Test-Path -LiteralPath $list) { @(Get-Content -LiteralPath $list)[0] } else { "" }
  Assert-Equal $stamp $(if ($cpu) { "2 $cpu" } else { "" }) "the version unpacked by $what"
}

function Get-FileId([string]$path) {
  $id = "$(& fsutil.exe file queryFileID $path)"
  if ($LASTEXITCODE -ne 0) { throw "no file ID for ${path}: $id" }
  return $id
}

function Start-Holder([string]$name, [string]$starts, [int]$seconds) {
  Remove-Item -LiteralPath (Join-Path $scratch "holding.txt") -ErrorAction SilentlyContinue
  $path = (Join-Path $folder $name).Replace("'", "''")
  $noted = (Join-Path $scratch "holding.txt").Replace("'", "''")
  $begins = (Join-Path $staging "swap.txt").Replace("'", "''")
  $code = @"
`$until = (Get-Date).AddSeconds(60)
while ((Get-Date) -lt `$until) {
  try {
    if ('$starts' -eq 'new' -and -not [IO.File]::ReadAllText('$path').Contains('new ')) { Start-Sleep -Milliseconds 50; continue }
    `$held = if ('$starts' -eq 'loaded') { (Add-Type -PassThru -Name Load -Namespace Swap -MemberDefinition '[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadLibraryExW(string name, IntPtr unused, uint flags);')::LoadLibraryExW('$path', [IntPtr]::Zero, 1) } else { [IO.File]::Open('$path', 'Open', 'Read', 'Read') }
    if (`$held -eq [IntPtr]::Zero) { exit 2 }
    [IO.File]::WriteAllText('$noted', 'yes')
    while ('$starts' -eq 'swap' -and -not (Test-Path -LiteralPath '$begins') -and (Get-Date) -lt `$until) { Start-Sleep -Milliseconds 20 }
    Start-Sleep -Seconds $seconds
    if ('$starts' -ne 'loaded') { `$held.Dispose() }
    exit 0
  } catch { }
}
exit 1
"@
  $process = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList "-NoProfile", "-EncodedCommand", ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))) -PassThru
  $null = $process.Handle
  return $process
}

function Wait-Holding {
  $deadline = (Get-Date).AddSeconds(30)
  while (-not (Test-Path -LiteralPath (Join-Path $scratch "holding.txt")) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 50 }
  if (-not (Test-Path -LiteralPath (Join-Path $scratch "holding.txt"))) { throw "the test's own program doesn't hold its file" }
}

function Wait-Reopened([string]$what) {
  $deadline = (Get-Date).AddSeconds(30)
  while (-not (Test-Path -LiteralPath (Join-Path $folder "reopened.txt")) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
  if (-not (Test-Path -LiteralPath (Join-Path $folder "reopened.txt"))) { throw "Ardia doesn't open again after $what`n$(Get-Said)" }
  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt")
}

function Remove-Install {
  $uninstaller = Join-Path $folder "unins000.exe"
  if (Test-Path -LiteralPath $uninstaller) { Start-Process -FilePath $uninstaller -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait }
  $deadline = (Get-Date).AddSeconds(20)
  while ((Test-Path -LiteralPath $folder) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
}

function Reset-ToOld {
  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt") -ErrorAction SilentlyContinue
  Remove-Install
  Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
  Assert-Equal (Invoke-Setup $old) 0 "the old version's exit code"
  Assert-Same $was "the old version"
}

try {
  $iscc = Find-InnoCompiler (Get-InnoCandidates (Join-Path $scratch "inno")) { param($candidate) Test-InnoCompiler $candidate $scratch }
  if (-not $iscc) { throw "no Inno Setup 6.3 or later was found" }
  $probe = Join-Path $scratch "probe.iss"
  [System.IO.File]::WriteAllText($probe, @"
[Setup]
AppName=Ardia reopen probe
AppVersion=1
DefaultDirName={tmp}
PrivilegesRequired=lowest
OutputDir=.
OutputBaseFilename=probe
[Code]
function InitializeSetup: Boolean;
begin
  SaveStringToFile(ExpandConstant('{src}\reopened.txt'), 'yes', False);
  Result := False;
end;
"@)
  Invoke-Compiler "/Q", $probe
  $program = Join-Path $scratch "probe.exe"

  $script = [System.IO.File]::ReadAllText((Join-Path $PSScriptRoot "Ardia.iss"))
  $before = "ArdiaApp.dll", "chrome.dll", "chrome_elf.dll", "Ardia.build.json", "resources.pak", "locales\en-US.pak", "Resources\gone.txt"
  $after = "ArdiaApp.dll", "chrome.dll", "chrome_elf.dll", "Ardia.build.json", "resources.pak", "locales\en-US.pak", "locales\added.pak", "fresh\deep\added.txt"
  $old = New-Setup "old" $before $script
  $new = New-Setup "new" $after $script
  $needy = New-Setup "needy" $after $script "/DNeededMB=999999999"
  $step = "        Replaced := Replaced + 1"
  if ($script.Split($step).Count -ne 2) { throw "Ardia.iss doesn't count the replaced files exactly once" }
  $dies = $script.Replace($step, "      begin`r`n$step;`r`n        if Replaced = 3 then ExitProcess(9);`r`n      end").Replace("function RelaunchAsked: Boolean;", "procedure ExitProcess(Code: Cardinal);`r`n  external 'ExitProcess@kernel32.dll stdcall';`r`n`r`nfunction RelaunchAsked: Boolean;")
  $killed = New-Setup "killed" $after $dies
  $paused = New-Setup "paused" $after $script.Replace($step, "      begin`r`n$step;`r`n        if Replaced = 1 then begin SaveStringToFile(StagingFolder + '\paused.txt', '', False); Sleep(8000); end;`r`n      end")

  $back = "IntToStr(I), Deadline) then Continue;"
  if ($script.Split($back).Count -ne 2) { throw "Ardia.iss doesn't put the old files back exactly once" }
  $killedBack = New-Setup "killed-back" $after ($script.Replace($back, "IntToStr(I), Deadline) then begin if Names[I] = 'chrome.dll' then ExitProcess(9); Continue; end;").Replace("function RelaunchAsked: Boolean;", "procedure ExitProcess(Code: Cardinal);`r`n  external 'ExitProcess@kernel32.dll stdcall';`r`n`r`nfunction RelaunchAsked: Boolean;"))

  $limit = "GetTickCount64 + 60000"
  if ($script.Split($limit).Count -ne 2) { throw "Ardia.iss doesn't limit the way back exactly once" }
  $impatient = New-Setup "impatient" $after $script.Replace($limit, "GetTickCount64 + 2000")
  $unpacks = "    Result := StagingFolder + '\new'"
  if ($script.Split($unpacks).Count -ne 2) { throw "Ardia.iss doesn't name the folder for the new files exactly once" }
  $unpackable = New-Setup "unpackable" $after $script.Replace($unpacks, "  begin`r`n    if Installing then RaiseException('no space left');`r`n    Result := StagingFolder + '\new';`r`n  end")
  $asks = "function AppBlocksUpdate: Boolean;"
  $answers = "  Result := BlocksUpdate(ExpandConstant('{app}\Ardia.exe'))"
  if ($script.Split($asks).Count -ne 2 -or $script.Split($answers).Count -ne 2) { throw "Ardia.iss doesn't ask whether the app blocks an update exactly once" }
  $glanced = New-Setup "glanced" $after $script.Replace($asks, "var`r`n  Asked: Integer;`r`n`r`n$asks").Replace($answers, "  Asked := Asked + 1;`r`n  Result := (Asked = 2) or BlocksUpdate(ExpandConstant('{app}\Ardia.exe'))")
  $keeps = "    OldKept := KeepOldFiles(Names);"
  if ($script.Split($keeps).Count -ne 2) { throw "Ardia.iss doesn't keep the old files exactly once" }
  $unkept = New-Setup "unkept" $after $script.Replace($keeps, "    OldKept := KeepOldFiles(Names) and (Names.Count < 0);")

  $codes = "1260, 4551,"
  if ($script.Split($codes).Count -ne 2) { throw "Ardia.iss doesn't list the app-control errors exactly once" }
  $blocked = New-Setup "blocked" $after $script.Replace($codes, "1260, 193,")
  $unpacks = "  if UnpackedAndScanned(Unpacked)"
  if ($script.Split($unpacks).Count -ne 2) { throw "Ardia.iss doesn't unpack ahead exactly once" }
  $late = New-Setup "late" $after $script.Replace($unpacks, "  SaveStringToFile(ExpandConstant('{src}\late.txt'), '', False);`r`n  while not FileExists(ExpandConstant('{src}\go.txt')) do Sleep(50);`r`n$unpacks")

  $takes = "  if not InterruptedSwapUndone or not ReadyFilesTakenOrGone then"
  if ($script.Split($takes).Count -ne 2) { throw "Ardia.iss doesn't take the unpacked files exactly once" }
  $twice = New-Setup "twice" $after $script.Replace($takes, $takes.Replace(" then", " or not InterruptedSwapUndone or not ReadyFilesTakenOrGone then"))

  Assert-Equal (Invoke-Setup $new "/relaunch=1", "/prepare=1") 7 "unpacking ahead without an install"
  if (Test-Path -LiteralPath $folder) { throw "unpacking ahead without an install leaves $folder" }
  Assert-Equal (Invoke-Setup $needy) 7 "a first install without enough space"
  $said = [System.IO.File]::ReadAllText($log)
  if (-not $said.Contains("free disk space to install, but only") -or $said.Contains("current version") -or (Get-Installed).Count) { throw "a first install without enough space says or leaves the wrong thing" }

  Assert-Equal (Invoke-Setup $new) 0 "a first install's exit code"
  $wanted = Get-Installed
  if (-not $wanted["fresh\deep\added.txt"] -or (Test-Path -LiteralPath $staging)) { throw "a first install isn't complete or leaves $staging" }
  Remove-Install
  if (Test-Path -LiteralPath $folder) { throw "uninstalling a first install leaves $((Get-Installed).Keys -join ', ')" }

  Assert-Equal (Invoke-Setup $old) 0 "the old version's exit code"
  $was = Get-Installed
  Assert-Equal (Invoke-Setup $new) 0 "an update's exit code"
  Assert-Same $wanted "an update"
  Assert-Equal (Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion) "2" "the registered version after an update"
  Remove-Install
  if (Test-Path -LiteralPath $folder) { throw "uninstalling after an update leaves $((Get-Installed).Keys -join ', ')" }
  Write-Host "swap: a first install and an update are complete, and uninstalling leaves nothing"

  Reset-ToOld
  Assert-Prepared $new $was "new" "unpacking ahead"
  $unpacked = Get-FileId (Join-Path $ready "chrome.dll")
  Assert-Prepared $new $was "new" "unpacking ahead again"
  Assert-Equal (Get-FileId (Join-Path $ready "chrome.dll")) $unpacked "the file after unpacking ahead again"
  $held = [System.IO.File]::Open((Join-Path $folder "chrome.dll"), "Open", "Read", "Read")
  try { $code = Invoke-Setup $new "/NOCLOSEAPPLICATIONS", "/relaunch=1" } finally { $held.Dispose() }
  Assert-Equal $code 7 "an update while Ardia still runs"
  Wait-Reopened "an update while its file is in use"
  Assert-Equal (Get-FileId (Join-Path $ready "chrome.dll")) $unpacked "the unpacked file after an update while Ardia still runs"
  Assert-Equal (Invoke-Setup $new) 0 "an update that was unpacked ahead"
  Assert-Same $wanted "an update that was unpacked ahead"
  Assert-Equal (Get-FileId (Join-Path $folder "chrome.dll")) $unpacked "the file installed by an update that was unpacked ahead"
  Assert-Equal (Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion) "2" "the registered version after an update that was unpacked ahead"
  Assert-Prepared $new $wanted "" "unpacking the installed version ahead"
  if (Test-Path -LiteralPath $staging) { throw "an update that was unpacked ahead leaves $staging" }
  Remove-Install
  if (Test-Path -LiteralPath $folder) { throw "uninstalling after an update that was unpacked ahead leaves $((Get-Installed).Keys -join ', ')" }
  Write-Host "swap: unpacking ahead changes nothing, and the update after it uses those files and is complete"

  $damages = [ordered]@{
    "a file of another size" = { [System.IO.File]::AppendAllText((Join-Path $ready "resources.pak"), "x") }
    "a program with one other byte" = { $bytes = [System.IO.File]::ReadAllBytes((Join-Path $ready "chrome.dll")); $bytes[-1] = $bytes[-1] -bxor 1; [System.IO.File]::WriteAllBytes((Join-Path $ready "chrome.dll"), $bytes) }
    "a missing file" = { Remove-Item -LiteralPath (Join-Path $ready "locales\added.pak") }
    "a file too many" = { [System.IO.File]::WriteAllText((Join-Path $ready "more.txt"), "x") }
    "no list" = { Remove-Item -LiteralPath $list }
    "files of another build" = { Assert-Prepared $paused $was "paused" "unpacking another build ahead" }
    "a link in its place" = { Move-Item -LiteralPath $ready -Destination (Join-Path $scratch "elsewhere"); New-Item -ItemType Junction -Path $ready -Target (Join-Path $scratch "elsewhere") | Out-Null }
  }
  foreach ($damage in $damages.Keys) {
    Reset-ToOld
    Assert-Prepared $new $was "new" "unpacking ahead"
    & $damages[$damage]
    Assert-Equal (Invoke-Setup $new) 0 "an update with $damage"
    Assert-Same $wanted "an update with $damage"
    if (-not [System.IO.File]::ReadAllText($log).Contains("so everything is unpacked") -or (Test-Path -LiteralPath $staging)) { throw "an update with $damage uses the unpacked files or leaves $staging`n$(Get-Said)" }
  }
  if (-not (Test-Path -LiteralPath (Join-Path $scratch "elsewhere\chrome.dll"))) { throw "clearing a link deleted the files behind it" }
  Write-Host "swap: a damaged, incomplete, linked or other copy leads to a full install"

  Reset-ToOld
  Assert-Prepared $twice $was "twice" "unpacking ahead"
  Assert-Equal (Invoke-Setup $twice) 0 "an update that prepares to install twice"
  Assert-Same $wanted "an update that prepares to install twice"
  Write-Host "swap: a setup that goes back and on again still installs the complete new version"

  Reset-ToOld
  Assert-Prepared $new $was "new" "unpacking ahead"
  $held = [System.IO.File]::Open((Join-Path $folder "resources.pak"), "Open", "Read", "Read")
  try { $code = Invoke-Setup $new } finally { $held.Dispose() }
  Assert-Equal $code 4 "an update that was unpacked ahead while resources.pak is in use"
  Assert-Same $was "an update that was unpacked ahead while resources.pak is in use"
  Assert-Prepared $new $was "new" "unpacking ahead"
  Assert-Prepared $needy $was "" "unpacking ahead without enough space"
  Assert-Prepared $blocked $was "" "unpacking blocked files ahead"
  if (Test-Path -LiteralPath $staging) { throw "unpacking ahead without a result leaves $staging" }
  $setup = Start-Process -FilePath $late -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/relaunch=1", "/prepare=1" -PassThru
  $null = $setup.Handle
  $deadline = (Get-Date).AddSeconds(60)
  while (-not (Test-Path -LiteralPath (Join-Path $scratch "late.txt")) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 50 }
  try { $code = Invoke-Setup $new } finally { [System.IO.File]::WriteAllText((Join-Path $scratch "go.txt"), "") }
  Assert-Equal $code 0 "an update while another setup unpacks ahead"
  $setup.WaitForExit()
  Assert-Equal $setup.ExitCode 7 "unpacking ahead while another setup installs"
  Assert-Same $wanted "an update while another setup unpacks ahead"
  if (Test-Path -LiteralPath $staging) { throw "unpacking ahead too late leaves $staging" }
  Reset-ToOld
  Assert-Prepared $new $was "new" "unpacking ahead"
  Remove-Install
  if (Test-Path -LiteralPath $folder) { throw "uninstalling with an unpacked update leaves $((Get-Installed).Keys -join ', ')" }
  Write-Host "swap: a skipped or late copy leaves nothing, and neither does uninstalling with one that waits"

  Reset-ToOld
  Assert-Equal (Invoke-Setup $needy "/NOCLOSEAPPLICATIONS", "/relaunch=1") 7 "a silent update without enough space"
  Assert-Equal ([System.IO.File]::ReadAllText("$needy.blocked")) "-1" "the note for the next start"
  Assert-Same $was "a silent update without enough space"
  Wait-Reopened "a silent update without enough space"
  Write-Host "swap: a silent update without enough space changes nothing, leaves a note and opens Ardia again"

  $pending = { (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager" -ErrorAction SilentlyContinue).PendingFileRenameOperations -match [regex]::Escape($folder) }
  foreach ($name in "ArdiaApp.dll", "chrome.dll", "resources.pak", "locales\en-US.pak", "Ardia.build.json") {
    $held = [System.IO.File]::Open((Join-Path $folder $name), "Open", "Read", "Read")
    try { $code = Invoke-Setup $new } finally { $held.Dispose() }
    if ($code -eq 0) { throw "an update reports success although $name was in use`n$(Get-Said)" }
    Assert-Same $was "an update while $name is in use"
    Assert-Equal (Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion) "1" "the registered version after an update while $name is in use"
    if (& $pending) { throw "an update while $name is in use left a replacement for the next restart" }
    Write-Host "swap: while $name is in use, the update ends with $code and every old file stays"
  }

  Assert-Equal (Invoke-Setup $killed) 9 "the killed setup's exit code"
  $mixed = Get-Installed
  Assert-Prepared $new $mixed "" "unpacking ahead after a killed setup"
  if ($mixed["chrome.dll"] -ne $wanted["chrome.dll"] -or $mixed["Ardia.build.json"] -ne $was["Ardia.build.json"]) { throw "the setup wasn't killed in the middle of the swap" }
  Assert-Equal (Invoke-Setup $needy) 7 "a setup without enough space"
  if (-not [System.IO.File]::ReadAllText($log).Contains("Your current version of Ardia is untouched")) { throw "an update without enough space doesn't say that the old version is untouched" }
  Assert-Same $was "a setup that can't install after a killed one"
  $null = Invoke-Setup $killed
  Assert-Equal (Invoke-Setup $new) 0 "the update after a killed one"
  Assert-Same $wanted "the update after a killed one"
  Reset-ToOld
  $null = Invoke-Setup $killed
  [System.IO.File]::WriteAllText((Join-Path $staging "swap.txt"), "..\outside.txt`r`nchrome.dll`r`n")
  Assert-Equal (Invoke-Setup $needy) 7 "a setup that can't install after a damaged list"
  Assert-Same $was "a setup that can't install after a damaged list"
  Assert-Equal (Invoke-Setup $new) 0 "the update after a damaged list"
  Assert-Same $wanted "the update after a damaged list"
  Reset-ToOld
  foreach ($name in "ArdiaApp.dll", "chrome.dll") {
    $holder = Start-Holder $name "loaded" 12
    Wait-Holding
    Assert-Equal (Invoke-Setup $new) 4 "an update while a program has $name loaded"
    Assert-Same $was "an update while a program has $name loaded"
    $holder.WaitForExit()
    Assert-Equal $holder.ExitCode 0 "the program that has $name loaded"
  }
  $setup = Start-Process -FilePath $paused -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS" -PassThru
  $null = $setup.Handle
  try {
    $deadline = (Get-Date).AddSeconds(60)
    while (-not (Test-Path -LiteralPath (Join-Path $staging "paused.txt")) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 50 }
    if (-not (Test-Path -LiteralPath (Join-Path $staging "paused.txt"))) { throw "the setup didn't stop in the middle of the swap" }
    $holder = Start-Holder "chrome.dll" "loaded" 20
    Wait-Holding
  } catch {
    & taskkill.exe /PID $setup.Id /T /F 2>&1 | Out-Null
    throw
  }
  $setup.WaitForExit()
  Assert-Equal $setup.ExitCode 4 "an update when a program loads the old chrome.dll in the middle of the swap"
  Assert-Same $was "an update when a program loads the old chrome.dll in the middle of the swap"
  $holder.WaitForExit()
  Assert-Equal $holder.ExitCode 0 "the program that loads the old chrome.dll"
  Write-Host "swap: a program that has a library loaded, before or during the swap, stops the update and every old file stays"

  foreach ($name in "ArdiaApp.dll", "chrome.dll", "resources.pak") {
    $holder = Start-Holder $name "swap" 2
    Wait-Holding
    Assert-Equal (Invoke-Setup $new) 0 "an update while $name is held for 2 seconds"
    Assert-Same $wanted "an update while $name is held for 2 seconds"
    if ($name -eq "resources.pak" -and -not (Get-Said).Contains("$name was in use for a moment")) { throw "the update didn't wait for $name" }
    $holder.WaitForExit()
    Assert-Equal $holder.ExitCode 0 "the program that holds $name"
    Reset-ToOld
  }
  Write-Host "swap: a file held for 2 seconds only delays the update"

  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt") -ErrorAction SilentlyContinue
  Assert-Equal (Invoke-Setup $glanced "/NOCLOSEAPPLICATIONS", "/relaunch=1") 0 "an update when a program opens a file right after setup found it free"
  Assert-Same $wanted "an update when a program opens a file right after setup found it free"
  Wait-Reopened "an update when a program opens a file right after setup found it free"
  Reset-ToOld

  Assert-Equal (Invoke-Setup $unkept "/NOCLOSEAPPLICATIONS", "/relaunch=1") 4 "an update that can't keep the old files"
  Assert-Same $was "an update that can't keep the old files"
  Assert-Equal ([System.IO.File]::ReadAllText("$unkept.blocked")) "-1" "the note of an update that can't keep the old files"
  Write-Host "swap: an update that can't keep the old files changes nothing and names the disk, not a running Ardia"

  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt") -ErrorAction SilentlyContinue
  $code = Invoke-Setup $unpackable "/NOCLOSEAPPLICATIONS", "/relaunch=1"
  if ($code -eq 0) { throw "an update that can't unpack its files reports success" }
  Assert-Same $was "an update that can't unpack its files"
  Assert-Equal ([System.IO.File]::ReadAllText("$unpackable.blocked")) "-1" "the note of an update that can't unpack its files"
  Wait-Reopened "an update that can't unpack its files"
  Write-Host "swap: an update that can't unpack its files changes nothing, leaves a note and opens Ardia again"

  $held = [System.IO.File]::Open((Join-Path $folder "resources.pak"), "Open", "Read", "Read")
  $holder = Start-Holder "ArdiaApp.dll" "new" 10
  try { $code = Invoke-Setup $new } finally { $held.Dispose() }
  Assert-Equal $code 4 "an update that has to go back while ArdiaApp.dll is held"
  Assert-Same $was "an update that has to go back while ArdiaApp.dll is held"
  if (-not (Get-Said).Contains("ArdiaApp.dll was in use for a moment")) { throw "ArdiaApp.dll wasn't held on the way back" }
  $holder.WaitForExit()
  Assert-Equal $holder.ExitCode 0 "the program that holds the new ArdiaApp.dll"

  $held = [System.IO.File]::Open((Join-Path $folder "resources.pak"), "Open", "Read", "Read")
  $holder = Start-Holder "locales\added.pak" "new" 10
  try { $code = Invoke-Setup $new } finally { $held.Dispose() }
  Assert-Equal $code 4 "an update that has to go back while a new file is held"
  Assert-Same $was "an update that has to go back while a new file is held"
  $holder.WaitForExit()
  Assert-Equal $holder.ExitCode 0 "the program that holds the new file"

  $held = [System.IO.File]::Open((Join-Path $folder "resources.pak"), "Open", "Read", "Read")
  try { $code = Invoke-Setup $killedBack } finally { $held.Dispose() }
  Assert-Equal $code 9 "a setup killed on the way back"
  if ((Get-Installed)["ArdiaApp.dll"] -ne $wanted["ArdiaApp.dll"] -or (Get-Installed)["chrome.dll"] -ne $was["chrome.dll"]) { throw "the setup wasn't killed on the way back" }
  Assert-Equal (Invoke-Setup $needy) 7 "a setup that can't install after one killed on the way back"
  Assert-Same $was "a setup that can't install after one killed on the way back"
  Reset-ToOld
  $holder = Start-Holder "Ardia.update\swap.txt" "any" 30
  Assert-Equal (Invoke-Setup $paused) 0 "an update whose list is held"
  if (-not (Test-Path -LiteralPath (Join-Path $staging "swap.txt"))) { throw "the list wasn't held after the update" }
  Assert-Equal (Invoke-Setup $needy) 7 "a setup that can't install after an update whose list was held"
  if (-not (Get-Said).Contains("the list of files is in use")) { throw "the list wasn't held any more for the second setup" }
  $holder.WaitForExit()
  Assert-Equal $holder.ExitCode 0 "the program that holds the list"
  Assert-Equal (Invoke-Setup $needy) 7 "a setup that can't install once the list is free"
  Assert-Same $wanted "a finished update whose list was held"

  Reset-ToOld
  New-Item -ItemType Directory -Force -Path $staging | Out-Null
  [System.IO.File]::WriteAllText((Join-Path $staging "done.txt"), "")
  $held = [System.IO.File]::Open((Join-Path $staging "done.txt"), "Open", "Read", "Read")
  try { $code = Invoke-Setup $new } finally { $held.Dispose() }
  Assert-Equal $code 7 "an update while the mark of an earlier one can't be removed"
  Assert-Same (Get-With $was "Ardia.update\done.txt") "an update while the mark of an earlier one can't be removed"
  Reset-ToOld

  Remove-Item -LiteralPath (Join-Path $folder "reopened.txt") -ErrorAction SilentlyContinue
  $held = [System.IO.File]::Open((Join-Path $folder "resources.pak"), "Open", "Read", "Read")
  $holder = Start-Holder "ArdiaApp.dll" "new" 20
  try { $code = Invoke-Setup $impatient "/NOCLOSEAPPLICATIONS", "/relaunch=1" } finally { $held.Dispose() }
  Assert-Equal $code 4 "an update that can't go back in time"
  $holder.WaitForExit()
  Assert-Equal $holder.ExitCode 0 "the program that holds the new ArdiaApp.dll for longer"
  if ((Test-Path -LiteralPath (Join-Path $folder "reopened.txt")) -or -not (Test-Path -LiteralPath (Join-Path $staging "swap.txt"))) { throw "an update that can't go back in time opens Ardia or forgets the way back" }
  Assert-Equal (Invoke-Setup $needy) 7 "a setup that can't install after one that couldn't go back in time"
  Assert-Same $was "a setup that can't install after one that couldn't go back in time"
  Write-Host "swap: a way back that is blocked waits, and one that is killed is finished by the next setup"
  Write-Host "swap: after a setup killed halfway, the next one brings the old version back or finishes the new one"
} finally {
  Remove-Install
  Remove-Item -LiteralPath $folder, $scratch -Recurse -Force -ErrorAction SilentlyContinue
}
