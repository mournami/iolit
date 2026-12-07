//! A TLS client whose greeting looks like a browser's in the one respect that
//! matters to DPI: current browsers offer the post-quantum X25519MLKEM768 key
//! share, so their ClientHello no longer fits one packet. A strategy can pass
//! a check with a small greeting and still fail the browser.
use ml_kem::{Ciphertext, Decapsulate, Kem, KeyExport, MlKem768};
use rustls::{
    ClientConfig, Error, NamedGroup, ProtocolVersion, RootCertStore,
    crypto::{ActiveKeyExchange, SharedSecret, SupportedKxGroup, ring},
};
use std::sync::Arc;

/// Sizes of the two halves in the server's key share.
const CIPHERTEXT: usize = 1088;
const X25519: usize = 32;

#[derive(Debug)]
struct Hybrid;

struct Active {
    classical: Box<dyn ActiveKeyExchange>,
    secret: <MlKem768 as Kem>::DecapsulationKey,
    /// ML-KEM encapsulation key followed by the X25519 public key.
    share: Vec<u8>,
}

impl SupportedKxGroup for Hybrid {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let classical = ring::kx_group::X25519.start()?;
        let (secret, public) = MlKem768::generate_keypair();
        let mut share = public.to_bytes().to_vec();
        share.extend_from_slice(classical.pub_key());
        Ok(Box::new(Active {
            classical,
            secret,
            share,
        }))
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

impl ActiveKeyExchange for Active {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        let wrong = || Error::General("wrong X25519MLKEM768 key share".into());
        if peer.len() != CIPHERTEXT + X25519 {
            return Err(wrong());
        }
        let (ciphertext, classical) = peer.split_at(CIPHERTEXT);
        let ciphertext = Ciphertext::<MlKem768>::try_from(ciphertext).map_err(|_| wrong())?;
        let mut secret = self.secret.decapsulate(&ciphertext).to_vec();
        secret.extend_from_slice(self.classical.complete(classical)?.secret_bytes());
        Ok(SharedSecret::from(secret))
    }

    // Like browsers, also offer the X25519 key on its own, for servers
    // without the hybrid group.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((NamedGroup::X25519, self.classical.pub_key()))
    }

    fn complete_hybrid_component(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        self.classical.complete(peer)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

/// The usual public roots; HTTP/1.1 only, which is what the checks speak.
pub fn config() -> Result<ClientConfig, Error> {
    let mut provider = ring::default_provider();
    provider.kx_groups.insert(0, &Hybrid);
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.into(),
    };
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_too_big_for_one_packet() {
        let mut connection = rustls::ClientConnection::new(
            Arc::new(config().unwrap()),
            "www.youtube.com".try_into().unwrap(),
        )
        .unwrap();
        let mut greeting = Vec::new();
        connection.write_tls(&mut greeting).unwrap();
        // An Ethernet TCP segment carries at most 1460 bytes.
        assert!(greeting.len() > 1460, "{}", greeting.len());
    }

    /// reqwest takes only a config of the exact rustls version it was built
    /// with; a mismatch would show up as every strict check failing.
    #[test]
    fn reqwest_accepts_the_config() {
        reqwest::Client::builder()
            .use_preconfigured_tls(config().unwrap())
            .build()
            .unwrap();
    }

    /// Needs the internet: `cargo test -p zapret-core -- --ignored hybrid`.
    #[test]
    #[ignore = "contacts Google, Discord and Cloudflare"]
    fn servers_accept_the_hybrid_key_share() {
        for host in ["www.youtube.com", "discord.com", "speed.cloudflare.com"] {
            let mut connection = rustls::ClientConnection::new(
                Arc::new(config().unwrap()),
                host.try_into().unwrap(),
            )
            .unwrap();
            let mut socket = std::net::TcpStream::connect((host, 443)).unwrap();
            while connection.is_handshaking() {
                connection.complete_io(&mut socket).unwrap();
            }
            let group = connection.negotiated_key_exchange_group().unwrap();
            assert_eq!(group.name(), NamedGroup::X25519MLKEM768, "{host}");
        }
    }
}
