use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rapidfuzz::distance::damerau_levenshtein::{self, Args};

use crate::card::{EngineOptions, MatchProfile, SongCard};
use crate::judge::{JudgeOptions, JudgeVia, Verdict};
use crate::normalize::{cjk_key, fold_key, pinyin_keys, PinyinKeys};
use crate::query::{parse_query, QuerySpec, RawQuery};

pub const INITIALS_MIN_LEN: usize = 2;

pub const PINYIN_MIN_LEN: usize = 2;

const PINYIN_TEXT_MIN_LEN: usize = 3;

const NUCLEO_MIN_RUNES: usize = 3;

const REVERSE_MIN_ASCII: usize = 4;

const REVERSE_MIN_NARROW: usize = 2;

const REVERSE_MIN_COVERAGE: f32 = 0.45;

const BASE_TITLE_MIN_RUNES: usize = 2;

const BASE_OPENERS: [char; 6] = ['(', '[', '{', '（', '【', '《'];

const BASE_DECOR: [char; 8] = ['†', '∀', '∞', '★', '☆', '♥', '♦', '♪'];

const BASE_TRAILING: [char; 8] = [' ', '-', '~', ':', ',', '&', '/', '·'];

const FUZZY_BASE: f32 = 0.60;

const FUZZY_SPAN: f32 = 0.38;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Title,
    Alias,
    Artist,
    Pack,
}

impl Field {
    pub fn is_strong(self) -> bool {
        matches!(self, Field::Title | Field::Alias)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Fuzzy,
    Contains,
    Prefix,
    Key,
    Exact,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub score: f32,
    pub tier: Tier,
    pub field: Field,
    pub coverage: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Match {
    Exact(Hit),
    AutoSelected(Hit),
    Ambiguous { query: String, hits: Vec<Hit> },
    Suggested { query: String, hits: Vec<Hit> },
    NotFound { query: String },
}

impl Match {
    pub fn hit(&self) -> Option<&Hit> {
        match self {
            Match::Exact(hit) | Match::AutoSelected(hit) => Some(hit),
            Match::Ambiguous { .. } | Match::Suggested { .. } | Match::NotFound { .. } => None,
        }
    }

    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Match::Ambiguous { .. })
    }

    pub fn resolved_id(&self) -> Option<&str> {
        self.hit().map(|hit| hit.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub outcome: Match,
    pub hits: Vec<Hit>,
}

impl SearchResult {
    pub fn picked(&self) -> Option<&Hit> {
        self.outcome.hit()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    All,
    StrongOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub songs: usize,
    pub fields: usize,
}

#[derive(Debug)]
struct FieldEntry {
    kind: Field,
    fold: String,
    cjk: String,
    chars: Vec<char>,
    runes: usize,
    pinyin: String,
    pinyin_runes: usize,
    initials: Vec<String>,
    mask_fold: u64,
    mask_cjk: u64,
    mask_pinyin: u64,
}

impl FieldEntry {
    fn mentions(&self, keys: &QueryKeys) -> bool {
        (!keys.cjk.is_empty() && self.cjk.contains(&keys.cjk))
            || (!keys.fold.is_empty() && self.fold.contains(&keys.fold))
            || (keys.pinyin_runes >= PINYIN_TEXT_MIN_LEN
                && !keys.pinyin.is_empty()
                && self.pinyin.contains(&keys.pinyin))
    }
}

#[derive(Debug)]
struct SongEntry {
    card: SongCard,
    fields: Vec<FieldEntry>,
}

#[derive(Debug, Default)]
struct Snapshot {
    songs: Vec<SongEntry>,
    fields: usize,
    exact_fold: HashMap<String, Vec<usize>>,
    exact_cjk: HashMap<String, Vec<usize>>,
}

struct Scanned {
    hits: Vec<Hit>,
    ambiguity: usize,
}

impl Snapshot {
    fn build(cards: impl IntoIterator<Item = SongCard>) -> Self {
        let mut snapshot = Snapshot::default();
        for card in cards {
            let mut fields: Vec<FieldEntry> =
                Vec::with_capacity(3 + card.aliases.len() + card.packs.len());
            push_field(&mut fields, Field::Title, card.title.as_str());
            if let Some(base) = base_title(card.title.as_str()) {
                push_field(&mut fields, Field::Title, base.as_str());
            }
            for alias in &card.aliases {
                push_field(&mut fields, Field::Alias, alias.as_str());
            }
            push_field(&mut fields, Field::Artist, card.artist.as_str());
            for pack in &card.packs {
                push_field(&mut fields, Field::Pack, pack.as_str());
            }
            let index = snapshot.songs.len();
            for field in &fields {
                if !field.kind.is_strong() {
                    continue;
                }
                if !field.fold.is_empty() {
                    push_exact(&mut snapshot.exact_fold, field.fold.as_str(), index);
                }
                if !field.cjk.is_empty() {
                    push_exact(&mut snapshot.exact_cjk, field.cjk.as_str(), index);
                }
            }
            snapshot.fields += fields.len();
            snapshot.songs.push(SongEntry { card, fields });
        }
        snapshot
    }

    fn song(&self, id: &str) -> Option<&SongEntry> {
        self.songs
            .iter()
            .find(|song| song.card.id.eq_ignore_ascii_case(id))
    }
}

fn push_field(fields: &mut Vec<FieldEntry>, kind: Field, text: &str) {
    if let Some(entry) = field_entry(kind, text) {
        fields.push(entry);
    }
}

fn field_entry(kind: Field, text: &str) -> Option<FieldEntry> {
    let fold = fold_key(text);
    let cjk = cjk_key(text);
    if fold.is_empty() && cjk.is_empty() {
        return None;
    }
    let keys: PinyinKeys = pinyin_keys(text);
    let chars: Vec<char> = cjk.chars().collect();
    Some(FieldEntry {
        kind,
        runes: chars.len(),
        chars,
        mask_fold: mask_of(fold.as_str()),
        mask_cjk: mask_of(cjk.as_str()),
        mask_pinyin: mask_of(keys.full.as_str()),
        fold,
        cjk,
        pinyin_runes: keys.full.chars().count(),
        pinyin: keys.full,
        initials: keys.initials,
    })
}

fn base_title(text: &str) -> Option<String> {
    let mut head_end = text.len();
    if let Some((index, _)) = text.char_indices().find(|(_, ch)| BASE_OPENERS.contains(ch)) {
        head_end = index;
    }
    let mut kept = String::with_capacity(head_end);
    for word in text[..head_end].split_whitespace() {
        let marker = word.trim_end_matches(['.', ',', ':', '"', '\'']);
        if marker.eq_ignore_ascii_case("feat") || marker.eq_ignore_ascii_case("ft") {
            break;
        }
        for ch in word.chars() {
            if !BASE_DECOR.contains(&ch) {
                kept.push(ch);
            }
        }
    }
    let trimmed = kept.trim_end_matches(BASE_TRAILING).trim();
    if trimmed.chars().count() < BASE_TITLE_MIN_RUNES {
        return None;
    }
    match fold_key(trimmed) == fold_key(text) {
        true => None,
        false => Some(trimmed.to_string()),
    }
}

#[derive(Debug, Clone, Default)]
struct QueryKeys {
    fold: String,
    cjk: String,
    chars: Vec<char>,
    runes: usize,
    pinyin: String,
    pinyin_runes: usize,
    mask_fold: u64,
    mask_cjk: u64,
    mask_pinyin: u64,
}

impl QueryKeys {
    fn new(text: &str) -> Self {
        let keys = pinyin_keys(text);
        let cjk = cjk_key(text);
        let chars: Vec<char> = cjk.chars().collect();
        let fold = fold_key(text);
        Self {
            mask_fold: mask_of(fold.as_str()),
            mask_cjk: mask_of(cjk.as_str()),
            mask_pinyin: mask_of(keys.full.as_str()),
            runes: chars.len(),
            chars,
            cjk,
            pinyin_runes: keys.full.chars().count(),
            pinyin: keys.full,
            fold,
        }
    }

    fn is_empty(&self) -> bool {
        self.chars.is_empty() && self.pinyin.is_empty() && self.fold.is_empty()
    }

    fn is_single_ascii(&self) -> bool {
        self.runes == 1 && self.chars.iter().all(char::is_ascii)
    }
}

struct Probe {
    matcher: Matcher,
    hay: Vec<char>,
    indices: Vec<u32>,
}

struct Scratch {
    probe: Probe,
    needle: Vec<char>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch {
        probe: Probe {
            matcher: Matcher::new(matcher_config()),
            hay: Vec::new(),
            indices: Vec::new(),
        },
        needle: Vec::new(),
    });
}

fn matcher_config() -> Config {
    let mut config = Config::DEFAULT;
    config.prefer_prefix = true;
    config
}

pub struct SongIndex {
    snapshot: ArcSwap<Snapshot>,
    options: EngineOptions,
}

impl SongIndex {
    pub fn new(cards: impl IntoIterator<Item = SongCard>) -> Self {
        Self::with_options(cards, EngineOptions::default())
    }

    pub fn with_options(cards: impl IntoIterator<Item = SongCard>, options: EngineOptions) -> Self {
        Self {
            snapshot: ArcSwap::from_pointee(Snapshot::build(cards)),
            options,
        }
    }

    pub fn replace(&self, cards: impl IntoIterator<Item = SongCard>) {
        self.snapshot.store(Arc::new(Snapshot::build(cards)));
    }

    pub fn options(&self) -> EngineOptions {
        self.options
    }

    pub fn stats(&self) -> Stats {
        let snapshot = self.snapshot.load();
        Stats {
            songs: snapshot.songs.len(),
            fields: snapshot.fields,
        }
    }

    pub fn titles(&self) -> Vec<(String, String)> {
        self.snapshot
            .load()
            .songs
            .iter()
            .map(|song| (song.card.id.clone(), song.card.title.clone()))
            .collect()
    }

    pub fn search(&self, raw: &str, spec: &QuerySpec, limit: usize) -> SearchResult {
        self.search_profile(raw, spec, limit, MatchProfile::Lookup)
    }

    pub fn exact(&self, raw: &str, limit: usize) -> Vec<Hit> {
        let snapshot = self.snapshot.load();
        exact_hits(&snapshot, &QueryKeys::new(raw.trim()), limit)
    }

    pub fn search_profile(
        &self,
        raw: &str,
        spec: &QuerySpec,
        limit: usize,
        profile: MatchProfile,
    ) -> SearchResult {
        let trimmed = raw.trim();
        let options = self.options_for(profile);
        let exact = {
            let snapshot = self.snapshot.load();
            exact_hits(&snapshot, &QueryKeys::new(trimmed), limit.max(1))
        };
        if !exact.is_empty() {
            let outcome = decide(&exact, trimmed, &options);
            return SearchResult {
                outcome,
                hits: exact,
            };
        }
        let parsed = parse_query(raw, spec);
        let Some(first) = self.search_once(&parsed, limit, profile) else {
            return SearchResult {
                outcome: Match::NotFound {
                    query: parsed.text.clone(),
                },
                hits: Vec::new(),
            };
        };
        if !matches!(first.outcome, Match::NotFound { .. }) {
            return first;
        }
        let trimmed = raw.trim();
        if parsed.text == trimmed {
            return first;
        }
        let bare = RawQuery {
            text: trimmed.to_string(),
            ..RawQuery::default()
        };
        self.search_once(&bare, limit, profile).unwrap_or(first)
    }

    pub fn query(&self, raw: &str, spec: &QuerySpec) -> Match {
        self.query_profile(raw, spec, MatchProfile::Lookup)
    }

    pub fn query_profile(&self, raw: &str, spec: &QuerySpec, profile: MatchProfile) -> Match {
        self.search_profile(raw, spec, self.options_for(profile).top_k, profile)
            .outcome
    }

    fn options_for(&self, profile: MatchProfile) -> EngineOptions {
        match profile == self.options.profile {
            true => self.options,
            false => self.options.for_profile(profile),
        }
    }

    fn search_once(
        &self,
        parsed: &RawQuery,
        limit: usize,
        profile: MatchProfile,
    ) -> Option<SearchResult> {
        let keys = QueryKeys::new(&parsed.text);
        if keys.is_empty() {
            return None;
        }
        let options = self.options_for(profile);
        let snapshot = self.snapshot.load();
        let mut hits = self.scan(&snapshot, &keys, Scope::All, &options).hits;
        let outcome = decide(&hits, parsed.text.as_str(), &options);
        hits.truncate(limit.max(1));
        Some(SearchResult { outcome, hits })
    }

    fn scan(
        &self,
        snapshot: &Snapshot,
        keys: &QueryKeys,
        scope: Scope,
        options: &EngineOptions,
    ) -> Scanned {
        let mut hits: Vec<Hit> = Vec::new();
        let mut ambiguity = 0usize;
        let want_ambiguity = scope == Scope::StrongOnly;
        SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let Scratch { probe, needle } = &mut *scratch;
            needle.clear();
            let pattern = Utf32Str::new(&keys.cjk, needle);
            let self_score = probe.matcher.fuzzy_match(pattern, pattern).unwrap_or(0);
            for song in &snapshot.songs {
                let mut best: Option<(f32, Tier, Field, f32)> = None;
                let mut mentioned = false;
                for field in &song.fields {
                    if scope == Scope::StrongOnly && !field.kind.is_strong() {
                        continue;
                    }
                    if want_ambiguity && !mentioned && field.mentions(keys) {
                        mentioned = true;
                    }
                    let Some((score, tier)) =
                        score_field(keys, self_score, pattern, field, probe, options)
                    else {
                        continue;
                    };
                    let weighted = score
                        * match field.kind.is_strong() {
                            true => 1.0,
                            false => options.weak_bias,
                        };
                    if best
                        .as_ref()
                        .map(|(current, _, _, _)| weighted > *current)
                        .unwrap_or(true)
                    {
                        let coverage = match tier {
                            Tier::Exact | Tier::Key => 1.0,
                            _ => coverage_of(keys.runes, field.runes),
                        };
                        best = Some((weighted, tier, field.kind, coverage));
                    }
                }
                if mentioned {
                    ambiguity += 1;
                }
                if let Some((score, tier, field, coverage)) = best {
                    hits.push(Hit {
                        id: song.card.id.clone(),
                        title: song.card.title.clone(),
                        score,
                        tier,
                        field,
                        coverage,
                    });
                }
            }
        });
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.title.cmp(&right.title))
                .then_with(|| left.id.cmp(&right.id))
        });
        Scanned { hits, ambiguity }
    }

    pub fn judge(&self, raw: &str, target: &str, spec: &QuerySpec, options: &JudgeOptions) -> Verdict {
        let snapshot = self.snapshot.load();
        let exact = exact_hits(&snapshot, &QueryKeys::new(raw.trim()), usize::MAX);
        if !exact.is_empty() {
            let hit = exact
                .iter()
                .find(|hit| hit.id.eq_ignore_ascii_case(target));
            let Some(hit) = hit else {
                return Verdict::Wrong;
            };
            if fold_key(raw.trim()) == fold_key(target) {
                return Verdict::Correct(JudgeVia::Id);
            }
            return Verdict::Correct(match hit.field {
                Field::Title => JudgeVia::Title,
                _ => JudgeVia::Alias,
            });
        }
        let parsed = parse_query(raw, spec);
        let keys = QueryKeys::new(&parsed.text);
        if keys.is_empty() {
            return Verdict::Wrong;
        }
        if fold_key(&parsed.text) == fold_key(target) {
            return Verdict::Correct(JudgeVia::Id);
        }
        let Some(song) = snapshot.song(target) else {
            return Verdict::Unknown;
        };
        for field in &song.fields {
            if field.kind.is_strong() && (keys.fold == field.fold || keys.cjk == field.cjk) {
                return Verdict::Correct(match field.kind {
                    Field::Title => JudgeVia::Title,
                    _ => JudgeVia::Alias,
                });
            }
        }
        if keys.pinyin_runes >= PINYIN_MIN_LEN
            && !keys.pinyin.is_empty()
            && song
                .fields
                .iter()
                .any(|field| field.kind.is_strong() && field.pinyin == keys.pinyin)
        {
            return Verdict::Correct(JudgeVia::Pinyin);
        }
        if keys.runes >= INITIALS_MIN_LEN
            && !keys.fold.is_empty()
            && song.fields.iter().any(|field| {
                field.kind.is_strong() && field.initials.iter().any(|value| value == &keys.fold)
            })
        {
            return Verdict::Correct(JudgeVia::Initials);
        }
        let cross_talk = snapshot.songs.iter().any(|other| {
            !other.card.id.eq_ignore_ascii_case(target)
                && other.fields.iter().any(|field| {
                    field.kind.is_strong() && (keys.fold == field.fold || keys.cjk == field.cjk)
                })
        });
        if cross_talk || keys.is_single_ascii() {
            return Verdict::Wrong;
        }
        let engine = self.options_for(MatchProfile::Entertainment);
        let scanned = self.scan(&snapshot, &keys, Scope::StrongOnly, &engine);
        if scanned.ambiguity > options.ambiguity_max {
            return Verdict::Wrong;
        }
        let target_hit = scanned
            .hits
            .iter()
            .find(|hit| hit.id.eq_ignore_ascii_case(target));
        if target_hit.is_some_and(|hit| matches!(hit.tier, Tier::Prefix | Tier::Contains)) {
            return Verdict::Correct(JudgeVia::Fuzzy);
        }
        let Some(target_hit) = target_hit else {
            return Verdict::Wrong;
        };
        if target_hit.score < options.tau {
            return Verdict::Unknown;
        }
        let best = scanned.hits.first().map(|hit| hit.score).unwrap_or(0.0);
        match best - target_hit.score > options.margin {
            true => Verdict::Wrong,
            false => Verdict::Correct(JudgeVia::Fuzzy),
        }
    }
}

fn score_field(
    keys: &QueryKeys,
    self_score: u16,
    pattern: Utf32Str<'_>,
    field: &FieldEntry,
    probe: &mut Probe,
    options: &EngineOptions,
) -> Option<(f32, Tier)> {
    let budget = edit_budget(keys.runes.max(field.runes).max(3), options.profile).max(2);
    if !mask_near(keys.mask_cjk, field.mask_cjk, budget)
        && !mask_near(keys.mask_fold, field.mask_fold, budget)
        && !mask_near(keys.mask_pinyin, field.mask_pinyin, budget)
    {
        return None;
    }
    if !keys.fold.is_empty() && keys.fold == field.fold {
        return Some((1.0, Tier::Exact));
    }
    if !keys.cjk.is_empty() && keys.cjk == field.cjk {
        return Some((1.0, Tier::Exact));
    }
    if keys.pinyin_runes >= PINYIN_MIN_LEN
        && !keys.pinyin.is_empty()
        && keys.pinyin == field.pinyin
    {
        return Some((0.97, Tier::Key));
    }
    if keys.runes >= INITIALS_MIN_LEN
        && !keys.fold.is_empty()
        && field.initials.iter().any(|value| value == &keys.fold)
    {
        return Some((0.95, Tier::Key));
    }
    let coverage = coverage_of(keys.runes, field.runes);
    if !keys.cjk.is_empty() && field.cjk.starts_with(&keys.cjk) {
        return Some((0.90 + 0.09 * coverage, Tier::Prefix));
    }
    if !keys.fold.is_empty() && field.fold.starts_with(&keys.fold) {
        return Some((0.90 + 0.09 * coverage, Tier::Prefix));
    }
    if keys.pinyin_runes >= PINYIN_TEXT_MIN_LEN
        && !keys.pinyin.is_empty()
        && field.pinyin.starts_with(&keys.pinyin)
    {
        let span = coverage_of(keys.pinyin_runes, field.pinyin_runes);
        return Some((0.88 + 0.08 * span, Tier::Prefix));
    }
    if keys.runes >= INITIALS_MIN_LEN
        && !keys.fold.is_empty()
        && field
            .initials
            .iter()
            .any(|value| value.starts_with(&keys.fold))
    {
        return Some((0.87, Tier::Prefix));
    }
    if !keys.cjk.is_empty()
        && keys.cjk.starts_with(&field.cjk)
        && field.runes >= reverse_min(&field.cjk)
    {
        let reverse = coverage_of(field.runes, keys.runes);
        if reverse >= REVERSE_MIN_COVERAGE {
            return Some((0.86 + 0.08 * reverse, Tier::Prefix));
        }
    }
    if !keys.fold.is_empty()
        && keys.fold.starts_with(&field.fold)
        && field.runes >= reverse_min(&field.fold)
    {
        let reverse = coverage_of(field.runes, keys.runes);
        if reverse >= REVERSE_MIN_COVERAGE {
            return Some((0.86 + 0.08 * reverse, Tier::Prefix));
        }
    }
    if !keys.cjk.is_empty() && field.cjk.contains(&keys.cjk) {
        return Some((0.80 + 0.09 * coverage, Tier::Contains));
    }
    if !keys.fold.is_empty() && field.fold.contains(&keys.fold) {
        return Some((0.80 + 0.09 * coverage, Tier::Contains));
    }
    if keys.pinyin_runes >= PINYIN_TEXT_MIN_LEN
        && !keys.pinyin.is_empty()
        && field.pinyin.contains(&keys.pinyin)
    {
        let span = coverage_of(keys.pinyin_runes, field.pinyin_runes);
        return Some((0.80 + 0.08 * span, Tier::Contains));
    }
    let fuzzy = fuzzy_score(keys, self_score, pattern, field, probe, options)?;
    Some((fuzzy, Tier::Fuzzy))
}

fn mask_of(text: &str) -> u64 {
    let mut mask = 0u64;
    for ch in text.chars() {
        mask |= 1u64 << ((ch as u32) & 63);
    }
    mask
}

fn mask_overlap(query: u64, target: u64) -> bool {
    query & !target == 0 || target & !query == 0
}

fn mask_near(query: u64, target: u64, budget: usize) -> bool {
    mask_overlap(query, target) || (query ^ target).count_ones() as usize <= budget
}

fn reverse_min(field: &str) -> usize {
    match field.chars().next() {
        Some(ch) if !ch.is_ascii() => REVERSE_MIN_NARROW,
        _ => REVERSE_MIN_ASCII,
    }
}

fn coverage_of(query: usize, target: usize) -> f32 {
    if target == 0 || query == 0 {
        return 0.0;
    }
    (query as f32 / target as f32).min(1.0)
}

fn edit_budget(longest: usize, profile: MatchProfile) -> usize {
    if longest == 0 {
        return 0;
    }
    match profile {
        MatchProfile::Lookup => match longest {
            0..=4 => 1,
            5..=9 => 2,
            _ => (longest / 3).min(5),
        },
        MatchProfile::Entertainment => match longest {
            0..=2 => 0,
            3..=5 => 1,
            6..=8 => 2,
            9..=12 => 3,
            _ => (longest * 35 / 100).min(5),
        },
    }
}

fn bounded_similarity<I1, I2>(left: I1, right: I2, budget: usize, longest: usize) -> Option<f32>
where
    I1: IntoIterator<Item = char>,
    I1::IntoIter: DoubleEndedIterator + Clone,
    I2: IntoIterator<Item = char>,
    I2::IntoIter: DoubleEndedIterator + Clone,
{
    if budget == 0 || longest == 0 {
        return None;
    }
    let args = Args::<usize, _>::default().score_cutoff(budget);
    let distance = damerau_levenshtein::distance_with_args(left, right, &args)?;
    Some(1.0 - distance as f32 / longest as f32)
}

fn fuzzy_score(
    keys: &QueryKeys,
    self_score: u16,
    pattern: Utf32Str<'_>,
    field: &FieldEntry,
    probe: &mut Probe,
    options: &EngineOptions,
) -> Option<f32> {
    let mut best = 0.0f32;
    let char_longest = keys.runes.max(field.runes);
    let char_shortest = keys.runes.min(field.runes);
    if char_shortest > 0 && char_longest <= char_shortest * 2 {
        if let Some(score) = bounded_similarity(
            keys.chars.iter().copied(),
            field.chars.iter().copied(),
            edit_budget(char_longest, options.profile),
            char_longest,
        ) {
            best = best.max(score);
        }
    }
    let pinyin_longest = keys.pinyin_runes.max(field.pinyin_runes);
    let pinyin_shortest = keys.pinyin_runes.min(field.pinyin_runes);
    if keys.pinyin_runes >= PINYIN_TEXT_MIN_LEN
        && pinyin_shortest > 0
        && pinyin_longest <= pinyin_shortest * 2
    {
        if let Some(score) = bounded_similarity(
            keys.pinyin.chars(),
            field.pinyin.chars(),
            edit_budget(pinyin_longest, options.profile),
            pinyin_longest,
        ) {
            best = best.max(score);
        }
    }
    if let Some(score) = nucleo_ratio(keys, self_score, pattern, field, probe) {
        best = best.max(score);
    }
    match best > 0.0 {
        true => Some(FUZZY_BASE + FUZZY_SPAN * best),
        false => None,
    }
}

fn nucleo_ratio(
    keys: &QueryKeys,
    self_score: u16,
    pattern: Utf32Str<'_>,
    field: &FieldEntry,
    probe: &mut Probe,
) -> Option<f32> {
    if self_score == 0 || keys.runes < NUCLEO_MIN_RUNES || keys.cjk.is_empty() {
        return None;
    }
    if !subsequence_of(keys.cjk.as_str(), field.cjk.as_str()) {
        return None;
    }
    probe.hay.clear();
    probe.indices.clear();
    let target = Utf32Str::new(&field.cjk, &mut probe.hay);
    let score = probe
        .matcher
        .fuzzy_indices(target, pattern, &mut probe.indices)?;
    if scattered(keys, &probe.indices) {
        return None;
    }
    Some(score as f32 / self_score as f32)
}

fn scattered(keys: &QueryKeys, indices: &[u32]) -> bool {
    if !keys.chars.iter().all(char::is_ascii) {
        return false;
    }
    let need = (keys.runes * 3).div_ceil(5).max(2);
    let mut run = 0_usize;
    let mut longest = 0_usize;
    let mut previous: Option<u32> = None;
    for at in indices {
        run = match previous {
            Some(last) if *at == last + 1 => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(*at);
    }
    longest < need
}

fn subsequence_of(needle: &str, hay: &str) -> bool {
    let mut rest = hay.chars();
    'outer: for want in needle.chars() {
        for have in rest.by_ref() {
            if have == want || have.eq_ignore_ascii_case(&want) {
                continue 'outer;
            }
        }
        return false;
    }
    true
}

fn exact_hits(snapshot: &Snapshot, keys: &QueryKeys, limit: usize) -> Vec<Hit> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mut indices: Vec<usize> = Vec::new();
    if !keys.fold.is_empty() {
        if let Some(list) = snapshot.exact_fold.get(&keys.fold) {
            indices.extend_from_slice(list);
        }
    }
    if !keys.cjk.is_empty() {
        if let Some(list) = snapshot.exact_cjk.get(&keys.cjk) {
            indices.extend_from_slice(list);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    let mut hits: Vec<Hit> = Vec::with_capacity(indices.len());
    for index in indices {
        let song = &snapshot.songs[index];
        let matched = song.fields.iter().find(|field| {
            field.kind.is_strong()
                && ((!keys.fold.is_empty() && keys.fold == field.fold)
                    || (!keys.cjk.is_empty() && keys.cjk == field.cjk))
        });
        let Some(field) = matched else {
            continue;
        };
        hits.push(Hit {
            id: song.card.id.clone(),
            title: song.card.title.clone(),
            score: 1.0,
            tier: Tier::Exact,
            field: field.kind,
            coverage: 1.0,
        });
    }
    hits.sort_by(|left, right| left.title.cmp(&right.title).then_with(|| left.id.cmp(&right.id)));
    hits.truncate(limit.max(1));
    hits
}

fn push_exact(map: &mut HashMap<String, Vec<usize>>, key: &str, index: usize) {
    let list = map.entry(key.to_string()).or_default();
    if list.last().copied() != Some(index) {
        list.push(index);
    }
}

fn decide(hits: &[Hit], query: &str, options: &EngineOptions) -> Match {
    let label = query.trim().to_string();
    let Some(best) = hits.first() else {
        return Match::NotFound { query: label };
    };
    if best.tier == Tier::Exact && best.field.is_strong() {
        let rival = hits.iter().skip(1).find(|hit| {
            hit.tier == Tier::Exact && hit.field.is_strong() && hit.id != best.id
        });
        if rival.is_none() {
            return Match::Exact(best.clone());
        }
    }
    let second = hits
        .iter()
        .skip(1)
        .find(|hit| hit.id != best.id)
        .map(|hit| hit.score)
        .unwrap_or(0.0);
    if best.field.is_strong()
        && best.coverage >= options.auto_min_coverage
        && best.score >= options.tau_auto
        && best.score - second >= options.margin_auto
    {
        return Match::AutoSelected(best.clone());
    }
    if best.score >= options.tau_ambiguous {
        let floor = (best.score - options.ambiguous_window)
            .max(options.floor_ambiguous)
            .min(best.score);
        let mut kept: Vec<Hit> = hits
            .iter()
            .take_while(|hit| hit.score >= floor)
            .take(options.top_k.max(1))
            .cloned()
            .collect();
        if kept.len() == 1 {
            return Match::AutoSelected(kept.swap_remove(0));
        }
        return Match::Ambiguous {
            query: label,
            hits: kept,
        };
    }
    let suggestions: Vec<Hit> = hits
        .iter()
        .take_while(|hit| hit.score >= options.suggest_floor)
        .take(options.suggest_k)
        .cloned()
        .collect();
    if suggestions.is_empty() {
        return Match::NotFound { query: label };
    }
    Match::Suggested {
        query: label,
        hits: suggestions,
    }
}
