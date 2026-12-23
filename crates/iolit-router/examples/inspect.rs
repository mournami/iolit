//! Offline validation of the payload used by the desktop wizard.
fn main() -> anyhow::Result<()> {
    let path = std::env::args_os().nth(1).ok_or_else(|| {
        anyhow::anyhow!("usage: cargo run -p iolit-router --example inspect -- ARCHIVE")
    })?;
    let bytes = std::fs::read(path)?;
    let package = iolit_router::Package::inspect(&bytes)?;
    println!(
        "{}: all files verified; {} KiB unpacked",
        package.arch,
        package.unpacked.div_ceil(1024)
    );
    Ok(())
}
