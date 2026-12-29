param([Parameter(Mandatory)][ValidateSet("assemble", "film", "smoke")][string]$Task)
$script = if ($Task -eq "film") { "../dev/film-windows.ps1" } else { "../build/windows/$Task.ps1" }
(Resolve-Path -LiteralPath "$PSScriptRoot/$script" -ErrorAction Stop).Path
