//! Zero-allocation ASCII case-folding and comparison helpers for hot paths.

/// Lowercase `input` into a caller-provided stack buffer when it is pure ASCII
/// and fits within `N` bytes. Returns `None` for non-ASCII or oversized input.
pub(crate) fn lower_stack<'a, const N: usize>(input: &str, buf: &'a mut [u8; N]) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.len() > N || !bytes.is_ascii() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

/// ASCII case-insensitive `starts_with` that also handles arbitrary UTF-8 prefixes/haystacks.
pub(crate) fn starts_with_ignore_case(haystack: &str, prefix: &str) -> bool {
    haystack.len() >= prefix.len()
        && haystack.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// ASCII case-insensitive `ends_with` that also handles arbitrary UTF-8 suffixes/haystacks.
pub(crate) fn ends_with_ignore_case(haystack: &str, suffix: &str) -> bool {
    haystack.len() >= suffix.len()
        && haystack.as_bytes()[haystack.len() - suffix.len()..]
            .eq_ignore_ascii_case(suffix.as_bytes())
}
