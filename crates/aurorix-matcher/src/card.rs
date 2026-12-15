#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongCard {
    pub id: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub artist: String,
    pub packs: Vec<String>,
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
        self.packs.push(pack.into());
        self
    }

    pub fn with_packs(mut self, packs: impl IntoIterator<Item = String>) -> Self {
        self.packs.extend(packs);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchProfile {
    #[default]
    Lookup,
    Entertainment,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineOptions {
    pub profile: MatchProfile,
    pub tau_auto: f32,
    pub margin_auto: f32,
    pub tau_ambiguous: f32,
    pub top_k: usize,
    pub weak_bias: f32,
    pub auto_min_coverage: f32,
    pub ambiguous_window: f32,
    pub floor_ambiguous: f32,
    pub suggest_k: usize,
    pub suggest_floor: f32,
    pub fuzzy_tau: f32,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self::lookup()
    }
}

impl EngineOptions {
    pub const fn lookup() -> Self {
        Self {
            profile: MatchProfile::Lookup,
            tau_auto: 0.82,
            margin_auto: 0.06,
            tau_ambiguous: 0.55,
            top_k: 5,
            weak_bias: 0.85,
            auto_min_coverage: 0.70,
            ambiguous_window: 0.12,
            floor_ambiguous: 0.50,
            suggest_k: 3,
            suggest_floor: 0.32,
            fuzzy_tau: 0.72,
        }
    }

    pub const fn entertainment() -> Self {
        Self {
            profile: MatchProfile::Entertainment,
            tau_auto: 0.74,
            margin_auto: 0.05,
            tau_ambiguous: 0.50,
            top_k: 5,
            weak_bias: 0.85,
            auto_min_coverage: 0.55,
            ambiguous_window: 0.16,
            floor_ambiguous: 0.45,
            suggest_k: 3,
            suggest_floor: 0.28,
            fuzzy_tau: 0.62,
        }
    }

    pub const fn for_profile(self, profile: MatchProfile) -> Self {
        match profile {
            MatchProfile::Lookup => Self::lookup(),
            MatchProfile::Entertainment => Self::entertainment(),
        }
    }
}
