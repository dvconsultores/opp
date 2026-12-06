//! Hand-written Server-Sent Events parser (003 D5).
//!
//! Line endings `\n`, `\r\n` and `\r`; multi-line `data:` lines are joined with `\n`;
//! a blank line ends the event; comments and other fields pass through.

/// One complete SSE event.
#[derive(Debug, Clone)]
pub struct SseEvent {
    /// The event's original bytes, blank-line terminator included.
    pub raw: Vec<u8>,
    /// The event's data, when it has any.
    pub data: Option<String>,
}

/// The parser buffer.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: Vec<u8>,
}

impl SseParser {
    /// Bytes buffered for an incomplete event.
    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }

    /// Appends upstream bytes and returns every event they complete.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buffer.extend_from_slice(chunk);
        self.drain()
    }

    fn drain(&mut self) -> Vec<SseEvent> {
        let mut events = Vec::new();
        while let Some(end) = event_end(&self.buffer) {
            let raw: Vec<u8> = self.buffer.drain(..end).collect();
            events.push(SseEvent {
                data: data_of(&raw),
                raw,
            });
        }
        events
    }
}

/// The byte index just past the blank line that ends the first event, if any.
fn event_end(buffer: &[u8]) -> Option<usize> {
    let mut line_start = 0usize;
    loop {
        let mut at = line_start;
        let mut ending = 0usize;
        while at < buffer.len() {
            match buffer[at] {
                b'\n' => {
                    ending = 1;
                    break;
                }
                b'\r' => {
                    ending = if buffer.get(at + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    break;
                }
                _ => at += 1,
            }
        }
        if ending == 0 {
            return None;
        }
        let next = at + ending;
        if at == line_start {
            return Some(next);
        }
        line_start = next;
    }
}

fn data_of(raw: &[u8]) -> Option<String> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for line in lines(raw) {
        let Some(rest) = line.strip_prefix(b"data:") else {
            continue;
        };
        let rest = rest.strip_prefix(b" ").unwrap_or(rest);
        parts.push(rest);
    }
    if parts.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&String::from_utf8_lossy(part));
    }
    Some(out)
}

fn lines(raw: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut at = 0usize;
    while at < raw.len() {
        match raw[at] {
            b'\n' => {
                out.push(&raw[start..at]);
                at += 1;
                start = at;
            }
            b'\r' => {
                out.push(&raw[start..at]);
                at += if raw.get(at + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = at;
            }
            _ => at += 1,
        }
    }
    if start < raw.len() {
        out.push(&raw[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lf_events_and_multiline_data() {
        let mut parser = SseParser::default();
        let events = parser.push(b"data: one\ndata: two\n\ndata: three\n\n");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data.as_deref(), Some("one\ntwo"));
        assert_eq!(events[0].raw, b"data: one\ndata: two\n\n");
        assert_eq!(events[1].data.as_deref(), Some("three"));
    }

    #[test]
    fn parses_crlf_and_cr() {
        let mut parser = SseParser::default();
        let events = parser.push(b"data: a\r\n\r\ndata: b\r\r");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data.as_deref(), Some("a"));
        assert_eq!(events[1].data.as_deref(), Some("b"));
    }

    #[test]
    fn keeps_comments_and_other_fields_verbatim() {
        let mut parser = SseParser::default();
        let events = parser.push(b": keepalive\nevent: ping\nid: 7\ndata: x\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data.as_deref(), Some("x"));
        assert_eq!(
            events[0].raw,
            b": keepalive\nevent: ping\nid: 7\ndata: x\n\n"
        );
    }

    #[test]
    fn waits_for_the_blank_line() {
        let mut parser = SseParser::default();
        assert!(parser.push(b"data: not yet\n").is_empty());
        assert_eq!(parser.push(b"\n").len(), 1);
    }
}
