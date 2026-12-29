$ErrorActionPreference = "Stop"
if ($env:RUNNER_ENVIRONMENT -ne "github-hosted" -or -not $env:RUNNER_TEMP) { throw "a second display installs a driver, so it only runs on GitHub's own machines, which are thrown away afterwards" }

$release = "26.12.3"
$sha256 = "9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066"
$width, $height = 1024, 768

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class RootDevice {
  [StructLayout(LayoutKind.Sequential)] struct DEVINFO { public int size; public Guid kind; public uint instance; public IntPtr reserved; }
  [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid kind, IntPtr parent);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid kind, string text, IntPtr parent, uint flags, ref DEVINFO device);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref DEVINFO device, uint property, byte[] data, int size);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiCallClassInstaller(uint work, IntPtr set, ref DEVINFO device);
  [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr parent, string id, string inf, uint flags, out bool restart);
  static void Check(bool worked, string what) { if (!worked) throw new Exception("couldn't " + what + ": " + new Win32Exception(Marshal.GetLastWin32Error()).Message); }
  public static void Install(string id, string inf) {
    var display = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
    var set = SetupDiCreateDeviceInfoList(ref display, IntPtr.Zero);
    var device = new DEVINFO(); device.size = Marshal.SizeOf(device);
    Check(SetupDiCreateDeviceInfoW(set, "Display", ref display, null, IntPtr.Zero, 1, ref device), "create the display device");
    var ids = System.Text.Encoding.Unicode.GetBytes(id + "\0\0");
    Check(SetupDiSetDeviceRegistryPropertyW(set, ref device, 1, ids, ids.Length), "name the display device");
    Check(SetupDiCallClassInstaller(0x19, set, ref device), "register the display device");
    bool restart;
    Check(UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, id, inf, 1, out restart), "install the display driver");
  }
}
"@

$folder = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP "second-display")).FullName
$zip = Join-Path $folder "driver.zip"
Invoke-WebRequest "https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/$release/VirtualDisplayDriver-x64.Driver.Only.zip" -OutFile $zip -MaximumRetryCount 3 -RetryIntervalSec 2
$found = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
if ($found -ne $sha256) { throw "the display driver $release has SHA-256 $found, not $sha256" }
Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $folder "driver")
$inf, $catalog, $options = "*.inf", "*.cat", "*.xml" | ForEach-Object {
  $file = Get-ChildItem -LiteralPath $folder -Recurse -Filter $_ | Select-Object -First 1
  if (-not $file) { throw "the display driver $release has no $_" }
  $file.FullName
}

$signed = Get-AuthenticodeSignature -LiteralPath $catalog
if ($signed.Status -ne "Valid") { throw "the display driver's signature is $($signed.Status)" }
$trusted = New-Object System.Security.Cryptography.X509Certificates.X509Store "TrustedPublisher", "LocalMachine"
$trusted.Open("ReadWrite"); $trusted.Add($signed.SignerCertificate); $trusted.Close()

$settings = [xml](Get-Content -LiteralPath $options -Raw)
$first, $others = @($settings.SelectNodes("//resolution"))
$others | Where-Object { $_ } | ForEach-Object { [void]$_.ParentNode.RemoveChild($_) }
$first.width, $first.height = "$width", "$height"
New-Item -ItemType Directory -Force C:\VirtualDisplayDriver | Out-Null
$settings.Save("C:\VirtualDisplayDriver\vdd_settings.xml")

[RootDevice]::Install("Root\MttVDD", $inf)
$wanted = "0,0 $($width * 2)x$height"
$deadline = (Get-Date).AddSeconds(30)
do {
  Start-Sleep -Milliseconds 250
  $all = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $desktop = "$($all.X),$($all.Y) $($all.Width)x$($all.Height)"
} while ($desktop -ne $wanted -and (Get-Date) -lt $deadline)
if ($desktop -ne $wanted) { throw "the desktop is $desktop with $([System.Windows.Forms.SystemInformation]::MonitorCount) displays, not $wanted with 2" }
