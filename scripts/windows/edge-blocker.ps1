param(
  [Parameter(Mandatory = $true)][string]$Cache,
  [string]$Pins = ""
)

$ErrorActionPreference = "Stop"
if (-not $Pins) {
  $repository = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
  $Pins = Join-Path $repository "crates\ardia-app\resources\ubol-webkit.sh"
}
$text = [System.IO.File]::ReadAllText($Pins)
function Read-Pin([string]$name) {
  $found = [regex]::Match($text, "(?m)^$name=""([^""]+)""")
  if (-not $found.Success) { throw "$Pins has no $name" }
  return $found.Groups[1].Value
}
$version = Read-Pin "UBOL_VERSION"
$expected = Read-Pin "UBOL_CHROMIUM_SHA256"

$folder = Join-Path $Cache "ubol-$version-$($expected.Substring(0, 12))"
if (Test-Path -LiteralPath (Join-Path $folder "manifest.json") -PathType Leaf) {
  Write-Output $folder
  return
}
New-Item -ItemType Directory -Path $Cache -Force | Out-Null
$zip = Join-Path $Cache "uBOLite_$version.chromium.zip"
$address = "https://github.com/uBlockOrigin/uBOL-home/releases/download/$version/uBOLite_$version.chromium.zip"
for ($try = 1; $true; $try++) {
  try {
    if (-not (Test-Path -LiteralPath $zip -PathType Leaf)) {
      Invoke-WebRequest -Uri $address -OutFile "$zip.part" -UseBasicParsing -TimeoutSec 180
      Move-Item -LiteralPath "$zip.part" -Destination $zip -Force
    }
    $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
      Remove-Item -LiteralPath $zip -Force
      throw "$address has SHA-256 $actual, expected $expected"
    }
    break
  } catch {
    if ($try -ge 3) { throw }
    Start-Sleep -Seconds (2 * $try)
  }
}
$partial = "$folder.partial"
if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Recurse -Force }
Expand-Archive -LiteralPath $zip -DestinationPath $partial
if (-not (Test-Path -LiteralPath (Join-Path $partial "manifest.json") -PathType Leaf)) { throw "$zip has no manifest.json" }
Move-Item -LiteralPath $partial -Destination $folder
Remove-Item -LiteralPath $zip -Force
Write-Output $folder
