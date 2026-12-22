//! Shared text-search match data types used by LSP references/call hierarchy and project search.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMatch {
    pub path: String,
    pub line: usize,
    pub excerpt: String,
    pub match_range: Option<std::ops::Range<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSearchOutput {
    pub matches: Vec<TextMatch>,
    pub truncated: bool,
}
