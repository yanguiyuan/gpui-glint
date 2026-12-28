use crate::model::{ColumnInfo, QueryResult};

pub fn display_text_width(text: &str, char_px: f32) -> f32 {
    let first_line = text.lines().next().unwrap_or("");
    let mut width = 0.0f32;
    for ch in first_line.chars().take(64) {
        width += if ch.is_ascii() {
            char_px
        } else {
            char_px * 1.65
        };
    }
    width
}

pub fn compute_column_layout(result: &QueryResult) -> Vec<(f32, bool)> {
    let widths: Vec<f32> = result
        .columns
        .iter()
        .enumerate()
        .map(|(col_idx, name)| {
            let header_w = display_text_width(name, 8.2) + 46.;
            let content_w = result
                .rows
                .iter()
                .take(50)
                .filter_map(|row| row.get(col_idx))
                .map(|cell| display_text_width(cell, 7.6) + 22.)
                .fold(0.0f32, f32::max);
            header_w.max(content_w).clamp(110., 460.)
        })
        .collect();

    let total_w: f32 = widths.iter().sum();
    let mut flexible = vec![false; widths.len()];
    if total_w < 880. && !widths.is_empty() {
        let mut any_flex = false;
        for (idx, w) in widths.iter().enumerate() {
            if *w >= 180. {
                flexible[idx] = true;
                any_flex = true;
            }
        }
        if !any_flex
            && let Some((max_idx, _)) =
                widths.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
        {
            flexible[max_idx] = true;
        }
    }

    widths.into_iter().zip(flexible).collect()
}

pub fn format_csv_cell(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

pub fn format_result_csv(result: &QueryResult) -> String {
    let mut out = String::new();
    out.push_str(
        &result
            .columns
            .iter()
            .map(|c| format_csv_cell(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    for row in &result.rows {
        out.push('\n');
        out.push_str(
            &row.iter()
                .map(|c| format_csv_cell(c))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    out
}

pub fn row_to_json(columns: &[String], row: &[String]) -> String {
    let mut map = serde_json::Map::new();
    for (col, val) in columns.iter().zip(row.iter()) {
        map.insert(col.clone(), serde_json::Value::String(val.clone()));
    }
    serde_json::to_string_pretty(&map).unwrap_or_default()
}

pub fn column_to_json(column: &ColumnInfo) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "name": column.name,
        "data_type": column.data_type,
        "nullable": column.nullable,
        "primary_key": column.primary_key,
        "default_value": column.default_value,
    }))
    .unwrap_or_default()
}

/// Returns `(language, formatted_text)` where `language` is `"json"` if `value`
/// is a valid JSON object or array, otherwise `"text"`.
pub fn format_cell_detail(value: &str) -> (&'static str, String) {
    let trimmed = value.trim();
    if ((trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']')))
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        return (
            "json",
            serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| value.to_owned()),
        );
    }
    ("text", value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_column_layout_expands_content_heavy_columns() {
        let result = QueryResult {
            columns: vec!["resource_id".into(), "text".into()],
            rows: vec![vec![
                "4188".into(),
                "<p>九月份初的北辰区已经能感受到明显的秋意，这是一段较长的富文本内容</p>".into(),
            ]],
            total_rows: Some(1),
            affected_rows: None,
            elapsed_ms: 1,
            message: None,
        };
        let layout = compute_column_layout(&result);
        assert_eq!(layout.len(), 2);
        assert!(layout[0].0 < 160.);
        assert!(!layout[0].1);
        assert!(layout[1].0 >= 300.);
        assert!(layout[1].1);
    }

    #[test]
    fn format_result_csv_escapes_quotes_commas_and_newlines() {
        let result = QueryResult {
            columns: vec!["id".into(), "note".into()],
            rows: vec![
                vec!["1".into(), "plain".into()],
                vec!["2".into(), "a, \"quoted\"\nline".into()],
            ],
            total_rows: Some(2),
            affected_rows: None,
            elapsed_ms: 1,
            message: None,
        };
        assert_eq!(
            format_result_csv(&result),
            "id,note\n1,plain\n2,\"a, \"\"quoted\"\"\nline\""
        );
    }

    #[test]
    fn row_and_cell_json_formatting() {
        let json = row_to_json(
            &["id".into(), "name".into()],
            &["1".into(), "alice".into()],
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["id"], "1");
        assert_eq!(parsed["name"], "alice");

        let (lang, pretty) = format_cell_detail("{\"a\":1}");
        assert_eq!(lang, "json");
        assert!(pretty.contains("\n"));

        let (lang, raw) = format_cell_detail("plain text");
        assert_eq!(lang, "text");
        assert_eq!(raw, "plain text");
    }
}
