use unicode_normalization::UnicodeNormalization;

const QUOTE_PAIRS: [(char, char); 4] = [
    ('\u{201c}', '"'),
    ('\u{201d}', '"'),
    ('\u{2018}', '\''),
    ('\u{2019}', '\''),
];

const PROTECTED_QUOTES: [char; 4] = ['\u{300c}', '\u{300d}', '\u{300e}', '\u{300f}'];

pub fn normalize(content: &str) -> String {
    let trimmed = content.trim();
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.nfkc() {
        if PROTECTED_QUOTES.contains(&ch) {
            out.push(ch);
            continue;
        }
        match QUOTE_PAIRS.iter().find(|(from, _)| *from == ch) {
            Some((_, to)) => out.push(*to),
            None => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_fullwidth_prefix_and_letters() {
        assert_eq!(normalize("／a ｂ５０"), "/a b50");
        assert_eq!(normalize("  /P Song \n"), "/P Song");
    }

    #[test]
    fn folds_curly_quotes_but_keeps_corner_brackets() {
        assert_eq!(normalize("“花 海”"), "\"花 海\"");
        assert_eq!(normalize("‘wyy x’"), "'wyy x'");
        assert_eq!(normalize("「花 海」"), "「花 海」");
        assert_eq!(normalize("『曲名』"), "『曲名』");
    }

    #[test]
    fn trims_fullwidth_space_and_newlines() {
        assert_eq!(normalize("\u{3000}/a b50\u{3000}"), "/a b50");
        assert_eq!(normalize("\r\n/a b50\r\n"), "/a b50");
    }
}
