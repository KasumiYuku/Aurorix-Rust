#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Geometry,
    Color,
    Stylize,
    Texture,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Geometry => "几何",
            Category::Color => "色彩",
            Category::Stylize => "风格",
            Category::Texture => "纹理",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effect {
    Warp,
    Polar,
    Twirl,
    Mirror,
    Slice,
    TileShuffle,
    Spotlight,
    Palette,
    Hue,
    Chroma,
    Posterize,
    Duotone,
    PrismEcho,
    Glitch,
    Outline,
    Bloom,
    Chart,
    Voronoi,
    NeonEdge,
    Mosaic,
    Halftone,
    Scanlines,
    PixelSort,
}

pub const EFFECT_COUNT: usize = 23;

impl Effect {
    pub const ALL: [Effect; EFFECT_COUNT] = [
        Effect::Warp,
        Effect::Polar,
        Effect::Twirl,
        Effect::Mirror,
        Effect::Slice,
        Effect::TileShuffle,
        Effect::Spotlight,
        Effect::Palette,
        Effect::Hue,
        Effect::Chroma,
        Effect::Posterize,
        Effect::Duotone,
        Effect::PrismEcho,
        Effect::Glitch,
        Effect::Outline,
        Effect::Bloom,
        Effect::Chart,
        Effect::Voronoi,
        Effect::NeonEdge,
        Effect::Mosaic,
        Effect::Halftone,
        Effect::Scanlines,
        Effect::PixelSort,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Effect::Warp => "warp",
            Effect::Polar => "polar",
            Effect::Twirl => "twirl",
            Effect::Mirror => "mirror",
            Effect::Slice => "slice",
            Effect::TileShuffle => "tile_shuffle",
            Effect::Spotlight => "spotlight",
            Effect::Palette => "palette",
            Effect::Hue => "hue",
            Effect::Chroma => "chroma",
            Effect::Posterize => "posterize",
            Effect::Duotone => "duotone",
            Effect::PrismEcho => "prism_echo",
            Effect::Glitch => "glitch",
            Effect::Outline => "outline",
            Effect::Bloom => "bloom",
            Effect::Chart => "chart",
            Effect::Voronoi => "voronoi",
            Effect::NeonEdge => "neon_edge",
            Effect::Mosaic => "mosaic",
            Effect::Halftone => "halftone",
            Effect::Scanlines => "scanlines",
            Effect::PixelSort => "pixel_sort",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Effect::Warp => "空间扭曲",
            Effect::Polar => "极坐标",
            Effect::Twirl => "漩涡",
            Effect::Mirror => "镜像",
            Effect::Slice => "错位切片",
            Effect::TileShuffle => "拼图打乱",
            Effect::Spotlight => "探照灯",
            Effect::Palette => "色卡量化",
            Effect::Hue => "色相",
            Effect::Chroma => "色散",
            Effect::Posterize => "色阶压缩",
            Effect::Duotone => "双色调",
            Effect::PrismEcho => "棱镜残影",
            Effect::Glitch => "信号干扰",
            Effect::Outline => "线稿",
            Effect::Bloom => "辉光",
            Effect::Chart => "谱面遮挡",
            Effect::Voronoi => "晶格彩绘",
            Effect::NeonEdge => "霓虹描边",
            Effect::Mosaic => "马赛克",
            Effect::Halftone => "网点",
            Effect::Scanlines => "扫描线",
            Effect::PixelSort => "像素排序",
        }
    }

    pub fn category(self) -> Category {
        match self {
            Effect::Warp
            | Effect::Polar
            | Effect::Twirl
            | Effect::Mirror
            | Effect::Slice
            | Effect::TileShuffle
            | Effect::Spotlight => Category::Geometry,
            Effect::Palette
            | Effect::Hue
            | Effect::Chroma
            | Effect::Posterize
            | Effect::Duotone
            | Effect::PrismEcho => Category::Color,
            Effect::Glitch
            | Effect::Outline
            | Effect::Bloom
            | Effect::Chart
            | Effect::Voronoi
            | Effect::NeonEdge => Category::Stylize,
            Effect::Mosaic | Effect::Halftone | Effect::Scanlines | Effect::PixelSort => {
                Category::Texture
            }
        }
    }

    pub fn weight(self) -> f64 {
        match self {
            Effect::Warp => 0.85,
            Effect::Polar => 0.95,
            Effect::Twirl => 0.80,
            Effect::Mirror => 0.70,
            Effect::Slice => 0.60,
            Effect::TileShuffle => 0.85,
            Effect::Spotlight => 0.55,
            Effect::Palette => 0.80,
            Effect::Hue => 0.45,
            Effect::Chroma => 0.35,
            Effect::Posterize => 0.60,
            Effect::Duotone => 0.85,
            Effect::PrismEcho => 0.55,
            Effect::Glitch => 0.60,
            Effect::Outline => 0.95,
            Effect::Bloom => 0.55,
            Effect::Chart => 0.90,
            Effect::Voronoi => 0.75,
            Effect::NeonEdge => 0.90,
            Effect::Mosaic => 0.80,
            Effect::Halftone => 0.75,
            Effect::Scanlines => 0.30,
            Effect::PixelSort => 0.65,
        }
    }

    pub fn clarity_forward(self) -> bool {
        matches!(
            self,
            Effect::TileShuffle
                | Effect::Spotlight
                | Effect::Duotone
                | Effect::Voronoi
                | Effect::NeonEdge
        )
    }

    pub fn in_point_pipeline(self) -> bool {
        matches!(
            self,
            Effect::Chroma | Effect::Hue | Effect::Duotone | Effect::Posterize | Effect::Scanlines
        )
    }

    fn foes(self) -> &'static [Effect] {
        match self {
            Effect::Polar => &[Effect::Twirl, Effect::Warp],
            Effect::Twirl => &[Effect::Polar, Effect::Warp],
            Effect::Warp => &[Effect::Polar, Effect::Twirl],
            Effect::Mirror => &[Effect::Spotlight, Effect::TileShuffle],
            Effect::Slice => &[Effect::Scanlines, Effect::PixelSort, Effect::Glitch],
            Effect::TileShuffle => &[Effect::Mosaic, Effect::Mirror],
            Effect::Spotlight => &[Effect::Mirror, Effect::Chart, Effect::NeonEdge],
            Effect::Palette => &[
                Effect::Outline,
                Effect::NeonEdge,
                Effect::Duotone,
                Effect::Posterize,
            ],
            Effect::Hue => &[Effect::Duotone, Effect::Palette],
            Effect::Chroma => &[Effect::PrismEcho, Effect::Glitch],
            Effect::Posterize => &[Effect::Halftone, Effect::Palette],
            Effect::Duotone => &[Effect::Palette, Effect::Outline, Effect::NeonEdge, Effect::Hue],
            Effect::PrismEcho => &[Effect::Chroma, Effect::Hue],
            Effect::Glitch => &[Effect::Slice, Effect::Chroma],
            Effect::Outline => &[Effect::NeonEdge, Effect::Palette, Effect::Duotone, Effect::Chart],
            Effect::Bloom => &[Effect::NeonEdge, Effect::Outline],
            Effect::Chart => &[Effect::Spotlight, Effect::Outline],
            Effect::Voronoi => &[Effect::Halftone, Effect::Mosaic],
            Effect::NeonEdge => &[
                Effect::Outline,
                Effect::Palette,
                Effect::Duotone,
                Effect::Bloom,
                Effect::Spotlight,
            ],
            Effect::Mosaic => &[Effect::TileShuffle, Effect::Halftone, Effect::Voronoi],
            Effect::Halftone => &[Effect::Mosaic, Effect::Posterize, Effect::Voronoi],
            Effect::Scanlines => &[Effect::Slice],
            Effect::PixelSort => &[Effect::Slice],
        }
    }

    pub fn conflicts_with(self, other: Effect) -> bool {
        if self == other {
            return true;
        }
        self.foes().contains(&other) || other.foes().contains(&self)
    }
}

pub fn conflicts(recipe: &[Effect]) -> bool {
    for (index, left) in recipe.iter().enumerate() {
        for right in &recipe[index + 1..] {
            if left.conflicts_with(*right) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_has_unique_code_and_name() {
        let mut codes: Vec<&str> = Effect::ALL.iter().map(|effect| effect.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), EFFECT_COUNT);
        let mut names: Vec<&str> = Effect::ALL.iter().map(|effect| effect.name_zh()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), EFFECT_COUNT);
    }

    #[test]
    fn conflict_table_is_symmetric_and_irreflexive() {
        for left in Effect::ALL {
            assert!(left.conflicts_with(left));
            for right in Effect::ALL {
                assert_eq!(
                    left.conflicts_with(right),
                    right.conflicts_with(left),
                    "{} vs {}",
                    left.code(),
                    right.code()
                );
            }
        }
    }

    #[test]
    fn categories_cover_every_effect() {
        let counted: usize = [
            Category::Geometry,
            Category::Color,
            Category::Stylize,
            Category::Texture,
        ]
        .iter()
        .map(|category| {
            Effect::ALL
                .iter()
                .filter(|effect| effect.category() == *category)
                .count()
        })
        .sum();
        assert_eq!(counted, EFFECT_COUNT);
    }
}
