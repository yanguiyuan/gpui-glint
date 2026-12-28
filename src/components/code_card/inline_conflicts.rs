use super::*;

impl CodeCard {
    pub(super) fn parse_inline_conflicts(
        content: &str,
        ranges: &[Range<usize>],
    ) -> Vec<(usize, usize, usize, String, String)> {
        let mut hunks = Vec::new();
        let mut start: Option<(usize, String)> = None;
        let mut mid: Option<usize> = None;
        for (line_idx, range) in ranges.iter().enumerate() {
            let line = content[range.clone()].trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("<<<<<<<") {
                start = Some((line_idx, rest.trim().to_owned()));
                mid = None;
            } else if start.is_some() && mid.is_none() && line.starts_with("=======") {
                mid = Some(line_idx);
            } else if let (Some((s, ours)), Some(m)) = (&start, mid)
                && let Some(rest) = line.strip_prefix(">>>>>>>")
            {
                hunks.push((*s, m, line_idx, ours.clone(), rest.trim().to_owned()));
                start = None;
                mid = None;
            }
        }
        hunks
    }

    pub(super) fn resolve_inline_conflict(&mut self, hunk_index: usize, side: usize, cx: &mut Context<Self>) {
        let mut ranges = Vec::new();
        let mut start = 0usize;
        for (idx, byte) in self.content.bytes().enumerate() {
            if byte == b'\n' {
                ranges.push(start..idx);
                start = idx + 1;
            }
        }
        if start <= self.content.len() {
            ranges.push(start..self.content.len());
        }
        let hunks = Self::parse_inline_conflicts(&self.content, &ranges);
        let Some((s, m, e, _, _)) = hunks
            .get(hunk_index)
            .map(|(s, m, e, _, _)| (*s, *m, *e, (), ()))
        else {
            return;
        };
        let replace_start = ranges[s].start;
        let replace_end = if e + 1 < ranges.len() {
            ranges[e + 1].start
        } else {
            self.content.len()
        };
        let ours_start = if s + 1 < ranges.len() {
            ranges[s + 1].start
        } else {
            ranges[m].start
        };
        let ours = &self.content[ours_start..ranges[m].start];
        let theirs_start = if m + 1 < ranges.len() {
            ranges[m + 1].start
        } else {
            ranges[e].start
        };
        let theirs = &self.content[theirs_start..ranges[e].start];
        let replacement = match side {
            0 => ours.to_owned(),
            1 => theirs.to_owned(),
            _ => format!("{ours}{theirs}"),
        };
        if !self.read_only {
            self.remember();
        }
        let mut next = String::with_capacity(self.content.len());
        next.push_str(&self.content[..replace_start]);
        next.push_str(&replacement);
        next.push_str(&self.content[replace_end..]);
        self.content = next.into();
        let cursor = (replace_start + replacement.len()).min(self.content.len());
        self.selected_range = cursor..cursor;
        self.marked_range = None;
        self.changed(cx);
    }

}
