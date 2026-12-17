use std::fmt;
use url::{Host, Url};

/// Only stable, redacted categories can cross the output boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishError {
    Cancelled,
    Connection,
    Security,
    Rejected,
    Disconnected,
    Protocol,
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for PublishError {}

pub(crate) struct Endpoint {
    pub host: String,
    pub port: u16,
    pub secure: bool,
    pub app: String,
    pub url: String,
}

impl Endpoint {
    pub fn parse(endpoint: &str, key: &str) -> Result<Self, PublishError> {
        use PublishError::Rejected;
        // Reject URL user info and ambiguous app paths before URL normalization.
        if key.is_empty()
            || key.len() > 4096
            || key.chars().any(char::is_control)
            || endpoint.len() > 1024
            || endpoint.contains(['@', '?', '#', '%', '\\'])
            || endpoint.bytes().any(|ch| !ch.is_ascii_graphic())
        {
            return Err(Rejected);
        }
        let (scheme, address) = endpoint.split_once("://").ok_or(Rejected)?;
        let secure = match scheme {
            "rtmp" => false,
            "rtmps" => true,
            _ => return Err(Rejected),
        };
        let (authority, raw_app) = address.split_once('/').ok_or(Rejected)?;
        let app = raw_app.strip_suffix('/').unwrap_or(raw_app);
        if authority.is_empty()
            || authority.ends_with(':')
            || app.split('/').any(|part| {
                matches!(part, "" | "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
        {
            return Err(Rejected);
        }
        let url = Url::parse(endpoint).map_err(|_| Rejected)?;
        let raw_host = url.host_str().ok_or(Rejected)?;
        let host = Host::parse(raw_host).map_err(|_| Rejected)?;
        if !host.to_string().eq_ignore_ascii_case(raw_host) {
            return Err(Rejected);
        }
        let host = match host {
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
            Host::Domain(name) => {
                if name.len() > 253
                    || name.split('.').any(|label| {
                        label.is_empty()
                            || label.len() > 63
                            || label.starts_with('-')
                            || label.ends_with('-')
                            || !label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
                {
                    return Err(Rejected);
                }
                name
            }
        };
        let port = url.port().unwrap_or(if secure { 443 } else { 1935 });
        if port == 0 {
            return Err(Rejected);
        }
        Ok(Self {
            host,
            port,
            secure,
            app: app.to_owned(),
            url: endpoint.trim_end_matches('/').to_owned(),
        })
    }
}
