use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::time::Instant;

use aurorix_fx::{compose, stage, variants, Effect, Engine, Plate, Recipe, Stage, STEPS};

const DISPLAY_W: usize = 820;

const DISPLAY_H: usize = 433;

fn artwork(w: usize, h: usize) -> Plate {
    let mut plate = Plate::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 255) / w.max(1)) as u8;
            let g = ((y * 255) / h.max(1)) as u8;
            let b = (((x * 3 + y * 5) * 255) / (w * 3 + h * 5).max(1)) as u8;
            plate.put(x, y, [r, g, b, 255]);
        }
    }
    let mut seed = 0x2545_F491_u64;
    for _ in 0..48 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let w0 = 40 + (seed >> 33) as usize % 260;
        let h0 = 20 + (seed >> 21) as usize % 160;
        let px = (seed >> 11) as usize % w.saturating_sub(w0).max(1);
        let py = (seed >> 44) as usize % h.saturating_sub(h0).max(1);
        let tint = [
            (seed & 0xFF) as u8,
            ((seed >> 8) & 0xFF) as u8,
            ((seed >> 16) & 0xFF) as u8,
            255,
        ];
        for y in py..(py + h0).min(h) {
            for x in px..(px + w0).min(w) {
                plate.put(x, y, tint);
            }
        }
    }
    plate
}

fn time_steps(art: &Plate, recipe: &Recipe, seed: u64, rounds: usize) -> (u128, Vec<u128>) {
    let mut engine = Engine::new();
    let mut per_step = vec![u128::MAX; STEPS];
    for _ in 0..rounds {
        for step in 1..=STEPS {
            let slot = stage(seed, step);
            let at = Instant::now();
            let _ = engine.render(art, recipe, &slot, seed);
            let cost = at.elapsed().as_micros();
            if cost < per_step[step - 1] {
                per_step[step - 1] = cost;
            }
        }
    }
    (per_step.iter().sum(), per_step)
}

#[test]
#[ignore]
fn zz_bench_new_engine() {
    let art = artwork(DISPLAY_W, DISPLAY_H);
    println!("artwork {}x{} = {} px", art.w, art.h, art.len());
    let mut total_best = u128::MAX;
    let mut totals: Vec<u128> = Vec::new();
    for seed in [0_u64, 7, 12345, 424_242, 999_983, 2_024_011, 3_141_592, 8_675_309] {
        let recipe = compose(seed);
        let (total, per_step) = time_steps(&art, &recipe, seed, 3);
        totals.push(total);
        if total < total_best {
            total_best = total;
        }
        println!(
            "seed {:>9} {:>34} total {:>6}us  1:{:>4} 4:{:>4} 8:{:>4} 12:{:>4} 15:{:>4}",
            seed,
            recipe.codes(),
            total,
            per_step[0],
            per_step[3],
            per_step[7],
            per_step[11],
            per_step[14]
        );
    }
    totals.sort_unstable();
    let median = totals[totals.len() / 2];
    println!(
        "per-round total: best {total_best}us median {median}us worst {}us",
        totals[totals.len() - 1]
    );
    println!("per-step average: {}us", median / STEPS as u128);
}

#[test]
#[ignore]
fn zz_bench_allocation() {
    let art = artwork(DISPLAY_W, DISPLAY_H);
    let mut engine = Engine::new();
    let seed = 12_345_u64;
    let recipe = compose(seed);
    for step in 1..=STEPS {
        let _ = engine.render(&art, &recipe, &stage(seed, step), seed);
    }
    let (w, h) = engine.dims();
    println!(
        "canvas {}x{} holds {} bytes of ping-pong buffer",
        w,
        h,
        w * h * 4 * 2
    );
    let mut engine = Engine::new();
    let first = capacity_probe(&mut engine, &art, &recipe, seed);
    let second = capacity_probe(&mut engine, &art, &recipe, seed);
    println!("capacity after first render {first}B, after repeat {second}B");
    assert_eq!(first, second);
}

#[test]
#[ignore]
fn zz_recipe_stats() {
    let all = variants();
    println!("valid recipes: {}", all.len());
    let mut hero = BTreeMap::new();
    let mut texture = BTreeMap::new();
    let mut complement = BTreeMap::new();
    let mut distinct = BTreeSet::new();
    let mut max_weight = 0.0_f64;
    let mut conflicts = 0_usize;
    let mut without_complement = 0_usize;
    for seed in 0..2000_u64 {
        let recipe = compose(seed);
        *hero.entry(recipe.hero.code()).or_insert(0_usize) += 1;
        *texture.entry(recipe.texture.code()).or_insert(0_usize) += 1;
        match recipe.complement {
            Some(effect) => {
                *complement.entry(effect.code()).or_insert(0_usize) += 1;
            }
            None => without_complement += 1,
        }
        distinct.insert(recipe.codes());
        max_weight = max_weight.max(recipe.weight());
        if !recipe.is_valid() {
            conflicts += 1;
        }
    }
    println!("distinct recipes over 2000 seeds: {}", distinct.len());
    println!("invalid recipes: {conflicts}");
    println!("max weight {max_weight:.2} (budget 2.05)");
    println!("without complement: {without_complement}/2000");
    let mut hero: Vec<(&str, usize)> = hero.into_iter().collect();
    hero.sort_by(|a, b| b.1.cmp(&a.1));
    println!("hero spread: {} effects, top {:?}", hero.len(), &hero[..5.min(hero.len())]);
    let mut texture: Vec<(&str, usize)> = texture.into_iter().collect();
    texture.sort_by(|a, b| b.1.cmp(&a.1));
    println!("texture spread {texture:?}");
    let mut complement: Vec<(&str, usize)> = complement.into_iter().collect();
    complement.sort_by(|a, b| b.1.cmp(&a.1));
    println!("complement spread: {} effects", complement.len());
    println!("effects reachable as hero: {}", hero.len());
    let mut covered = BTreeSet::new();
    for seed in 0..2000_u64 {
        for effect in compose(seed).effects() {
            covered.insert(effect);
        }
    }
    println!("effects reachable overall: {}/{}", covered.len(), Effect::ALL.len());
}

#[test]
#[ignore]
fn zz_stage_table() {
    let seed = 42_u64;
    for step in 1..=STEPS {
        let slot: Stage = stage(seed, step);
        println!(
            "step {step:02} {:>6} zoom {:5.3} amount {:5.3} hero {:5.3} accent {:5.3} texture {:5.3} blur {:2} block {:5.2}",
            slot.phase.label(),
            slot.zoom,
            slot.amount,
            slot.hero,
            slot.accent,
            slot.texture,
            slot.blur_radius(),
            slot.block_ratio()
        );
    }
    let recipe = compose(seed);
    println!("recipe {} = {}", recipe.codes(), recipe.names_zh());
}

fn capacity_probe(engine: &mut Engine, art: &Plate, recipe: &Recipe, seed: u64) -> usize {
    for step in 1..=STEPS {
        let _ = engine.render(art, recipe, &stage(seed, step), seed);
    }
    let (w, h) = engine.dims();
    w * h * 4 * 2
}

#[test]
#[ignore]
fn zz_bench_effects() {
    let art = artwork(DISPLAY_W, DISPLAY_H);
    println!("effect timings at {DISPLAY_W}x{DISPLAY_H} (best of 5)");
    for effect in Effect::ALL {
        let recipe = Recipe {
            hero: effect,
            complement: None,
            texture: Effect::Scanlines,
        };
        let slot = Stage {
            step: 4,
            phase: aurorix_fx::Phase::Brighten,
            zoom: 1.0,
            amount: 0.0,
            hero: 0.9,
            accent: 0.0,
            texture: 0.0,
        };
        let mut engine = Engine::new();
        let _ = engine.render(&art, &recipe, &slot, 5);
        let mut best = u128::MAX;
        for _ in 0..5 {
            let at = Instant::now();
            let _ = engine.render(&art, &recipe, &slot, 5);
            let cost = at.elapsed().as_micros();
            if cost < best {
                best = cost;
            }
        }
        println!("  {:>12} {:>5}us", effect.code(), best);
    }
}
