$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "gpui-layout.ps1")

$failures = @()

function Check([string]$Name, $Expected, $Actual) {
  if ("$Expected" -eq "$Actual") { Write-Host "pass: $Name" } else { $script:failures += "$Name`: expected '$Expected', got '$Actual'" }
}

function Check-Throws([string]$Name, [string]$Pattern, [scriptblock]$Action) {
  try {
    & $Action
    $script:failures += "$Name`: did not throw"
  } catch {
    if ($_.Exception.Message -match $Pattern) { Write-Host "pass: $Name" } else { $script:failures += "$Name`: threw '$($_.Exception.Message)', expected /$Pattern/" }
  }
}

function New-ValidLayout([string]$Path) {
  New-Item -ItemType Directory -Force -Path (Join-Path $Path "Resources\Extensions\ublock") | Out-Null
  foreach ($name in "Ardia.exe", "ArdiaApp.dll", "chrome.dll", "Ardia.build.json", "ardia-update-verify.exe", "windows-update.pem") {
    [System.IO.File]::WriteAllText((Join-Path $Path $name), "stub")
  }
  [System.IO.File]::WriteAllText((Join-Path $Path "Resources\Extensions\ublock\manifest.json"), "{}")
  [System.IO.File]::WriteAllText((Join-Path $Path "Resources\Extensions\ublock.fingerprint"), "abc`n")
  New-Item -ItemType Directory -Force -Path (Join-Path $Path "Resources\Extensions\ubol") | Out-Null
  [System.IO.File]::WriteAllText((Join-Path $Path "Resources\Extensions\ubol\manifest.json"), "{}")
  return $Path
}

$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("ardia-gpui-layout-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $scratch | Out-Null
try {
  $good = New-ValidLayout (Join-Path $scratch "good")

  $incomplete = Join-Path $scratch "incomplete"
  New-Item -ItemType Directory -Force -Path (Join-Path $incomplete "Resources\Extensions\ublock") | Out-Null
  Check "legacy dev builds without uBlock need reassembly" $false (Test-GpuiBlocker $incomplete)
  [IO.File]::WriteAllText((Join-Path $incomplete "Resources\Extensions\ublock\manifest.json"), "{}")
  Check "a missing uBlock fingerprint needs reassembly" $false (Test-GpuiBlocker $incomplete)
  Check "the assembled blocker can be reused" $true (Test-GpuiBlocker $good)

  Check "valid GPUI layout reports no problems" 0 (Get-GpuiLayoutProblems $good).Count

  $manifest = Join-Path $scratch "ardia-gpui-files.txt"
  Write-GpuiManifest $good $manifest
  $entries = @(Get-Content -LiteralPath $manifest | Where-Object { $_ })
  Check "manifest includes ArdiaApp.dll" $true ($entries -contains "ArdiaApp.dll")
  Check "manifest includes bundled uBlock manifest" $true ($entries -contains "Resources\Extensions\ublock\manifest.json")

  [System.IO.File]::WriteAllText((Join-Path $good "Ardia.test-build"), "")
  Check "test-build marker fails shippable layout check" 1 (Get-GpuiLayoutProblems $good).Count
  Check "test-build marker allowed with -AllowTestBuild" 0 (Get-GpuiLayoutProblems $good -AllowTestBuild).Count
  Remove-Item -LiteralPath (Join-Path $good "Ardia.test-build") -Force

  New-Item -ItemType Directory -Force -Path (Join-Path $good "ardia-ui") | Out-Null
  Check "retired ardia-ui folder fails layout check" 1 (Get-GpuiLayoutProblems $good).Count
  Remove-Item -LiteralPath (Join-Path $good "ardia-ui") -Recurse -Force

  [System.IO.File]::WriteAllText((Join-Path $good "hermes.dll"), "stub")
  Check "retired hermes.dll fails layout check" 1 (Get-GpuiLayoutProblems $good).Count
  Remove-Item -LiteralPath (Join-Path $good "hermes.dll") -Force

  New-Item -ItemType Directory -Force -Path (Join-Path $good "fr-FR") | Out-Null
  [System.IO.File]::WriteAllText((Join-Path $good "fr-FR\Microsoft.ui.xaml.dll.mui"), "stub")
  Check "retired wildcard entry fails layout check" 1 (Get-GpuiLayoutProblems $good).Count
  Remove-Item -LiteralPath (Join-Path $good "fr-FR") -Recurse -Force

  [System.IO.File]::WriteAllText((Join-Path $good "ardia-webui-migrate.exe"), "stub")
  [System.IO.File]::WriteAllText((Join-Path $good "Ardia.test-build"), "")
  Check "every problem is counted" 2 (Get-GpuiLayoutProblems $good).Count
  Remove-Item -LiteralPath (Join-Path $good "ardia-webui-migrate.exe") -Force
  Remove-Item -LiteralPath (Join-Path $good "Ardia.test-build") -Force

  [System.IO.File]::WriteAllText((Join-Path $good "ardia-plugin-host.exe"), "stub")
  Check "a leftover ardia-plugin-host.exe fails layout check" 1 (Get-GpuiLayoutProblems $good).Count
  Check "the retired plugin host problem names it" $true ((Get-GpuiLayoutProblems $good)[0] -match "ardia-plugin-host\.exe")
  Remove-Item -LiteralPath (Join-Path $good "ardia-plugin-host.exe") -Force
  Check "the installed file list no longer names ardia-plugin-host.exe" $false ((Get-GpuiInstalledFiles) -contains "ardia-plugin-host.exe")

  Remove-Item -LiteralPath (Join-Path $good "ArdiaApp.dll") -Force
  Check "missing ArdiaApp.dll fails layout check" 1 (Get-GpuiLayoutProblems $good).Count

  $copySource = New-ValidLayout (Join-Path $scratch "copy-source")
  Check "the copy source is a valid shippable layout" 0 (Get-GpuiLayoutProblems $copySource).Count
  $testCopy = New-GpuiTestCopy $copySource (Join-Path $scratch "test-copy")
  Check "a test copy carries the test-build marker" $true (Test-Path -LiteralPath (Join-Path $testCopy $GpuiLayout.TestMarker) -PathType Leaf)
  Check "the shippable source stays unmarked" 0 (Find-TestMarkers $copySource).Count
  Check "a test copy holds every file of the source" "stub" ([System.IO.File]::ReadAllText((Join-Path $testCopy "Ardia.exe")))
  Check "a test copy keeps nested folders" "{}" ([System.IO.File]::ReadAllText((Join-Path $testCopy "Resources\Extensions\ublock\manifest.json")))
  Check "a test copy passes the test-build layout check" 0 (Get-GpuiLayoutProblems $testCopy -AllowTestBuild).Count
  Check "a test copy fails the shippable layout check" 1 (Get-GpuiLayoutProblems $testCopy).Count
  Check-Throws "a test copy never reuses an existing folder" "already exists" { New-GpuiTestCopy $copySource $testCopy }
  $replaced = New-GpuiTestCopy $copySource $testCopy -Replace
  Check "-Replace makes a fresh test copy over a stale one" $true (Test-Path -LiteralPath (Join-Path $replaced $GpuiLayout.TestMarker) -PathType Leaf)
  $notACopy = Join-Path $scratch "not-a-copy"
  New-Item -ItemType Directory -Force -Path $notACopy | Out-Null
  [System.IO.File]::WriteAllText((Join-Path $notACopy "keep.txt"), "keep")
  Check-Throws "-Replace never deletes a folder that isn't a test copy" "isn't a test copy" { New-GpuiTestCopy $copySource $notACopy -Replace }
  Check "the folder that isn't a test copy keeps its files" "keep" ([System.IO.File]::ReadAllText((Join-Path $notACopy "keep.txt")))
  Check-Throws "a test copy never goes inside its source" "is inside" { New-GpuiTestCopy $copySource (Join-Path $copySource "test-build") }
  Check "refusing a copy inside the source leaves the source unmarked" 0 (Find-TestMarkers $copySource).Count
  Remove-GpuiTestCopy $replaced
  Check "Remove-GpuiTestCopy removes the test copy" $false (Test-Path -LiteralPath $replaced)
  Check "removing a hard-linked test copy keeps the source's files" "stub" ([System.IO.File]::ReadAllText((Join-Path $copySource "Ardia.exe")))

  $markedSource = New-ValidLayout (Join-Path $scratch "marked-source")
  [System.IO.File]::WriteAllText((Join-Path $markedSource $GpuiLayout.TestMarker), "keep")
  $markedCopy = New-GpuiTestCopy $markedSource (Join-Path $scratch "marked-copy")
  Check "a marked source's marker is never truncated through a hard link" "keep" ([System.IO.File]::ReadAllText((Join-Path $markedSource $GpuiLayout.TestMarker)))
  Check "a marked source's copy gets its own fresh marker" "" ([System.IO.File]::ReadAllText((Join-Path $markedCopy $GpuiLayout.TestMarker)))

  $missingExe = Join-Path $scratch "no-exe"
  New-Item -ItemType Directory -Force -Path $missingExe | Out-Null
  Check-Throws "make-installer refuses folder without Ardia.exe" "no Ardia\.exe" {
    & (Join-Path $PSScriptRoot "make-installer.ps1") -Source $missingExe -Out (Join-Path $scratch "out") -Cpu x64
  }
} finally {
  Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count) {
  $failures | ForEach-Object { Write-Host "::error::$_" }
  exit 1
}
Write-Host "GPUI Windows layout checks passed."
