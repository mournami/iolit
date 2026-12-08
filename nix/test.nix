# Boots NixOS with the module and turns the bypass on and off. The test VM has
# no internet: it checks the service, the engine and the firewall rules.
{ self, pkgs }:
pkgs.testers.runNixOSTest {
  name = "iolit";
  nodes.machine = {
    imports = [ self.nixosModules.default ];
    services.iolit.enable = true;
  };
  testScript = ''
    machine.wait_for_unit("iolit.service")
    machine.wait_until_succeeds("iolitctl status")
    machine.succeed("iolitctl strategy general")
    machine.succeed("iolitctl on")
    machine.succeed("nft list table inet iolit")
    machine.succeed("pgrep nfqws2")
    machine.succeed("iolitctl off")
    machine.fail("nft list table inet iolit")
  '';
}
