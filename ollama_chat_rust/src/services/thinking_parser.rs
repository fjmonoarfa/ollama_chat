const TAG_PAIRS: &[(&str, &str)] = &[
    ("<think>", "</think>"),
    ("<thought>", "</thought>"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThinkChannel {
    Thinking,
    Content,
}

#[derive(Debug, Default)]
pub struct ThinkingStreamParser {
    structured_mode: bool,
    in_think: bool,
    active_close_tag: &'static str,
    buffer: String,
    strip_leading_ws: bool,
}

impl ThinkingStreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, content_delta: &str, thinking_delta: &str) -> Vec<(ThinkChannel, String)> {
        let mut events = Vec::new();
        if !thinking_delta.is_empty() {
            if !self.structured_mode && !self.buffer.is_empty() {
                events.extend(self.flush());
            }
            self.structured_mode = true;
            events.push((ThinkChannel::Thinking, thinking_delta.to_string()));
        }

        if content_delta.is_empty() {
            return events;
        }
        if self.structured_mode {
            events.push((ThinkChannel::Content, content_delta.to_string()));
            return events;
        }

        self.buffer.push_str(content_delta);
        self.drain_buffer(&mut events);
        events
    }

    pub fn flush(&mut self) -> Vec<(ThinkChannel, String)> {
        if self.buffer.is_empty() {
            return Vec::new();
        }
        let mut remaining = std::mem::take(&mut self.buffer);
        if self.in_think {
            return vec![(ThinkChannel::Thinking, remaining)];
        }
        if self.strip_leading_ws {
            remaining = remaining.trim_start_matches(['\r', '\n', ' ']).to_string();
            self.strip_leading_ws = false;
        }
        if remaining.is_empty() {
            Vec::new()
        } else {
            vec![(ThinkChannel::Content, remaining)]
        }
    }

    fn drain_buffer(&mut self, events: &mut Vec<(ThinkChannel, String)>) {
        let open_tags: Vec<&str> = TAG_PAIRS.iter().map(|(o, _)| *o).collect();
        while !self.buffer.is_empty() {
            if !self.in_think {
                if let Some((idx, open_tag, close_tag)) = find_earliest_open_tag(&self.buffer) {
                    let before = self.buffer[..idx].to_string();
                    self.emit_content(events, &before);
                    self.buffer.drain(..idx + open_tag.len());
                    self.in_think = true;
                    self.active_close_tag = close_tag;
                    continue;
                }
                let hold = longest_tag_prefix_suffix(&self.buffer, &open_tags);
                let emit_len = self.buffer.len().saturating_sub(hold);
                if emit_len > 0 {
                    let prefix = self.buffer[..emit_len].to_string();
                    self.emit_content(events, &prefix);
                    self.buffer.drain(..emit_len);
                }
                break;
            }

            if let Some(close_idx) = self.buffer.find(self.active_close_tag) {
                if close_idx > 0 {
                    events.push((ThinkChannel::Thinking, self.buffer[..close_idx].to_string()));
                }
                self.buffer.drain(..close_idx + self.active_close_tag.len());
                self.in_think = false;
                self.active_close_tag = "";
                self.strip_leading_ws = true;
                continue;
            }

            let hold = longest_tag_prefix_suffix(&self.buffer, &[self.active_close_tag]);
            let emit_len = self.buffer.len().saturating_sub(hold);
            if emit_len > 0 {
                events.push((ThinkChannel::Thinking, self.buffer[..emit_len].to_string()));
                self.buffer.drain(..emit_len);
            }
            break;
        }
    }

    fn emit_content(&mut self, events: &mut Vec<(ThinkChannel, String)>, text: &str) {
        if text.is_empty() {
            return;
        }
        let slice = if self.strip_leading_ws {
            let trimmed = text.trim_start_matches(['\r', '\n', ' ']);
            if trimmed.is_empty() {
                return;
            }
            self.strip_leading_ws = false;
            trimmed
        } else {
            text
        };
        events.push((ThinkChannel::Content, slice.to_string()));
    }
}

fn find_earliest_open_tag(text: &str) -> Option<(usize, &'static str, &'static str)> {
    let mut best: Option<(usize, &'static str, &'static str)> = None;
    for &(open, close) in TAG_PAIRS {
        if let Some(idx) = text.find(open) {
            if best.is_none_or(|(best_idx, _, _)| idx < best_idx) {
                best = Some((idx, open, close));
            }
        }
    }
    best
}

fn longest_tag_prefix_suffix(text: &str, candidates: &[&str]) -> usize {
    let max_tag_len = candidates.iter().map(|t| t.len()).max().unwrap_or(0);
    let max_check = text.len().min(max_tag_len.saturating_sub(1));
    for len in (1..=max_check).rev() {
        // ASCII tags: text.ends_with(&tag[..len]) never needs byte indexing on `text`
        if candidates.iter().any(|tag| tag.len() > len && text.ends_with(&tag[..len])) {
            return len;
        }
    }
    0
}
