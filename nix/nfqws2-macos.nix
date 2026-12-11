# nfqws2 for macOS: the pinned zapret2 release with engines/nfqws2-macos's
# patch (pf/pflog + BPF interception), built as engines/nfqws2-macos/build.sh
# does. LuaJIT is linked statically, as in the release archive.
{
  lib,
  stdenv,
  fetchurl,
  luajit,
  zlib,
}:
let
  upstream = lib.importJSON ../resources/upstream.lock.json;
in
stdenv.mkDerivation {
  pname = "nfqws2-macos";
  version = upstream.zapret2.version or "pinned";
  src = fetchurl {
    url = upstream.zapret2.linux_url;
    sha256 = upstream.zapret2.linux_sha256;
  };
  patches = [ ../engines/nfqws2-macos/macos.patch ];
  buildInputs = [
    luajit
    zlib
  ];
  # macOS names: st_mtimespec; getentropy lives in sys/random.h.
  buildPhase = ''
    runHook preBuild
    cd nfq2
    $CC -std=gnu99 -O2 -mmacosx-version-min=13.0 -Wno-address-of-packed-member \
      -Dst_mtim=st_mtimespec -include sys/random.h \
      -I${luajit}/include/luajit-2.1 -o nfqws2 *.c crypto/*.c \
      ${luajit}/lib/libluajit-5.1.a -lz -lm
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm755 nfqws2 $out/bin/nfqws2
    runHook postInstall
  '';
  meta = {
    description = "zapret2's nfqws2 with pf/pflog interception for macOS";
    homepage = "https://github.com/bol-van/zapret2";
    license = lib.licenses.mit;
    platforms = lib.platforms.darwin;
  };
}
