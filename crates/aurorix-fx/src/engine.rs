use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{
    CropBox, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, SrcCropping,
};
use rand::{rngs::StdRng, Rng, SeedableRng};

use crate::effect::Effect;
use crate::fx::point::PointPlan;
use crate::fx::util::box_blur;
use crate::fx::point;
use crate::plate::{Canvas, Plate};
use crate::recipe::Recipe;
use crate::timeline::Stage;

pub const CENTER_SALT: u64 = 0x5EED_2A17_C0FF_EE11;

pub const FX_SALT: u64 = 0x1BAD_5EED_0F1C_E5A3;

pub const ZOOM_ALGORITHM: ResizeAlg = ResizeAlg::Interpolation(FilterType::Bilinear);

pub const BLOCK_ALGORITHM: ResizeAlg = ResizeAlg::Interpolation(FilterType::Bilinear);

pub const BLUR_RADIUS_SCALE: f64 = 12.0;

pub const BLOCK_SCALE: f64 = 14.0;

pub const CLARITY_SCALE: f64 = 0.5;

pub const MIN_BLOCK_SIDE: usize = 8;

pub const MIN_ZOOM: f64 = 0.04;

pub const MIN_SOFTEN_RATIO: f64 = 1.2;

pub const CLARITY_FORWARD_BASE: f64 = 0.42;

pub const SPOTLIGHT_ZOOM_BOOST: f64 = 1.18;

pub const SPOTLIGHT_ZOOM_CAP: f64 = 0.42;

pub const SOFTEN_LOW_RADIUS: f64 = 2.6;

pub fn fragment_center(seed: u64) -> (f64, f64) {
    let mut rng = StdRng::seed_from_u64(seed ^ CENTER_SALT);
    (
        0.28 + 0.44 * rng.gen::<f64>(),
        0.28 + 0.44 * rng.gen::<f64>(),
    )
}

pub fn crop_box(w: usize, h: usize, zoom: f64, seed: u64) -> CropBox {
    let reveal = zoom.clamp(MIN_ZOOM, 1.0);
    if reveal >= 1.0 {
        return CropBox {
            left: 0.0,
            top: 0.0,
            width: w as f64,
            height: h as f64,
        };
    }
    let (cx, cy) = fragment_center(seed);
    let left = (cx - reveal / 2.0).clamp(0.0, 1.0 - reveal);
    let top = (cy - reveal / 2.0).clamp(0.0, 1.0 - reveal);
    CropBox {
        left: (left * w as f64).trunc(),
        top: (top * h as f64).trunc(),
        width: (reveal * w as f64).round().max(1.0),
        height: (reveal * h as f64).round().max(1.0),
    }
}

fn resize_plate(
    resizer: &mut Resizer,
    src: &Plate,
    dst: &mut Plate,
    algorithm: ResizeAlg,
    cropping: SrcCropping,
) -> bool {
    if src.is_empty() || dst.is_empty() {
        return false;
    }
    let Ok(source) = ImageRef::new(src.w as u32, src.h as u32, &src.px, PixelType::U8x4) else {
        return false;
    };
    let Ok(mut target) = Image::from_slice_u8(dst.w as u32, dst.h as u32, &mut dst.px, PixelType::U8x4)
    else {
        return false;
    };
    let options = ResizeOptions {
        algorithm,
        cropping,
        mul_div_alpha: false,
    };
    resizer.resize(&source, &mut target, Some(&options)).is_ok()
}

pub struct Engine {
    resizer: Resizer,
    canvas: Canvas,
    scratch: Plate,
    rng: StdRng,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            resizer: Resizer::new(),
            canvas: Canvas::new(0, 0),
            scratch: Plate::new(0, 0),
            rng: StdRng::seed_from_u64(0),
        }
    }

    pub fn dims(&self) -> (usize, usize) {
        self.canvas.dims()
    }

    pub fn render(&mut self, art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) -> &Plate {
        self.reserve(art.w, art.h);
        self.rng = StdRng::seed_from_u64(seed ^ FX_SALT);
        if art.is_empty() {
            return self.canvas.front();
        }
        self.crop(art, recipe, stage, seed);
        let base = base_amount(recipe, stage);
        self.soften(base);
        let mut plan = PointPlan::default();
        plan.clarity = (1.0 - CLARITY_SCALE * base).max(0.0);
        let layers = [
            Some((recipe.hero, stage.hero)),
            recipe.complement.map(|effect| (effect, stage.accent)),
            Some((recipe.texture, stage.texture)),
        ];
        for layer in layers.into_iter().flatten() {
            let (effect, strength) = layer;
            if strength <= 0.0 {
                continue;
            }
            if effect.in_point_pipeline() {
                plan.with_effect(effect, strength, &mut self.rng, art.w);
            } else {
                crate::fx::apply(effect, &mut self.canvas, strength, &mut self.rng);
            }
        }
        plan.set_grain(base, &mut self.rng, art.w, art.h);
        if !plan.is_empty() {
            {
                let (src, dst) = self.canvas.split();
                point::apply(src, dst, &plan);
            }
            self.canvas.swap();
        }
        self.canvas.front()
    }

    pub fn reveal(&mut self, art: &Plate) -> &Plate {
        self.reserve(art.w, art.h);
        self.canvas.seed(art);
        self.canvas.front()
    }

    fn reserve(&mut self, w: usize, h: usize) {
        self.canvas.ensure(w, h);
    }

    fn crop(&mut self, art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) {
        let zoom = crop_zoom(recipe, stage);
        if zoom >= 1.0 {
            self.canvas.seed(art);
            return;
        }
        let cropping = SrcCropping::Crop(crop_box(art.w, art.h, zoom, seed));
        let done = {
            let Self {
                resizer,
                canvas,
                scratch: _,
                rng: _,
            } = self;
            let dst = canvas.back();
            dst.resize_to(art.w, art.h);
            resize_plate(resizer, art, dst, ZOOM_ALGORITHM, cropping)
        };
        if done {
            self.canvas.swap();
        } else {
            self.canvas.seed(art);
        }
    }

    fn soften(&mut self, amount: f64) {
        let amount = amount.max(0.0);
        let ratio = BLOCK_SCALE * amount;
        let (w, h) = self.canvas.dims();
        if ratio < MIN_SOFTEN_RATIO || w < MIN_BLOCK_SIDE || h < MIN_BLOCK_SIDE {
            self.blur(amount);
            return;
        }
        let scale = 1.0 / (1.0 + ratio);
        let sw = ((w as f64 * scale).round() as usize).max(MIN_BLOCK_SIDE);
        let sh = ((h as f64 * scale).round() as usize).max(MIN_BLOCK_SIDE);
        if sw >= w && sh >= h {
            self.blur(amount);
            return;
        }
        self.scratch.resize_to(sw, sh);
        let downscaled = {
            let Self {
                resizer,
                canvas,
                scratch,
                rng: _,
            } = self;
            resize_plate(resizer, canvas.front(), scratch, BLOCK_ALGORITHM, SrcCropping::None)
        };
        if !downscaled {
            self.blur(amount);
            return;
        }
        let low_radius = (SOFTEN_LOW_RADIUS * amount + 0.5) as usize;
        if low_radius >= 1 {
            box_blur(&mut self.scratch, low_radius);
        }
        let upscaled = {
            let Self {
                resizer,
                canvas,
                scratch,
                rng: _,
            } = self;
            let small = &*scratch;
            let dst = canvas.back();
            dst.resize_to(w, h);
            resize_plate(resizer, small, dst, BLOCK_ALGORITHM, SrcCropping::None)
        };
        if upscaled {
            self.canvas.swap();
        } else {
            self.blur(amount);
        }
    }

    fn blur(&mut self, amount: f64) {
        let radius = (BLUR_RADIUS_SCALE * amount + 0.5) as usize;
        if radius < 2 {
            return;
        }
        {
            let (src, dst) = self.canvas.split();
            dst.copy_from(src);
        }
        box_blur(self.canvas.back(), radius);
        self.canvas.swap();
    }
}

pub fn base_amount(recipe: &Recipe, stage: &Stage) -> f64 {
    if recipe.hero.clarity_forward() {
        stage.amount * CLARITY_FORWARD_BASE
    } else {
        stage.amount
    }
}

pub fn crop_zoom(recipe: &Recipe, stage: &Stage) -> f64 {
    if recipe.hero == Effect::Spotlight {
        (stage.zoom * SPOTLIGHT_ZOOM_BOOST).min(SPOTLIGHT_ZOOM_CAP)
    } else {
        stage.zoom
    }
}
