//! Search queries and their ZXInfo `/v3/search` URLs.

/// Which machines the results must run on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MachineFilter {
    /// Every ZX Spectrum model and the Pentagon (no ZX81, QL, SAM, Timex...).
    #[default]
    Any,
    /// Runs on a 48K: 16K, 16K/48K, 48K and 48K/128K titles.
    Spectrum48K,
    /// Made for the 128K: 128K, 48K/128K, +2 and "USR 0 mode" titles.
    Spectrum128K,
    /// +3 / +2A titles (mostly on disk).
    Plus3,
    /// Pentagon / Scorpion titles (mostly TR-DOS disks).
    Pentagon,
}

impl MachineFilter {
    /// The `machinetype` values sent to the API (ZXSPECTRUM and PENTAGON are
    /// expanded by the server).
    pub fn api_values(self) -> &'static [&'static str] {
        match self {
            MachineFilter::Any => &["ZXSPECTRUM", "PENTAGON"],
            MachineFilter::Spectrum48K => {
                &["ZX-Spectrum 16K", "ZX-Spectrum 16K/48K", "ZX-Spectrum 48K", "ZX-Spectrum 48K/128K"]
            }
            MachineFilter::Spectrum128K => &[
                "ZX-Spectrum 128K",
                "ZX-Spectrum 48K/128K",
                "ZX-Spectrum 128 +2",
                "ZX-Spectrum 128K (load in USR0 mode)",
            ],
            MachineFilter::Plus3 => &["ZX-Spectrum 128 +3", "ZX-Spectrum 128 +2A/+3", "ZX-Spectrum 128 +2B"],
            MachineFilter::Pentagon => &["Pentagon 128", "Scorpion"],
        }
    }
}

/// Result order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    /// Best match first (ties by title). Original titles rank above
    /// modified versions.
    #[default]
    Relevance,
    /// A to Z.
    Title,
    /// Oldest first.
    Year,
    /// Newest first.
    YearNewest,
    /// Best rated first. The API cannot sort by score: the results are
    /// fetched by relevance and each page is ordered by score, so this is a
    /// per-page order only.
    Score,
}

impl Sort {
    pub(crate) fn api_value(self) -> &'static str {
        match self {
            Sort::Relevance | Sort::Score => "rel_desc",
            Sort::Title => "title_asc",
            Sort::Year => "date_asc",
            Sort::YearNewest => "date_desc",
        }
    }
}

/// Genre types of ZXDB (the `genre` filter); "GAMES" selects all game genres.
pub const GENRE_TYPES: &[&str] = &[
    "GAMES",
    "Adventure Game",
    "Arcade Game",
    "Casual Game",
    "Game",
    "Puzzle Game",
    "Sport Game",
    "Strategy Game",
    "Compilation",
    "Covertape",
    "Demoscene",
    "Electronic Magazine",
    "Programming",
    "Utility",
    "General",
    "Tech Demo",
];

/// The API pages through at most this many results (Elasticsearch window).
pub const MAX_RESULTS: u64 = 10_000;

pub const DEFAULT_PAGE_SIZE: u32 = 20;
pub const MAX_PAGE_SIZE: u32 = 50;

/// A search. `Query::default()` lists everything for any Spectrum model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Query {
    /// Words to look for in titles (also re-release titles), publishers and
    /// authors. Empty: no text condition.
    pub text: String,
    pub machine: MachineFilter,
    /// A ZXDB genre type, e.g. "Arcade Game" (see `GENRE_TYPES`).
    pub genre: Option<String>,
    /// Year of original release, inclusive. Entries without a known year
    /// are left out when either bound is set.
    pub year_from: Option<u16>,
    pub year_to: Option<u16>,
    /// Only entries whose files may be downloaded.
    pub only_available: bool,
    pub sort: Sort,
    /// 0-based.
    pub page: u32,
    /// 1..=50; 0 means 20.
    pub page_size: u32,
}

impl Query {
    pub fn text(text: &str) -> Query {
        Query { text: text.to_string(), ..Query::default() }
    }

    pub fn effective_page_size(&self) -> u32 {
        match self.page_size {
            0 => DEFAULT_PAGE_SIZE,
            n => n.min(MAX_PAGE_SIZE),
        }
    }

    /// Years asked for, as the API takes a list of exact years.
    pub fn years(&self) -> Vec<u16> {
        if self.year_from.is_none() && self.year_to.is_none() {
            return Vec::new();
        }
        let (mut a, mut b) = (self.year_from.unwrap_or(1980), self.year_to.unwrap_or_else(|| current_year() + 1));
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        // Keep the URL short: the Spectrum catalogue spans ~50 years.
        let a = a.max(b.saturating_sub(79));
        (a..=b).collect()
    }

    /// The search URL for `api_base` (e.g. "https://api.zxinfo.dk/v3").
    /// `random`: `size` random hits instead of a page (the API allows 10).
    pub fn url(&self, api_base: &str, random: bool) -> String {
        let size = if random { self.effective_page_size().min(10) } else { self.effective_page_size() };
        let mut p: Vec<(&str, String)> = Vec::new();
        let text = self.text.trim();
        if !text.is_empty() {
            p.push(("query", text.to_string()));
        }
        p.push(("mode", "tiny".into()));
        p.push(("size", size.to_string()));
        p.push(("offset", if random { "random".into() } else { self.page.to_string() }));
        p.push(("sort", self.sort.api_value().into()));
        p.push(("contenttype", "SOFTWARE".into()));
        for m in self.machine.api_values() {
            p.push(("machinetype", m.to_string()));
        }
        if let Some(g) = self.genre.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            p.push(("genretype", g.to_string()));
        }
        for y in self.years() {
            p.push(("year", y.to_string()));
        }
        if self.only_available {
            p.push(("availability", "Available".into()));
        }
        let qs: Vec<String> = p.iter().map(|(k, v)| format!("{k}={}", encode_query(v))).collect();
        format!("{}/search?{}", api_base.trim_end_matches('/'), qs.join("&"))
    }
}

fn current_year() -> u16 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    (1970 + secs / 31_556_952) as u16
}

/// Percent-encode a query-string value (RFC 3986 unreserved characters kept).
pub(crate) fn encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-encode a mirror path ("/zxdb/.../Horace Goes (2011).pok"): '/'
/// and the characters servers take literally are kept.
pub(crate) fn encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/()!*',".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
