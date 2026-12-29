$ErrorActionPreference = "Stop"
$verify = Join-Path $PSScriptRoot "verify-authenticode.ps1"

function Assert-Rejected([string]$File, [string]$Policy, [string]$Reason, [hashtable]$Pin = @{}) {
  try {
    & $verify -Path $File -Policy $Policy @Pin
  } catch {
    if ($_.Exception.Message -notmatch $Reason) { throw }
    Write-Host "pass: $Policy rejected $File ($Reason)"
    return
  }
  throw "$Policy accepted $File"
}

$scratch = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))
try {
  $signed = Join-Path $PSHOME "pwsh.exe"
  Assert-Rejected $signed release-signing "release certificate pin"
  $publisher = (Get-AuthenticodeSignature -LiteralPath $signed).SignerCertificate
  $pin = @{ ExpectedSubject = $publisher.Subject; ExpectedThumbprint = $publisher.Thumbprint }
  & $verify -Path $signed -Policy release-signing @pin
  Assert-Rejected $signed release-signing "release certificate pin" @{ ExpectedSubject = $publisher.Subject }
  Assert-Rejected $signed release-signing "release certificate pin" @{ ExpectedThumbprint = $publisher.Thumbprint }
  Assert-Rejected $signed release-signing "unexpected release signer" @{ ExpectedSubject = "CN=Other"; ExpectedThumbprint = $publisher.Thumbprint }
  Assert-Rejected $signed release-signing "unexpected release signer" @{ ExpectedSubject = $publisher.Subject; ExpectedThumbprint = "0" * 40 }
  Assert-Rejected $signed test-signing "unexpected test signer"
  $unsigned = Join-Path $scratch "unsigned.exe"
  [IO.File]::WriteAllBytes($unsigned, [byte[]](0x4d, 0x5a))
  $altered = Join-Path $scratch "altered.exe"
  $bytes = [IO.File]::ReadAllBytes($signed)
  $bytes[64] = $bytes[64] -bxor 1
  [IO.File]::WriteAllBytes($altered, $bytes)
  foreach ($policy in "test-signing", "release-signing") {
    Assert-Rejected $unsigned $policy "no intact embedded" $pin
    Assert-Rejected $altered $policy "no intact embedded" $pin
  }
} finally {
  Remove-Item -LiteralPath $scratch.FullName -Recurse -Force
}

$subject = "CN=Test certificate for 'Ardia [OSS]'"
$fixture = @{
  SignatureType = "Authenticode"
  Status = "UnknownError"
  StatusMessage = [ComponentModel.Win32Exception]::new(0x800B0109).Message
  SignerCertificate = @{
    Subject = $subject
    Issuer = $subject
    Thumbprint = "15C669E728D61288FA61240F5B5A777E5032CE09"
  }
}

function Get-AuthenticodeSignature([string]$LiteralPath) {
  return $fixture
}

& $verify -Path $signed -Policy test-signing
Assert-Rejected $signed release-signing "no intact embedded" $pin
$fixture.SignatureType = "Catalog"
Assert-Rejected $signed test-signing "no intact embedded"
$fixture.SignatureType = "Authenticode"
$fixture.SignerCertificate.Thumbprint = "0" * 40
Assert-Rejected $signed test-signing "unexpected test signer"
$fixture.StatusMessage = [ComponentModel.Win32Exception]::new(0x800B0101).Message
Assert-Rejected $signed test-signing "no intact embedded"
