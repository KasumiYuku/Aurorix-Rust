use aurorix_matcher::{
    DifficultySpec, JudgeOptions, LevelSpec, Match, QuerySpec, SongCard, SongIndex,
};

fn spec() -> QuerySpec {
    QuerySpec::new(
        DifficultySpec::from_pairs([
            ("pst", "past"),
            ("prs", "present"),
            ("ftr", "future"),
            ("byd", "beyond"),
        ]),
        LevelSpec::new(1, 12),
    )
}

fn cards() -> Vec<SongCard> {
    vec![
        SongCard::new("zhuanmowang", "砖魔王"),
        SongCard::new("grievouslady", "Grievous Lady").with_aliases(vec!["病女".to_string()]),
        SongCard::new("tempestissimo", "Tempestissimo (Arcaea)"),
        SongCard::new("crosssoul", "CROSS†SOUL").with_aliases(vec!["ccc".to_string()]),
        SongCard::new("bigcc", "Censored").with_aliases(vec!["大cc".to_string()]),
        SongCard::new("smallcc", "Small Censored").with_aliases(vec!["小cc".to_string()]),
        SongCard::new("chronostasis", "Chronostasis"),
        SongCard::new("chronomia", "Chronomia"),
        SongCard::new("shenguang", "神光"),
        SongCard::new("xingguang", "星光"),
        SongCard::new("yueguang", "月光"),
        SongCard::new("jiguang", "极光"),
        SongCard::new("xiaguang", "霞光"),
        SongCard::new("fractureray", "Fracture Ray").with_aliases(vec!["骨折光".to_string()]),
    ]
}

fn index() -> SongIndex {
    SongIndex::new(cards())
}

fn judge(guess: &str, target: &str) -> bool {
    index()
        .judge(guess, target, &spec(), &JudgeOptions::default())
        .is_correct()
}

#[test]
fn cjk_single_character_lands_on_the_only_song() {
    assert!(judge("砖", "zhuanmowang"), "砖 全库只指向砖魔王时必须判对");
    assert!(!judge("砖", "grievouslady"), "砖 绝不能判成别的曲目");
}

#[test]
fn single_ascii_letters_are_rejected() {
    assert!(!judge("s", "grievouslady"), "单字母不能刷出成绩");
    assert!(!judge("a", "grievouslady"), "单字母不能刷出成绩");
    assert!(!judge("g", "grievouslady"), "单字母即使能对上首字母也不算");
}

#[test]
fn crowded_single_cjk_character_is_rejected() {
    assert!(!judge("光", "shenguang"), "全库 5 首带光，不能凭单字判对");
    assert!(!judge("光", "xingguang"), "全库 5 首带光，不能凭单字判对");
}

#[test]
fn dropped_letters_and_swaps_are_forgiven() {
    assert!(judge("grvslady", "grievouslady"), "漏字母要能判对");
    assert!(judge("greivouslady", "grievouslady"), "相邻字母打反要能判对");
    assert!(judge("tempstisimo", "tempestissimo"), "漏字母与打反要能判对");
    assert!(judge("binfnv", "grievouslady"), "拼音手滑要能判对");
    assert!(judge("bingnv", "grievouslady"), "拼音全拼要能判对");
}

#[test]
fn foreign_titles_never_bleed_into_each_other() {
    assert!(!judge("Chronostasis", "chronomia"), "精确输入别的曲名不能串曲");
    assert!(!judge("Chronomia", "chronostasis"), "精确输入别的曲名不能串曲");
    assert!(!judge("Fracture Ray", "grievouslady"), "精确输入别的曲名不能串曲");
}

#[test]
fn ambiguous_lookup_keeps_the_whole_family() {
    let outcome = index().query("cc", &spec());
    let Match::Ambiguous { hits, .. } = outcome else {
        panic!("cc 必须给出候选而不是硬指一首：{outcome:?}");
    };
    let ids: Vec<&str> = hits.iter().map(|hit| hit.id.as_str()).collect();
    for wanted in ["crosssoul", "bigcc", "smallcc"] {
        assert!(ids.contains(&wanted), "{wanted} 必须留在候选里：{ids:?}");
    }
}

#[test]
fn base_title_resolves_without_the_subtitle() {
    let outcome = index().query("Tempestissimo", &spec());
    let id = outcome.hit().map(|hit| hit.id.as_str());
    assert_eq!(id, Some("tempestissimo"), "去副标题的主名要能直出");
    let outcome = index().query("Tempestissimo (Arcaea)", &spec());
    assert_eq!(outcome.resolved_id(), Some("tempestissimo"), "全名要能直出");
}

#[test]
fn difficulty_suffixes_do_not_break_the_decision() {
    let outcome = index().query("病女 ftr", &spec());
    assert_eq!(outcome.resolved_id(), Some("grievouslady"));
    let outcome = index().query("砖魔王 11", &spec());
    assert_eq!(outcome.resolved_id(), Some("zhuanmowang"));
}
