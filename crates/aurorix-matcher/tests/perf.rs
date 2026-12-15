use std::time::Instant;

use aurorix_matcher::{DifficultySpec, LevelSpec, QuerySpec, SongCard, SongIndex};

#[derive(serde::Deserialize)]
struct Raw {
    id: String,
    title: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    pack: String,
}

const ARCAEA: &str = include_str!("../data/arcaea.json");

fn spec() -> QuerySpec {
    QuerySpec::new(
        DifficultySpec::from_pairs([
            ("pst", "past"),
            ("prs", "present"),
            ("ftr", "future"),
            ("byd", "beyond"),
            ("etr", "eternal"),
        ]),
        LevelSpec::new(1, 12),
    )
}

fn cards() -> Vec<SongCard> {
    let rows: Vec<Raw> = serde_json::from_str(ARCAEA).expect("fixture");
    rows.into_iter()
        .map(|row| {
            SongCard::new(row.id, row.title)
                .with_aliases(row.aliases)
                .with_artist(row.artist)
                .with_pack(row.pack)
        })
        .collect()
}

fn sample(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 4 {
        return text.to_string();
    }
    let cut = chars.len() / 2;
    chars[..cut].iter().collect()
}

#[test]
fn latency_report() {
    let cards = cards();
    let index = SongIndex::new(cards.clone());
    let spec = spec();
    let mut queries: Vec<String> = Vec::new();
    for card in cards.iter().take(400) {
        queries.push(card.title.clone());
        queries.push(card.title.to_lowercase());
        queries.push(sample(&card.title));
        if let Some(alias) = card.aliases.first() {
            queries.push(alias.clone());
        }
        queries.push(format!("{} ftr", card.title));
    }
    for query in queries.iter().take(200) {
        let _ = index.query(query, &spec);
    }
    let mut micros: Vec<u128> = Vec::with_capacity(queries.len());
    for query in &queries {
        let started = Instant::now();
        let _ = index.query(query, &spec);
        micros.push(started.elapsed().as_micros());
    }
    micros.sort_unstable();
    let pick = |ratio: f64| micros[((micros.len() as f64 * ratio) as usize).min(micros.len() - 1)];
    let mean = micros.iter().sum::<u128>() as f64 / micros.len() as f64;
    println!();
    println!(
        "songs={} fields={} n={} mean={:.1}us p50={}us p90={}us p99={}us max={}us",
        index.stats().songs,
        index.stats().fields,
        micros.len(),
        mean,
        pick(0.50),
        pick(0.90),
        pick(0.99),
        micros[micros.len() - 1]
    );
    assert!(pick(0.99) < 5_000, "P99 超过 5ms: {}us", pick(0.99));
}
