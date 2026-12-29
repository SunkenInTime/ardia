param(
  [Parameter(Mandatory)][string[]]$Path,
  [Parameter(Mandatory)][ValidateSet("test-signing", "release-signing")][string]$Policy,
  [string]$ExpectedSubject,
  [string]$ExpectedThumbprint
)

$ErrorActionPreference = "Stop"
$untrustedRoot = [ComponentModel.Win32Exception]::new(0x800B0109).Message

if ($Policy -eq "release-signing") {
  if ([string]::IsNullOrWhiteSpace($ExpectedSubject) -or $ExpectedThumbprint -notmatch '^[0-9a-f]{40}\z') {
    throw "Missing or invalid release certificate pin. Supply the expected subject and 40-digit hex thumbprint."
  }
  $sdk = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
  $tool = Get-ChildItem -Path "$sdk\10.*\x64\signtool.exe" -File | Sort-Object FullName -Descending | Select-Object -First 1
  if (-not $tool) { throw "No Windows SDK signtool.exe under $sdk" }
}

foreach ($file in $Path) {
  $full = (Resolve-Path -LiteralPath $file).Path
  $signature = Get-AuthenticodeSignature -LiteralPath $full
  $cert = $signature.SignerCertificate
  $selfSigned = $Policy -eq "test-signing" -and $signature.Status -eq "UnknownError" -and $signature.StatusMessage -ceq $untrustedRoot
  if ($signature.SignatureType -ne "Authenticode" -or -not $cert -or ($signature.Status -ne "Valid" -and -not $selfSigned)) {
    throw "$file has no intact embedded Authenticode signature ($($signature.Status), $($signature.StatusMessage))"
  }
  if ($Policy -eq "test-signing") {
    $subject = "CN=Test certificate for 'Ardia [OSS]'"
    if ($cert.Subject -cne $subject -or $cert.Issuer -cne $subject -or $cert.Thumbprint -ne "15C669E728D61288FA61240F5B5A777E5032CE09") {
      throw "$file has an unexpected test signer ($($cert.Subject), $($cert.Thumbprint))"
    }
  } else {
    if ($cert.Subject -cne $ExpectedSubject -or $cert.Thumbprint -ne $ExpectedThumbprint) {
      throw "$file has an unexpected release signer ($($cert.Subject), $($cert.Thumbprint))"
    }
    & $tool.FullName verify /pa $full
    if ($LASTEXITCODE -ne 0) { throw "signtool verify /pa failed for $file ($LASTEXITCODE)" }
  }
  Write-Host "Verified $file ($Policy, $($cert.Subject), $($cert.Thumbprint))"
}
