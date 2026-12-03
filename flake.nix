{
  description = "Manage multiple Kubernetes kubeconfig contexts";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      cargoManifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      eachSystem = nixpkgs.lib.genAttrs systems;
    in {
      packages = eachSystem (system:
        let pkgs = import nixpkgs { inherit system; };
        in {
          kconf = pkgs.rustPlatform.buildRustPackage {
            pname = "kconf";
            version = cargoManifest.package.version;
            src = self;
            cargoLock.lockFile = ./Cargo.lock;
          };
          default = self.packages.${system}.kconf;
        });

      devShells = eachSystem (system:
        let pkgs = import nixpkgs { inherit system; };
        in {
          default = pkgs.mkShell {
            packages = with pkgs; [ cargo rustc rustfmt clippy cargo-nextest cargo-llvm-cov llvmPackages_23.llvm kubectl actionlint cargo-dist ];
            LLVM_COV = "${pkgs.llvmPackages_23.llvm}/bin/llvm-cov";
            LLVM_PROFDATA = "${pkgs.llvmPackages_23.llvm}/bin/llvm-profdata";
          };
        });

      apps = eachSystem (system: {
        kconf = {
          type = "app";
          program = "${self.packages.${system}.kconf}/bin/kconf";
        };
        default = self.apps.${system}.kconf;
      });
    };
}
