#[cfg(any(feature = "markdown", test))]
use gpui::HighlightStyle;
use gpui::{Hsla, rgba};
use std::ops::Range;

/// Returns `true` for characters guaranteed to fold to themselves with no other
/// Unicode scalar value folding to them.
#[inline]
fn is_caseless_char(ch: char) -> bool {
    (ch.is_ascii() && !ch.is_ascii_alphabetic())
        || matches!(
            ch,
            '\u{3000}'..='\u{303F}'
                | '\u{3040}'..='\u{309F}'
                | '\u{30A0}'..='\u{30FF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{AC00}'..='\u{D7AF}'
                | '\u{F900}'..='\u{FAFF}'
        )
}

/// Zero-allocation ASCII case-insensitive Boyer-Moore-Horspool scan returning
/// non-overlapping byte ranges.
fn match_ranges_ascii(haystack: &[u8], q_lower: &[u8]) -> Vec<Range<usize>> {
    let qlen = q_lower.len();
    if qlen == 0 || qlen > haystack.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    if qlen == 1 {
        let first = q_lower[0];
        if first.is_ascii_lowercase() {
            for (idx, &b) in haystack.iter().enumerate() {
                if (b | 0x20) == first {
                    ranges.push(idx..idx + 1);
                }
            }
        } else {
            for (idx, &b) in haystack.iter().enumerate() {
                if b == first {
                    ranges.push(idx..idx + 1);
                }
            }
        }
        return ranges;
    }

    let mut shift = [qlen; 256];
    for (idx, &b) in q_lower[..qlen - 1].iter().enumerate() {
        let step = qlen - 1 - idx;
        shift[b as usize] = step;
        if b.is_ascii_lowercase() {
            shift[(b ^ 0x20) as usize] = step;
        }
    }
    let last = q_lower[qlen - 1];
    let last_upper = if last.is_ascii_lowercase() {
        last ^ 0x20
    } else {
        last
    };
    let prefix = &q_lower[..qlen - 1];
    let limit = haystack.len() - qlen;
    let mut i = 0usize;
    while i <= limit {
        let tail = haystack[i + qlen - 1];
        if (tail == last || tail == last_upper)
            && haystack[i..i + qlen - 1].eq_ignore_ascii_case(prefix)
        {
            ranges.push(i..i + qlen);
            i += qlen;
        } else {
            i += shift[tail as usize];
        }
    }
    ranges
}

fn match_ranges_unicode(text: &str, query: &str) -> Vec<Range<usize>> {
    let query_lower: String = query.chars().flat_map(char::to_lowercase).collect();
    if query_lower.is_empty() || (text.is_ascii() && !query_lower.is_ascii()) {
        return Vec::new();
    }
    let mut folded = String::with_capacity(text.len());
    let mut original: Option<Vec<Range<usize>>> = None;
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() {
        let b = bytes[start];
        if b < 0x80 {
            folded.push(b.to_ascii_lowercase() as char);
            if let Some(map) = &mut original {
                map.push(start..start + 1);
            }
            start += 1;
        } else {
            let ch = text[start..].chars().next().unwrap();
            let end = start + ch.len_utf8();
            let before_len = folded.len();
            let mut emitted_chars = 0usize;
            for lower in ch.to_lowercase() {
                folded.push(lower);
                emitted_chars += 1;
            }
            let emitted_bytes = folded.len() - before_len;
            if let Some(map) = &mut original {
                map.extend(std::iter::repeat_n(start..end, emitted_bytes));
            } else if emitted_chars != 1 || emitted_bytes != ch.len_utf8() {
                let mut map = Vec::with_capacity(text.len());
                for (s, c) in text[..start].char_indices() {
                    let e = s + c.len_utf8();
                    map.extend(std::iter::repeat_n(s..e, c.len_utf8()));
                }
                map.extend(std::iter::repeat_n(start..end, emitted_bytes));
                original = Some(map);
            }
            start = end;
        }
    }

    let Some(original) = original else {
        return folded
            .match_indices(&query_lower)
            .map(|(s, _)| s..s + query_lower.len())
            .collect();
    };

    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (s, _) in folded.match_indices(&query_lower) {
        let range = original[s].start..original[s + query_lower.len() - 1].end;
        if let Some(previous) = ranges.last_mut()
            && range.start < previous.end
        {
            previous.end = previous.end.max(range.end);
        } else {
            ranges.push(range);
        }
    }
    ranges
}

/// Match without case sensitivity while retaining byte ranges in the original UTF-8 text.
pub fn match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if query.chars().all(is_caseless_char) {
        return text
            .match_indices(query)
            .map(|(start, _)| start..start + query.len())
            .collect();
    }
    if query.is_ascii() {
        let qbytes = query.as_bytes();
        let mut stack_buf = [0u8; 128];
        let mut heap_buf = Vec::new();
        let q_lower: &mut [u8] = if qbytes.len() <= stack_buf.len() {
            &mut stack_buf[..qbytes.len()]
        } else {
            heap_buf.resize(qbytes.len(), 0);
            &mut heap_buf
        };
        let mut has_i = false;
        let mut has_k = false;
        for (dst, &b) in q_lower.iter_mut().zip(qbytes) {
            let low = b.to_ascii_lowercase();
            *dst = low;
            has_i |= low == b'i';
            has_k |= low == b'k';
        }
        // Only U+0130 ('İ') -> "i\u{0307}" and U+212A ('K') -> "k" fold from non-ASCII into ASCII.
        let needs_unicode_fallback = (has_i || has_k)
            && !text.is_ascii()
            && ((has_i && text.contains('\u{0130}')) || (has_k && text.contains('\u{212A}')));
        if !needs_unicode_fallback {
            return match_ranges_ascii(text.as_bytes(), q_lower);
        }
    }
    match_ranges_unicode(text, query)
}

pub fn color(dark: bool) -> Hsla {
    gpui::rgb_to_hsla(rgba(if dark { 0xffcf6655 } else { 0xffcf6670 }))
}

/// Split existing style runs so search decoration preserves Markdown formatting.
#[cfg(any(feature = "markdown", test))]
pub fn apply_styles(
    text: &str,
    mut styles: Vec<(Range<usize>, HighlightStyle)>,
    query: &str,
    dark: bool,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if query.is_empty() || styles.is_empty() {
        styles.retain(|(r, _)| !r.is_empty());
        return styles;
    }
    let matches = match_ranges(text, query);
    if matches.is_empty() {
        styles.retain(|(r, _)| !r.is_empty());
        return styles;
    }
    let highlight_bg = color(dark);
    let mut result = Vec::with_capacity(styles.len() + matches.len() * 2);
    for (range, style) in styles {
        if range.is_empty() {
            continue;
        }
        let first = matches.partition_point(|hit| hit.end <= range.start);
        let mut cursor = range.start;
        for hit in &matches[first..] {
            if hit.start >= range.end {
                break;
            }
            if hit.start > cursor {
                result.push((cursor..hit.start, style));
            }
            let seg_start = hit.start.max(cursor);
            let seg_end = hit.end.min(range.end);
            if seg_start < seg_end {
                let mut highlighted = style;
                highlighted.background_color = Some(highlight_bg);
                result.push((seg_start..seg_end, highlighted));
                cursor = seg_end;
            }
        }
        if cursor < range.end {
            result.push((cursor..range.end, style));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
        if query.is_empty() {
            return Vec::new();
        }
        let query: String = query.chars().flat_map(char::to_lowercase).collect();
        let mut folded = String::new();
        let mut original = Vec::new();
        for (start, ch) in text.char_indices() {
            let end = start + ch.len_utf8();
            for lower in ch.to_lowercase() {
                folded.push(lower);
                original.extend(std::iter::repeat_n(start..end, lower.len_utf8()));
            }
        }
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (start, _) in folded.match_indices(&query) {
            let range = original[start].start..original[start + query.len() - 1].end;
            if let Some(previous) = ranges.last_mut()
                && range.start < previous.end
            {
                previous.end = previous.end.max(range.end);
            } else {
                ranges.push(range);
            }
        }
        ranges
    }

    fn legacy_apply_styles(
        text: &str,
        styles: Vec<(Range<usize>, HighlightStyle)>,
        query: &str,
        dark: bool,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let matches = legacy_match_ranges(text, query);
        let mut result = Vec::new();
        for (range, style) in styles {
            let mut boundaries = vec![range.start, range.end];
            for hit in &matches {
                if hit.start < range.end && hit.end > range.start {
                    boundaries.extend([hit.start.max(range.start), hit.end.min(range.end)]);
                }
            }
            boundaries.sort_unstable();
            boundaries.dedup();
            for pair in boundaries.windows(2) {
                let mut style = style;
                if matches
                    .iter()
                    .any(|hit| hit.start <= pair[0] && pair[0] < hit.end)
                {
                    style.background_color = Some(color(dark));
                }
                result.push((pair[0]..pair[1], style));
            }
        }
        result
    }

    #[test]
    fn matches_chinese_emoji_and_repeated_case_insensitive_terms() {
        let text = "📄 Rust 文档 rust，关键词关键词";
        let ranges = match_ranges(text, "RUST");
        assert_eq!(
            ranges
                .iter()
                .map(|range| &text[range.clone()])
                .collect::<Vec<_>>(),
            ["Rust", "rust"]
        );
        assert_eq!(match_ranges(text, "关键词").len(), 2);
        assert!(match_ranges(text, "").is_empty());
        assert!(match_ranges(text, "missing").is_empty());
    }

    #[test]
    fn lowercase_expansion_keeps_original_character_boundaries() {
        let text = "İ文档";
        assert_eq!(match_ranges(text, "i"), vec![0..2]);
        assert_eq!(match_ranges(text, "文档"), vec![2..8]);
    }

    #[test]
    fn highlight_crosses_style_boundaries_without_losing_formatting() {
        let bold = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        };
        let styles = apply_styles(
            "hello world",
            vec![(0..6, bold), (6..11, HighlightStyle::default())],
            "lo wo",
            false,
        );
        assert_eq!(
            styles
                .iter()
                .map(|(range, _)| range.clone())
                .collect::<Vec<_>>(),
            vec![0..3, 3..6, 6..8, 8..11]
        );
        assert_eq!(styles[1].1.font_weight, bold.font_weight);
        assert_eq!(styles[1].1.background_color, Some(color(false)));
        assert_eq!(styles[2].1.background_color, Some(color(false)));
        assert!(styles[0].1.background_color.is_none());
    }

    #[test]
    fn unicode_fast_path_invariants_hold_for_all_scalar_values() {
        for ch in '\0'..=char::MAX {
            let mut lowered = ch.to_lowercase();
            let first = lowered.next().unwrap();
            let second = lowered.next();
            if is_caseless_char(ch) {
                assert_eq!(first, ch, "caseless char {ch:?} ({:X}) changed", ch as u32);
                assert!(second.is_none(), "caseless char {ch:?} ({:X}) expanded", ch as u32);
            }
            for lc in ch.to_lowercase() {
                if is_caseless_char(lc) {
                    assert_eq!(
                        lc, ch,
                        "char {ch:?} ({:X}) folded to caseless {lc:?} ({:X})",
                        ch as u32, lc as u32
                    );
                }
            }
            if !ch.is_ascii() && ch.to_lowercase().any(|lc| lc.is_ascii()) {
                assert!(
                    ch == '\u{0130}' || ch == '\u{212A}',
                    "unexpected non-ASCII char {ch:?} (U+{:04X}) folding to ASCII",
                    ch as u32
                );
            }
        }
    }

    #[test]
    fn optimized_matches_and_styles_match_legacy_across_edge_cases() {
        let long_ascii_query = "aBcDeFgH".repeat(20); // 160 bytes (> 128 stack buffer)
        let samples: Vec<(&str, &str)> = vec![
            ("", ""),
            ("abc", ""),
            ("", "abc"),
            ("abc", "abcdef"),
            ("aaaaa", "aaa"),
            ("aaaa", "aa"),
            ("aAaA", "a"),
            ("a1b2c3", "1"),
            ("fn render_viewport() { render_viewport(); }", "RENDER_VIEWPORT"),
            ("fn render_viewport() {}", "nonexistent"),
            ("İ文档 i 文档", "i"),
            ("İ文档 i\u{0307} 文档", "i\u{0307}"),
            ("İ", "i"),
            ("Kelvin K and k and K", "k"),
            ("Kelvin K and k and K", "K"),
            ("Straße und ẞ and ss", "ß"),
            ("Straße und ẞ and ss", "ẞ"),
            ("Café café CAFÉ over ÜBER über", "café"),
            ("Café café CAFÉ over ÜBER über", "über"),
            ("📄 Rust 文档 rust，关键词关键词 🚀 123", "关键词"),
            ("📄 Rust 文档 rust，关键词关键词 🚀 123", "🚀"),
            ("📄 Rust 文档 rust，关键词关键词 🚀 123", "RUST"),
            ("prefix İ middle café suffix", "café"),
            ("prefix K middle over ÜBER", "über"),
            (&long_ascii_query, "abcdefgh"),
            ("xxxx", &long_ascii_query),
        ];

        for (text, query) in samples {
            assert_eq!(
                match_ranges(text, query),
                legacy_match_ranges(text, query),
                "match_ranges mismatch for text={text:?}, query={query:?}"
            );
        }

        let long_mixed = format!("pre {} mid {} post", long_ascii_query, long_ascii_query);
        assert_eq!(
            match_ranges(&long_mixed, &long_ascii_query),
            legacy_match_ranges(&long_mixed, &long_ascii_query)
        );

        let bold = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        };
        let style_text = "Hello İ World café 关键词 rust";
        let styles = vec![
            (0..0, bold),
            (0..8, bold),
            (8..8, HighlightStyle::default()),
            (8..style_text.len(), HighlightStyle::default()),
        ];
        for q in ["", "missing", "i", "café", "关键词", "o İ w"] {
            assert_eq!(
                apply_styles(style_text, styles.clone(), q, false),
                legacy_apply_styles(style_text, styles.clone(), q, false),
                "apply_styles mismatch for query={q:?}"
            );
        }
    }

    #[test]
    #[ignore = "manual performance benchmark"]
    fn search_highlight_performance() {
        use std::time::Instant;

        fn median_ms(samples: &mut [f64]) -> f64 {
            samples.sort_by(f64::total_cmp);
            samples[samples.len() / 2]
        }

        let rust_line = "pub fn render_viewport(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { let width = self.wrap_width; width }\n";
        let rust_500k = rust_line.repeat(500 * 1024 / rust_line.len());

        let md_line = "## 小节标题\n\n这是一段用于检查滚动与搜索性能的中文正文，包含 **Rust 关键词** 与 Café 示例。\n\n";
        let md_500k = md_line.repeat(500 * 1024 / md_line.len());

        let cases: &[(&str, &str, &str)] = &[
            ("rust_500k_hit", &rust_500k, "render_viewport"),
            ("rust_500k_miss", &rust_500k, "nonexistent_symbol"),
            ("md_500k_cjk", &md_500k, "关键词"),
            ("md_500k_ascii", &md_500k, "Rust"),
            ("md_500k_ascii_with_i", &md_500k, "if "),
            ("md_500k_unicode", &md_500k, "Café"),
        ];

        for (label, text, query) in cases {
            let mut old_t = Vec::new();
            let mut new_t = Vec::new();
            for _ in 0..7 {
                let t0 = Instant::now();
                let old_r = legacy_match_ranges(text, query);
                old_t.push(t0.elapsed().as_secs_f64() * 1000.0);

                let t1 = Instant::now();
                let new_r = match_ranges(text, query);
                new_t.push(t1.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(new_r, old_r, "mismatch in {label}");
            }
            let om = median_ms(&mut old_t);
            let nm = median_ms(&mut new_t);
            eprintln!(
                "[{label}] bytes={} | {:.3}ms -> {:.3}ms ({:.1}x)",
                text.len(),
                om,
                nm,
                om / nm.max(1e-6)
            );
        }

        // apply_styles benchmark: 2,000 style runs, 500 matches.
        let chunk = "alpha beta gamma delta ";
        let styled_text = chunk.repeat(500);
        let run_len = styled_text.len() / 2000;
        let mut styles = Vec::new();
        let mut pos = 0usize;
        while pos < styled_text.len() {
            let end = (pos + run_len).min(styled_text.len());
            styles.push((pos..end, HighlightStyle::default()));
            pos = end;
        }
        for (label, q) in [
            ("apply_styles_2000x500_hit", "gamma"),
            ("apply_styles_2000x500_empty", ""),
            ("apply_styles_2000x500_miss", "zzz_missing"),
        ] {
            let mut old_t = Vec::new();
            let mut new_t = Vec::new();
            for _ in 0..7 {
                let t0 = Instant::now();
                let old_r = legacy_apply_styles(&styled_text, styles.clone(), q, true);
                old_t.push(t0.elapsed().as_secs_f64() * 1000.0);

                let t1 = Instant::now();
                let new_r = apply_styles(&styled_text, styles.clone(), q, true);
                new_t.push(t1.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(new_r, old_r, "mismatch in {label}");
            }
            let om = median_ms(&mut old_t);
            let nm = median_ms(&mut new_t);
            eprintln!(
                "[{label}] runs={} | {:.3}ms -> {:.3}ms ({:.1}x)",
                styles.len(),
                om,
                nm,
                om / nm.max(1e-6)
            );
        }
    }
}