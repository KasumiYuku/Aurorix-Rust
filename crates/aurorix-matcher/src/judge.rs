#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JudgeOptions {
    pub tau: f32,
    pub margin: f32,
    pub min_len: usize,
}

impl Default for JudgeOptions {
    fn default() -> Self {
        Self {
            tau: 0.70,
            margin: 0.04,
            min_len: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgeVia {
    Id,
    Title,
    Alias,
    Pinyin,
    Initials,
    Fuzzy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Correct(JudgeVia),
    Wrong,
    Unknown,
}

impl Verdict {
    pub fn is_correct(self) -> bool {
        matches!(self, Verdict::Correct(_))
    }
}
