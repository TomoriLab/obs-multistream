use super::ConfigError;
use super::model::{Platform, Protocol, Target};
use url::{Host, Url};

const BAD_ENDPOINT: ConfigError = ConfigError("invalid server endpoint");
const MAX_ENDPOINT_BYTES: usize = 1024;

impl Protocol {
    fn scheme(self) -> &'static str {
        match self {
            Self::Rtmp => "rtmp",
            Self::Rtmps => "rtmps",
            Self::Srt => "srt",
        }
    }
}

impl Target {
    /// Derive the host from the same normalized address used by the transport.
    pub fn host_name(&self) -> Result<String, ConfigError> {
        let url = Url::parse(&self.server_url()?).map_err(|_| BAD_ENDPOINT)?;
        let host = url.host_str().ok_or(BAD_ENDPOINT)?;
        Ok(host.trim_prefix('[').trim_suffix(']').to_owned())
    }

    pub fn srt_port(&self) -> Result<u16, ConfigError> {
        if self.protocol != Protocol::Srt {
            return Err(BAD_ENDPOINT);
        }
        Url::parse(&self.server_url()?)
            .ok()
            .and_then(|url| url.port())
            .ok_or(BAD_ENDPOINT)
    }

    #[must_use]
    pub fn is_plaintext(&self) -> bool {
        match self.protocol {
            Protocol::Rtmp => true,
            Protocol::Srt => !self.srt_encrypted,
            Protocol::Rtmps => false,
        }
    }

    /// Return only the public application address. The transport receives typed options separately.
    pub fn server_url(&self) -> Result<String, ConfigError> {
        if self.is_plaintext() && !self.allow_plaintext {
            return Err(ConfigError(
                "plaintext transport requires explicit approval",
            ));
        }
        self.compose_server_url()
    }

    /// An unapproved import may validate the endpoint but cannot obtain a usable server URL.
    pub(super) fn validate_endpoint(&self) -> Result<(), ConfigError> {
        self.compose_server_url().map(drop)
    }

    fn compose_server_url(&self) -> Result<String, ConfigError> {
        let endpoint = normalized_endpoint(self.platform, self.protocol, &self.endpoint)?;
        // These fields persist across transport switches and must pass the same checks on export.
        self.validate_srt_options()?;
        Ok(endpoint)
    }

    /// Portable configurations must also validate dormant SRT options.
    pub(super) fn validate_srt_options(&self) -> Result<(), ConfigError> {
        let connect_ms = self.srt_connect_timeout_ms;
        let latency_ms = self.srt_latency_ms;
        if connect_ms == 0
            || latency_ms == 0
            || connect_ms > 15_000
            || latency_ms > u32::from(u16::MAX)
        {
            return Err(ConfigError(
                "invalid SRT latency (1-65535 ms) or connection timeout (1-15000 ms)",
            ));
        }
        Ok(())
    }

    /// Call only on a validated target. Credentials must not follow an endpoint or policy change.
    pub fn binding(&self) -> String {
        // A raw address edit, even an equivalent spelling, requires reauthorization.
        format!(
            "v1|{}|{}|{}|{}|{}",
            self.id,
            self.protocol.scheme(),
            self.allow_plaintext,
            self.srt_encrypted,
            self.endpoint
        )
    }
}

fn normalized_endpoint(
    platform: Platform,
    protocol: Protocol,
    input: &str,
) -> Result<String, ConfigError> {
    // Reject credentials, raw transport options, escapes and path traversal before URL normalization.
    if input.len() > MAX_ENDPOINT_BYTES
        || !input.bytes().all(|c| c.is_ascii_graphic())
        || input.contains(['@', '?', '#', '%', '\\'])
    {
        return Err(BAD_ENDPOINT);
    }
    let (scheme, address) = input.split_once("://").ok_or(BAD_ENDPOINT)?;
    if !scheme.eq_ignore_ascii_case(protocol.scheme()) {
        return Err(ConfigError(
            "server scheme does not match selected transport",
        ));
    }
    let (authority, path) = address
        .split_once('/')
        .map_or((address, None), |(host, path)| (host, Some(path)));
    if authority.ends_with(':') {
        return Err(BAD_ENDPOINT);
    }
    // Twitch documents a full publish URL with a final private key segment. Only the public
    // application belongs in the profile, including during portable import and revalidation.
    if platform == Platform::Twitch && !matches!(path, Some("app" | "app/")) {
        return Err(ConfigError(
            "Twitch requires a public /app endpoint without the stream key",
        ));
    }
    if platform == Platform::Cime && protocol == Protocol::Srt {
        return Err(ConfigError(
            "CI.ME needs a Studio RTMP or RTMPS application URL",
        ));
    }
    match (protocol, path) {
        (Protocol::Srt, None) => {}
        (Protocol::Rtmp | Protocol::Rtmps, Some(app))
            if app
                .strip_suffix('/')
                .unwrap_or(app)
                .split('/')
                .all(valid_app_segment) => {}
        _ => {
            return Err(ConfigError(
                "RTMP needs a public application path and SRT needs a bare host and port",
            ));
        }
    }
    let mut url = Url::parse(input).map_err(|_| BAD_ENDPOINT)?;
    if url.port() == Some(0) || protocol == Protocol::Srt && url.port().is_none() {
        return Err(ConfigError("invalid or missing server port"));
    }
    let raw_host = url.host_str().ok_or(BAD_ENDPOINT)?;
    // Non-HTTP schemes have opaque hosts, so parse the hostname again and reject
    // numeric shorthands that a second URL parser might resolve differently.
    let host = Host::parse(raw_host).map_err(|_| BAD_ENDPOINT)?;
    if let Host::Domain(name) = &host
        && (name.len() > 253 || !name.split('.').all(valid_label))
    {
        return Err(BAD_ENDPOINT);
    }
    let canonical = host.to_string();
    if !canonical.eq_ignore_ascii_case(raw_host) {
        return Err(BAD_ENDPOINT);
    }
    url.set_host(Some(&canonical)).map_err(|_| BAD_ENDPOINT)?;
    Ok(url.into())
}

fn valid_app_segment(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..")
        && segment
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn valid_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
