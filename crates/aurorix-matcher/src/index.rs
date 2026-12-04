use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rapidfuzz::distance::damerau_levenshtein::{self, Args};

use crate::card::{EngineOptions, SongCard};
use crate::judge::{JudgeOptions, JudgeVia, Verdict};
use crate::normalize::{cjk_key, fold_key, pinyin_keys, PinyinKeys};
use crate::query::{parse_query, QuerySpec, RawQuery};

pub const INITIALS_MIN_LEN: usize = 2;

pub const PINYIN_MIN_LEN: usize = 2;

const REVERSE_MIN_ASCII: usize = 4;

const REVERSE_MIN_NARROW: usize = 2;

const REVERSE_MIN_COVERAGE: f32 = 0.45;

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
    NotFound { query: String },
}

impl Match {
    pub fn hit(&self) -> Option<&Hit> {
        match self {
            Match::Exact(hit) | Match::AutoSelected(hit) => Some(hit),
            Match::Ambiguous { .. } | Match::NotFound { .. } => None,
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
    initials: Vec<String>,
}

#[derive(Debug)]
struct SongEntry {
    card: SongCard,
    fields: Vec<FieldEntry>,
}

#[derive(Debug, Default)]
struct Snapshot {
    songs: Vec<SongEntry>,
    by_fold: HashMap<String, Vec<u32>>,
    by_cjk: HashMap<String, Vec<u32>>,
    by_pinyin: HashMap<String, Vec<u32>>,
    by_initials: HashMap<String, Vec<u32>>,
    fields: usize,
}

impl Snapshot {
    fn build(cards: impl IntoIterator<Item = SongCard>) -> Self {
        let mut snapshot = Snapshot::default();
        for card in cards {
            let index = snapshot.songs.len() as u32;
            let mut fields: Vec<FieldEntry> = Vec::with_capacity(2 + card.aliases.len());
            let mut push = |kind: Field, text: &str| {
                if let Some(entry) = field_entry(kind, text) {
                    fields.push(entry);
                }
            };
            push(Field::Title, card.title.as_str());
            for alias in &card.aliases {
                push(Field::Alias, alias.as_str());
            }
            push(Field::Artist, card.artist.as_str());
            push(Field::Pack, card.pack.as_str());
            snapshot.fields += fields.len();
            for entry in &fields {
                index_key(&mut snapshot.by_fold, &entry.fold, index);
                index_key(&mut snapshot.by_cjk, &entry.cjk, index);
                index_key(&mut snapshot.by_pinyin, &entry.pinyin, index);
                for initials in &entry.initials {
                    index_key(&mut snapshot.by_initials, initials, index);
                }
            }
            snapshot.songs.push(SongEntry { card, fields });
        }
        snapshot
    }
}

fn index_key(map: &mut HashMap<String, Vec<u32>>, key: &str, index: u32) {
    if key.is_empty() {
        return;
    }
    let slot = map.entry(key.to_string()).or_default();
    if slot.last() != Some(&index) {
        slot.push(index);
    }
}

fn field_entry(kind: Field, text: &str) -> Option<FieldEntry> {
    let fold = fold_key(text);
    let cjk = cjk_key(text);
    if fold.is_empty() && cjk.is_empty() {
        return None;
    }
    let keys: PinyinKeys = pinyin_keys(text);
    Some(FieldEntry {
        kind,
        chars: cjk.chars().collect(),
        runes: cjk.chars().count(),
        fold,
        cjk,
        pinyin: keys.full,
        initials: keys.initials,
    })
}

#[derive(Debug, Clone, Default)]
struct QueryKeys {
    fold: String,
    cjk: String,
    chars: Vec<char>,
    runes: usize,
    pinyin: String,
    self_score: u16,
}

impl QueryKeys {
    fn new(text: &str) -> Self {
        let keys = pinyin_keys(text);
        let cjk = cjk_key(text);
        let chars: Vec<char> = cjk.chars().collect();
        Self {
            fold: fold_key(text),
            runes: chars.len(),
            chars,
            cjk,
            pinyin: keys.full,
            self_score: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.chars.is_empty() && self.pinyin.is_empty() && self.fold.is_empty()
    }

    fn meets(&self, minimum: usize) -> bool {
        self.runes >= minimum
    }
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
        let parsed = parse_query(raw, spec);
        let Some(first) = self.search_once(&parsed, limit) else {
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
        self.search_once(&bare, limit).unwrap_or(first)
    }

    fn search_once(&self, parsed: &RawQuery, limit: usize) -> Option<SearchResult> {
        let keys = QueryKeys::new(&parsed.text);
        if keys.is_empty() {
            return None;
        }
        let snapshot = self.snapshot.load();
        let mut hits = self.scan(&snapshot, &keys, Scope::All);
        let outcome = decide(hits.clone(), parsed.text.as_str(), &self.options);
        hits.truncate(limit.max(1));
        Some(SearchResult { outcome, hits })
    }

    pub fn query(&self, raw: &str, spec: &QuerySpec) -> Match {
        self.search(raw, spec, self.options.top_k).outcome
    }

    fn scan(&self, snapshot: &Snapshot, keys: &QueryKeys, scope: Scope) -> Vec<Hit> {
        let mut matcher = Matcher::new(Config::DEFAULT);
        let mut self_buf: Vec<char> = Vec::new();
        let self_score = {
            let needle = Utf32Str::new(&keys.cjk, &mut self_buf);
            matcher.fuzzy_match(needle, needle).unwrap_or(0)
        };
        let mut keys = keys.clone();
        keys.self_score = self_score;
        let mut hits: Vec<Hit> = Vec::with_capacity(snapshot.songs.len());
        for song in &snapshot.songs {
            let mut best: Option<(f32, Tier, Field, f32)> = None;
            for field in &song.fields {
                if scope == Scope::StrongOnly && !field.kind.is_strong() {
                    continue;
                }
                let Some((score, tier)) = score_field(&keys, field, &mut matcher, &self.options)
                else {
                    continue;
                };
                let floor = if field.kind.is_strong() {
                    1.0
                } else {
                    self.options.weak_bias
                };
                let weighted = score * floor;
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
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.title.cmp(&right.title))
                .then_with(|| left.id.cmp(&right.id))
        });
        hits
    }

    pub fn exact_candidates(&self, text: &str) -> Vec<String> {
        let snapshot = self.snapshot.load();
        let keys = QueryKeys::new(text);
        let mut ids: Vec<String> = Vec::new();
        for map in [&snapshot.by_fold, &snapshot.by_cjk] {
            let Some(entries) = map.get(&keys.fold).or_else(|| map.get(&keys.cjk)) else {
                continue;
            };
            for index in entries {
                if let Some(song) = snapshot.songs.get(*index as usize) {
                    if !ids.contains(&song.card.id) {
                        ids.push(song.card.id.clone());
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids
    }
}

fn score_field(
    keys: &QueryKeys,
    field: &FieldEntry,
    matcher: &mut Matcher,
    options: &EngineOptions,
) -> Option<(f32, Tier)> {
    if !keys.fold.is_empty() && keys.fold == field.fold {
        return Some((1.0, Tier::Exact));
    }
    if !keys.cjk.is_empty() && keys.cjk == field.cjk {
        return Some((1.0, Tier::Exact));
    }
    if keys.meets(PINYIN_MIN_LEN) && !keys.pinyin.is_empty() && keys.pinyin == field.pinyin {
        return Some((0.97, Tier::Key));
    }
    if keys.meets(INITIALS_MIN_LEN)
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
    let fuzzy = fuzzy_score(keys, field, matcher, options)?;
    Some((fuzzy, Tier::Fuzzy))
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

fn fuzzy_score(
    keys: &QueryKeys,
    field: &FieldEntry,
    matcher: &mut Matcher,
    options: &EngineOptions,
) -> Option<f32> {
    if !keys.meets(INITIALS_MIN_LEN) {
        return None;
    }
    let longest = keys.runes.max(field.runes);
    let shortest = keys.runes.min(field.runes);
    if shortest == 0 || longest > shortest * 2 {
        return None;
    }
    let similarity = damerau(keys, field, options.fuzzy_floor)?;
    let mut best = similarity;
    if let Some(nucleo) = nucleo_ratio(keys, field, matcher) {
        if nucleo > best {
            best = nucleo;
        }
    }
    if best < options.fuzzy_floor {
        return None;
    }
    let span = 1.0 - options.fuzzy_floor;
    let normalized = (best - options.fuzzy_floor) / span;
    Some(0.62 + 0.36 * normalized)
}

fn damerau(keys: &QueryKeys, field: &FieldEntry, floor: f32) -> Option<f32> {
    if field.chars.is_empty() || keys.chars.is_empty() {
        return None;
    }
    let cutoff = f64::from(floor);
    let args = Args::<f64, _>::default().score_cutoff(cutoff);
    let score = damerau_levenshtein::normalized_similarity_with_args(
        keys.chars.iter().copied(),
        field.chars.iter().copied(),
        &args,
    )?;
    Some(score as f32)
}

fn nucleo_ratio(keys: &QueryKeys, field: &FieldEntry, matcher: &mut Matcher) -> Option<f32> {
    if keys.self_score == 0 {
        return None;
    }
    let mut haystack: Vec<char> = Vec::new();
    let mut needle: Vec<char> = Vec::new();
    let hay = Utf32Str::new(&field.cjk, &mut haystack);
    let pattern = Utf32Str::new(&keys.cjk, &mut needle);
    let score = matcher.fuzzy_match(hay, pattern)?;
    Some(score as f32 / keys.self_score as f32)
}

fn decide(hits: Vec<Hit>, query: &str, options: &EngineOptions) -> Match {
    let label = query.trim().to_string();
    if hits.is_empty() {
        return Match::NotFound { query: label };
    }
    let best = &hits[0];
    if best.tier == Tier::Exact && best.field.is_strong() {
        let rival = hits
            .get(1)
            .filter(|hit| hit.tier == Tier::Exact && hit.field.is_strong());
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
        let floor = best.score * 0.9;
        let mut kept: Vec<Hit> = Vec::with_capacity(options.top_k.min(hits.len()));
        for hit in hits {
            if hit.score < floor || kept.len() >= options.top_k {
                break;
            }
            kept.push(hit);
        }
        return Match::Ambiguous {
            query: label,
            hits: kept,
        };
    }
    Match::NotFound { query: label }
}

impl Snapshot {
    fn song(&self, id: &str) -> Option<&SongEntry> {
        self.songs
            .iter()
            .find(|song| song.card.id.eq_ignore_ascii_case(id))
    }
}

impl SongIndex {
    pub fn judge(&self, raw: &str, target: &str, spec: &QuerySpec, options: &JudgeOptions) -> Verdict {
        let parsed = parse_query(raw, spec);
        let snapshot = self.snapshot.load();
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
        if !keys.meets(1) {
            return Verdict::Wrong;
        }
        for field in &song.fields {
            if !field.kind.is_strong() {
                continue;
            }
            if keys.fold == field.fold || keys.cjk == field.cjk {
                return Verdict::Correct(match field.kind {
                    Field::Title => JudgeVia::Title,
                    _ => JudgeVia::Alias,
                });
            }
        }
        if keys.meets(PINYIN_MIN_LEN) && !keys.pinyin.is_empty() {
            let hit = song
                .fields
                .iter()
                .any(|field| field.kind.is_strong() && field.pinyin == keys.pinyin);
            if hit {
                return Verdict::Correct(JudgeVia::Pinyin);
            }
        }
        if keys.meets(INITIALS_MIN_LEN) && !keys.fold.is_empty() {
            let hit = song.fields.iter().any(|field| {
                field.kind.is_strong() && field.initials.iter().any(|value| value == &keys.fold)
            });
            if hit {
                return Verdict::Correct(JudgeVia::Initials);
            }
        }
        if !keys.meets(options.min_len) {
            return Verdict::Wrong;
        }
        let hits = self.scan(&snapshot, &keys, Scope::StrongOnly);
        let Some(best) = hits.first() else {
            return Verdict::Unknown;
        };
        if best.score < self.options.tau_ambiguous {
            return Verdict::Unknown;
        }
        if !best.id.eq_ignore_ascii_case(target) || best.score < options.tau {
            return Verdict::Wrong;
        }
        let rival = hits
            .iter()
            .skip(1)
            .find(|hit| !hit.id.eq_ignore_ascii_case(target))
            .map(|hit| hit.score)
            .unwrap_or(0.0);
        if best.score - rival < options.margin {
            return Verdict::Wrong;
        }
        Verdict::Correct(JudgeVia::Fuzzy)
    }
}
