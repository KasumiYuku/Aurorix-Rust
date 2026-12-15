use std::collections::BTreeMap;

use aurorix_matcher::{
    pinyin_keys, to_traditional, DifficultySpec, EngineOptions, JudgeOptions, LevelSpec, Match,
    QuerySpec, SongCard, SongIndex, Verdict,
};

const ARCAEA: &str = include_str!("../data/arcaea.json");
const PHIGROS: &str = include_str!("../data/phigros.json");

#[derive(serde::Deserialize)]
struct Raw {
    id: String,
    title: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    pack: String,
}

struct Catalog {
    name: &'static str,
    cards: Vec<SongCard>,
    spec: QuerySpec,
    difficulty_suffix: &'static str,
}

fn load(raw: &str) -> Vec<SongCard> {
    let rows: Vec<Raw> = serde_json::from_str(raw).expect("fixture");
    rows.into_iter()
        .map(|row| {
            SongCard::new(row.id, row.title)
                .with_aliases(row.aliases)
                .with_artist(row.artist)
                .with_pack(row.pack)
        })
        .collect()
}

fn arcaea() -> Catalog {
    Catalog {
        name: "arcaea",
        cards: load(ARCAEA),
        spec: QuerySpec::new(
            DifficultySpec::from_pairs([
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
            LevelSpec::new(1, 12),
        ),
        difficulty_suffix: " byd",
    }
}

fn phigros() -> Catalog {
    Catalog {
        name: "phigros",
        cards: load(PHIGROS),
        spec: QuerySpec::new(
            DifficultySpec::from_pairs([
                ("ez", "EZ"),
                ("easy", "EZ"),
                ("hd", "HD"),
                ("hard", "HD"),
                ("in", "IN"),
                ("insane", "IN"),
                ("at", "AT"),
                ("another", "AT"),
                ("legacy", "LEGACY"),
            ]),
            LevelSpec::new(1, 17),
        ),
        difficulty_suffix: " in",
    }
}

#[derive(Default, Clone, Copy)]
struct Tally {
    total: usize,
    exact: usize,
    auto: usize,
    ambiguous: usize,
    truncated: usize,
    collision: usize,
    wrong: usize,
    missing: usize,
}

impl Tally {
    fn record(&mut self, target: &str, outcome: &Match) {
        self.total += 1;
        match outcome {
            Match::Exact(hit) => match hit.id == target {
                true => self.exact += 1,
                false => self.collision += 1,
            },
            Match::AutoSelected(hit) => match hit.id == target {
                true => self.auto += 1,
                false => self.wrong += 1,
            },
            Match::Ambiguous { hits, .. } => match hits.iter().any(|hit| hit.id == target) {
                true => self.ambiguous += 1,
                false => self.truncated += 1,
            },
            Match::Suggested { .. } => self.missing += 1,
            Match::NotFound { .. } => self.missing += 1,
        }
    }

    fn resolved(&self) -> usize {
        self.exact + self.auto
    }

    fn found(&self) -> usize {
        self.exact + self.auto + self.ambiguous + self.truncated
    }

    fn rate(&self, part: usize) -> f64 {
        match self.total {
            0 => 0.0,
            _ => part as f64 / self.total as f64,
        }
    }

    fn merge(&mut self, other: Tally) {
        self.total += other.total;
        self.exact += other.exact;
        self.auto += other.auto;
        self.ambiguous += other.ambiguous;
        self.truncated += other.truncated;
        self.collision += other.collision;
        self.wrong += other.wrong;
        self.missing += other.missing;
    }
}

fn has_cjk(text: &str) -> bool {
    text.chars()
        .any(|ch| matches!(ch as u32, 0x3400..=0x9fff | 0x3040..=0x30ff))
}

fn chars_of(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn drop_middle(text: &str) -> Option<String> {
    let chars = chars_of(text);
    if chars.len() < 5 {
        return None;
    }
    let mut out = chars.clone();
    out.remove(chars.len() / 2);
    Some(out.into_iter().collect())
}

fn swap_adjacent(text: &str) -> Option<String> {
    let mut chars = chars_of(text);
    if chars.len() < 5 {
        return None;
    }
    let at = chars.len() / 2 - 1;
    chars.swap(at, at + 1);
    Some(chars.into_iter().collect())
}

fn truncate_head(text: &str) -> Option<String> {
    let chars = chars_of(text);
    if chars.len() < 6 {
        return None;
    }
    let keep = (chars.len() * 3) / 5;
    Some(chars[..keep].iter().collect())
}

fn katakana_to_hiragana(text: &str) -> Option<String> {
    let mut changed = false;
    let out: String = text
        .chars()
        .map(|ch| {
            let code = ch as u32;
            if (0x30a1..=0x30f6).contains(&code) {
                changed = true;
                char::from_u32(code - 0x60).unwrap_or(ch)
            } else {
                ch
            }
        })
        .collect();
    changed.then_some(out)
}

fn cases(catalog: &Catalog, card: &SongCard) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = vec![
        ("exact_title", card.title.clone()),
        ("upper_case", card.title.to_uppercase()),
        ("no_space", card.title.replace(' ', "")),
    ];
    if let Some(alias) = card.aliases.first() {
        out.push(("exact_alias", alias.clone()));
    }
    if let Some(text) = drop_middle(&card.title) {
        out.push(("drop_one_char", text));
    }
    if let Some(text) = swap_adjacent(&card.title) {
        out.push(("swap_adjacent", text));
    }
    if let Some(text) = truncate_head(&card.title) {
        out.push(("prefix_truncate", text));
    }
    if has_cjk(&card.title) {
        let traditional = to_traditional(&card.title);
        if traditional != card.title {
            out.push(("traditional", traditional));
        }
        let keys = pinyin_keys(&card.title);
        if !keys.full.is_empty() {
            out.push(("pinyin_full", keys.full));
        }
        if let Some(first) = keys.initials.first() {
            if first.chars().count() >= 2 {
                out.push(("pinyin_initials", first.clone()));
            }
        }
    }
    if let Some(hiragana) = katakana_to_hiragana(&card.title) {
        out.push(("kana_fold", hiragana));
    }
    out.push((
        "with_difficulty",
        format!("{}{}", card.title, catalog.difficulty_suffix),
    ));
    out.push(("with_level", format!("{} 11", card.title)));
    out
}

fn evaluate(catalog: &Catalog) -> BTreeMap<&'static str, Tally> {
    let index = SongIndex::new(catalog.cards.clone());
    let mut by_case: BTreeMap<&'static str, Tally> = BTreeMap::new();
    for card in &catalog.cards {
        for (label, query) in cases(catalog, card) {
            let outcome = index.query(&query, &catalog.spec);
            by_case.entry(label).or_default().record(&card.id, &outcome);
        }
    }
    by_case
}

#[test]
fn accuracy_report() {
    let mut overall = Tally::default();
    let mut rows: Vec<(String, &'static str, Tally)> = Vec::new();
    for catalog in [arcaea(), phigros()] {
        for (label, tally) in evaluate(&catalog) {
            overall.merge(tally);
            rows.push((catalog.name.to_string(), label, tally));
        }
    }
    println!();
    println!(
        "{:<9} {:<16} {:>6} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}",
        "catalog", "case", "n", "exact", "auto", "ambig", "coll", "wrong", "miss"
    );
    for (catalog, label, tally) in &rows {
        println!(
            "{:<9} {:<16} {:>6} {:>7.3} {:>7.3} {:>7.3} {:>7} {:>7} {:>7}",
            catalog,
            label,
            tally.total,
            tally.rate(tally.exact),
            tally.rate(tally.auto),
            tally.rate(tally.ambiguous),
            tally.collision,
            tally.wrong,
            tally.missing
        );
    }
    println!(
        "{:<9} {:<16} {:>6} {:>7.3} {:>7.3} {:>7.3} {:>7} {:>7} {:>7}",
        "ALL",
        "summary",
        overall.total,
        overall.rate(overall.exact),
        overall.rate(overall.auto),
        overall.rate(overall.ambiguous),
        overall.collision,
        overall.wrong,
        overall.missing
    );
    println!(
        "auto_rate={:.4} found_rate={:.4} ambiguous_rate={:.4} wrong_rate={:.4} collision_rate={:.4}",
        overall.rate(overall.resolved()),
        overall.rate(overall.found()),
        overall.rate(overall.ambiguous),
        overall.rate(overall.wrong),
        overall.rate(overall.collision)
    );
    assert_eq!(overall.wrong, 0, "不允许把查询自动解析成别的曲目");
    assert!(
        overall.rate(overall.found()) >= 0.99,
        "目标召回率过低: {:.4}",
        overall.rate(overall.found())
    );
    assert!(
        overall.rate(overall.resolved()) >= 0.85,
        "自动命中率过低: {:.4}",
        overall.rate(overall.resolved())
    );
}

#[test]
fn every_case_keeps_a_floor() {
    for catalog in [arcaea(), phigros()] {
        for (label, tally) in evaluate(&catalog) {
            assert!(
                tally.wrong == 0,
                "{} {} 出现错配 {} 次",
                catalog.name,
                label,
                tally.wrong
            );
            assert!(
                tally.rate(tally.found()) >= 0.90,
                "{} {} 召回率 {:.3} 低于下限",
                catalog.name,
                label,
                tally.rate(tally.found())
            );
        }
    }
}

#[test]
fn query_mode_never_auto_selects_from_artist_or_pack() {
    let catalog = arcaea();
    let index = SongIndex::with_options(
        catalog.cards.clone(),
        EngineOptions {
            tau_auto: 0.1,
            margin_auto: 0.0,
            ..EngineOptions::default()
        },
    );
    let artist = catalog
        .cards
        .iter()
        .find(|card| !card.artist.is_empty())
        .map(|card| card.artist.clone())
        .expect("需要一条有作曲家的曲目");
    let outcome = index.query(&artist, &catalog.spec);
    assert!(
        !matches!(outcome, Match::AutoSelected(_)),
        "作曲家字段绝不能自动选中曲目"
    );
}

#[test]
fn judge_protects_single_char_titles_and_blocks_guessing() {
    let catalog = arcaea();
    let index = SongIndex::new(catalog.cards.clone());
    let options = JudgeOptions::default();
    let target = "xanatos";
    assert!(index
        .judge("xanatos", target, &catalog.spec, &options)
        .is_correct());
    assert!(index
        .judge("XANATOS", target, &catalog.spec, &options)
        .is_correct());
    assert!(index
        .judge("42姐", target, &catalog.spec, &options)
        .is_correct());
    assert_eq!(
        index.judge("xanato", target, &catalog.spec, &options),
        Verdict::Correct(aurorix_matcher::JudgeVia::Fuzzy)
    );
    for noise in ["x", "a", "1", "??", "  ", "zzzz"] {
        let verdict = index.judge(noise, target, &catalog.spec, &options);
        assert!(!verdict.is_correct(), "{noise:?} 不该判对");
    }
    let wrong_song = index.judge("testify", target, &catalog.spec, &options);
    assert!(!wrong_song.is_correct(), "猜别的歌不该算对");
}

#[test]
fn arcaea_chinese_aliases_resolve_through_pinyin_and_initials() {
    let catalog = arcaea();
    let index = SongIndex::new(catalog.cards.clone());
    let options = JudgeOptions::default();
    for probe in ["病女", "bingnv", "bing nv", "gl", "grievouslady"] {
        assert!(
            index
                .judge(probe, "grievouslady", &catalog.spec, &options)
                .is_correct(),
            "{probe} 应判中 grievouslady"
        );
    }
    for probe in ["bingnv", "病女", "gl"] {
        let outcome = index.query(probe, &catalog.spec);
        let found = match &outcome {
            Match::Exact(hit) | Match::AutoSelected(hit) => hit.id == "grievouslady",
            Match::Ambiguous { hits, .. } => hits.iter().any(|hit| hit.id == "grievouslady"),
            Match::Suggested { hits, .. } => hits.iter().any(|hit| hit.id == "grievouslady"),
            Match::NotFound { .. } => false,
        };
        assert!(found, "{probe} 应检索到 grievouslady");
    }
}

#[test]
fn cjk_titles_fold_across_script_variants() {
    let index = SongIndex::new(vec![
        SongCard::new("kyouki", "狂喜蘭舞"),
        SongCard::new("lilis", "迷宮リリス"),
        SongCard::new("bingnv", "病女"),
    ]);
    let spec = QuerySpec::new(DifficultySpec::default(), LevelSpec::new(1, 17));
    let options = JudgeOptions::default();
    for (probe, target) in [
        ("狂喜蘭舞", "kyouki"),
        ("狂喜兰舞", "kyouki"),
        ("kuangxilanwu", "kyouki"),
        ("迷宮リリス", "lilis"),
        ("迷宮りりす", "lilis"),
        ("bingnv", "bingnv"),
        ("病女", "bingnv"),
    ] {
        assert!(
            index.judge(probe, target, &spec, &options).is_correct(),
            "{probe} 应判中 {target}"
        );
    }
}

#[test]
fn single_char_and_symbol_titles_are_judged_exactly() {
    let index = SongIndex::new(vec![
        SongCard::new("dagger", "†"),
        SongCard::new("omegafour", "ω4"),
        SongCard::new("onefr", "1F√"),
        SongCard::new("sacrosanct", "⊥⊬"),
        SongCard::new("crosssoul", "CROSS†SOUL"),
    ]);
    let spec = QuerySpec::new(DifficultySpec::default(), LevelSpec::new(1, 17));
    let options = JudgeOptions::default();
    for (probe, target) in [
        ("†", "dagger"),
        ("ω4", "omegafour"),
        ("1F√", "onefr"),
        ("⊥⊬", "sacrosanct"),
        ("cross†soul", "crosssoul"),
        ("CROSSSOUL", "crosssoul"),
    ] {
        assert!(
            index.judge(probe, target, &spec, &options).is_correct(),
            "{probe} 应判中 {target}"
        );
    }
    for noise in ["†", "ω", "√", "⊥", "?", "1", "z"] {
        assert!(
            !index.judge(noise, "crosssoul", &spec, &options).is_correct(),
            "{noise:?} 不该判中 crosssoul"
        );
    }
}

#[test]
fn explicit_alias_outranks_derived_initials() {
    let index = SongIndex::new(vec![
        SongCard::new("galacticlove", "Galactic Love"),
        SongCard::new("distortedfate", "Distorted Fate").with_aliases([String::from("df")]),
    ]);
    let spec = QuerySpec::new(DifficultySpec::default(), LevelSpec::new(1, 12));
    let picked = index.query("df", &spec);
    assert_eq!(picked.resolved_id(), Some("distortedfate"));
    assert!(
        index.judge("df", "distortedfate", &spec, &JudgeOptions::default()).is_correct()
    );
    let collided = index.query("gl", &spec);
    assert!(
        collided.is_ambiguous() || collided.resolved_id() == Some("galacticlove"),
        "派生首字母相撞时不能凭空造出唯一答案"
    );
}

#[test]
fn reverse_prefix_needs_a_long_enough_key() {
    let index = SongIndex::new(vec![
        SongCard::new("kugou", "kugou"),
        SongCard::new("shortfr", "Short Alias").with_aliases([String::from("fr")]),
    ]);
    let spec = QuerySpec::new(DifficultySpec::default(), LevelSpec::new(1, 12));
    assert_eq!(
        index.query("kugoumusic", &spec).resolved_id(),
        Some("kugou"),
        "用户把名字写长时仍要命中真名"
    );
    for probe in ["freedomdive", "fr123456", "fr"] {
        let outcome = index.query(probe, &spec);
        if probe == "fr" {
            continue;
        }
        assert!(
            !matches!(outcome, Match::Exact(_) | Match::AutoSelected(_)),
            "{probe} 不该被两字符别名靠反向前缀吃掉"
        );
    }
    assert!(
        !index
            .judge("freedomdive", "shortfr", &spec, &JudgeOptions::default())
            .is_correct(),
        "猜歌更不能靠短别名反向前缀判对"
    );
    assert!(
        index
            .judge("fr", "shortfr", &spec, &JudgeOptions::default())
            .is_correct(),
        "显式别名本身仍然是对的"
    );
    assert!(
        !index
            .judge("f", "shortfr", &spec, &JudgeOptions::default())
            .is_correct(),
        "单字母噪声不许判对"
    );
}
