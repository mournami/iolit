//! Run only on trusted release inputs, never on a user-supplied archive.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use iolit_router::{Package, release::Release};
use std::{env, fs, path::PathBuf};
use zapret_core::bundle::{SignedManifest, decode_key, public_key, signed_payload};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let bytes = fs::read(args.next().context("expected ARCHIVE OUTPUT_DIR")?)?;
    let out = PathBuf::from(args.next().context("expected OUTPUT_DIR")?);
    let package = Package::inspect(&bytes)?;
    let release = Release::from_package(&package)?;
    let payload = serde_json::to_vec(&release)?;
    let seed =
        decode_key(&env::var("ZAPRET_BUNDLE_SIGNING_KEY")?).context("invalid signing key")?;
    let key = SigningKey::from_bytes(&seed);
    let envelope = SignedManifest {
        payload: STANDARD.encode(&payload),
        signature: STANDARD.encode(key.sign(&payload).to_bytes()),
    };
    ensure!(
        signed_payload(&envelope, &public_key().context("missing public key")?)? == payload,
        "wrong release key"
    );
    fs::create_dir_all(&out)?;
    fs::write(out.join(release.archive_name()), bytes)?;
    fs::write(
        out.join(Release::manifest_name(&package.arch)?),
        serde_json::to_vec(&envelope)?,
    )?;
    Ok(())
}
