{
  description = "Baozi CLI for inspecting, comparing, and converting 3D assets";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forEachSystem = make: nixpkgs.lib.genAttrs systems (system: make nixpkgs.legacyPackages.${system});
      workspacePackage = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package;
    in
    {
      packages = forEachSystem (
        pkgs:
        let
          inherit (pkgs) installShellFiles lib rustPlatform;
          baozi = rustPlatform.buildRustPackage {
            pname = "baozi";
            inherit (workspacePackage) version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "--locked"
              "-p"
              "baozi-cli"
            ];
            cargoTestFlags = [
              "--locked"
              "-p"
              "baozi-cli"
            ];

            nativeBuildInputs = [ installShellFiles ];

            postInstall = lib.optionalString
              (pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform)
              ''
                "$out/bin/baozi" man --out-dir manpages
                installManPage manpages/*.1

                "$out/bin/baozi" completions bash > baozi.bash
                "$out/bin/baozi" completions zsh > baozi.zsh
                "$out/bin/baozi" completions fish > baozi.fish
                installShellCompletion baozi.bash baozi.zsh baozi.fish
              '';

            meta = {
              description = "Inspect, validate, compare, and convert 3D assets";
              homepage = workspacePackage.repository;
              license = [
                lib.licenses.mit
                lib.licenses.asl20
              ];
              mainProgram = "baozi";
            };
          };
        in
        {
          inherit baozi;
          default = baozi;
        }
      );

      devShells = forEachSystem (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            python313
            nodejs
            cargo-nextest
            cargo-deny
            actionlint
          ];
        };
      });
    };
}
