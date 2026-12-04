#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongCard {
    pub id: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub artist: String,
    pub pack: String,
}

impl SongCard {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = String>) -> Self {
        self.aliases.extend(aliases);
        self
    }

    pub fn with_artist(mut self, artist: impl Into<String>) -> Self {
        self.artist = artist.into();
        self
    }

    pub fn with_pack(mut self, pack: impl Into<String>) -> Self {
        self.pack = pack.into();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineOptions {
    pub tau_auto: f32,
    pub margin_auto: f32,
    pub tau_ambiguous: f32,
    pub top_k: usize,
    pub weak_bias: f32,
    pub fuzzy_floor: f32,
    pub auto_min_coverage: f32,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            tau_auto: 0.82,
            margin_auto: 0.06,
            tau_ambiguous: 0.55,
            top_k: 5,
            weak_bias: 0.85,
            fuzzy_floor: 0.45,
            auto_min_coverage: 0.70,
        }
    }
}
