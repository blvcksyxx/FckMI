use std::sync::Once;

static RUSTLS_PROVIDER: Once = Once::new();

/// reqwest is built with `rustls-no-provider`, so configure the selected ring
/// backend once before any HTTPS client is constructed.
pub(crate) fn ensure_rustls_provider() {
    RUSTLS_PROVIDER.call_once(|| {
        // Cargo explicitly selects ring. Rustls deprecates this convenience
        // function because ring does not support post-quantum algorithms.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn provider_initialization_is_idempotent() {
        super::ensure_rustls_provider();
        super::ensure_rustls_provider();
    }
}
