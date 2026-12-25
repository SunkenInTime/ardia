export type WindowsArch = "x64" | "arm64";
export type LinuxArch = "x64" | "arm64";
export const windowsInstaller = (version: string, arch: WindowsArch) => `Ardia-${version}-windows-${arch}-setup.exe`;
export const linuxTarball = (version: string, arch: LinuxArch = "x64") => `Ardia-${version}-linux-${arch}.tar.xz`;
export const macDmg = (version: string, intel = false) => `Ardia-${version}${intel ? "-x86_64" : ""}.dmg`;
