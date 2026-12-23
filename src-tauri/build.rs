fn main() {
    // Explicit local testing only. Normal builds ship no unsigned router payload.
    println!("cargo:rerun-if-env-changed=IOLIT_ROUTER_DEV_PAYLOADS");
    let mut generated = String::from("const PAYLOADS: &[&[u8]] = &[\n");
    if std::env::var("IOLIT_ROUTER_DEV_PAYLOADS").as_deref() == Ok("1") {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        for file in [
            "outputs/iolit-openwrt-aarch64-web-recovery-test.tar.gz",
            "outputs/openwrt-ci/iolit-openwrt-armv7-development.tar.gz",
        ] {
            let path = root.join(file);
            println!("cargo:rerun-if-changed={}", path.display());
            if path.is_file() {
                generated.push_str(&format!("include_bytes!({:?}),\n", path));
            }
        }
        if !generated.contains("include_bytes!") {
            panic!("No local OpenWrt payloads. Download the CI artifacts first.");
        }
    }
    generated.push_str("];\n");
    // Production offline bundles carry BOTH signed metadata and the archive.
    // The pinned release key is checked by the client before any upload.
    println!("cargo:rerun-if-env-changed=IOLIT_ROUTER_RELEASE_DIR");
    generated.push_str("const SIGNED: &[iolit_router::release::Included] = &[\n");
    if let Some(dir) = std::env::var_os("IOLIT_ROUTER_RELEASE_DIR") {
        assert!(
            !generated.contains("include_bytes!"),
            "Choose signed or local test packages"
        );
        let dir = std::path::Path::new(&dir)
            .canonicalize()
            .expect("Invalid router release directory");
        let version = env!("CARGO_PKG_VERSION");
        for arch in ["aarch64", "armv7l"] {
            let manifest = dir.join(format!("router-{arch}.json"));
            let archive = dir.join(format!("iolit-openwrt-{arch}-{version}.tar.gz"));
            for file in [&manifest, &archive] {
                assert!(
                    file.is_file(),
                    "Missing router release file {}",
                    file.display()
                );
                println!("cargo:rerun-if-changed={}", file.display());
            }
            generated.push_str(&format!(
                "iolit_router::release::Included {{ arch: {arch:?}, manifest: include_bytes!({manifest:?}), bytes: include_bytes!({archive:?}) }},\n"
            ));
        }
    }
    generated.push_str("];\n");
    std::fs::write(
        std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("router_payloads.rs"),
        generated,
    )
    .unwrap();
    tauri_build::build()
}
