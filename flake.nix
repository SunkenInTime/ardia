{
  description = "Ardia browser and CLI for Linux";

  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      eachSystem = nixpkgs.lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
      package =
        system: file:
        let
          pin = builtins.fromJSON (builtins.readFile file);
        in
        nixpkgs.legacyPackages.${system}.callPackage ./nix/package.nix {
          release = if system == "aarch64-linux" then pin.arm64 else pin;
        };
      packages = eachSystem (system: rec {
        ardia = package system ./nix/stable.json;
        nightly = package system ./nix/nightly.json;
        default = ardia;
      });
      app = pkg: {
        type = "app";
        program = nixpkgs.lib.getExe pkg;
        inherit (pkg) meta;
      };
    in
    {
      inherit packages;

      apps = eachSystem (system: {
        default = app packages.${system}.ardia;
        nightly = app packages.${system}.nightly;
      });

      checks = eachSystem (system: {
        inherit (packages.${system}) ardia nightly;
      });
      formatter = eachSystem (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
