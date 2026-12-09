# services.iolit: the same unit as packaging/linux/init/iolit.service.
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
    gui.enable = lib.mkEnableOption "the Iolit window";
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ] ++ lib.optional cfg.gui.enable packages.gui;
    # Members manage the service without sudo.
    users.groups.iolit = { };
    boot.kernelModules = [ "nfnetlink_queue" ];

    systemd.services.iolit = {
      description = "Iolit";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      path = with pkgs; [
        nftables
        iptables
        iproute2
      ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/zapretd";
        Restart = "on-failure";
        RestartSec = 2;
        TimeoutStopSec = 20;
        RuntimeDirectory = "iolit iolit-nfqws";
        RuntimeDirectoryMode = "0750";
        StateDirectory = "iolit";
        StateDirectoryMode = "0700";
        # Downloaded strategy bundles; ProtectSystem makes the rest read-only.
        CacheDirectory = "iolit";
        CacheDirectoryMode = "0755";
        CapabilityBoundingSet = "CAP_NET_ADMIN CAP_NET_RAW CAP_SETUID CAP_SETGID CAP_CHOWN CAP_KILL CAP_SYS_PTRACE";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        ProtectKernelTunables = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = "AF_UNIX AF_INET AF_INET6 AF_NETLINK";
      };
    };
  };
}
