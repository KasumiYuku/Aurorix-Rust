use pinyin::{ToPinyin, ToPinyinMulti};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

pub const MAX_INITIAL_VARIANTS: usize = 16;

const MAX_READINGS_PER_CHAR: usize = 4;

const KATAKANA_START: u32 = 0x30A1;
const KATAKANA_END: u32 = 0x30F6;
const KANA_OFFSET: u32 = 0x60;

pub fn fold_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.nfkd() {
        if is_combining_mark(ch) {
            continue;
        }
        for lowered in ch.to_lowercase() {
            if !is_noise(lowered) {
                out.push(lowered);
            }
        }
    }
    out
}

pub fn cjk_key(raw: &str) -> String {
    let full: String = raw.nfkc().collect();
    let simplified = zhconv::zhconv(&full, zhconv::Variant::ZhHans);
    let kana: String = simplified.chars().map(hiragana_of).collect();
    fold_key(&kana)
}

fn is_noise(ch: char) -> bool {
    if ch.is_whitespace() || ch.is_ascii_punctuation() {
        return true;
    }
    matches!(
        ch,
        '\u{3001}'..='\u{3003}'
            | '\u{3008}'..='\u{3011}'
            | '\u{3014}'..='\u{301f}'
            | '\u{2010}'..='\u{2015}'
            | '\u{2018}'..='\u{201f}'
            | '\u{2025}'..='\u{2027}'
            | '\u{2032}'..='\u{2033}'
            | '\u{203b}'..='\u{203c}'
            | '\u{2047}'..='\u{2049}'
            | '\u{fe50}'..='\u{fe6b}'
    )
}

pub fn to_traditional(raw: &str) -> String {
    zhconv::zhconv(raw, zhconv::Variant::ZhHant)
}

fn hiragana_of(ch: char) -> char {
    let code = ch as u32;
    if (KATAKANA_START..=KATAKANA_END).contains(&code) {
        if let Some(converted) = char::from_u32(code - KANA_OFFSET) {
            return converted;
        }
    }
    ch
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinyinKeys {
    pub full: String,
    pub initials: Vec<String>,
}

pub fn pinyin_keys(raw: &str) -> PinyinKeys {
    let full_text: String = raw.nfkc().collect();
    let simplified = zhconv::zhconv(&full_text, zhconv::Variant::ZhHans);
    let mut full = String::with_capacity(simplified.len() * 2);
    let mut variants: Vec<String> = vec![String::new()];
    let mut word_start = true;
    for ch in simplified.chars() {
        if ch.is_ascii_alphanumeric() {
            let lowered = ch.to_ascii_lowercase();
            full.push(lowered);
            if word_start {
                for variant in &mut variants {
                    variant.push(lowered);
                }
            }
            word_start = false;
            continue;
        }
        if is_noise(ch) {
            word_start = true;
            continue;
        }
        word_start = true;
        if let Some(reading) = ch.to_pinyin() {
            for letter in reading.plain().chars() {
                full.push(match letter {
                    '\u{fc}' => 'v',
                    other => other,
                });
            }
        }
        let mut readings: Vec<&'static str> = Vec::with_capacity(MAX_READINGS_PER_CHAR);
        if let Some(multi) = ch.to_pinyin_multi() {
            for reading in multi.into_iter().take(MAX_READINGS_PER_CHAR) {
                readings.push(reading.first_letter());
            }
        }
        if readings.is_empty() {
            continue;
        }
        variants = expand(&variants, &readings);
    }
    PinyinKeys {
        full,
        initials: trim_variants(variants),
    }
}

fn expand(prefixes: &[String], readings: &[&'static str]) -> Vec<String> {
    let mut next: Vec<String> = Vec::with_capacity(prefixes.len().saturating_mul(readings.len()));
    for prefix in prefixes {
        for reading in readings {
            if next.len() >= MAX_INITIAL_VARIANTS {
                return next;
            }
            let mut joined = String::with_capacity(prefix.len() + reading.len());
            joined.push_str(prefix);
            joined.push_str(reading);
            next.push(joined);
        }
    }
    next
}

fn trim_variants(variants: Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(variants.len());
    for variant in variants {
        if variant.is_empty() || kept.iter().any(|existing| existing == &variant) {
            continue;
        }
        kept.push(variant);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_strips_marks_and_punctuation_but_keeps_symbols() {
        assert_eq!(fold_key("Ävril"), "avril");
        assert_eq!(fold_key("Rrhar'il"), "rrharil");
        assert_eq!(fold_key("DESTRUCTION 3,2,1"), "destruction321");
        assert_eq!(fold_key("†"), "†");
        assert_eq!(fold_key("ω4"), "ω4");
        assert_eq!(fold_key("ＧＬ byd"), "glbyd");
    }

    #[test]
    fn cjk_folds_traditional_and_katakana() {
        assert_eq!(cjk_key("狂喜蘭舞"), cjk_key("狂喜兰舞"));
        assert_eq!(cjk_key("迷宮リリス"), cjk_key("迷宮りりす"));
        assert_eq!(cjk_key("迷宮りりす"), cjk_key("迷宫りりす"));
    }

    #[test]
    fn pinyin_offers_full_and_initials() {
        let keys = pinyin_keys("病女");
        assert_eq!(keys.full, "bingnv");
        assert!(keys.initials.contains(&String::from("bn")));
        let latin = pinyin_keys("Grievous Lady");
        assert_eq!(latin.full, "grievouslady");
        assert!(latin.initials.contains(&String::from("gl")));
    }

    #[test]
    fn pinyin_variants_stay_bounded() {
        let keys = pinyin_keys("长长长长长长长长长长");
        assert!(keys.initials.len() <= MAX_INITIAL_VARIANTS);
        assert!(!keys.initials.is_empty());
    }
}
