/// Errors are stable categories. They never contain server text, keys or user input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishError {
    Cancelled,
    Connection,
    Rejected,
    Congested,
    Disconnected,
    Security,
    Protocol,
}

/// The stream identifier goes into the SRT handshake, even with payload encryption.
/// A missing passphrase is accepted only for explicitly unencrypted destinations.
pub struct Options<'a> {
    /// Nominal video and audio rate before container and network overhead.
    pub media_kbps: u32,
    pub latency_ms: u32,
    pub connect_timeout_ms: u32,
    pub stream_id: &'a str,
    pub passphrase: Option<&'a str>,
}

impl Options<'_> {
    pub fn validate(&self) -> Result<(), PublishError> {
        if !(1..=1_001_024).contains(&self.media_kbps)
            || !(1..=15_000).contains(&self.connect_timeout_ms)
            || !(1..=65_535).contains(&self.latency_ms)
            || self.stream_id.len() > 512
            || self.stream_id.chars().any(char::is_control)
            || self.passphrase.is_some_and(|text| {
                !(10..=79).contains(&text.len())
                    || !text
                        .bytes()
                        .all(|byte| byte.is_ascii_graphic() || byte == b' ')
            })
        {
            return Err(PublishError::Rejected);
        }
        Ok(())
    }
}
