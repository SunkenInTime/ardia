$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "control-pipe.ps1")

$proc = [System.Diagnostics.Process]::GetCurrentProcess()
$start = $proc.StartTime
$drawn = @{ windows = @(@{ category = "main"; first_frame_drawn = $true }) }
function Get-Date { $script:now }
function Start-Sleep([int]$Milliseconds) { $script:now = $script:now.AddMilliseconds($Milliseconds) }

foreach ($elapsed in 29999, 30000, 30001) {
  $script:now = $start
  $message = ""
  try {
    $message = Wait-FirstFrame $proc {
      if ($script:now -eq $start) {
        $script:now = $start.AddSeconds(15)
        return @{ windows = @() }
      }
      $script:now = $start.AddMilliseconds($elapsed)
      return $drawn
    }
  } catch { $message = $_.Exception.Message }
  $expected = if ($elapsed -lt 30000) { "^PASS" } else { "no first frame within 30 s" }
  if ($message -notmatch $expected) { throw "At $elapsed ms got '$message', expected '$expected'" }
}

foreach ($initial in "busy", "other") {
  $script:now = $start
  $script:queries = 0
  $result = Wait-FirstFrame $proc {
    param($deadline)
    $script:queries++
    if ($script:queries -eq 1) {
      if ($deadline -ne $start.AddSeconds(20)) { throw "Lost the pipe timeout" }
      $script:now = $start.AddSeconds(18)
      if ($initial -eq "busy") { throw "control method debug.windows failed: failed - Ardia didn't answer in time; the request may still run." }
      return @{ windows = @(@{ category = "little"; first_frame_drawn = $true }, @{ category = "main"; first_frame_drawn = $false }) }
    }
    if ($deadline -ne $start.AddSeconds(30)) { throw "Query can exceed the frame deadline" }
    return $drawn
  }
  if ($result -notmatch "^PASS" -or $queries -ne 2) { throw "Wrong result after $initial ($queries queries): $result" }
}

foreach ($failure in "refused", "malformed", "pending", "busy") {
  $script:now = $start
  $script:queries = 0
  $message = ""
  try {
    Wait-FirstFrame $proc {
      $script:queries++
      if ($queries -gt 1) { throw "Unexpected retry after $failure" }
      if ($failure -eq "refused") { throw "Control is off" }
      if ($failure -eq "malformed") { return @{ message = "Ardia didn't answer in time" } }
      $script:now = $start.AddMilliseconds(29950)
      if ($failure -eq "busy") { throw "control method debug.windows failed: failed - Ardia didn't answer in time; the request may still run." }
      return @{ windows = @() }
    }
  } catch { $message = $_.Exception.Message }
  $expected = switch ($failure) {
    "refused" { "Control is off" }
    "malformed" { "debug.windows named no windows" }
    "pending" { "hasn't drawn yet" }
    "busy" { "waiting for an answer" }
  }
  if ($message -notmatch $expected -or $now -gt $start.AddSeconds(30)) { throw "Unexpected outcome for $failure at $now ($message)" }
}
