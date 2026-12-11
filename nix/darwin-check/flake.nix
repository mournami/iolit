{
  # Evaluates a nix-darwin system with services.iolit and checks the launchd
  # job it writes. Kept apart so the main flake does not pull in nix-darwin.
  #   nix build ./nix/darwin-check#check --override-input iolit path:$PWD
  inputs = {
    iolit.url = "path:../..";
    nixpkgs.follows = "iolit/nixpkgs";
    nix-darwin = {
      # The branch that matches the release of the main flake's locked nixpkgs.
      url = "github:nix-darwin/nix-darwin/nix-darwin-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      iolit,
      nixpkgs,
      nix-darwin,
      ...
    }:
    let
      system = "aarch64-darwin";
      pkgs = nixpkgs.legacyPackages.${system};
      darwin = nix-darwin.lib.darwinSystem {
        modules = [
          iolit.darwinModules.default
          {
            nixpkgs.hostPlatform = system;
            system.stateVersion = 6;
            services.iolit.enable = true;
          }
        ];
      };
      plist = darwin.config.environment.launchDaemons."app.iolit.service.plist".source;
      package = darwin.config.services.iolit.package;
    in
    {
      packages.${system} = {
        system = darwin.system;
        check = pkgs.runCommand "iolit-darwin-check" { } ''
          grep -q "<plist" ${plist}
          grep -q '<string>app.iolit.service</string>' ${plist}
          grep -q '<string>${package}/bin/zapretd</string>' ${plist}
          test -x ${package}/runtime/macos/bin/nfqws2
          test -n "$(ls ${package}/runtime/macos)"
          ${package}/bin/iolitctl --version
          touch $out
        '';
      };
    };
}
