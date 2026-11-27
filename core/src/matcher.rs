//! Ranking used everywhere: exact > prefix > word-boundary substring > initials > fuzzy subsequence.
//! Returns 0..=100 so results from different providers are comparable.

/// Score lower-case query `q` against `text`. 0 means no match.
pub fn score_text(q: &str, text: &str) -> f32 {
    if q.is_empty() || text.is_empty() {
        return 0.0;
    }
    let t = text.to_lowercase();
    if t == q {
        return 100.0;
    }
    if t.starts_with(q) {
        let extra = (t.chars().count() - q.chars().count()).min(30) as f32;
        return 92.0 - extra * 0.25;
    }
    if let Some(i) = t.find(q) {
        let prev = t[..i].chars().next_back();
        let boundary = prev.map_or(true, |c| !c.is_alphanumeric());
        let pos = t[..i].chars().count().min(30) as f32;
        return if boundary { 80.0 } else { 60.0 } - pos * 0.2;
    }
    let qn = q.chars().count();
    if qn >= 2 && initials(text).starts_with(q) {
        return 74.0;
    }
    if qn < 3 {
        return 0.0;
    }
    // ordered subsequence with gap penalty
    let tc: Vec<char> = t.chars().collect();
    let (mut pos, mut last, mut gaps, mut first) = (0usize, None::<usize>, 0usize, None::<usize>);
    for ch in q.chars() {
        let j = match tc[pos..].iter().position(|&c| c == ch) {
            Some(off) => pos + off,
            None => return 0.0,
        };
        if first.is_none() {
            first = Some(j);
        }
        if let Some(l) = last {
            gaps += j - l - 1;
        }
        last = Some(j);
        pos = j + 1;
    }
    (46.0 - gaps as f32 * 2.0 - first.unwrap_or(0) as f32 * 0.5).max(6.0)
}

/// First letters of words, splitting on non-alphanumerics and camelCase ("VisualStudioCode" -> "vsc").
pub fn initials(text: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in text.chars() {
        let start = match prev {
            None => c.is_alphanumeric(),
            Some(p) => {
                c.is_alphanumeric()
                    && (!p.is_alphanumeric() || (c.is_uppercase() && p.is_lowercase()))
            }
        };
        if start {
            out.extend(c.to_lowercase());
        }
        prev = Some(c);
    }
    out
}

/// Best weighted score across fields; multi-word queries need every word to match somewhere.
pub fn score_fields(q: &str, fields: &[(&str, f32)]) -> f32 {
    let best = fields
        .iter()
        .filter(|(f, _)| !f.is_empty())
        .map(|(f, w)| score_text(q, f) * w)
        .fold(0.0, f32::max);
    if best > 0.0 || !q.contains(' ') {
        return best;
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut total = 0.0;
    for w in &words {
        let s = fields.iter().map(|(f, wt)| score_text(w, f) * wt).fold(0.0, f32::max);
        if s == 0.0 {
            return 0.0;
        }
        total += s;
    }
    total / words.len() as f32 * 0.9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_order() {
        assert_eq!(score_text("firefox", "Firefox"), 100.0);
        assert!(score_text("fire", "Firefox") > score_text("fox", "Firefox"));
        assert!(score_text("vsc", "Visual Studio Code") >= 74.0);
        assert!(score_text("vsc", "VisualStudioCode") >= 74.0);
        assert!(score_text("thndr", "Thunderbird") > 0.0);
        assert_eq!(score_text("zz", "Firefox"), 0.0);
        assert!(score_fields("term app", &[("Terminal", 1.0), ("app", 0.8)]) > 0.0);
    }
}
