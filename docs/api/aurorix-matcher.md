# aurorix-matcher API 索引

> 本文件由 `cargo run -p xtask -- gen-api` 从源码生成，请勿手改。完整签名与泛型约束用 `cargo doc --workspace --no-deps --open` 查看。

## `src/card.rs`

- `pub struct SongCard`
- `impl SongCard`
  - `pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self`
  - `pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = String>) -> Self`
  - `pub fn with_artist(mut self, artist: impl Into<String>) -> Self`
  - `pub fn with_pack(mut self, pack: impl Into<String>) -> Self`
- `pub struct EngineOptions`

## `src/index.rs`

- `pub const INITIALS_MIN_LEN: usize = 2`
- `pub const PINYIN_MIN_LEN: usize = 2`
- `pub enum Field`
- `impl Field`
  - `pub fn is_strong(self) -> bool`
- `pub enum Tier`
- `pub struct Hit`
- `pub enum Match`
- `impl Match`
  - `pub fn hit(&self) -> Option<&Hit>`
  - `pub fn is_ambiguous(&self) -> bool`
  - `pub fn resolved_id(&self) -> Option<&str>`
- `pub struct SearchResult`
- `impl SearchResult`
  - `pub fn picked(&self) -> Option<&Hit>`
- `pub struct Stats`
- `impl Snapshot`
- `impl QueryKeys`
- `pub struct SongIndex`
- `impl SongIndex`
  - `pub fn new(cards: impl IntoIterator<Item = SongCard>) -> Self`
  - `pub fn with_options(cards: impl IntoIterator<Item = SongCard>, options: EngineOptions) -> Self`
  - `pub fn replace(&self, cards: impl IntoIterator<Item = SongCard>)`
  - `pub fn options(&self) -> EngineOptions`
  - `pub fn stats(&self) -> Stats`
  - `pub fn titles(&self) -> Vec<(String, String)>`
  - `pub fn search(&self, raw: &str, spec: &QuerySpec, limit: usize) -> SearchResult`
  - `pub fn query(&self, raw: &str, spec: &QuerySpec) -> Match`
  - `pub fn exact_candidates(&self, text: &str) -> Vec<String>`
- `impl Snapshot`
- `impl SongIndex`
  - `pub fn judge(&self, raw: &str, target: &str, spec: &QuerySpec, options: &JudgeOptions) -> Verdict`

## `src/judge.rs`

- `pub struct JudgeOptions`
- `pub enum JudgeVia`
- `pub enum Verdict`
- `impl Verdict`
  - `pub fn is_correct(self) -> bool`

## `src/lib.rs`

- `pub use card::{EngineOptions, SongCard}`
- `pub use index::{ Field, Hit, Match, SearchResult, SongIndex, Stats, Tier, INITIALS_MIN_LEN, PINYIN_MIN_LEN, }`
- `pub use judge::{JudgeOptions, JudgeVia, Verdict}`
- `pub use normalize::{ cjk_key, fold_key, pinyin_keys, to_traditional, PinyinKeys, MAX_INITIAL_VARIANTS, }`
- `pub use query::{parse_query, DifficultySpec, LevelSpec, QuerySpec, RawQuery}`

## `src/normalize.rs`

- `pub const MAX_INITIAL_VARIANTS: usize = 16`
- `pub fn fold_key(raw: &str) -> String`
- `pub fn cjk_key(raw: &str) -> String`
- `pub fn to_traditional(raw: &str) -> String`
- `pub struct PinyinKeys`
- `pub fn pinyin_keys(raw: &str) -> PinyinKeys`

## `src/query.rs`

- `pub struct DifficultySpec`
- `impl DifficultySpec`
  - `pub fn new(tokens: impl IntoIterator<Item = (String, String)>) -> Self`
  - `pub fn from_pairs(tokens: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self`
  - `pub fn canonical(&self, token: &str) -> Option<&str>`
  - `pub fn longest_token(&self) -> usize`
  - `pub fn is_empty(&self) -> bool`
- `pub struct LevelSpec`
- `impl LevelSpec`
  - `pub fn new(min: u16, max: u16) -> Self`
- `pub struct QuerySpec`
- `impl QuerySpec`
  - `pub fn new(difficulty: DifficultySpec, level: LevelSpec) -> Self`
  - `pub fn with_bounds(min: u16, max: u16) -> Self`
- `pub struct RawQuery`
- `impl RawQuery`
  - `pub fn is_bare(&self) -> bool`
- `pub fn parse_query(raw: &str, spec: &QuerySpec) -> RawQuery`

