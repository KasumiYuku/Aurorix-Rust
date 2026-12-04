pub mod point;
pub mod spatial;
pub mod util;

use rand::rngs::StdRng;

use crate::effect::Effect;
use crate::plate::Canvas;

pub fn apply(effect: Effect, canvas: &mut Canvas, amount: f64, rng: &mut StdRng) {
    {
        let (src, dst) = canvas.split();
        match effect {
            Effect::Warp => spatial::warp(src, dst, amount, rng),
            Effect::Polar => spatial::polar(src, dst, amount, rng),
            Effect::Twirl => spatial::twirl(src, dst, amount, rng),
            Effect::Mirror => spatial::mirror(src, dst, amount, rng),
            Effect::Slice => spatial::slice(src, dst, amount, rng),
            Effect::TileShuffle => spatial::tile_shuffle(src, dst, amount, rng),
            Effect::Spotlight => spatial::spotlight(src, dst, amount, rng),
            Effect::Palette => spatial::palette(src, dst, amount, rng),
            Effect::PrismEcho => spatial::prism_echo(src, dst, amount, rng),
            Effect::Glitch => spatial::glitch(src, dst, amount, rng),
            Effect::Outline => spatial::outline(src, dst, amount, rng),
            Effect::Bloom => spatial::bloom(src, dst, amount, rng),
            Effect::Chart => spatial::chart(src, dst, amount, rng),
            Effect::Voronoi => spatial::voronoi(src, dst, amount, rng),
            Effect::NeonEdge => spatial::neon_edge(src, dst, amount, rng),
            Effect::Mosaic => spatial::mosaic(src, dst, amount, rng),
            Effect::Halftone => spatial::halftone(src, dst, amount, rng),
            Effect::PixelSort => spatial::pixel_sort(src, dst, amount, rng),
            Effect::Chroma | Effect::Hue | Effect::Duotone | Effect::Posterize | Effect::Scanlines => {
                dst.copy_from(src);
            }
        }
    }
    canvas.swap();
}
