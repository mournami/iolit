{
  # Iolit from source: the service with its engine and iolitctl, the window,
  # and a NixOS module. Linux only for now.
  #
  # TODO(nix-darwin): this flake must also work under nix-darwin (owner's
  # decision of 2026-12-08). It waits for the macOS engine: add the darwin
  # systems here and a darwinModules.default next to nixosModules.default.
  description = "Iolit: YouTube, Discord and Telegram where they are throttled or blocked";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          service = pkgs.callPackage ./nix/service.nix { };
          gui = pkgs.callPackage ./nix/gui.nix { };
        in
        {
          inherit service gui;
          default = pkgs.symlinkJoin {
            name = "iolit-${service.version}";
            paths = [
              service
              gui
            ];
            meta = service.meta;
          };
        }
      );

      nixosModules.default = import ./nix/module.nix self;

      checks = forSystems (system: {
        package = self.packages.${system}.default;
        nixos = import ./nix/test.nix {
          inherit self;
          pkgs = nixpkgs.legacyPackages.${system};
        };
      });
    };
}
