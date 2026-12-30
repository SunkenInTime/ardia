function Invoke-PipeRequest([System.IO.StreamWriter]$writer, [System.IO.StreamReader]$reader, [int]$id, [string]$method, [hashtable]$params, [datetime]$ReplyDeadline = (Get-Date).AddSeconds(20)) {
  $req = [ordered]@{ id = $id; method = $method; params = $params } | ConvertTo-Json -Depth 10 -Compress
  $writer.WriteLine($req)
  $writer.Flush()
  $readTask = $reader.ReadLineAsync()
  while (-not $readTask.IsCompleted) {
    Pump-Http
    $left = ($ReplyDeadline - (Get-Date)).TotalMilliseconds
    if ($left -le 0) { throw "control pipe timed out waiting for reply to $method" }
    $null = $readTask.Wait([int][Math]::Min(50.0, [Math]::Ceiling($left)))
  }
  $line = $readTask.GetAwaiter().GetResult()
  if (-not $line) { throw "control pipe closed while waiting for reply to $method" }
  $reply = $line | ConvertFrom-Json
  if ($reply.error) { throw "control method $method failed: $($reply.error.code) - $($reply.error.message)" }
  return $reply.result
}

function Wait-FirstFrame([System.Diagnostics.Process]$Ardia, [scriptblock]$AskWindows) {
  $limit = (Get-Date).AddSeconds(30)
  $state = "its main window hasn't drawn yet"
  while (($now = Get-Date) -lt $limit) {
    if ($Ardia.HasExited) { throw "Ardia.exe exited early with code $($Ardia.ExitCode) before it drew its first frame" }
    $until = $now.AddSeconds(20)
    if ($until -gt $limit) { $until = $limit }
    try {
      $health = & $AskWindows $until
      if ($health.windows -isnot [array]) { throw "debug.windows named no windows: $($health | ConvertTo-Json -Depth 5 -Compress)" }
      $state = "its main window hasn't drawn yet"
      if ($health.windows | Where-Object { $_.category -eq "main" -and $_.first_frame_drawn -is [bool] -and $_.first_frame_drawn }) {
        $received = Get-Date
        if ($received -ge $limit) { $state = "debug.windows answered too late"; break }
        return "PASS  first frame -> drawn $("{0:0.0}" -f ($received - $Ardia.StartTime).TotalSeconds) s after the launch"
      }
    } catch {
      if ($_.Exception.Message -notlike "control method debug.windows failed: failed - Ardia didn't answer in time*") { throw }
      $state = "debug.windows is still waiting for an answer"
    }
    $left = ($limit - (Get-Date)).TotalMilliseconds
    if ($left -le 0) { break }
    Start-Sleep -Milliseconds ([Math]::Min(100.0, $left))
  }
  throw "Ardia drew no first frame within 30 s after its window opened ($state)"
}
