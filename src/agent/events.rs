/// Incremental Server-Sent-Events frame splitter.
///
/// `kilo serve` streams frames separated by a blank line, each carrying one or
/// more `data:` lines. Network chunks may split anywhere, so state is kept.
#[derive(Default)]
pub struct SseParser {
    buffer: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a chunk; returns every complete frame's joined data payload.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.buffer.push_str(chunk);
        if self.buffer.contains("\r\n") {
            self.buffer = self.buffer.replace("\r\n", "\n");
        }
        let mut out = Vec::new();
        while let Some(idx) = self.buffer.find("\n\n") {
            let frame: String = self.buffer.drain(..idx + 2).collect();
            if let Some(data) = parse_frame(&frame) {
                out.push(data);
            }
        }
        out
    }
}

pub fn parse_frame(frame: &str) -> Option<String> {
    let data: Vec<&str> = frame
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|d| d.strip_prefix(' ').unwrap_or(d))
        .collect();
    if data.is_empty() {
        None
    } else {
        Some(data.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_frames() {
        let mut p = SseParser::new();
        let out = p.push("data: {\"a\":1}\n\ndata: {\"b\":2}\n\n");
        assert_eq!(out, vec!["{\"a\":1}", "{\"b\":2}"]);
    }

    #[test]
    fn reassembles_split_chunks() {
        let mut p = SseParser::new();
        assert!(p.push("data: {\"hel").is_empty());
        assert!(p.push("lo\":true}\n").is_empty());
        assert_eq!(p.push("\n"), vec!["{\"hello\":true}"]);
    }

    #[test]
    fn joins_multiline_data_and_ignores_comments() {
        let mut p = SseParser::new();
        let out = p.push(": keep-alive\nevent: message\ndata: line1\ndata: line2\n\n");
        assert_eq!(out, vec!["line1\nline2"]);
    }

    #[test]
    fn crlf_frames_are_tolerated() {
        let mut p = SseParser::new();
        let out = p.push("data: x\r\n\r\n");
        assert_eq!(out, vec!["x"]);
    }
}
