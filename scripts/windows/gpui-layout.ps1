$GpuiLayout = @{
  Launcher = "Ardia.exe"
  Engine = "chrome.dll"
  EngineLauncher = "chrome.exe"
  AppLibrary = "ArdiaApp.dll"
  BuildIdentity = "Ardia.build.json"
  UpdateVerifier = "ardia-update-verify.exe"
  UpdateKey = "windows-update.pem"
  TestMarker = "Ardia.test-build"
  LegacyUiFolder = "ardia-ui"
  LegacyUiEntry = "ardia-ui\index.html"
  LegacyMigrator = "ardia-webui-migrate.exe"
  AppUserModelId = "Ardia.Browser"
  Manifest = "ardia-gpui-files.txt"
}

$GpuiOwnedEntries = @(
  "ArdiaApp.dll",
  "Resources\Extensions\ublock.fingerprint"
)

$GpuiOwnedFolders = @(
  "Resources"
)

$GpuiKeptFiles = @(
  "Ardia.exe",
  "ArdiaApp.dll",
  "Ardia.ico",
  "Ardia.build.json",
  "ardia-update-verify.exe",
  "windows-update.pem",
  "chrome.dll",
  "chrome_elf.dll",
  "locales\",
  "Resources\",
  "unins000.exe",
  "unins000.dat"
)

$RetiredLegacyFiles = @(
  "ardia-plugin-host.exe",
  "ardia-ui\index.html",
  "ardia-webui-migrate.exe",
  "ardia-webui-files.txt",
  "ardia-rnw-files.txt",
  "ArdiaApp.winrt.manifest",
  "Ardia.pri",
  "RestartAgent.exe",
  "concrt140_app.dll",
  "msvcp140_app.dll",
  "msvcp140_1_app.dll",
  "msvcp140_2_app.dll",
  "vcamp140_app.dll",
  "vccorlib140_app.dll",
  "vcomp140_app.dll",
  "vcruntime140_app.dll",
  "vcruntime140_1_app.dll",
  "CoreMessagingXP.dll",
  "dcompi.dll",
  "DirectML.dll",
  "dwmcorei.dll",
  "DwmSceneI.dll",
  "DWriteCore.dll",
  "hermes.dll",
  "hermes-icu.dll",
  "marshal.dll",
  "MRM.dll",
  "onnxruntime.dll",
  "onnxruntime_providers_shared.dll",
  "PushNotificationsLongRunningTask.ProxyStub.dll",
  "SessionHandleIPCProxyStub.dll",
  "WinUIEdit.dll",
  "wuceffectsi.dll",
  "Microsoft.DirectManipulation.dll",
  "Microsoft.Graphics.Display.dll",
  "Microsoft.Graphics.Imaging.dll",
  "Microsoft.InputStateManager.dll",
  "Microsoft.Internal.FrameworkUdk.dll",
  "Microsoft.ReactNative.dll",
  "Microsoft.ReactNative.pri",
  "Microsoft.UI.Composition.OSSupport.dll",
  "Microsoft.UI.Designer.dll",
  "Microsoft.UI.dll",
  "Microsoft.UI.Input.dll",
  "Microsoft.UI.pri",
  "Microsoft.UI.Windowing.Core.dll",
  "Microsoft.UI.Windowing.dll",
  "Microsoft.UI.Xaml.Controls.dll",
  "Microsoft.UI.Xaml.Controls.pri",
  "Microsoft.ui.xaml.dll",
  "Microsoft.UI.Xaml.Internal.dll",
  "Microsoft.UI.Xaml.Phone.dll",
  "Microsoft.ui.xaml.resources.19h1.dll",
  "Microsoft.ui.xaml.resources.common.dll",
  "Microsoft.Web.WebView2.Core.dll",
  "Microsoft.Windows.AI.AICapabilities.dll",
  "Microsoft.Windows.AI.ContentSafety.dll",
  "Microsoft.Windows.AI.Imaging.dll",
  "Microsoft.Windows.AI.MachineLearning.dll",
  "Microsoft.Windows.AI.Text.dll",
  "Microsoft.Windows.ApplicationModel.Resources.dll",
  "Microsoft.Windows.Widgets.dll",
  "Microsoft.Windows.Workloads.dll",
  "Microsoft.Windows.Workloads.Resources.dll",
  "Microsoft.Windows.Workloads.Resources_ec.dll",
  "Microsoft.WindowsAppRuntime.Bootstrap.dll",
  "Microsoft.WindowsAppRuntime.dll",
  "Microsoft.WindowsAppRuntime.Insights.Resource.dll",
  "Microsoft.WindowsAppRuntime.pri",
  "WindowsAppRuntime.DeploymentExtensions.OneCore.dll",
  "WindowsAppRuntime.png",
  "WindowsAppSdk.AppxDeploymentExtensions.Desktop-EventLog-Instrumentation.dll",
  "WindowsAppSdk.AppxDeploymentExtensions.Desktop.dll",
  "workloads.json",
  "workloads.365.json",
  "workloads.j32.json",
  "workloads.lnl.json",
  "workloads.qnn.json",
  "workloads.stx.json",
  "Bundle\index.windows.bundle",
  "Microsoft.UI.Xaml\Assets\map.html",
  "Microsoft.UI.Xaml\Assets\NoiseAsset_256X256_PNG.png",
  "NpuDetect\NPUDetect.dll",
  "*\Microsoft.ui.xaml.dll.mui",
  "*\Microsoft.UI.Xaml.Phone.dll.mui"
)

function Get-RelativeFiles([string]$root, [string]$folder) {
  $base = (Resolve-Path -LiteralPath $root).Path.TrimEnd('\', '/')
  $path = Join-Path $base $folder
  if (-not (Test-Path -LiteralPath $path -PathType Container)) { return ,@() }
  ,@(Get-ChildItem -LiteralPath $path -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($base.Length + 1).Replace('/', '\') })
}

function Find-GpuiOwnedFiles([string]$root) {
  $found = @()
  foreach ($entry in $GpuiOwnedEntries) {
    if (Test-Path -LiteralPath (Join-Path $root $entry) -PathType Leaf) { $found += $entry }
  }
  foreach ($folder in $GpuiOwnedFolders) {
    $found += Get-RelativeFiles $root $folder
  }
  ,@($found | Sort-Object -Unique)
}

function Write-GpuiManifest([string]$root, [string]$path) {
  $lines = Find-GpuiOwnedFiles $root
  [System.IO.File]::WriteAllText($path, (($lines -join "`r`n") + $(if ($lines.Count) { "`r`n" } else { "" })), (New-Object System.Text.UTF8Encoding $true))
}

function Write-RetiredLegacyList([string]$path) {
  [System.IO.File]::WriteAllText($path, (($RetiredLegacyFiles -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding $false))
}

function Write-KeptFileList([string]$path) {
  [System.IO.File]::WriteAllText($path, (($GpuiKeptFiles -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding $false))
}

function Write-UninstallList([string]$root, [string]$path) {
  $base = (Resolve-Path -LiteralPath $root).Path.TrimEnd('\', '/')
  $files = @(Get-ChildItem -LiteralPath $base -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($base.Length + 1) }) + $GpuiLayout.Manifest, "Ardia.ico"
  $folders = @(Get-ChildItem -LiteralPath $base -Recurse -Directory -Force | ForEach-Object { $_.FullName.Substring($base.Length + 1) } | Sort-Object Length -Descending)
  $lines = @($files | ForEach-Object { "Type: files; Name: `"{app}\$($_.Replace('/', '\').Replace('{', '{{'))`"" }) + @($folders | ForEach-Object { "Type: dirifempty; Name: `"{app}\$($_.Replace('/', '\').Replace('{', '{{'))`"" })
  [System.IO.File]::WriteAllText($path, (($lines -join "`r`n") + "`r`n"), (New-Object System.Text.UTF8Encoding $true))
}

function Find-TestMarkers([string]$root) {
  return @(Get-ChildItem -LiteralPath $root -Recurse -File -Force -Filter $GpuiLayout.TestMarker -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
}

function Test-PathInside([string]$Path, [string]$Root) {
  $full = [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/')
  $base = [System.IO.Path]::GetFullPath($Root).TrimEnd('\', '/')
  return $full.Equals($base, [StringComparison]::OrdinalIgnoreCase) -or $full.StartsWith($base + [System.IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase) -or $full.StartsWith($base + "/", [StringComparison]::OrdinalIgnoreCase)
}

function Remove-GpuiTestCopy([string]$Path) {
  if (-not (Test-Path -LiteralPath $Path)) { return }
  if (-not (Test-Path -LiteralPath (Join-Path $Path $GpuiLayout.TestMarker) -PathType Leaf)) { throw "'$Path' isn't a test copy (no $($GpuiLayout.TestMarker)), so it stays" }
  Remove-Item -LiteralPath $Path -Recurse -Force
}

function New-GpuiTestCopy([string]$Source, [string]$Destination, [switch]$Replace) {
  $sourceRoot = (Resolve-Path -LiteralPath $Source).Path.TrimEnd('\', '/')
  if (Test-PathInside $Destination $sourceRoot) { throw "'$Destination' is inside '$sourceRoot', so a test marker would land in the build it copies" }
  if ($Replace) { Remove-GpuiTestCopy $Destination }
  if (Test-Path -LiteralPath $Destination) { throw "'$Destination' already exists, so it can't become a fresh test copy" }
  New-Item -ItemType Directory -Path $Destination | Out-Null
  $copyRoot = (Resolve-Path -LiteralPath $Destination).Path.TrimEnd('\', '/')
  foreach ($folder in Get-ChildItem -LiteralPath $sourceRoot -Recurse -Directory -Force) {
    New-Item -ItemType Directory -Force -Path (Join-Path $copyRoot $folder.FullName.Substring($sourceRoot.Length).TrimStart('\', '/')) | Out-Null
  }
  foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Recurse -File -Force) {
    if ($file.Name -eq $GpuiLayout.TestMarker) { continue }
    $target = Join-Path $copyRoot $file.FullName.Substring($sourceRoot.Length).TrimStart('\', '/')
    try {
      New-Item -ItemType HardLink -Path $target -Target $file.FullName -ErrorAction Stop | Out-Null
    } catch {
      Copy-Item -LiteralPath $file.FullName -Destination $target
    }
  }
  [System.IO.File]::WriteAllText((Join-Path $copyRoot $GpuiLayout.TestMarker), "")
  return $copyRoot
}

function Get-GpuiInstalledFiles {
  return @(
    $GpuiLayout.Launcher,
    $GpuiLayout.AppLibrary,
    $GpuiLayout.Engine,
    "Ardia.ico",
    $GpuiLayout.BuildIdentity,
    $GpuiLayout.UpdateVerifier,
    $GpuiLayout.UpdateKey,
    "unins000.exe",
    $GpuiLayout.Manifest
  )
}

function Test-GpuiBlocker([string]$root) {
  $extensions = Join-Path $root "Resources\Extensions"
  return (Test-Path -LiteralPath (Join-Path $extensions "ublock\manifest.json") -PathType Leaf) -and
         (Test-Path -LiteralPath (Join-Path $extensions "ublock.fingerprint") -PathType Leaf) -and
         (Test-Path -LiteralPath (Join-Path $extensions "ubol\manifest.json") -PathType Leaf)
}

function Get-GpuiLayoutProblems([string]$root, [switch]$AllowTestBuild) {
  $problems = @()
  if (-not (Test-Path -LiteralPath $root -PathType Container)) { return ,@("'$root' is not a folder") }
  foreach ($name in $GpuiLayout.Launcher, $GpuiLayout.AppLibrary, $GpuiLayout.Engine) {
    if (-not (Test-Path -LiteralPath (Join-Path $root $name) -PathType Leaf)) { $problems += "it has no $name" }
  }
  if (-not (Test-Path -LiteralPath (Join-Path $root $GpuiLayout.BuildIdentity) -PathType Leaf)) {
    $problems += "it has no $($GpuiLayout.BuildIdentity), so updates can't tell its version and build"
  }
  foreach ($name in $GpuiLayout.UpdateVerifier, $GpuiLayout.UpdateKey) {
    if (-not (Test-Path -LiteralPath (Join-Path $root $name) -PathType Leaf)) {
      $problems += "it has no $name, so it can't verify the updates it downloads"
    }
  }
  if (Test-Path -LiteralPath (Join-Path $root $GpuiLayout.EngineLauncher)) {
    $problems += "it still holds $($GpuiLayout.EngineLauncher) beside $($GpuiLayout.Launcher)"
  }
  if (Test-Path -LiteralPath (Join-Path $root $GpuiLayout.LegacyUiFolder)) {
    $problems += "it still holds the retired $($GpuiLayout.LegacyUiFolder) folder"
  }
  foreach ($retired in $RetiredLegacyFiles) {
    $candidate = Join-Path $root $retired
    $present = if ($retired.Contains('*')) { Test-Path -Path $candidate } else { Test-Path -LiteralPath $candidate }
    if ($present) { $problems += "it still holds the retired $retired" }
  }
  if (-not $AllowTestBuild) {
    foreach ($marker in (Find-TestMarkers $root)) {
      $problems += "it carries a test-build marker at $marker, so it would read test keys"
    }
  }
  return ,$problems
}
