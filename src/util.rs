use std::path::Path;

/// Shell-friendly path relative to a root when possible.
pub fn display_path(path: &Path, root: Option<&Path>) -> String {
    if let Some(root) = root {
        if let Ok(rel) = path.strip_prefix(root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    path.to_string_lossy().to_string()
}

/// Keep both ends of a long string readable.
pub fn middle_ellipsis(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max || max < 8 {
        return text.to_string();
    }
    let tail = (max - 1) / 2;
    let head = max - 1 - tail;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(chars[chars.len() - tail..].iter());
    out
}

pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn is_likely_binary(sample: &[u8]) -> bool {
    sample.contains(&0)
}

/// Case-insensitive fuzzy subsequence score. Higher is better; None = no match.
/// Rewards contiguous runs, word starts and early first match.
pub fn fuzzy_score(needle: &str, haystack: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let needle: Vec<char> = needle.to_lowercase().chars().collect();
    let hay: Vec<char> = haystack.to_lowercase().chars().collect();
    let mut score = 0i32;
    let mut hi = 0usize;
    let mut last: Option<usize> = None;
    for (ni, nc) in needle.iter().enumerate() {
        let mut found = None;
        while hi < hay.len() {
            if &hay[hi] == nc {
                found = Some(hi);
                break;
            }
            hi += 1;
        }
        let idx = found?;
        if let Some(prev) = last {
            if idx == prev + 1 {
                score += 8;
            }
        }
        let at_word_start = idx == 0
            || matches!(
                hay.get(idx.wrapping_sub(1)),
                Some('/') | Some('\\') | Some('_') | Some('-') | Some('.') | Some(' ')
            );
        if at_word_start {
            score += 6;
        }
        if ni == 0 && idx < 3 {
            score += 4;
        }
        score -= idx as i32 / 8;
        last = Some(idx);
        hi = idx + 1;
    }
    Some(score)
}

pub fn fuzzy_indices(needle: &str, haystack: &str) -> Vec<usize> {
    let needle: Vec<char> = needle.to_lowercase().chars().collect();
    let hay: Vec<char> = haystack.to_lowercase().chars().collect();
    let mut out = Vec::new();
    let mut hi = 0usize;
    for nc in needle {
        while hi < hay.len() {
            if hay[hi] == nc {
                out.push(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
    }
    out
}

/// Word boundaries used by Ctrl+Left / Ctrl+Right.
pub fn prev_word_boundary(line: &[char], col: usize) -> usize {
    let mut i = col;
    while i > 0 && !is_word_char(line[i - 1]) {
        i -= 1;
    }
    if i > 0 {
        if is_word_char(line[i - 1]) {
            while i > 0 && is_word_char(line[i - 1]) {
                i -= 1;
            }
        } else {
            while i > 0 && !is_word_char(line[i - 1]) && !line[i - 1].is_whitespace() {
                i -= 1;
            }
        }
    }
    i
}

pub fn next_word_boundary(line: &[char], col: usize) -> usize {
    let mut i = col;
    if i < line.len() && is_word_char(line[i]) {
        while i < line.len() && is_word_char(line[i]) {
            i += 1;
        }
    } else if i < line.len() && !line[i].is_whitespace() {
        while i < line.len() && !is_word_char(line[i]) && !line[i].is_whitespace() {
            i += 1;
        }
    }
    while i < line.len() && line[i].is_whitespace() {
        i += 1;
    }
    i
}

pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Byte offset of a char index inside a string (clamped).
pub fn byte_of_char(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matches_subsequence_and_ranks_prefix() {
        assert!(fuzzy_score("srcapp", "src/app.rs").is_some());
        assert!(fuzzy_score("zzz", "src/app.rs").is_none());
        let near = fuzzy_score("app", "src/app.rs").unwrap();
        let far = fuzzy_score("app", "web/node_modules/app.rs").unwrap();
        assert!(near > far);
    }

    #[test]
    fn fuzzy_indices_are_ordered() {
        let idx = fuzzy_indices("abc", "xaybzc");
        assert_eq!(idx, vec![1, 3, 5]);
    }

    #[test]
    fn word_jumps() {
        let line: Vec<char> = "let alpha_beta = gamma;".chars().collect();
        assert_eq!(next_word_boundary(&line, 0), 4);
        assert_eq!(next_word_boundary(&line, 4), 15);
        assert_eq!(prev_word_boundary(&line, line.len()), 17);
    }

    #[test]
    fn ellipsis_keeps_ends() {
        let s = middle_ellipsis("C:/very/long/path/to/some/file.rs", 20);
        assert!(s.starts_with("C:/very"));
        assert!(s.ends_with("file.rs"));
        assert!(s.chars().count() <= 20);
    }

    #[test]
    fn binary_detection() {
        assert!(is_likely_binary(b"ab\0cd"));
        assert!(!is_likely_binary(b"hello world"));
    }
}
