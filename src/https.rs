//! Quill's TLS setup: the crypto provider, and where a `ureq` agent's
//! configuration starts.
//!
//! The provider is `ring`; `aws-lc-rs` would add a C library to the build.
//! `ureq` is built with `rustls-no-provider`, which panics at the first TLS
//! connect of an agent that was given no provider. Passing it per agent,
//! rather than installing a process default, leaves nothing to depend on
//! startup order.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

pub(crate) fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    // Deprecated for lacking post-quantum key exchange, which only the
    // aws-lc-rs provider has.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    Arc::new(provider)
}

/// `ureq::Agent::config_builder` with TLS set up.
#[cfg(any(feature = "ui", test))]
pub fn agent_config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder().tls_config(
        ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(ring_provider())
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// `ureq` builds its rustls configuration at the first handshake, so only
    /// a connection shows that the provider and the root store are there. The
    /// peer is a loopback socket that hangs up, so the request fails; without
    /// a provider it would panic instead.
    #[test]
    fn an_agent_reaches_the_tls_handshake_with_ring() -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let url = format!("https://{}/", listener.local_addr()?);
        let agent = agent_config().proxy(None).build().new_agent();
        let provider = agent
            .config()
            .tls_config()
            .unversioned_rustls_crypto_provider();
        assert!(
            provider
                .as_ref()
                .is_some_and(|provider| { format!("{:?}", provider.secure_random) == "Ring" })
        );
        let peer = std::thread::spawn(move || listener.accept().map(drop));
        assert!(agent.get(&url).call().is_err());
        match peer.join() {
            Ok(accepted) => accepted,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
}
