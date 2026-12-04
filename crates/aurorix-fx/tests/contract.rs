use aurorix_fx::{
    compose, reveal, stage, timeline, Effect, Engine, Plate, Recipe, Stage, STEPS,
};

const W: usize = 164;
const H: usize = 87;

fn artwork() -> Plate {
    let mut plate = Plate::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let r = ((x * 255) / W.max(1)) as u8;
            let g = ((y * 255) / H.max(1)) as u8;
            let b = (((x + y) * 255) / (W + H)) as u8;
            plate.put(x, y, [r, g, b, 255]);
        }
    }
    for y in 12..28 {
        for x in 20..70 {
            plate.put(x, y, [240, 240, 220, 255]);
        }
    }
    for y in 44..80 {
        for x in 96..150 {
            plate.put(x, y, [18, 22, 40, 255]);
        }
    }
    plate
}

fn distance(left: &Plate, right: &Plate) -> f64 {
    if left.w != right.w || left.h != right.h {
        return f64::MAX;
    }
    let mut total = 0.0;
    for (a, b) in left.px.iter().zip(right.px.iter()) {
        total += (f64::from(*a) - f64::from(*b)).abs();
    }
    total / left.px.len().max(1) as f64
}

fn render(engine: &mut Engine, art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) -> Plate {
    engine.render(art, recipe, stage, seed).clone()
}

#[test]
fn render_is_deterministic() {
    let art = artwork();
    let mut left = Engine::new();
    let mut right = Engine::new();
    for seed in [0_u64, 7, 424_242] {
        let recipe = compose(seed);
        let slot = stage(seed, 4);
        let a = render(&mut left, &art, &recipe, &slot, seed);
        let b = render(&mut right, &art, &recipe, &slot, seed);
        assert_eq!(a, b, "{}", seed);
    }
}

#[test]
fn render_is_seed_sensitive() {
    let art = artwork();
    let mut engine = Engine::new();
    let recipe = compose(11);
    let a = render(&mut engine, &art, &recipe, &stage(11, 3), 11);
    let b = render(&mut engine, &art, &recipe, &stage(12, 3), 12);
    assert_ne!(a, b);
}

#[test]
fn output_keeps_the_source_dimensions() {
    let art = artwork();
    let mut engine = Engine::new();
    for step in 1..=STEPS {
        let seed = 99_u64;
        let recipe = compose(seed);
        let out = engine.render(&art, &recipe, &stage(seed, step), seed);
        assert_eq!((out.w, out.h), (W, H));
    }
}

#[test]
fn last_step_is_readable_but_incomplete() {
    let art = artwork();
    let mut engine = Engine::new();
    for seed in 0..64_u64 {
        let recipe = compose(seed);
        let last = stage(seed, STEPS);
        assert!(!last.is_clean());
        let out = engine.render(&art, &recipe, &last, seed).clone();
        let gap = distance(&out, &art);
        assert!(gap > 10.0, "{} {gap}", seed);
        assert!(gap < 80.0, "{} {gap}", seed);
    }
}

#[test]
fn reveal_delivers_the_untouched_artwork() {
    let art = artwork();
    let mut engine = Engine::new();
    for seed in 0..32_u64 {
        let recipe = compose(seed);
        let _ = engine.render(&art, &recipe, &stage(seed, STEPS), seed);
        let revealed = engine.reveal(&art).clone();
        assert_eq!(revealed, art, "{}", seed);
    }
}

#[test]
fn clarity_forward_heroes_keep_more_detail() {
    let stage = aurorix_fx::Stage {
        step: 3,
        phase: aurorix_fx::Phase::Start,
        zoom: 0.38,
        amount: 0.48,
        hero: 1.0,
        accent: 1.0,
        texture: 1.0,
    };
    for effect in Effect::ALL {
        let recipe = Recipe {
            hero: effect,
            complement: None,
            texture: Effect::Scanlines,
        };
        let base = aurorix_fx::base_amount(&recipe, &stage);
        if effect.clarity_forward() {
            assert!(base < stage.amount * 0.5, "{}", effect.code());
        } else {
            assert_eq!(base, stage.amount, "{}", effect.code());
        }
    }
}

#[test]
fn spotlight_widens_the_crop_without_revealing_everything() {
    let stage = aurorix_fx::Stage {
        step: 1,
        phase: aurorix_fx::Phase::Start,
        zoom: 0.38,
        amount: 0.48,
        hero: 1.0,
        accent: 1.0,
        texture: 1.0,
    };
    for seed in 0..64_u64 {
        let recipe = compose(seed);
        let zoom = aurorix_fx::crop_zoom(&recipe, &stage);
        if recipe.hero == Effect::Spotlight {
            assert!(zoom > stage.zoom);
            assert!(zoom <= 0.42);
        } else {
            assert_eq!(zoom, stage.zoom);
        }
    }
}

#[test]
fn reveal_is_untouched() {
    let art = artwork();
    let mut engine = Engine::new();
    let out = engine.reveal(&art).clone();
    assert_eq!(out, art);
    let again = engine.reveal(&art).clone();
    assert_eq!(again, art);
}

#[test]
fn buffer_reuse_does_not_bleed_between_renders() {
    let art = artwork();
    let mut engine = Engine::new();
    let seed = 21_u64;
    let recipe = compose(seed);
    let slot = stage(seed, 5);
    let first = render(&mut engine, &art, &recipe, &slot, seed);
    let other = compose(22);
    let _ = engine.render(&art, &other, &stage(22, 9), 22).clone();
    let second = render(&mut engine, &art, &recipe, &slot, seed);
    assert_eq!(first, second);
}

#[test]
fn opening_step_is_far_from_the_clean_frame() {
    let art = artwork();
    let mut engine = Engine::new();
    let mut total_opening = 0.0;
    let mut total_break = 0.0;
    let mut total_detail = 0.0;
    for seed in 0..16_u64 {
        let recipe = compose(seed);
        let opening = render(&mut engine, &art, &recipe, &stage(seed, 1), seed);
        let mid = render(&mut engine, &art, &recipe, &stage(seed, 6), seed);
        let late = render(&mut engine, &art, &recipe, &stage(seed, 12), seed);
        let clean = render(&mut engine, &art, &recipe, &reveal(STEPS), seed);
        total_opening += distance(&opening, &clean);
        total_break += distance(&mid, &clean);
        total_detail += distance(&late, &clean);
    }
    assert!(total_opening > total_break, "{total_opening} {total_break}");
    assert!(total_break > total_detail, "{total_break} {total_detail}");
    assert!(total_detail > 0.0);
}

#[test]
fn every_effect_changes_pixels() {
    let art = artwork();
    for effect in Effect::ALL {
        let recipe = match effect.in_point_pipeline() {
            true => Recipe {
                hero: Effect::Warp,
                complement: Some(effect),
                texture: Effect::Scanlines,
            },
            false => Recipe {
                hero: effect,
                complement: Some(Effect::Hue),
                texture: Effect::Posterize,
            },
        };
        let flat = Stage {
            step: 4,
            phase: aurorix_fx::Phase::Brighten,
            zoom: 1.0,
            amount: 0.0,
            hero: 0.9,
            accent: 0.9,
            texture: 0.0,
        };
        let mut engine = Engine::new();
        let out = engine.render(&art, &recipe, &flat, 5).clone();
        let moved = distance(&out, &art);
        assert!(moved > 0.05, "{} moved {moved}", effect.code());
    }
}

#[test]
fn chrono_timeline_stays_monotone_for_many_seeds() {
    for seed in 0..512_u64 {
        let table = timeline(seed);
        for pair in table.windows(2) {
            assert!(pair[1].zoom >= pair[0].zoom);
            assert!(pair[1].amount <= pair[0].amount);
            assert!(pair[1].hero <= pair[0].hero);
            assert!(pair[1].accent <= pair[0].accent);
            assert!(pair[1].texture <= pair[0].texture);
        }
    }
}

#[test]
fn engines_do_not_share_state() {
    let art = artwork();
    let mut left = Engine::new();
    let mut right = Engine::new();
    let seed = 3_u64;
    let recipe = compose(seed);
    let slot = stage(seed, 2);
    let a = render(&mut left, &art, &recipe, &slot, seed);
    let b = render(&mut right, &art, &recipe, &slot, seed);
    assert_eq!(a, b);
    let reversed = render(&mut right, &Plate::filled(W, H, [1, 2, 3, 255]), &recipe, &slot, seed);
    assert_ne!(reversed, a);
}

fn luma_stats(plate: &Plate) -> (f64, f64) {
    let mut values: Vec<f64> = Vec::with_capacity(plate.w * plate.h);
    for pixel in plate.px.chunks_exact(4) {
        values.push(
            0.299 * f64::from(pixel[0]) + 0.587 * f64::from(pixel[1]) + 0.114 * f64::from(pixel[2]),
        );
    }
    let count = values.len().max(1) as f64;
    let mean = values.iter().sum::<f64>() / count;
    let variance = values
        .iter()
        .map(|value| (value - mean) * (value - mean))
        .sum::<f64>()
        / count;
    (mean, variance.sqrt())
}

#[test]
fn neon_edge_keeps_the_opening_frame_readable() {
    let art = artwork();
    let mut engine = Engine::new();
    let recipe = Recipe {
        hero: Effect::NeonEdge,
        complement: None,
        texture: Effect::Scanlines,
    };
    let mut means: Vec<f64> = Vec::new();
    let mut spreads: Vec<f64> = Vec::new();
    for seed in 0..24_u64 {
        let out = render(&mut engine, &art, &recipe, &stage(seed, 1), seed);
        let (mean, spread) = luma_stats(&out);
        means.push(mean);
        spreads.push(spread);
    }
    means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    spreads.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    assert!(means[0] >= 20.0, "开局亮度过低: {:.1}", means[0]);
    assert!(spreads[0] >= 10.0, "开局对比度过低: {:.1}", spreads[0]);
}
