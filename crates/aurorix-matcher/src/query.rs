#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DifficultySpec {
    tokens: Vec<(String, String)>,
}

impl DifficultySpec {
    pub fn new(tokens: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut normalized: Vec<(String, String)> = Vec::new();
        for (token, canonical) in tokens {
            let key = token.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            if normalized.iter().any(|(existing, _)| existing == &key) {
                continue;
            }
            normalized.push((key, canonical));
        }
        Self { tokens: normalized }
    }

    pub fn from_pairs(tokens: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self {
        Self::new(
            tokens
                .into_iter()
                .map(|(token, canonical)| (token.to_string(), canonical.to_string())),
        )
    }

    pub fn canonical(&self, token: &str) -> Option<&str> {
        let key = token.trim().to_lowercase();
        self.tokens
            .iter()
            .find(|(existing, _)| existing == &key)
            .map(|(_, canonical)| canonical.as_str())
    }

    pub fn longest_token(&self) -> usize {
        self.tokens
            .iter()
            .map(|(token, _)| token.chars().count())
            .max()
            .unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelSpec {
    pub min: u16,
    pub max: u16,
}

impl Default for LevelSpec {
    fn default() -> Self {
        Self { min: 1, max: 17 }
    }
}

impl LevelSpec {
    pub fn new(min: u16, max: u16) -> Self {
        Self {
            min,
            max: max.max(min),
        }
    }

    fn accept(&self, value: u16) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuerySpec {
    pub difficulty: DifficultySpec,
    pub level: LevelSpec,
}

impl QuerySpec {
    pub fn new(difficulty: DifficultySpec, level: LevelSpec) -> Self {
        Self { difficulty, level }
    }

    pub fn with_bounds(min: u16, max: u16) -> Self {
        Self {
            difficulty: DifficultySpec::default(),
            level: LevelSpec::new(min, max),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawQuery {
    pub text: String,
    pub difficulty: Option<String>,
    pub level: Option<u16>,
}

impl RawQuery {
    pub fn is_bare(&self) -> bool {
        self.difficulty.is_none() && self.level.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tail {
    Difficulty(String),
    Level(u16),
}

pub fn parse_query(raw: &str, spec: &QuerySpec) -> RawQuery {
    let trimmed = raw.trim();
    let mut text = trimmed.to_string();
    let mut parsed = RawQuery {
        text: text.clone(),
        difficulty: None,
        level: None,
    };
    for _ in 0..4 {
        let Some((remainder, tail)) = strip_once(&text, spec) else {
            break;
        };
        if remainder.trim().is_empty() {
            break;
        }
        match tail {
            Tail::Difficulty(canonical) => parsed.difficulty = Some(canonical),
            Tail::Level(value) => parsed.level = Some(value),
        }
        text = remainder;
    }
    parsed.text = text.trim().to_string();
    parsed
}

fn strip_once(text: &str, spec: &QuerySpec) -> Option<(String, Tail)> {
    if let Some(hit) = strip_bracket(text, spec) {
        return Some(hit);
    }
    if let Some(hit) = strip_last_token(text, spec) {
        return Some(hit);
    }
    if let Some(hit) = strip_glued(text, spec) {
        return Some(hit);
    }
    strip_first_token(text, spec)
}

fn strip_bracket(text: &str, spec: &QuerySpec) -> Option<(String, Tail)> {
    let trimmed = text.trim_end();
    let (close, open) = match trimmed.chars().last()? {
        ')' => (')', '('),
        '）' => ('）', '（'),
        ']' => (']', '['),
        '】' => ('】', '【'),
        _ => return None,
    };
    let close_len = close.len_utf8();
    let inner_end = trimmed.len() - close_len;
    let open_at = trimmed[..inner_end].rfind(open)?;
    let inner = &trimmed[open_at + open.len_utf8()..inner_end];
    let tail = classify(inner, spec)?;
    Some((trimmed[..open_at].trim_end().to_string(), tail))
}

fn strip_last_token(text: &str, spec: &QuerySpec) -> Option<(String, Tail)> {
    let trimmed = text.trim_end();
    let index = trimmed.rfind(char::is_whitespace)?;
    let tail = trimmed[index..].trim();
    let classified = classify(tail, spec)?;
    Some((trimmed[..index].trim_end().to_string(), classified))
}

fn strip_first_token(text: &str, spec: &QuerySpec) -> Option<(String, Tail)> {
    let trimmed = text.trim_start();
    let index = trimmed.find(char::is_whitespace)?;
    let head = trimmed[..index].trim();
    let classified = classify(head, spec)?;
    Some((trimmed[index..].trim_start().to_string(), classified))
}

fn strip_glued(text: &str, spec: &QuerySpec) -> Option<(String, Tail)> {
    let trimmed = text.trim_end();
    let start = trimmed
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map(|(index, ch)| index + ch.len_utf8())
        .unwrap_or(0);
    let token = &trimmed[start..];
    let limit = spec.difficulty.longest_token().min(8);
    for length in 1..=limit {
        let boundary = token.len().checked_sub(length)?;
        if boundary == 0 || !token.is_char_boundary(boundary) {
            continue;
        }
        let suffix = &token[boundary..];
        let Some(classified) = classify(suffix, spec) else {
            continue;
        };
        let blocked = suffix.eq_ignore_ascii_case("ly")
            && token[..boundary]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric());
        if blocked {
            continue;
        }
        if matches!(classified, Tail::Level(_)) {
            continue;
        }
        let remainder = format!("{}{}", &trimmed[..start], &token[..boundary]);
        return Some((remainder.trim_end().to_string(), classified));
    }
    None
}

fn classify(token: &str, spec: &QuerySpec) -> Option<Tail> {
    let cleaned = token.trim();
    if cleaned.is_empty() {
        return None;
    }
    if let Some(canonical) = spec.difficulty.canonical(cleaned) {
        return Some(Tail::Difficulty(canonical.to_string()));
    }
    parse_level(cleaned, spec.level).map(Tail::Level)
}

fn parse_level(token: &str, spec: LevelSpec) -> Option<u16> {
    let digits = token.trim_end_matches('+');
    let head = digits.split('.').next().unwrap_or(digits);
    if head.is_empty() || !head.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    if !digits.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return None;
    }
    let value: u16 = head.parse().ok()?;
    spec.accept(value).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arcaea() -> QuerySpec {
        QuerySpec {
            difficulty: DifficultySpec::from_pairs([
                ("pst", "past"),
                ("past", "past"),
                ("prs", "present"),
                ("present", "present"),
                ("ftr", "future"),
                ("future", "future"),
                ("byd", "beyond"),
                ("beyond", "beyond"),
                ("etr", "eternal"),
                ("eternal", "eternal"),
            ]),
            level: LevelSpec::new(1, 12),
        }
    }

    fn phigros() -> QuerySpec {
        QuerySpec {
            difficulty: DifficultySpec::from_pairs([
                ("ez", "EZ"),
                ("hd", "HD"),
                ("in", "IN"),
                ("at", "AT"),
                ("legacy", "LEGACY"),
                ("ly", "LEGACY"),
            ]),
            level: LevelSpec::new(1, 17),
        }
    }

    #[test]
    fn separates_trailing_difficulty_and_level() {
        let spec = arcaea();
        let parsed = parse_query("gl byd", &spec);
        assert_eq!(parsed.text, "gl");
        assert_eq!(parsed.difficulty.as_deref(), Some("beyond"));
        let parsed = parse_query("glbyd", &spec);
        assert_eq!(parsed.text, "gl");
        assert_eq!(parsed.difficulty.as_deref(), Some("beyond"));
        let parsed = parse_query("病女 11", &phigros());
        assert_eq!(parsed.text, "病女");
        assert_eq!(parsed.level, Some(11));
        let parsed = parse_query("rrharil (FTR)", &spec);
        assert_eq!(parsed.text, "rrharil");
        assert_eq!(parsed.difficulty.as_deref(), Some("future"));
    }

    #[test]
    fn digits_inside_titles_survive() {
        let spec = arcaea();
        for raw in ["ω4", "1F√", "DESTRUCTION 3,2,1"] {
            let parsed = parse_query(raw, &spec);
            assert_eq!(parsed.text, raw, "{raw} 不该被拆");
            assert!(parsed.level.is_none());
        }
    }

    #[test]
    fn lone_difficulty_word_is_kept_as_text() {
        let parsed = parse_query("byd", &arcaea());
        assert_eq!(parsed.text, "byd");
        assert_eq!(parsed.difficulty, None);
        let spec = phigros();
        for raw in ["only", "lovely", "finally"] {
            let parsed = parse_query(raw, &spec);
            assert_eq!(parsed.text, raw, "{raw} 不该被拆成 LEGACY");
            assert_eq!(parsed.difficulty, None);
        }
        let parsed = parse_query("aleph ly", &spec);
        assert_eq!(parsed.text, "aleph");
        assert_eq!(parsed.difficulty.as_deref(), Some("LEGACY"));
        let parsed = parse_query("大魔王ly", &spec);
        assert_eq!(parsed.text, "大魔王");
        assert_eq!(parsed.difficulty.as_deref(), Some("LEGACY"));
    }

    #[test]
    fn level_accepts_band_and_plus() {
        let parsed = parse_query("Spasmodic 15.6", &phigros());
        assert_eq!(parsed.text, "Spasmodic");
        assert_eq!(parsed.level, Some(15));
        let parsed = parse_query("Spasmodic 15+", &phigros());
        assert_eq!(parsed.level, Some(15));
    }
}
