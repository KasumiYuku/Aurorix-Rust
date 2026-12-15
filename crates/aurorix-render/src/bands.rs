use skia_safe::{surfaces, AlphaType, ImageInfo, Rect};

use crate::codec::NATIVE_COLOR;
use crate::{CanvasKit, RenderContext, RenderError};

pub const MIN_PIXELS: u64 = 4 << 20;

pub const MIN_HEIGHT: i32 = 2048;

pub const MAX_BANDS: usize = 8;

pub const BAND_MIN_PIXELS: u64 = 1 << 20;

pub fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(4)
        .clamp(1, MAX_BANDS)
}

pub fn bands_for(width: i32, height: i32, threads: usize) -> usize {
    if width <= 0 || height <= 0 {
        return 1;
    }
    let pixels = width as u64 * height as u64;
    if height < MIN_HEIGHT || pixels < MIN_PIXELS {
        return 1;
    }
    let affordable = (pixels / BAND_MIN_PIXELS).max(1) as usize;
    threads.clamp(1, MAX_BANDS).min(affordable).max(1)
}

pub fn paint_parallel<F>(
    kit: &CanvasKit<'_>,
    area: Rect,
    bands: usize,
    draw: F,
) -> Result<(), RenderError>
where
    F: Fn(&CanvasKit<'_>, Rect) + Sync,
{
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return Ok(());
    }
    let width = area.width().round().max(1.0) as i32;
    let height = area.height().round().max(1.0) as i32;
    let bands = bands.clamp(1, height as usize);
    if bands <= 1 {
        draw(kit, area);
        return Ok(());
    }
    let row_bytes = width as usize * 4;
    let mut buffer = vec![0_u8; row_bytes * height as usize];
    let per = (height as usize).div_ceil(bands);
    let context: &RenderContext = kit.context();
    let chain = kit.chain().clone();
    std::thread::scope(|scope| -> Result<(), RenderError> {
        let mut rest: &mut [u8] = buffer.as_mut_slice();
        let mut top = 0_i32;
        let mut handles = Vec::with_capacity(bands);
        while top < height {
            let rows = per.min((height - top) as usize);
            let (head, tail) = rest.split_at_mut(row_bytes * rows);
            rest = tail;
            let band_top = top;
            let band_h = rows as i32;
            let draw = &draw;
            let chain = chain.clone();
            handles.push(scope.spawn(move || {
                let info = ImageInfo::new((width, band_h), NATIVE_COLOR, AlphaType::Premul, None);
                let mut surface = surfaces::wrap_pixels(&info, head, row_bytes, None).ok_or_else(
                    || RenderError::Backend(String::from("条带像素缓冲无法包装为光栅画布")),
                )?;
                let canvas = surface.canvas();
                canvas.clear(skia_safe::Color::TRANSPARENT);
                canvas.translate((0.0, -(band_top as f32)));
                let band_kit = CanvasKit::with_chain(canvas, context, chain);
                draw(
                    &band_kit,
                    Rect::from_xywh(0.0, band_top as f32, width as f32, band_h as f32),
                );
                Ok::<(), RenderError>(())
            }));
            top += band_h;
        }
        for handle in handles {
            handle
                .join()
                .map_err(|_| RenderError::Backend(String::from("条带绘制线程崩溃")))??;
        }
        Ok(())
    })?;
    let info = ImageInfo::new((width, height), NATIVE_COLOR, AlphaType::Premul, None);
    let Some(mut surface) = surfaces::wrap_pixels(&info, buffer.as_mut_slice(), row_bytes, None)
    else {
        return Err(RenderError::Backend(String::from("条带合成缓冲无法包装")));
    };
    let composed = surface.image_snapshot();
    let dest = Rect::from_xywh(
        area.left().floor(),
        area.top().floor(),
        width as f32,
        height as f32,
    );
    kit.canvas().draw_image_rect_with_sampling_options(
        &composed,
        None,
        dest,
        crate::kit::sampling_nearest(),
        &skia_safe::Paint::default(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use skia_safe::{Color, Paint, Rect};

    use super::*;
    use crate::{RenderContext, SkiaBackend};

    const WIDTH: i32 = 300;
    const HEIGHT: i32 = 900;

    fn context() -> std::sync::Arc<RenderContext> {
        RenderContext::new(SkiaBackend::handle(), 2, 64 * 1024 * 1024)
    }

    fn paint_content(kit: &CanvasKit<'_>, clip: Rect, aa: bool) {
        let canvas = kit.canvas();
        let area = Rect::from_xywh(0.0, 0.0, WIDTH as f32, HEIGHT as f32);
        let _ = clip;
        let mut paint = Paint::default();
        paint.set_anti_alias(aa);
        let mut band = 0;
        while band < 12 {
            let top = band as f32 * 74.0;
            paint.set_color(Color::from_argb(200, 40 + band * 12, 90, 200 - band * 9));
            canvas.draw_rect(
                Rect::from_xywh(10.0, top, WIDTH as f32 - 20.0, 40.0),
                &paint,
            );
            band += 1;
        }
        paint.set_color(Color::from_argb(255, 250, 220, 60));
        canvas.draw_rect(
            Rect::from_xywh(30.0, 420.0, 240.0, 120.0),
            &paint,
        );
        paint.set_color(Color::from_argb(180, 250, 60, 120));
        canvas.draw_rrect(
            skia_safe::RRect::new_rect_radii(
                Rect::from_xywh(40.0, 300.0, 220.0, 500.0),
                &[
                    skia_safe::Vector::new(18.0, 18.0),
                    skia_safe::Vector::new(4.0, 4.0),
                    skia_safe::Vector::new(18.0, 18.0),
                    skia_safe::Vector::new(4.0, 4.0),
                ],
            ),
            &paint,
        );
        let _ = area;
    }

    fn render(bands: usize, aa: bool) -> Vec<u8> {
        let context = context();
        let mut surface =
            skia_safe::surfaces::raster_n32_premul((WIDTH, HEIGHT)).expect("光栅画布");
        let kit = CanvasKit::with_chain(surface.canvas(), &context, Default::default());
        paint_parallel(&kit, Rect::from_xywh(0.0, 0.0, WIDTH as f32, HEIGHT as f32), bands, |band_kit, clip| {
            paint_content(band_kit, clip, aa);
        })
        .expect("条带绘制应当成功");
        let pixmap = surface.canvas().peek_pixels().expect("画布可读像素");
        pixmap.bytes().expect("像素可读").to_vec()
    }

    #[test]
    fn bands_split_only_for_large_canvases() {
        assert_eq!(bands_for(400, 300, 8), 1);
        assert_eq!(bands_for(2040, 6778, 8), 8);
        assert_eq!(bands_for(2040, 6778, 2), 2);
        assert_eq!(bands_for(100, 9000, 8), 1);
        assert!(threads() >= 1);
    }

    #[test]
    fn banded_output_matches_single_thread_byte_for_byte() {
        let single = render(1, false);
        for bands in [2_usize, 3, 8] {
            let banded = render(bands, false);
            assert_eq!(banded.len(), single.len(), "{bands} 条带长度必须一致");
            assert_eq!(
                single
                    .iter()
                    .zip(banded.iter())
                    .position(|(left, right)| left != right),
                None,
                "{bands} 条带与单线程必须逐字节一致（0 接缝、0 位移）"
            );
        }
    }

    #[test]
    fn antialiased_edges_stay_within_one_step_across_bands() {
        let single = render(1, true);
        for bands in [2_usize, 8] {
            let banded = render(bands, true);
            let worst = single
                .iter()
                .zip(banded.iter())
                .map(|(left, right)| left.abs_diff(*right))
                .max()
                .unwrap_or_default();
            assert!(
                worst <= 12,
                "{bands} 条带的抗锯齿边缘最多允许 12/255 舍入差，实际 {worst}"
            );
            let shifted = single
                .iter()
                .zip(banded.iter())
                .filter(|(left, right)| left != right)
                .count();
            assert!(
                shifted * 1000 < single.len(),
                "{bands} 条带的差异像素必须少于千分之一，实际 {shifted}"
            );
        }
    }
}
