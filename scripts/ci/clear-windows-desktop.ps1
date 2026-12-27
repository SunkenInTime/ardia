$ErrorActionPreference = "Stop"
Add-Type -Namespace ClearDesktop -Name Front -MemberDefinition @"
[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr window, out uint owner);
"@

$setupAndStartMenu = "WWAHost", "SearchHost", "StartMenuExperienceHost"
$desktop = New-Object -ComObject Shell.Application
$quietLooks = 6

function Get-FrontProcess {
  $owner = [uint32]0
  [void][ClearDesktop.Front]::GetWindowThreadProcessId([ClearDesktop.Front]::GetForegroundWindow(), [ref]$owner)
  Get-Process -Id $owner -ErrorAction SilentlyContinue
}

$policy = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE"
New-Item -Path $policy -Force | Out-Null
Set-ItemProperty -Path $policy -Name DisablePrivacyExperience -Value 1 -Type DWord

$closed = @()
$quiet = 0
for ($look = 0; $look -lt 60 -and $quiet -lt $quietLooks; $look++) {
  $front = Get-FrontProcess
  if ($setupAndStartMenu -contains $front.ProcessName) {
    $closed += $front.ProcessName
    Stop-Process -Id $front.Id -Force -ErrorAction SilentlyContinue
    $quiet = 0
  } else {
    $desktop.MinimizeAll()
    $quiet = if ($front.ProcessName -eq "explorer") { $quiet + 1 } else { 0 }
  }
  Start-Sleep -Milliseconds 500
}

$names = if ($closed.Count) { ($closed | Sort-Object -Unique) -join ", " } else { "nothing" }
$front = (Get-FrontProcess).ProcessName
if ($quiet -ge $quietLooks -and $front -eq "explorer") {
  Write-Host "The desktop is clear after closing $names; $front is in front"
} else {
  Write-Host "::warning::Something still covers the desktop after closing $names; $front is in front"
}
