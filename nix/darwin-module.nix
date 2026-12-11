# services.iolit for nix-darwin: the same launchd job as
# packaging/macos/app.iolit.service.plist, with the program from the Nix store.
# Members of the admin group manage the service without sudo, as with the
# release installer. Nix updates the program; the strategy bundle in
# /Library/Iolit/bundles still updates itself.
self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.iolit;
  packages = self.packages.${pkgs.stdenv.hostPlatform.system};
in
{
  options.services.iolit = {
    enable = lib.mkEnableOption "the Iolit service and iolitctl";
    package = lib.mkOption {
      type = lib.types.package;
      default = packages.service;
      defaultText = lib.literalExpression "iolit.packages.\${system}.service";
      description = "The service, its engine and iolitctl.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        # The engine and the release installer are arm64 only so far.
        assertion = pkgs.stdenv.hostPlatform.isAarch64;
        message = "services.iolit: only Apple Silicon Macs are supported for now.";
      }
    ];

    environment.systemPackages = [ cfg.package ];

    launchd.daemons.iolit.serviceConfig = {
      Label = "app.iolit.service";
      ProgramArguments = [ "${cfg.package}/bin/zapretd" ];
      RunAtLoad = true;
      # Restart after a crash, not after a clean stop.
      KeepAlive.SuccessfulExit = false;
      ThrottleInterval = 5;
      ExitTimeOut = 20;
      StandardOutPath = "/var/log/iolit.log";
      StandardErrorPath = "/var/log/iolit.log";
    };
    # What a crashed service left in pf is undone by the service itself when
    # launchd starts it again.
  };
}
