//! Bounded, incrementally decoded UTF-8 Server-Sent Events (SSE) buffer.

const DISPLAY_LIMIT: usize = 1024 * 1024;

pub struct SseBuffer {
    decoder: encoding_rs::Decoder,
    text: String,
    truncated: bool,
    pub bytes: usize,
}

impl Default for SseBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl SseBuffer {
    pub fn new() -> Self {
        Self {
            decoder: encoding_rs::UTF_8.new_decoder(),
            text: String::new(),
            truncated: false,
            bytes: 0,
        }
    }

    pub fn push(&mut self, bytes: &[u8], last: bool) {
        self.bytes = self.bytes.saturating_add(bytes.len());
        let mut decoded = String::with_capacity(bytes.len().saturating_mul(3) + 8);
        let (_, read, _) = self.decoder.decode_to_string(bytes, &mut decoded, last);
        debug_assert_eq!(read, bytes.len());
        self.text.push_str(&decoded);
        if self.text.len() > DISPLAY_LIMIT {
            let mut start = self.text.len() - DISPLAY_LIMIT;
            while !self.text.is_char_boundary(start) {
                start += 1;
            }
            self.text.drain(..start);
            self.truncated = true;
        }
    }

    pub fn text(&self) -> String {
        if self.truncated {
            format!(": 早期内容已省略，仅显示最近 1 MiB\n\n{}", self.text)
        } else {
            self.text.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_utf8_bom_and_event_fields_stay_intact() {
        let text = "\u{feff}: heartbeat\r\nid: 7\r\nevent: message\r\ndata: 你好🌏\r\ndata: second line\r\n\r\n";
        let mut buffer = SseBuffer::new();
        for byte in text.as_bytes() {
            buffer.push(&[*byte], false);
        }
        buffer.push(&[], true);
        assert_eq!(buffer.text(), text.trim_start_matches('\u{feff}'));
        assert_eq!(buffer.bytes, text.len());
    }

    #[test]
    fn tail_stays_bounded_at_character_boundaries() {
        let mut buffer = SseBuffer::new();
        let text = "你好".repeat(DISPLAY_LIMIT / 3);
        buffer.push(text.as_bytes(), false);
        assert!(buffer.text.len() <= DISPLAY_LIMIT);
        assert!(buffer.text().contains("早期内容已省略"));
        assert!(!buffer.text().contains('\u{fffd}'));
        assert_eq!(buffer.bytes, text.len());
    }
}
