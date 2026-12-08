use std::fmt;

/// Everything that can go wrong. Plain data (Clone) so the UI can keep and
/// show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibError {
    /// No connection, DNS or TLS failure, timeout, connection reset.
    Network(String),
    /// The server answered with an HTTP error status. `retry_after` (seconds)
    /// is set when the server asked us to slow down (429 / 503).
    Http { status: u16, url: String, retry_after: Option<u64> },
    /// No such entry, or the file / screen is on none of the mirrors.
    NotFound(String),
    /// Refused by the distribution rule: only entries whose ZXDB
    /// availability is "Available" are downloaded, and only from the ZXDB
    /// mirrors. `web_page` is the entry's Spectrum Computing page.
    NotDistributable { reason: String, web_page: String },
    /// The response could not be understood.
    Parse(String),
    /// The cache directory could not be read or written.
    Io(String),
    /// The user cancelled the job (a catalogue download or build).
    Cancelled,
}

impl fmt::Display for LibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibError::Network(e) => write!(f, "network error: {e}"),
            LibError::Http { status, url, retry_after } => {
                write!(f, "HTTP {status} from {url}")?;
                if let Some(s) = retry_after {
                    write!(f, " (busy: try again in {s} s)")?;
                }
                Ok(())
            }
            LibError::NotFound(what) => write!(f, "not found: {what}"),
            LibError::NotDistributable { reason, web_page } => write!(f, "{reason}. See {web_page}"),
            LibError::Parse(e) => write!(f, "unexpected response: {e}"),
            LibError::Io(e) => write!(f, "cache: {e}"),
            LibError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for LibError {}
