{
  description = "AlienOS Page Cache Optimization";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    rust-overlay = {
      url = "github:oxalica/rust-overlay/6604534e44090c917db714faa58d47861657690c";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    nur = {
      url = "github:StarryReverie/StarryNix-Derivations/main";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, nur, ... }:
    let
      systems = [
        "x86_64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f {
        inherit system;
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
      });
    in
    {
      devShells = forAllSystems ({ pkgs, system, ... }:
        let
          crossGnu = pkgs.pkgsCross.riscv64.stdenv.cc;
          crossMusl = pkgs.pkgsCross.riscv64-musl.stdenv.cc;
          # Upstream build files use Debian-style cross names.
          crossAliases = pkgs.runCommand "riscv64-cross-aliases" { } ''
            mkdir -p $out/bin
            ln -s ${crossGnu}/bin/riscv64-unknown-linux-gnu-gcc $out/bin/riscv64-linux-gnu-gcc
            ln -s ${crossMusl}/bin/riscv64-unknown-linux-musl-gcc $out/bin/riscv64-linux-musl-gcc
            ln -s ${crossMusl}/bin/riscv64-unknown-linux-musl-gcc $out/bin/riscv64-linux-musl-cc
          '';

          # Match the toolchain recorded by the isolation tree.
          rust = pkgs.rust-bin.nightly."2024-10-25".minimal.override {
            targets = [
              "riscv64gc-unknown-none-elf"
              "riscv64gc-unknown-linux-musl"
            ];
            extensions = [
              "rust-src"
              "llvm-tools"
              "rustfmt"
              "clippy"
              "rust-analyzer"
            ];
          };
        in
        {
          default = pkgs.mkShell {
            packages = [
              nur.packages.${system}.ostool
              rust
              crossGnu
              crossMusl
              crossAliases
              pkgs.binutils
              pkgs.cpio
              pkgs.curl
              pkgs.dosfstools
              pkgs.dtc
              pkgs.file
              pkgs.gzip
              pkgs.jq
              pkgs.libsecret
              pkgs.meson
              pkgs.mtools
              pkgs.ninja
              pkgs.python3
              pkgs.python3Packages.pytest
              pkgs.qemu
              pkgs.ubootTools
              pkgs.util-linux
              pkgs.gnugrep
              pkgs.coreutils
            ];

            shellHook = ''
              export PATH="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin:$PATH"
            '';
          };
        });
    };
}
