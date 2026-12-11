{
  # Iolit from source: the service with its engine and iolitctl, the window
  # (Linux), a NixOS module and a nix-darwin module (Apple Silicon).
  description = "Iolit: YouTube, Discord and Telegram where they are throttled or blocked";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      linux = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      systems = linux ++ [ "aarch64-darwin" ];
      forSystems = nixpkgs.lib.genAttrs systems;
      isLinux = system: builtins.elem system linux;
    in
    {
      packages = forSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          service = pkgs.callPackage ./nix/service.nix { };
          gui = pkgs.callPackage ./nix/gui.nix { };
        in
        if isLinux system then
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
        else
          # The Mac window is Iolit.app from the releases; it talks to this
          # service the same way.
          {
            inherit service;
            default = service;
          }
      );

      nixosModules.default = import ./nix/module.nix self;
      darwinModules.default = import ./nix/darwin-module.nix self;

      checks = forSystems (
        system:
        {
          package = self.packages.${system}.default;
        }
        // nixpkgs.lib.optionalAttrs (isLinux system) {
          nixos = import ./nix/test.nix {
            inherit self;
            pkgs = nixpkgs.legacyPackages.${system};
          };
        }
      );
    };
}
