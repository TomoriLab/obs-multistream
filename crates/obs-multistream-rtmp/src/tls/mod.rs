use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::PublishError;

// Cap per-connection TLS send buffer to bound memory under slow-peer backpressure.
const OUTPUT_BUFFER_LIMIT_BYTES: usize = 64 * 1024;

pub(crate) fn client(host: &str) -> Result<Box<ClientConnection>, PublishError> {
    let server_name = ServerName::try_from(host.to_owned()).map_err(|_| PublishError::Security)?;

    // Load OS trust roots without caching so rotated system CAs take effect immediately.
    let native = rustls_native_certs::load_native_certs();
    let mut roots = RootCertStore::empty();
    let (added, _ignored) = roots.add_parsable_certificates(native.certs);
    if added == 0 || roots.is_empty() {
        return Err(PublishError::Security);
    }

    // Pin the AWS-LC provider explicitly instead of relying on process-global provider state.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| PublishError::Security)?
        .with_root_certificates(roots)
        .with_no_client_auth();

    let mut conn =
        ClientConnection::new(Arc::new(config), server_name).map_err(|_| PublishError::Security)?;
    conn.set_buffer_limit(Some(OUTPUT_BUFFER_LIMIT_BYTES));

    Ok(Box::new(conn))
}
