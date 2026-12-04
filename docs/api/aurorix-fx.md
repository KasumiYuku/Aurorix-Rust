# aurorix-fx API 索引

> 本文件由 `cargo run -p xtask -- gen-api` 从源码生成，请勿手改。完整签名与泛型约束用 `cargo doc --workspace --no-deps --open` 查看。

## `src/effect.rs`

- `pub enum Category`
- `impl Category`
  - `pub fn label(self) -> &'static str`
- `pub enum Effect`
- `pub const EFFECT_COUNT: usize = 23`
- `impl Effect`
  - `pub const ALL: [Effect; EFFECT_COUNT] = [`
  - `pub fn code(self) -> &'static str`
  - `pub fn name_zh(self) -> &'static str`
  - `pub fn category(self) -> Category`
  - `pub fn weight(self) -> f64`
  - `pub fn clarity_forward(self) -> bool`
  - `pub fn in_point_pipeline(self) -> bool`
  - `pub fn conflicts_with(self, other: Effect) -> bool`
- `pub fn conflicts(recipe: &[Effect]) -> bool`

## `src/engine.rs`

- `pub const CENTER_SALT: u64 = 0x5EED_2A17_C0FF_EE11`
- `pub const FX_SALT: u64 = 0x1BAD_5EED_0F1C_E5A3`
- `pub const ZOOM_ALGORITHM: ResizeAlg = ResizeAlg::Interpolation(FilterType::Bilinear)`
- `pub const BLOCK_ALGORITHM: ResizeAlg = ResizeAlg::Interpolation(FilterType::Bilinear)`
- `pub const BLUR_RADIUS_SCALE: f64 = 12.0`
- `pub const BLOCK_SCALE: f64 = 14.0`
- `pub const CLARITY_SCALE: f64 = 0.5`
- `pub const MIN_BLOCK_SIDE: usize = 8`
- `pub const MIN_ZOOM: f64 = 0.04`
- `pub const MIN_SOFTEN_RATIO: f64 = 1.2`
- `pub const CLARITY_FORWARD_BASE: f64 = 0.42`
- `pub const SPOTLIGHT_ZOOM_BOOST: f64 = 1.18`
- `pub const SPOTLIGHT_ZOOM_CAP: f64 = 0.42`
- `pub const SOFTEN_LOW_RADIUS: f64 = 2.6`
- `pub fn fragment_center(seed: u64) -> (f64, f64)`
- `pub fn crop_box(w: usize, h: usize, zoom: f64, seed: u64) -> CropBox`
- `pub struct Engine`
- `impl Engine`
  - `pub fn new() -> Self`
  - `pub fn dims(&self) -> (usize, usize)`
  - `pub fn render(&mut self, art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) -> &Plate`
  - `pub fn reveal(&mut self, art: &Plate) -> &Plate`
- `pub fn base_amount(recipe: &Recipe, stage: &Stage) -> f64`
- `pub fn crop_zoom(recipe: &Recipe, stage: &Stage) -> f64`

## `src/fx/mod.rs`

- `pub fn apply(effect: Effect, canvas: &mut Canvas, amount: f64, rng: &mut StdRng)`

## `src/fx/point.rs`

- `pub const BAYER4: [[f64; 4]; 4] = [`
- `pub const DUOTONE_PALETTES: [([f32; 3], [f32; 3]); 4] = [`
- `pub struct Scanline`
- `pub struct Grain`
- `pub struct PointPlan`
- `impl PointPlan`
  - `pub fn is_empty(&self) -> bool`
  - `pub fn with_effect(&mut self, effect: Effect, amount: f64, rng: &mut StdRng, w: usize)`
  - `pub fn set_grain(&mut self, amount: f64, rng: &mut StdRng, w: usize, h: usize)`
- `pub fn apply(src: &Plate, dst: &mut Plate, plan: &PointPlan)`

## `src/fx/spatial.rs`

- `pub const PALETTE_CENTERS: usize = 8`
- `pub const PALETTE_SAMPLES: usize = 2048`
- `pub const PALETTE_ROUNDS: usize = 4`
- `pub const CHART_KEEP: f64 = 0.16`
- `pub const CHART_REVEAL: f64 = 0.62`
- `pub const RADIAL_LUT: usize = 1024`
- `pub const SPOTLIGHT_BUDGET: f64 = 0.12`
- `pub const SPOTLIGHT_EDGE: f64 = 1.5`
- `pub fn warp(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn polar(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn twirl(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn mirror(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn slice(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn tile_shuffle(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn spotlight(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn dominant(src: &Plate, rng: &mut StdRng) -> Vec<[u8; 3]>`
- `pub fn palette(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn prism_echo(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn glitch(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn outline(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn bloom(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn chart(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn voronoi(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub const NEON_DARK: u32 = 54`
- `pub const NEON_DARK_BLUE: u32 = 61`
- `pub const NEON_FLOOR: u32 = 18`
- `pub const NEON_TARGET_MEAN: f64 = 48.0`
- `pub const NEON_BOOST_MAX: f64 = 14.0`
- `pub fn neon_edge(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn mosaic(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn halftone(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`
- `pub fn pixel_sort(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng)`

## `src/fx/util.rs`

- `pub fn clamp8(value: f64) -> u8`
- `pub fn luma(color: [u8; 4]) -> f64`
- `pub fn scale_i(value: i64, amount: f64) -> i64`
- `pub fn shift(x: usize, delta: i64, limit: usize) -> usize`
- `pub fn blend(base: [u8; 4], top: [u8; 4], t: f64) -> [u8; 4]`
- `pub fn gray_of(src: &Plate) -> Vec<u8>`
- `pub fn block_avg(src: &Plate, x0: usize, y0: usize, w: usize, h: usize) -> [u8; 4]`
- `pub fn box_blur(plate: &mut Plate, radius: usize)`
- `pub fn shuffle_permutation(rng: &mut StdRngSource, len: usize) -> Vec<usize>`
- `pub type StdRngSource = rand::rngs::StdRng`
- `pub trait Pick`
- `pub fn blur_u8(buf: &mut [u8], w: usize, h: usize, radius: usize)`

## `src/lib.rs`

- `pub use effect::{Category, Effect, EFFECT_COUNT}`
- `pub use engine::{base_amount, crop_box, crop_zoom, fragment_center, Engine}`
- `pub use fx::point::PointPlan`
- `pub use plate::{Canvas, Plate}`
- `pub use pool::EnginePool`
- `pub use recipe::{compose, variants, Recipe, BUDGET}`
- `pub use timeline::{reveal, stage, timeline, Phase, Stage, STEPS}`

## `src/plate.rs`

- `pub const CHANNELS: usize = 4`
- `pub struct Plate`
- `impl Plate`
  - `pub fn new(w: usize, h: usize) -> Self`
  - `pub fn filled(w: usize, h: usize, color: [u8; 4]) -> Self`
  - `pub fn from_rgba(w: usize, h: usize, px: Vec<u8>) -> Self`
  - `pub fn is_empty(&self) -> bool`
  - `pub fn len(&self) -> usize`
  - `pub fn aspect(&self) -> f64`
  - `pub fn clear(&mut self, color: [u8; 4])`
  - `pub fn resize_to(&mut self, w: usize, h: usize)`
  - `pub fn copy_from(&mut self, other: &Plate)`
  - `pub fn at(&self, x: usize, y: usize) -> [u8; 4]`
  - `pub fn put(&mut self, x: usize, y: usize, color: [u8; 4])`
  - `pub fn put_rgb(&mut self, x: usize, y: usize, r: u8, g: u8, b: u8)`
  - `pub fn sample(&self, fx: f64, fy: f64) -> [u8; 4]`
  - `pub fn row(&self, y: usize) -> &[u8]`
  - `pub fn row_mut(&mut self, y: usize) -> &mut [u8]`
- `pub struct Canvas`
- `impl Canvas`
  - `pub fn new(w: usize, h: usize) -> Self`
  - `pub fn dims(&self) -> (usize, usize)`
  - `pub fn ensure(&mut self, w: usize, h: usize)`
  - `pub fn front(&self) -> &Plate`
  - `pub fn back(&mut self) -> &mut Plate`
  - `pub fn split(&mut self) -> (&Plate, &mut Plate)`
  - `pub fn swap(&mut self)`
  - `pub fn seed(&mut self, source: &Plate)`
  - `pub fn take(self) -> Plate`

## `src/pool.rs`

- `pub const POOL_CAP: usize = 4`
- `pub struct EnginePool`
- `impl EnginePool`
  - `pub fn new() -> Self`
  - `pub fn idle_count(&self) -> usize`
  - `pub fn with<R>(&self, paint: impl FnOnce(&mut Engine) -> R) -> R`

## `src/recipe.rs`

- `pub const BUDGET: f64 = 2.05`
- `pub const HERO_MIN_WEIGHT: f64 = 0.55`
- `pub const RECIPE_SALT: u64 = 0xA17C_0FF5_EED2_1B3D`
- `pub struct Recipe`
- `impl Recipe`
  - `pub fn weight(&self) -> f64`
  - `pub fn effects(&self) -> Vec<Effect>`
  - `pub fn codes(&self) -> String`
  - `pub fn names_zh(&self) -> String`
  - `pub fn is_valid(&self) -> bool`
- `pub fn heroes() -> Vec<Effect>`
- `pub fn textures() -> Vec<Effect>`
- `pub fn variants() -> Vec<Recipe>`
- `pub fn compose(seed: u64) -> Recipe`

## `src/timeline.rs`

- `pub const STEPS: usize = 15`
- `pub const ZOOM_FROM: f64 = 0.22`
- `pub const ZOOM_TO: f64 = 0.90`
- `pub const AMOUNT_FROM: f64 = 0.86`
- `pub const AMOUNT_TO: f64 = 0.06`
- `pub const HERO_HOLD: usize = 7`
- `pub const HERO_OFF: usize = 10`
- `pub const ACCENT_HOLD: usize = 8`
- `pub const ACCENT_OFF: usize = 15`
- `pub const TEXTURE_HOLD: usize = 10`
- `pub const TEXTURE_OFF: usize = 15`
- `pub const TEXTURE_FLOOR: f64 = 0.08`
- `pub const ACCENT_FLOOR: f64 = 0.0`
- `pub const HERO_FLOOR: f64 = 0.0`
- `pub const TIMELINE_SALT: u64 = 0x7E11_3C05_5EED_9A41`
- `pub const JITTER_LOW: f64 = 0.72`
- `pub const JITTER_SPAN: f64 = 0.56`
- `pub enum Phase`
- `impl Phase`
  - `pub fn of(step: usize) -> Phase`
  - `pub fn label(self) -> &'static str`
- `pub struct Stage`
- `impl Stage`
  - `pub fn is_clean(&self) -> bool`
  - `pub fn blur_radius(&self) -> usize`
  - `pub fn block_ratio(&self) -> f64`
- `pub fn blur_radius_for(amount: f64) -> usize`
- `pub fn timeline(seed: u64) -> [Stage; STEPS]`
- `pub fn stage(seed: u64, step: usize) -> Stage`
- `pub fn reveal(step: usize) -> Stage`

