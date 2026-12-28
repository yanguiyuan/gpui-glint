use serde_json::Value;
use serde_json_path::JsonPath;
use std::ops::Range;

#[derive(Clone, Debug)]
pub(super) struct JsonNode {
    pub path: String,
    pub name: String,
    pub range: Range<usize>,
}

/// Index the actual source bytes, keeping escapes, whitespace and array indices intact.
pub(super) fn index(text: &str) -> Vec<JsonNode> {
    struct Parser<'a> {
        text: &'a str,
        offset: usize,
        nodes: Vec<JsonNode>,
    }
    impl Parser<'_> {
        fn whitespace(&mut self) {
            while self
                .text
                .as_bytes()
                .get(self.offset)
                .is_some_and(u8::is_ascii_whitespace)
            {
                self.offset += 1;
            }
        }
        fn string(&mut self) -> Option<String> {
            let start = self.offset;
            self.offset += 1;
            while let Some(&byte) = self.text.as_bytes().get(self.offset) {
                self.offset += 1;
                if byte == b'\\' {
                    self.offset += 1;
                } else if byte == b'"' {
                    return serde_json::from_str(&self.text[start..self.offset]).ok();
                }
            }
            None
        }
        fn value(
            &mut self,
            path: String,
            name: String,
            key_start: Option<usize>,
            depth: usize,
        ) -> Option<()> {
            if depth > 128 || self.nodes.len() >= 50_000 {
                return None;
            }
            self.whitespace();
            let start = key_start.unwrap_or(self.offset);
            match *self.text.as_bytes().get(self.offset)? {
                b'{' => {
                    self.offset += 1;
                    self.whitespace();
                    while *self.text.as_bytes().get(self.offset)? != b'}' {
                        let key_start = self.offset;
                        let key = self.string()?;
                        self.whitespace();
                        if *self.text.as_bytes().get(self.offset)? != b':' {
                            return None;
                        }
                        self.offset += 1;
                        let simple = key
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                        let child = if simple {
                            format!("{path}.{key}")
                        } else {
                            format!("{path}[{}]", serde_json::to_string(&key).ok()?)
                        };
                        self.value(child, key, Some(key_start), depth + 1)?;
                        self.whitespace();
                        if self.text.as_bytes().get(self.offset) == Some(&b',') {
                            self.offset += 1;
                            self.whitespace();
                        } else {
                            break;
                        }
                    }
                    if self.text.as_bytes().get(self.offset) != Some(&b'}') {
                        return None;
                    }
                    self.offset += 1;
                }
                b'[' => {
                    self.offset += 1;
                    self.whitespace();
                    let mut i = 0;
                    while *self.text.as_bytes().get(self.offset)? != b']' {
                        self.value(format!("{path}[{i}]"), name.clone(), None, depth + 1)?;
                        i += 1;
                        self.whitespace();
                        if self.text.as_bytes().get(self.offset) == Some(&b',') {
                            self.offset += 1;
                            self.whitespace();
                        } else {
                            break;
                        }
                    }
                    if self.text.as_bytes().get(self.offset) != Some(&b']') {
                        return None;
                    }
                    self.offset += 1;
                }
                b'"' => {
                    self.string()?;
                }
                _ => {
                    let value_start = self.offset;
                    while self
                        .text
                        .as_bytes()
                        .get(self.offset)
                        .is_some_and(|b| !b.is_ascii_whitespace() && !b",]}".contains(b))
                    {
                        self.offset += 1;
                    }
                    serde_json::from_str::<Value>(&self.text[value_start..self.offset]).ok()?;
                }
            }
            self.nodes.push(JsonNode {
                path,
                name,
                range: start..self.offset,
            });
            Some(())
        }
    }
    let mut parser = Parser {
        text,
        offset: 0,
        nodes: vec![],
    };
    if parser
        .value("$".into(), "response".into(), None, 0)
        .is_none()
    {
        return vec![];
    }
    parser.whitespace();
    if parser.offset != text.len() {
        return vec![];
    }
    parser.nodes
}

pub(super) fn suggested_name(key: &str) -> String {
    let mut name: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.chars().all(|c| c == '_') {
        name = "value".into();
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name = format!("var_{name}");
    }
    name
}

pub(super) fn is_sensitive_name(name: &str, path: &str) -> bool {
    let combined = format!("{name} {path}").to_lowercase();
    ["token", "secret", "password", "authorization", "cookie"]
        .iter()
        .any(|word| combined.contains(word))
}

pub(super) fn preview(json: Option<&Value>, path: &str, sensitive: bool) -> String {
    if path.trim().is_empty() {
        return "填写 JSONPath 或从响应选取".into();
    }
    let Some(json) = json else {
        return "发送请求获得 JSON 响应后可预览".into();
    };
    let Ok(path) = JsonPath::parse(path) else {
        return "JSONPath 格式无效".into();
    };
    let nodes = path.query(json).all();
    let Some(first) = nodes.first() else {
        return "0 个匹配".into();
    };
    let summary = if sensitive {
        "••••••".into()
    } else {
        match first {
            Value::Object(object) => format!("对象 · {} 个字段", object.len()),
            Value::Array(array) => format!("数组 · {} 项", array.len()),
            _ => {
                let raw = first.to_string();
                let short: String = raw.chars().take(64).collect();
                if short.len() < raw.len() {
                    format!("{short}…")
                } else {
                    short
                }
            }
        }
    };
    format!("{} 个匹配 · {summary}", nodes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths_preserve_unicode_arrays_and_escaped_property_names() {
        let value = json!({"user.name": {"a'b\\c\"": [ {"id": 17}, "中文" ]}, "normal_key": true});
        for text in [
            serde_json::to_string(&value).unwrap(),
            serde_json::to_string_pretty(&value).unwrap(),
        ] {
            let nodes = index(&text);
            assert_eq!(nodes.len(), 7);
            for node in &nodes {
                assert!(
                    text.is_char_boundary(node.range.start)
                        && text.is_char_boundary(node.range.end)
                );
                let result = JsonPath::parse(&node.path)
                    .unwrap()
                    .query(&value)
                    .exactly_one()
                    .unwrap();
                if node.name == "id" {
                    assert_eq!(result, &json!(17));
                    assert!(node.path.ends_with("[0].id"));
                }
                if node.name == "normal_key" {
                    assert_eq!(node.path, "$.normal_key");
                }
            }
        }
        assert_eq!(suggested_name("user.name"), "user_name");
        assert_eq!(suggested_name("123-id"), "var_123_id");
    }

    #[test]
    fn previews_report_counts_errors_and_mask_sensitive_values() {
        let value = json!({"access_token":"private-credential", "items":[{"id":1},{"id":2}]});
        assert_eq!(
            preview(Some(&value), "$.access_token", true),
            "1 个匹配 · ••••••"
        );
        assert!(preview(Some(&value), "$.items[*].id", false).starts_with("2 个匹配"));
        assert_eq!(preview(Some(&value), "$.missing", false), "0 个匹配");
        assert_eq!(preview(Some(&value), "$[", false), "JSONPath 格式无效");
        assert!(preview(None, "$.token", false).contains("JSON 响应"));
        assert!(is_sensitive_name("access_token", "$.data"));
        assert!(!is_sensitive_name("user_id", "$.data.id"));
    }
}
