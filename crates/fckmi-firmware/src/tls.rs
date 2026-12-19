use std::sync::Once;

static RUSTLS_PROVIDER: Once = Once::new();

/// reqwest is built with `rustls-no-provider`, so configure the selected
/// AWS-LC backend once before any HTTPS client is constructed.
pub(crate) fn ensure_rustls_provider() {
    RUSTLS_PROVIDER.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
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
