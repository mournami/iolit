# The window: the same Tauri client as on Windows, talking to the service.
{
  lib,
  rustPlatform,
  importNpmLock,
  nodejs,
  pkg-config,
  wrapGAppsHook3,
  gtk3,
  webkitgtk_4_1,
  libsoup_3,
  libayatana-appindicator,
}:
rustPlatform.buildRustPackage {
  pname = "iolit-gui";
  inherit ((lib.importTOML ../Cargo.toml).workspace.package) version;
  src = ../.;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "zapret-desktop"
    "--features"
    "tauri/custom-protocol"
  ];
  doCheck = false;

  npmDeps = importNpmLock { npmRoot = ../.; };
  nativeBuildInputs = [
    importNpmLock.npmConfigHook
    nodejs
    pkg-config
    wrapGAppsHook3
  ];
  buildInputs = [
    gtk3
    webkitgtk_4_1
    libsoup_3
    libayatana-appindicator
  ];
  preBuild = "npm run build";

  postInstall = ''
    mv $out/bin/zapret-desktop $out/bin/iolit-gui
    install -Dm644 packaging/linux/gui/io.zapret.desktop.desktop \
      $out/share/applications/io.zapret.desktop.desktop
    substituteInPlace $out/share/applications/io.zapret.desktop.desktop \
      --replace-fail /opt/iolit/bin/iolit-gui $out/bin/iolit-gui
    install -Dm644 src-tauri/icons/128x128.png $out/share/icons/hicolor/128x128/apps/iolit.png
  '';
  # The tray library is loaded at run time, so the linker does not record it.
  preFixup = ''
    gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator ]})
  '';

  meta = {
    description = "Iolit window";
    license = lib.licenses.gpl3Only;
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
    mainProgram = "iolit-gui";
  };
}
