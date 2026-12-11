# zapretd, iolitctl and the built-in runtime (nfqws2 and the strategies), laid
# out as the service expects: it finds runtime/linux (runtime/macos on a Mac)
# next to its own bin/.
{
  lib,
  stdenv,
  rustPlatform,
  fetchurl,
  installShellFiles,
  callPackage,
}:
let
  # The same pinned inputs as the release builds.
  upstream = lib.importJSON ../resources/upstream.lock.json;
  flowseal = fetchurl { inherit (upstream.flowseal) url sha256; };
  zapret2 = fetchurl {
    url = upstream.zapret2.linux_url;
    sha256 = upstream.zapret2.linux_sha256;
  };
  darwin = stdenv.hostPlatform.isDarwin;
  runtime = if darwin then "macos" else "linux";
  # Linux takes upstream's static binary byte for byte; macOS builds the
  # same release with our pf/pflog patch.
  macEngine = callPackage ./nfqws2-macos.nix { };
  engineDir =
    {
      x86_64-linux = "linux-x86_64";
      aarch64-linux = "linux-arm64";
    }
    .${stdenv.hostPlatform.system} or null;
  unpackEngine =
    if darwin then
      "nfqws2=${macEngine}/bin/nfqws2"
    else
      ''
        tar -xzf ${zapret2} --wildcards '*/binaries/${engineDir}/nfqws2'
        nfqws2=$(echo "$PWD"/*/binaries/${engineDir}/nfqws2)
      '';
in
rustPlatform.buildRustPackage {
  pname = "iolit";
  inherit ((lib.importTOML ../Cargo.toml).workspace.package) version;
  src = ../.;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "zapretd"
    "-p"
    "iolitctl"
    "-p"
    "zbuild"
  ];
  # The tests need root and a real firewall; CI runs them outside Nix.
  doCheck = false;
  nativeBuildInputs = [ installShellFiles ];
  # The engine is upstream's static binary and stays byte for byte as released.
  stripExclude = [ "runtime/${runtime}/bin/nfqws2" ];
  dontPatchELF = true;

  postInstall = ''
    ${unpackEngine}

    # zbuild takes the Flowseal archive from its cache instead of the network.
    mkdir -p work
    cp ${flowseal} work/flowseal-${builtins.substring 0 16 upstream.flowseal.sha256}.tar.gz
    $out/bin/zbuild prepare-${runtime} --root "$PWD" --out $out/runtime/${runtime} --nfqws "$nfqws2"
    install -Dm755 "$nfqws2" $out/runtime/${runtime}/bin/nfqws2
    rm $out/bin/zbuild

    $out/bin/iolitctl __man > iolitctl.1
    installManPage iolitctl.1
    for shell in bash zsh fish; do
      $out/bin/iolitctl completions $shell > iolitctl.$shell
    done
    installShellCompletion --cmd iolitctl \
      --bash iolitctl.bash --zsh iolitctl.zsh --fish iolitctl.fish

    install -Dm644 -t $out/share/licenses/iolit LICENSE licenses/* \
      contracts/golden/flowseal-${upstream.flowseal.version}/LICENSE-flowseal.txt
  '';

  meta = {
    description = "YouTube, Discord and Telegram where they are throttled or blocked";
    homepage = "https://github.com/mournami/iolit";
    license = lib.licenses.gpl3Only;
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "aarch64-darwin"
      "x86_64-darwin"
    ];
    mainProgram = "iolitctl";
  };
}
