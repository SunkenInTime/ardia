$ErrorActionPreference = "Stop"
$failures = @()

function Check([string]$Name, $Expected, $Actual) {
  if ("$Expected" -eq "$Actual") { Write-Host "pass: $Name" } else { $script:failures += "$Name`: expected '$Expected', got '$Actual'" }
}

function Get-FolderAccess([string]$Path) {
  return [System.IO.FileSystemAclExtensions]::GetAccessControl([System.IO.DirectoryInfo]::new($Path), [System.Security.AccessControl.AccessControlSections]::Access)
}

function Get-UntrustedRules([string]$Path) {
  $trusted = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value, "S-1-5-18", "S-1-5-32-544"
  $rules = (Get-FolderAccess $Path).GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])
  return @($rules | Where-Object {
    $_.AccessControlType -ne "Allow" -or ($_.IdentityReference.Value -notin $trusted -and ([int]$_.FileSystemRights -band 0x500D0156))
  } | ForEach-Object { "$($_.AccessControlType) $($_.IdentityReference.Value) $($_.FileSystemRights)" }) -join ", "
}

$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("ardia-smoke-test-" + [guid]::NewGuid().ToString("N"))
$app = Join-Path $scratch "app"
$out = Join-Path $scratch "out"
New-Item -ItemType Directory -Force -Path $app | Out-Null
try {
  foreach ($case in @(
    @{ File = "readme.txt"; Refusal = "has no Ardia.exe"; TestBuild = "" },
    @{ File = "Ardia.exe"; Refusal = "has no ArdiaApp.dll"; TestBuild = "" },
    @{ File = "ArdiaApp.dll", "Ardia.test-build"; Refusal = "carries an Ardia.test-build marker"; TestBuild = "True" }
  )) {
    foreach ($file in $case.File) { [System.IO.File]::WriteAllText((Join-Path $app $file), "") }
    $message = ""
    try { & (Join-Path $PSScriptRoot "smoke-gpui.ps1") -NoFeatures -App $app -Out $out } catch { $message = $_.Exception.Message }
    $report = Get-Content -LiteralPath (Join-Path $out "content-blocker.json") -Raw | ConvertFrom-Json
    Check "refuses a folder that $($case.Refusal)" $true $message.Contains($case.Refusal)
    Check "reports why: $($case.Refusal)" $message $report.failure
    Check "reports the marker: $($case.Refusal)" $case.TestBuild $report.testBuild
  }

  $shared = Join-Path $scratch "shared"
  $whole = Join-Path $scratch "whole"
  $data = Join-Path $shared "out\scratch-data"
  New-Item -ItemType Directory -Force -Path $shared, $whole | Out-Null
  foreach ($file in "Ardia.exe", "ArdiaApp.dll") { [System.IO.File]::WriteAllText((Join-Path $whole $file), "") }
  $open = Get-FolderAccess $shared
  $everyone = New-Object System.Security.Principal.SecurityIdentifier "S-1-1-0"
  $open.AddAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new($everyone, "Modify", "ContainerInherit, ObjectInherit", "None", "Allow"))
  [System.IO.FileSystemAclExtensions]::SetAccessControl([System.IO.DirectoryInfo]::new($shared), $open)
  $leftover = Join-Path $data "Chromium"
  New-Item -ItemType Directory -Force -Path $leftover | Out-Null
  Check "a folder made in the shared parent starts out open to everyone" $true (Get-UntrustedRules $leftover).Contains("S-1-1-0")

  $message = ""
  try { & (Join-Path $PSScriptRoot "smoke-gpui.ps1") -NoFeatures -App $whole -Out (Join-Path $shared "out") } catch { $message = $_.Exception.Message }
  Check "the run stops at the empty Ardia.exe: $message" $true $message.Contains("Ardia.exe")
  Check "the run got past its data folder" $true (Test-Path -LiteralPath (Join-Path $data "session.json") -PathType Leaf)
  Check "the data folder inherits nothing" $true (Get-FolderAccess $data).AreAccessRulesProtected
  Check "the data folder lets nobody else write" "" (Get-UntrustedRules $data)
  Check "a Chromium folder that was already there lets nobody else write" "" (Get-UntrustedRules $leftover)
  $fresh = Join-Path $data "fresh\Chromium"
  New-Item -ItemType Directory -Force -Path $fresh | Out-Null
  Check "a Chromium folder made later lets nobody else write" "" (Get-UntrustedRules $fresh)
  [System.IO.File]::WriteAllText((Join-Path $fresh "readable"), "yes")
  Check "the user who ran it still reads and writes there" "yes" ([System.IO.File]::ReadAllText((Join-Path $fresh "readable")))
} finally {
  Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count) {
  $failures | ForEach-Object { Write-Host "::error::$_" }
  exit 1
}
Write-Host "Windows smoke setup checks passed."
