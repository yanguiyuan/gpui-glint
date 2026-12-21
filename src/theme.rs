/// sRGB details shared by the Midnight editor and workbench chrome.
pub(crate) mod midnight {
    pub const ACTIVE_TAB: u32 = 0x1a2940;
    pub const FIELD: u32 = 0xffbdc8;
    pub const OPPOSITE_ADDITION: u32 = 0x1a2524;
    pub const OPPOSITE_DELETION: u32 = 0x251b1f;
}

/// sRGB details shared by the JetBrains New UI Dark / Light editors and workbench chrome.
pub(crate) mod jetbrains {
    pub const ACTIVE_TAB: u32 = 0x2e436e;
    pub const FIELD: u32 = 0xc77dbb;
    pub const FUNCTION: u32 = 0x56a8f5;
    pub const OPPOSITE_ADDITION: u32 = 0x1e2b22;
    pub const OPPOSITE_DELETION: u32 = 0x2e1f22;

    pub const LIGHT_ACTIVE_TAB: u32 = 0xdbe7ff;
    pub const LIGHT_FIELD: u32 = 0x871094;
    pub const LIGHT_FUNCTION: u32 = 0x00627a;
    pub const LIGHT_OPPOSITE_ADDITION: u32 = 0xf2faf4;
    pub const LIGHT_OPPOSITE_DELETION: u32 = 0xfdf5f6;
}

/// A cohesive set of neutral surface colors used by the Glint UI playground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePalette {
    pub canvas: u32,
    pub workspace: u32,
    pub panel: u32,
    pub surface: u32,
    pub surface_subtle: u32,
    pub preview_start: u32,
    pub preview_end: u32,
    pub border: u32,
    pub text: u32,
    pub text_muted: u32,
    pub accent: u32,
    pub accent_tint: u32,
    pub green_tint: u32,
}

/// Semantic color tokens for components, including surface materials and status roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeTokens {
    pub canvas: u32,
    pub workspace: u32,
    pub panel: u32,
    pub surface: u32,
    pub surface_subtle: u32,
    pub surface_hover: u32,
    pub surface_muted: u32,
    pub preview_start: u32,
    pub preview_end: u32,
    pub border: u32,
    pub border_subtle: u32,
    pub border_strong: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub text_on_accent: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_border: u32,
    pub accent_tint: u32,
    pub accent_tint_hover: u32,
    pub success: u32,
    pub success_tint: u32,
    pub warning: u32,
    pub warning_bright: u32,
    pub warning_tint: u32,
    pub danger: u32,
    pub danger_hover: u32,
    pub danger_tint: u32,
    pub danger_tint_hover: u32,
    pub panel_material: u32,
    pub menu_material: u32,
    pub glass_line: u32,
}

impl ThemeTokens {
    /// Remap a light hex token into the matching semantic color for this theme.
    pub const fn resolve(self, value: u32) -> u32 {
        if self.canvas >= 0x800000 {
            return value;
        }
        match value {
            0x007aff | 0x087bfa => self.accent,
            0x0874e8 | 0x1688ff | 0x2b3c4c | 0x345d8c | 0x69b0ff | 0x6aa9f4 => self.accent_hover,
            0x16833a | 0x24864c | 0x305343 | 0x34c759 => self.success,
            0x20242c | 0x262a32 | 0x282b31 | 0x292a35 | 0x292d32 | 0x303036 | 0x30303d
            | 0x303532 | 0x33343c | 0x41454e | 0x48484a | 0x494a55 | 0x4d4e57 | 0x4e5451
            | 0x505451 | 0x505651 | 0x505661 | 0x555b58 | 0x555b59 => self.text,
            0x604832 | 0x92683c | 0xb37716 | 0xff9500 => self.warning,
            0x666e6b | 0x6e6e73 | 0x6e7470 | 0x777f7b | 0x787882 | 0x7e8582 | 0x858c89
            | 0x8b928e | 0x8e8e93 | 0x92979a | 0x929895 | 0xaeaeb2 | 0xaeb2b6 => self.text_muted,
            0xa24e32 | 0xd9342b | 0xd95245 | 0xf0443a | 0xff3b30 | 0xff3d36 | 0xff5a50 => {
                self.danger
            }
            0xcfe5ff | 0xd4e8ff | 0xd9e9fc | 0xdcecff | 0xe1efff | 0xe3f0ff | 0xe6f1ff => {
                self.accent_tint
            }
            0xd2d6d4 | 0xd5dae2 | 0xdedee3 | 0xdfe3df | 0xdfe4df | 0xdfe4e0 | 0xe0e3e0
            | 0xe1e5e1 | 0xe1e5e2 | 0xe1e5e9 | 0xe2e3e7 | 0xe2e6e2 | 0xe3e5e8 | 0xe3e7e3
            | 0xe4e6e9 | 0xe5e5ea => self.border,
            0xdde1e8 | 0xe0e0e8 | 0xe7ebef | 0xe8eae8 | 0xe8ebe7 | 0xe8ebe8 | 0xe8ebf0
            | 0xe9ece9 | 0xededef | 0xf0f0f4 | 0xf0f2ee | 0xf0f2f4 | 0xf0f3f0 | 0xf0f4f9
            | 0xf1f4f6 | 0xf2f3f2 | 0xf3f5f8 | 0xf4f4f5 => self.surface_subtle,
            0xe0f2e2 => self.success_tint,
            0xf5f5f7 | 0xf7f8f6 | 0xfafafc | 0xfafcff | 0xfbfbfd | 0xfcfdfc => self.surface,
            0xffc6c1 | 0xffdeda | 0xffe0dc | 0xffe9e7 => self.danger_tint,
            _ => value,
        }
    }
}

/// Syntax and surface colors for code editors and source viewers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeColors {
    pub surface: u32,
    pub head: u32,
    pub border: u32,
    pub text: u32,
    pub key: u32,
    pub string: u32,
    pub number: u32,
    pub type_name: u32,
    pub comment: u32,
    pub selection: u32,
}

impl CodeColors {
    pub const DARK_MIDNIGHT: Self = Self {
        surface: 0x101115,
        head: 0x101115,
        border: 0x1e1f22,
        text: 0xf4f5f8,
        key: 0xa3d3ff,
        string: 0xb8e8c5,
        number: 0xf4c5a1,
        type_name: 0x7fe2de,
        comment: 0xa2a9b6,
        selection: 0x1d2f4f,
    };

    pub const LIGHT: Self = Self {
        surface: 0xfafafc,
        head: 0xededef,
        border: 0xdedee3,
        text: 0x303036,
        key: 0x345d8c,
        string: 0xa24e32,
        number: 0x7a4ea3,
        type_name: 0x92683c,
        comment: 0x787882,
        selection: 0xb4d3fa,
    };

    pub const DARK: Self = Self {
        surface: 0x1b1d23,
        head: 0x292b31,
        border: 0x3c3e45,
        text: 0xe3e3e8,
        key: 0x88b8ef,
        string: 0xefac89,
        number: 0xc8a0ea,
        type_name: 0xdfba85,
        comment: 0x9898a3,
        selection: 0x2c5d94,
    };

    pub const DARK_AMBER: Self = Self {
        surface: 0x14100e,
        head: 0x1e1915,
        border: 0x362e27,
        text: 0xebe5dc,
        key: 0xd49b54,
        string: 0xa5c998,
        number: 0xd99b72,
        type_name: 0xe0b575,
        comment: 0x8c8276,
        selection: 0x4a3822,
    };

    pub const DARK_INDIGO: Self = Self {
        surface: 0x1e1e22,
        head: 0x27272c,
        border: 0x333339,
        text: 0xededf1,
        key: 0xa5b4fd,
        string: 0x9ce0b5,
        number: 0xf0c37e,
        type_name: 0x8dd6e8,
        comment: 0x8e8e98,
        selection: 0x2b2c47,
    };

    pub const JETBRAINS_DARK: Self = Self {
        surface: 0x191a1c,
        head: 0x1e1f22,
        border: 0x292b2f,
        text: 0xbcbec4,
        key: 0xcf8e6d,
        string: 0x6aab73,
        number: 0x2aacb8,
        type_name: 0x6fafbd,
        comment: 0x7a7e85,
        selection: 0x214283,
    };

    pub const JETBRAINS_LIGHT: Self = Self {
        surface: 0xffffff,
        head: 0xf7f8fa,
        border: 0xdbe0e8,
        text: 0x080808,
        key: 0x0033b3,
        string: 0x067d17,
        number: 0x1750eb,
        type_name: 0x00627a,
        comment: 0x767a85,
        selection: 0xd4e2ff,
    };

    pub const fn for_theme(theme: ThemePreset) -> Self {
        theme.code_colors()
    }
}

/// Colors for unified/inline diff tints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffColors {
    pub deleted_row: u32,
    pub added_row: u32,
    pub deleted_word: u32,
    pub added_word: u32,
    pub deleted_marker: u32,
    pub added_marker: u32,
    pub number: u32,
    pub expander_bg: u32,
    pub expander_border: u32,
    pub whitespace_row: u32,
    pub whitespace_marker: u32,
    pub whitespace_text: u32,
}

impl DiffColors {
    pub const DARK_MIDNIGHT: Self = Self {
        deleted_row: 0x40282a,
        added_row: 0x223933,
        deleted_word: 0x613638,
        added_word: 0x305548,
        deleted_marker: 0xf7a494,
        added_marker: 0x65d0a7,
        number: 0x848992,
        expander_bg: 0x17181b,
        expander_border: 0x1e1f22,
        whitespace_row: 0x191a1d,
        whitespace_marker: 0x828995,
        whitespace_text: 0xa8afbc,
    };

    pub const LIGHT: Self = Self {
        deleted_row: 0xfdeeee,
        added_row: 0xe9f6ec,
        deleted_word: 0xf6c8c8,
        added_word: 0xbfe8c4,
        deleted_marker: 0xe05252,
        added_marker: 0x34a853,
        number: 0x9a9aa0,
        expander_bg: 0xf0f0f2,
        expander_border: 0xdedee3,
        whitespace_row: 0xf3f3f6,
        whitespace_marker: 0xb4b4bd,
        whitespace_text: 0x85858d,
    };

    pub const DARK: Self = Self {
        deleted_row: 0x35232a,
        added_row: 0x1e3026,
        deleted_word: 0x57282c,
        added_word: 0x2a4f35,
        deleted_marker: 0xff6961,
        added_marker: 0x4bc26b,
        number: 0x77777e,
        expander_bg: 0x26282e,
        expander_border: 0x3c3e45,
        whitespace_row: 0x25272e,
        whitespace_marker: 0x5a5a63,
        whitespace_text: 0x8b8b94,
    };

    pub const DARK_AMBER: Self = Self {
        deleted_row: 0x362022,
        added_row: 0x243122,
        deleted_word: 0x59292c,
        added_word: 0x355031,
        deleted_marker: 0xd97378,
        added_marker: 0x8ac284,
        number: 0x7d746a,
        expander_bg: 0x1e1915,
        expander_border: 0x362e27,
        whitespace_row: 0x221c18,
        whitespace_marker: 0x6b6258,
        whitespace_text: 0x968c80,
    };

    pub const DARK_INDIGO: Self = Self {
        deleted_row: 0x3b242a,
        added_row: 0x1f3a2b,
        deleted_word: 0x59313b,
        added_word: 0x2c523d,
        deleted_marker: 0xf5989d,
        added_marker: 0x6fd99b,
        number: 0x8e8e98,
        expander_bg: 0x202024,
        expander_border: 0x333339,
        whitespace_row: 0x202024,
        whitespace_marker: 0x6e6e78,
        whitespace_text: 0xa1a1aa,
    };

    pub const JETBRAINS_DARK: Self = Self {
        deleted_row: 0x362225,
        added_row: 0x203123,
        deleted_word: 0x583036,
        added_word: 0x2f4d34,
        deleted_marker: 0xf7768e,
        added_marker: 0x6aab73,
        number: 0x7a7e85,
        expander_bg: 0x222428,
        expander_border: 0x313339,
        whitespace_row: 0x1e2024,
        whitespace_marker: 0x6f737a,
        whitespace_text: 0x9397a0,
    };

    pub const JETBRAINS_LIGHT: Self = Self {
        deleted_row: 0xfdecef,
        added_row: 0xe6f7e9,
        deleted_word: 0xf8c6cf,
        added_word: 0xbbe6c4,
        deleted_marker: 0xcf222e,
        added_marker: 0x1a7f37,
        number: 0x767a85,
        expander_bg: 0xf5f7fa,
        expander_border: 0xdbe0e8,
        whitespace_row: 0xf3f5f8,
        whitespace_marker: 0xa8aeb8,
        whitespace_text: 0x6f7480,
    };

    pub const fn for_theme(theme: ThemePreset) -> Self {
        theme.diff_colors()
    }
}

/// Colors for split-diff bridge connectors, center gutter, and folded hunk bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffBridgeColors {
    pub added_row: u32,
    pub added_word: u32,
    pub added_border: u32,
    pub added_accent: u32,
    pub deleted_row: u32,
    pub deleted_word: u32,
    pub deleted_border: u32,
    pub deleted_accent: u32,
    pub modified_row: u32,
    pub modified_word: u32,
    pub modified_border: u32,
    pub modified_accent: u32,
    pub gutter_bg: u32,
    pub fold_bg: u32,
    pub fold_border: u32,
}

impl DiffBridgeColors {
    pub const DARK_MIDNIGHT: Self = Self {
        added_row: DiffColors::DARK_MIDNIGHT.added_row,
        added_word: DiffColors::DARK_MIDNIGHT.added_word,
        added_border: 0x386958,
        added_accent: DiffColors::DARK_MIDNIGHT.added_marker,
        deleted_row: DiffColors::DARK_MIDNIGHT.deleted_row,
        deleted_word: DiffColors::DARK_MIDNIGHT.deleted_word,
        deleted_border: 0x844b46,
        deleted_accent: DiffColors::DARK_MIDNIGHT.deleted_marker,
        modified_row: midnight::ACTIVE_TAB,
        modified_word: 0x1d2f4f,
        modified_border: 0x42648e,
        modified_accent: 0x8ebbff,
        gutter_bg: 0x101115,
        fold_bg: 0x17181b,
        fold_border: 0x1e1f22,
    };

    pub const LIGHT: Self = Self {
        added_row: 0xdaf0e3,
        added_word: 0xb6e3ca,
        added_border: 0x99d1b0,
        added_accent: 0x2f9e62,
        deleted_row: 0xfbe3e4,
        deleted_word: 0xf5c2c5,
        deleted_border: 0xefb0b4,
        deleted_accent: 0xd94848,
        modified_row: 0xdfe8fd,
        modified_word: 0xb8cdfb,
        modified_border: 0xa9c1f5,
        modified_accent: 0x3b6ef5,
        gutter_bg: 0xfafbfc,
        fold_bg: 0xf1f3f5,
        fold_border: 0xe3e6ea,
    };

    pub const DARK: Self = Self {
        added_row: 0x1b3428,
        added_word: 0x28543d,
        added_border: 0x2e6448,
        added_accent: 0x4bc26b,
        deleted_row: 0x392127,
        deleted_word: 0x5c2b35,
        deleted_border: 0x6e3743,
        deleted_accent: 0xff6961,
        modified_row: 0x1f2d47,
        modified_word: 0x2d4775,
        modified_border: 0x3b588c,
        modified_accent: 0x6b9cff,
        gutter_bg: 0x1a1c21,
        fold_bg: 0x252830,
        fold_border: 0x353944,
    };

    pub const DARK_AMBER: Self = Self {
        added_row: 0x243122,
        added_word: 0x355031,
        added_border: 0x3d5c38,
        added_accent: 0x8ac284,
        deleted_row: 0x362022,
        deleted_word: 0x59292c,
        deleted_border: 0x6e353a,
        deleted_accent: 0xd97378,
        modified_row: 0x2f2519,
        modified_word: 0x4d3a23,
        modified_border: 0x6b502f,
        modified_accent: 0xd49b54,
        gutter_bg: 0x181411,
        fold_bg: 0x1e1915,
        fold_border: 0x362e27,
    };

    pub const DARK_INDIGO: Self = Self {
        added_row: DiffColors::DARK_INDIGO.added_row,
        added_word: DiffColors::DARK_INDIGO.added_word,
        added_border: 0x36664b,
        added_accent: DiffColors::DARK_INDIGO.added_marker,
        deleted_row: DiffColors::DARK_INDIGO.deleted_row,
        deleted_word: DiffColors::DARK_INDIGO.deleted_word,
        deleted_border: 0x75414d,
        deleted_accent: DiffColors::DARK_INDIGO.deleted_marker,
        modified_row: 0x26273d,
        modified_word: 0x363857,
        modified_border: 0x565b91,
        modified_accent: 0xa5b4fd,
        gutter_bg: 0x1a1a1e,
        fold_bg: 0x202024,
        fold_border: 0x333339,
    };

    pub const JETBRAINS_DARK: Self = Self {
        added_row: DiffColors::JETBRAINS_DARK.added_row,
        added_word: DiffColors::JETBRAINS_DARK.added_word,
        added_border: 0x3f6b47,
        added_accent: DiffColors::JETBRAINS_DARK.added_marker,
        deleted_row: DiffColors::JETBRAINS_DARK.deleted_row,
        deleted_word: DiffColors::JETBRAINS_DARK.deleted_word,
        deleted_border: 0x7a424a,
        deleted_accent: DiffColors::JETBRAINS_DARK.deleted_marker,
        modified_row: 0x24344d,
        modified_word: jetbrains::ACTIVE_TAB,
        modified_border: 0x45679e,
        modified_accent: 0x548af7,
        gutter_bg: 0x1e1f22,
        fold_bg: 0x25272b,
        fold_border: 0x393b40,
    };

    pub const JETBRAINS_LIGHT: Self = Self {
        added_row: DiffColors::JETBRAINS_LIGHT.added_row,
        added_word: DiffColors::JETBRAINS_LIGHT.added_word,
        added_border: 0x82cf95,
        added_accent: DiffColors::JETBRAINS_LIGHT.added_marker,
        deleted_row: DiffColors::JETBRAINS_LIGHT.deleted_row,
        deleted_word: DiffColors::JETBRAINS_LIGHT.deleted_word,
        deleted_border: 0xe89aa7,
        deleted_accent: DiffColors::JETBRAINS_LIGHT.deleted_marker,
        modified_row: 0xeaf2ff,
        modified_word: jetbrains::LIGHT_ACTIVE_TAB,
        modified_border: 0x95b8f7,
        modified_accent: 0x3574f0,
        gutter_bg: 0xf7f8fa,
        fold_bg: 0xf2f4f8,
        fold_border: 0xdbe0e8,
    };

    pub const fn for_theme(theme: ThemePreset) -> Self {
        theme.diff_bridge_colors()
    }
}

/// Seven light surface palettes and nine dark appearances.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreset {
    FogWhite,
    ShallowBay,
    #[default]
    Sage,
    Linen,
    SilverGray,
    Moonstone,
    JetBrainsLight,
    DarkFogWhite,
    DarkShallowBay,
    DarkLinen,
    DarkSilverGray,
    DarkObsidian,
    DarkAmber,
    DarkIndigo,
    DarkMidnight,
    JetBrainsDark,
}

impl ThemePreset {
    pub const DEFAULT_LIGHT: Self = Self::Moonstone;
    pub const DEFAULT_DARK: Self = Self::DarkMidnight;

    pub const ALL: [Self; 16] = [
        Self::FogWhite,
        Self::ShallowBay,
        Self::Sage,
        Self::Linen,
        Self::SilverGray,
        Self::Moonstone,
        Self::JetBrainsLight,
        Self::DarkFogWhite,
        Self::DarkShallowBay,
        Self::DarkLinen,
        Self::DarkSilverGray,
        Self::DarkObsidian,
        Self::DarkAmber,
        Self::DarkIndigo,
        Self::DarkMidnight,
        Self::JetBrainsDark,
    ];

    /// Whether this theme uses JetBrains Islands floating-card workbench layout.
    pub const fn is_jetbrains_islands(self) -> bool {
        matches!(self, Self::JetBrainsDark | Self::JetBrainsLight)
    }

    /// Whether this theme uses opaque, flat IDE dark chrome (no translucent wallpaper glass).
    pub const fn is_solid_ide_dark(self) -> bool {
        matches!(self, Self::DarkMidnight | Self::JetBrainsDark)
    }

    /// Dedicated active-tab background fill for IDE themes.
    pub const fn active_tab_bg(self) -> Option<u32> {
        match self {
            Self::DarkMidnight => Some(midnight::ACTIVE_TAB),
            Self::JetBrainsDark => Some(jetbrains::ACTIVE_TAB),
            Self::JetBrainsLight => Some(jetbrains::LIGHT_ACTIVE_TAB),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        self.name_in(crate::locale::GlintLocale::ZhCn)
    }

    pub fn name_in(self, locale: crate::locale::GlintLocale) -> &'static str {
        match locale {
            crate::locale::GlintLocale::ZhCn => match self {
                Self::FogWhite => "雾白",
                Self::ShallowBay => "浅湾",
                Self::Sage => "鼠尾草",
                Self::Linen => "亚麻",
                Self::SilverGray => "银灰",
                Self::Moonstone => "月光白",
                Self::JetBrainsLight => "JetBrains Light",
                Self::DarkFogWhite => "深色雾白",
                Self::DarkShallowBay => "深色浅湾",
                Self::DarkLinen => "深色亚麻",
                Self::DarkSilverGray => "深色银灰",
                Self::DarkObsidian => "曜石黑",
                Self::DarkAmber => "琥珀黑",
                Self::DarkIndigo => "靛夜黑",
                Self::DarkMidnight => "午夜黑",
                Self::JetBrainsDark => "JetBrains Dark",
            },
            crate::locale::GlintLocale::EnUs => match self {
                Self::FogWhite => "Fog White",
                Self::ShallowBay => "Shallow Bay",
                Self::Sage => "Sage",
                Self::Linen => "Linen",
                Self::SilverGray => "Silver Gray",
                Self::Moonstone => "Moonstone",
                Self::JetBrainsLight => "JetBrains Light",
                Self::DarkFogWhite => "Dark Fog",
                Self::DarkShallowBay => "Dark Bay",
                Self::DarkLinen => "Dark Linen",
                Self::DarkSilverGray => "Dark Silver",
                Self::DarkObsidian => "Obsidian",
                Self::DarkAmber => "Amber",
                Self::DarkIndigo => "Indigo",
                Self::DarkMidnight => "Midnight",
                Self::JetBrainsDark => "JetBrains Dark",
            },
        }
    }

    pub fn description(self) -> &'static str {
        self.description_in(crate::locale::GlintLocale::ZhCn)
    }

    pub fn description_in(self, locale: crate::locale::GlintLocale) -> &'static str {
        match locale {
            crate::locale::GlintLocale::ZhCn => match self {
                Self::FogWhite => "最轻的中性底色，适合长时间工作。",
                Self::ShallowBay => "一点冷蓝，清爽而不偏紫。",
                Self::Sage => "低饱和灰绿，柔和、安静。",
                Self::Linen => "温暖的米灰，保留清晰的白色层次。",
                Self::SilverGray => "接近铝合金的淡灰，不带明显色相。",
                Self::Moonstone => "中性亮白玻璃，标准明亮的清晰层次。",
                Self::JetBrainsLight => {
                    "JetBrains Islands 浅灰底衬、纯白浮岛面板、浅蓝激活标签与经典 IntelliJ Light 语法配色。"
                }
                Self::DarkFogWhite => "中性石墨玻璃，清晰的浅色文字。",
                Self::DarkShallowBay => "深海灰蓝，安静的冷色层次。",
                Self::DarkLinen => "温暖的深米灰，低亮度工作空间。",
                Self::DarkSilverGray => "深银灰表面，克制的中性层次。",
                Self::DarkObsidian => "接近纯黑的中性玻璃，经典暗黑层次。",
                Self::DarkAmber => "深焙棕黑底色配暖琥珀强调，柔和低眩光的暗色工作区。",
                Self::DarkIndigo => "中性深灰底色配柔和靛蓝强调与薄荷绿状态点，克制而清晰。",
                Self::DarkMidnight => "冷黑底色、浅蓝选区与薄荷绿标记，适合阅读代码和审阅改动。",
                Self::JetBrainsDark => {
                    "JetBrains New UI 暗灰工作区、蓝灰激活标签与暖橙关键字配色，贴近 JetBrains IDE 体验。"
                }
            },
            crate::locale::GlintLocale::EnUs => match self {
                Self::FogWhite => "Ultra-light neutral backdrop suited for long sessions.",
                Self::ShallowBay => "Crisp cool blue tint without purple cast.",
                Self::Sage => "Muted sage green that stays soft and calm.",
                Self::Linen => "Warm beige-gray keeping bright card contrast clear.",
                Self::SilverGray => "Aluminum-like light gray with minimal hue.",
                Self::Moonstone => "Clean neutral glass with bright surface hierarchy.",
                Self::JetBrainsLight => {
                    "JetBrains Islands cool-gray canvas, crisp white floating panels, and IntelliJ Light syntax."
                }
                Self::DarkFogWhite => "Neutral graphite glass paired with crisp light text.",
                Self::DarkShallowBay => "Deep slate blue with calm, cool elevation.",
                Self::DarkLinen => "Warm dark taupe tuned for low-glare workspaces.",
                Self::DarkSilverGray => "Restrained dark silver surfaces with neutral layering.",
                Self::DarkObsidian => "Near-black neutral glass for classic dark mode.",
                Self::DarkAmber => "Deep espresso-black surfaces paired with warm amber accents.",
                Self::DarkIndigo => {
                    "Neutral zinc-charcoal surfaces with soft indigo accents and mint status cues."
                }
                Self::DarkMidnight => {
                    "Cool black surfaces, soft blue selections and mint diff markers."
                }
                Self::JetBrainsDark => {
                    "JetBrains New UI charcoal panels, blue active tabs, and warm Darcula syntax."
                }
            },
        }
    }

    pub const fn palette(self) -> ThemePalette {
        if matches!(self, Self::JetBrainsLight) {
            return ThemePalette {
                canvas: 0xf0f2f6,
                workspace: 0xffffff,
                panel: 0xffffff,
                surface: 0xffffff,
                surface_subtle: 0xf2f4f8,
                preview_start: 0xf0f2f6,
                preview_end: jetbrains::LIGHT_ACTIVE_TAB,
                border: 0xdbe0e8,
                text: 0x1f2328,
                text_muted: 0x5c6470,
                accent: 0x3574f0,
                accent_tint: jetbrains::LIGHT_ACTIVE_TAB,
                green_tint: 0xe6f7e9,
            };
        }
        if matches!(self, Self::JetBrainsDark) {
            return ThemePalette {
                canvas: 0x26282e,
                workspace: 0x191a1c,
                panel: 0x1e1f22,
                surface: 0x23252a,
                surface_subtle: 0x2b2d30,
                preview_start: 0x26282e,
                preview_end: jetbrains::ACTIVE_TAB,
                border: 0x35373d,
                text: 0xbcbec4,
                text_muted: 0x9397a0,
                accent: 0x548af7,
                accent_tint: jetbrains::ACTIVE_TAB,
                green_tint: 0x203123,
            };
        }
        if matches!(self, Self::DarkMidnight) {
            return ThemePalette {
                canvas: 0x0a0b0d,
                workspace: 0x101115,
                panel: 0x101115,
                surface: 0x17181b,
                surface_subtle: 0x1c1d20,
                preview_start: 0x101115,
                preview_end: midnight::ACTIVE_TAB,
                border: 0x28292b,
                text: 0xf4f5f8,
                text_muted: 0xa8afbc,
                accent: 0x8ebbff,
                accent_tint: 0x1d2f4f,
                green_tint: 0x223933,
            };
        }
        if matches!(self, Self::DarkIndigo) {
            return ThemePalette {
                canvas: 0x1a1a1e,
                workspace: 0x232327,
                panel: 0x1a1a1e,
                surface: 0x232327,
                surface_subtle: 0x27272c,
                preview_start: 0x1a1a1e,
                preview_end: 0x2b2c47,
                border: 0x333339,
                text: 0xededf1,
                text_muted: 0xa1a1aa,
                accent: 0xa5b4fd,
                accent_tint: 0x2b2c47,
                green_tint: 0x1f3a2b,
            };
        }
        if matches!(self, Self::DarkAmber) {
            return ThemePalette {
                canvas: 0x14100e,
                workspace: 0x181411,
                panel: 0x1e1915,
                surface: 0x221c18,
                surface_subtle: 0x2d2620,
                preview_start: 0x261f1a,
                preview_end: 0x201b16,
                border: 0x362e27,
                text: 0xebe5dc,
                text_muted: 0xa59b8f,
                accent: 0xd49b54,
                accent_tint: 0x3a2c1c,
                green_tint: 0x2c3828,
            };
        }
        if self.is_dark() {
            let (canvas, preview_start, preview_end) = match self {
                Self::DarkFogWhite => (0x151819, 0x22292c, 0x242d29),
                Self::DarkShallowBay => (0x141b20, 0x22333f, 0x233737),
                Self::DarkLinen => (0x1d1b18, 0x363027, 0x2c322b),
                Self::DarkSilverGray => (0x181a1d, 0x2b2e34, 0x292f31),
                Self::DarkObsidian => (0x141416, 0x202024, 0x1e1e21),
                _ => unreachable!(),
            };
            // Obsidian is the standard near-black set; the other dark presets
            // keep the shared graphite surfaces they have always used.
            let neutral = matches!(self, Self::DarkObsidian);
            let (workspace, panel, surface, surface_subtle, border) = if neutral {
                (0x1b1b1e, 0x212125, 0x212125, 0x303036, 0x38383e)
            } else {
                (0x1b1d23, 0x1e2026, 0x16181e, 0x303238, 0x404248)
            };
            let (text_muted, accent_tint, green_tint) = if neutral {
                (0x9e9ea4, 0x1c3252, 0x2e3d33)
            } else {
                (0xaeaeb2, 0x193654, 0x203e2c)
            };
            return ThemePalette {
                canvas,
                preview_start,
                preview_end,
                workspace,
                panel,
                surface,
                surface_subtle,
                border,
                text: 0xf2f2f7,
                text_muted,
                accent: 0x0a84ff,
                accent_tint,
                green_tint,
            };
        }
        match self {
            Self::FogWhite => ThemePalette {
                canvas: 0xf2f3f2,
                workspace: 0xf8f9f8,
                panel: 0xf6f7f4,
                surface: 0xffffff,
                surface_subtle: 0xe5e9ea,
                preview_start: 0xe5e9ea,
                preview_end: 0xe5ebe8,
                border: 0xe1e5e2,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xdcecff,
                green_tint: 0xe0f2e2,
            },
            Self::ShallowBay => ThemePalette {
                canvas: 0xedf2f5,
                workspace: 0xf3f7f8,
                panel: 0xf0f5f6,
                surface: 0xffffff,
                surface_subtle: 0xd7e3ec,
                preview_start: 0xd7e3ec,
                preview_end: 0xdce9e9,
                border: 0xd3dde1,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xdcecff,
                green_tint: 0xe2f0e7,
            },
            Self::Sage => ThemePalette {
                canvas: 0xeff2ed,
                workspace: 0xf8f9f8,
                panel: 0xf5f7f3,
                surface: 0xffffff,
                surface_subtle: 0xdbe5d9,
                preview_start: 0xdbe5d9,
                preview_end: 0xdce8e1,
                border: 0xe1e5e2,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xdcecff,
                green_tint: 0xe0f2e2,
            },
            Self::Linen => ThemePalette {
                canvas: 0xf4f1eb,
                workspace: 0xf9f6f0,
                panel: 0xf6f2eb,
                surface: 0xfffdf9,
                surface_subtle: 0xe8e1d6,
                preview_start: 0xe8e1d6,
                preview_end: 0xe4e7df,
                border: 0xe1dacf,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xe2edfb,
                green_tint: 0xe4efe5,
            },
            Self::SilverGray => ThemePalette {
                canvas: 0xeff0f2,
                workspace: 0xf6f7f8,
                panel: 0xf2f4f5,
                surface: 0xffffff,
                surface_subtle: 0xdfe2e6,
                preview_start: 0xdfe2e6,
                preview_end: 0xdfe4e5,
                border: 0xd9dde1,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xdcecff,
                green_tint: 0xe1eee5,
            },
            // Moonstone is the standard neutral light set: clear three-tier
            // contrast across outer frame, sidebars, and white main canvas.
            Self::Moonstone => ThemePalette {
                canvas: 0xf1f2f4,
                workspace: 0xffffff,
                panel: 0xf6f7f8,
                surface: 0xffffff,
                surface_subtle: 0xeaecef,
                preview_start: 0xe6e7e9,
                preview_end: 0xe9eaec,
                border: 0xe6e8eb,
                text: 0x1d1d1f,
                text_muted: 0x6e6e73,
                accent: 0x007aff,
                accent_tint: 0xe7eefe,
                green_tint: 0xe4f1e8,
            },
            _ => unreachable!(),
        }
    }

    pub const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::DarkFogWhite
                | Self::DarkShallowBay
                | Self::DarkLinen
                | Self::DarkSilverGray
                | Self::DarkObsidian
                | Self::DarkAmber
                | Self::DarkIndigo
                | Self::DarkMidnight
                | Self::JetBrainsDark
        )
    }

    /// Resolve the original light component tokens to the dark semantic colors.
    /// Light presets retain their existing component appearance.
    pub const fn color(self, value: u32) -> u32 {
        if !self.is_dark() {
            value
        } else {
            self.tokens().resolve(value)
        }
    }

    pub const fn code_colors(self) -> CodeColors {
        match self {
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone => CodeColors::LIGHT,
            Self::JetBrainsLight => CodeColors::JETBRAINS_LIGHT,
            Self::DarkFogWhite
            | Self::DarkShallowBay
            | Self::DarkLinen
            | Self::DarkSilverGray
            | Self::DarkObsidian => CodeColors::DARK,
            Self::DarkAmber => CodeColors::DARK_AMBER,
            Self::DarkIndigo => CodeColors::DARK_INDIGO,
            Self::DarkMidnight => CodeColors::DARK_MIDNIGHT,
            Self::JetBrainsDark => CodeColors::JETBRAINS_DARK,
        }
    }

    pub const fn diff_colors(self) -> DiffColors {
        match self {
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone => DiffColors::LIGHT,
            Self::JetBrainsLight => DiffColors::JETBRAINS_LIGHT,
            Self::DarkFogWhite
            | Self::DarkShallowBay
            | Self::DarkLinen
            | Self::DarkSilverGray
            | Self::DarkObsidian => DiffColors::DARK,
            Self::DarkAmber => DiffColors::DARK_AMBER,
            Self::DarkIndigo => DiffColors::DARK_INDIGO,
            Self::DarkMidnight => DiffColors::DARK_MIDNIGHT,
            Self::JetBrainsDark => DiffColors::JETBRAINS_DARK,
        }
    }

    pub const fn diff_bridge_colors(self) -> DiffBridgeColors {
        match self {
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone => DiffBridgeColors::LIGHT,
            Self::JetBrainsLight => DiffBridgeColors::JETBRAINS_LIGHT,
            Self::DarkFogWhite
            | Self::DarkShallowBay
            | Self::DarkLinen
            | Self::DarkSilverGray
            | Self::DarkObsidian => DiffBridgeColors::DARK,
            Self::DarkAmber => DiffBridgeColors::DARK_AMBER,
            Self::DarkIndigo => DiffBridgeColors::DARK_INDIGO,
            Self::DarkMidnight => DiffBridgeColors::DARK_MIDNIGHT,
            Self::JetBrainsDark => DiffBridgeColors::JETBRAINS_DARK,
        }
    }

    /// Dark wallpaper colors from the corresponding HTML background preset.
    pub const fn wallpaper_colors(self) -> [u32; 4] {
        match self {
            Self::DarkFogWhite => [0x22292c, 0x292c31, 0x2d2b28, 0x242d29],
            Self::DarkShallowBay => [0x22333f, 0x29343e, 0x253136, 0x233737],
            Self::DarkLinen => [0x363027, 0x38332c, 0x352e29, 0x2c322b],
            Self::DarkSilverGray => [0x2b2e34, 0x303237, 0x333231, 0x292f31],
            Self::DarkObsidian => [0x242429, 0x2b2b30, 0x222226, 0x1e1e23],
            Self::DarkMidnight => [self.palette().canvas; 4],
            Self::JetBrainsDark => [self.palette().canvas; 4],
            Self::JetBrainsLight => [0xdce6fa, 0xe6ecf9, 0xebf0f7, 0xe8edf6],
            Self::DarkIndigo => [self.palette().canvas; 4],
            Self::DarkAmber => [0x261f1a, 0x2c241d, 0x231d18, 0x1e1915],
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone => [
                self.palette().preview_start,
                self.palette().canvas,
                self.palette().preview_end,
                self.palette().canvas,
            ],
        }
    }

    /// Ultra-thin glass: the HTML demo surface is rgba(30,32,38,.44).
    pub const fn panel_material(self) -> u32 {
        match self {
            Self::DarkObsidian => 0x26262b70,
            Self::DarkAmber => 0x1e191570,
            Self::DarkIndigo => 0x1a1a1eff,
            Self::DarkMidnight => 0x101115ff,
            Self::JetBrainsDark => 0x1e1f22ff,
            Self::DarkFogWhite | Self::DarkShallowBay | Self::DarkLinen | Self::DarkSilverGray => {
                0x1e202670
            }
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone
            | Self::JetBrainsLight => (self.palette().panel << 8) | 255,
        }
    }

    /// Nearly opaque menu glass carrying the preset's dark hue, so popovers
    /// follow the wallpaper instead of one shared graphite. The HTML demo
    /// surface is rgba(30,32,38,.95) (--g-menu); each dark preset shifts it.
    pub const fn menu_material(self) -> u32 {
        match self {
            Self::DarkFogWhite => 0x1e2225f2,
            Self::DarkShallowBay => 0x1b2731f2,
            Self::DarkLinen => 0x28221bf2,
            Self::DarkSilverGray => 0x1f2227f2,
            Self::DarkObsidian => 0x262629f2,
            Self::DarkAmber => 0x221c18f2,
            Self::DarkIndigo => 0x232327f2,
            Self::DarkMidnight => 0x1c1d20f2,
            Self::JetBrainsDark => 0x2b2d30f2,
            Self::FogWhite
            | Self::ShallowBay
            | Self::Sage
            | Self::Linen
            | Self::SilverGray
            | Self::Moonstone
            | Self::JetBrainsLight => (self.palette().surface << 8) | 255,
        }
    }

    pub const fn glass_line(self) -> u32 {
        if matches!(self, Self::DarkMidnight) {
            0x1e1f22ff
        } else if matches!(self, Self::JetBrainsDark) {
            0x313339ff
        } else if matches!(self, Self::JetBrainsLight) {
            0xdbe0e8ff
        } else if matches!(self, Self::DarkIndigo) {
            0x333339ff
        } else if self.is_dark() {
            0xffffff1f
        } else {
            (self.palette().surface << 8) | 255
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::FogWhite => "fog-white",
            Self::ShallowBay => "shallow-bay",
            Self::Sage => "sage",
            Self::Linen => "linen",
            Self::SilverGray => "silver-gray",
            Self::Moonstone => "moonstone",
            Self::JetBrainsLight => "jetbrains-light",
            Self::DarkFogWhite => "dark-fog-white",
            Self::DarkShallowBay => "dark-shallow-bay",
            Self::DarkLinen => "dark-linen",
            Self::DarkSilverGray => "dark-silver-gray",
            Self::DarkObsidian => "dark-obsidian",
            Self::DarkAmber => "dark-amber",
            Self::DarkIndigo => "dark-indigo",
            Self::DarkMidnight => "dark-midnight",
            Self::JetBrainsDark => "jetbrains-dark",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.id() == id)
    }

    /// Returns semantic design tokens for surfaces, text, accents, and status indicators.
    pub const fn tokens(self) -> ThemeTokens {
        let p = self.palette();
        let dark = self.is_dark();
        if matches!(self, Self::JetBrainsLight) {
            return ThemeTokens {
                canvas: p.canvas,
                workspace: p.workspace,
                panel: p.panel,
                surface: p.surface,
                surface_subtle: p.surface_subtle,
                surface_hover: 0xe8edf5,
                surface_muted: 0xedf0f5,
                preview_start: p.preview_start,
                preview_end: p.preview_end,
                border: p.border,
                border_subtle: 0xe6eaf0,
                border_strong: 0xc7ced9,
                text: p.text,
                text_secondary: 0x3b424d,
                text_muted: p.text_muted,
                text_on_accent: 0xffffff,
                accent: p.accent,
                accent_hover: 0x2b63d9,
                accent_border: 0x3574f0,
                accent_tint: p.accent_tint,
                accent_tint_hover: 0xc9dcff,
                success: DiffColors::JETBRAINS_LIGHT.added_marker,
                success_tint: p.green_tint,
                warning: 0xa66a00,
                warning_bright: 0xd98a00,
                warning_tint: 0xfff4db,
                danger: DiffColors::JETBRAINS_LIGHT.deleted_marker,
                danger_hover: 0xa40e26,
                danger_tint: DiffColors::JETBRAINS_LIGHT.deleted_row,
                danger_tint_hover: DiffColors::JETBRAINS_LIGHT.deleted_word,
                panel_material: self.panel_material(),
                menu_material: self.menu_material(),
                glass_line: self.glass_line(),
            };
        }
        if matches!(self, Self::JetBrainsDark) {
            return ThemeTokens {
                canvas: p.canvas,
                workspace: p.workspace,
                panel: p.panel,
                surface: p.surface,
                surface_subtle: p.surface_subtle,
                surface_hover: 0x303238,
                surface_muted: 0x202226,
                preview_start: p.preview_start,
                preview_end: p.preview_end,
                border: p.border,
                border_subtle: 0x292b2f,
                border_strong: 0x45484f,
                text: p.text,
                text_secondary: 0xa6aab3,
                text_muted: p.text_muted,
                text_on_accent: 0xffffff,
                accent: p.accent,
                accent_hover: 0x70a0ff,
                accent_border: 0x3574f0,
                accent_tint: p.accent_tint,
                accent_tint_hover: 0x375185,
                success: DiffColors::JETBRAINS_DARK.added_marker,
                success_tint: p.green_tint,
                warning: 0xd9a343,
                warning_bright: 0xf2c55c,
                warning_tint: 0x3d3221,
                danger: DiffColors::JETBRAINS_DARK.deleted_marker,
                danger_hover: 0xff94a8,
                danger_tint: DiffColors::JETBRAINS_DARK.deleted_row,
                danger_tint_hover: DiffColors::JETBRAINS_DARK.deleted_word,
                panel_material: self.panel_material(),
                menu_material: self.menu_material(),
                glass_line: self.glass_line(),
            };
        }
        if matches!(self, Self::DarkMidnight) {
            return ThemeTokens {
                canvas: p.canvas,
                workspace: p.workspace,
                panel: p.panel,
                surface: p.surface,
                surface_subtle: p.surface_subtle,
                surface_hover: 0x28292b,
                surface_muted: 0x191a1d,
                preview_start: p.preview_start,
                preview_end: p.preview_end,
                border: p.border,
                border_subtle: 0x1e1f22,
                border_strong: 0x3b3c3d,
                text: p.text,
                text_secondary: 0xb6bfcc,
                text_muted: p.text_muted,
                text_on_accent: p.canvas,
                accent: p.accent,
                accent_hover: 0xa3d3ff,
                accent_border: 0x7091be,
                accent_tint: p.accent_tint,
                accent_tint_hover: 0x263e63,
                success: DiffColors::DARK_MIDNIGHT.added_marker,
                success_tint: p.green_tint,
                warning: 0xe79a6c,
                warning_bright: 0xf0d987,
                warning_tint: 0x382b23,
                danger: DiffColors::DARK_MIDNIGHT.deleted_marker,
                danger_hover: 0xffbdc8,
                danger_tint: DiffColors::DARK_MIDNIGHT.deleted_row,
                danger_tint_hover: DiffColors::DARK_MIDNIGHT.deleted_word,
                panel_material: self.panel_material(),
                menu_material: self.menu_material(),
                glass_line: self.glass_line(),
            };
        }
        if matches!(self, Self::DarkIndigo) {
            return ThemeTokens {
                canvas: p.canvas,
                workspace: p.workspace,
                panel: p.panel,
                surface: p.surface,
                surface_subtle: p.surface_subtle,
                surface_hover: 0x2f2f35,
                surface_muted: 0x202024,
                preview_start: p.preview_start,
                preview_end: p.preview_end,
                border: p.border,
                border_subtle: 0x2b2b31,
                border_strong: 0x3f3f46,
                text: p.text,
                text_secondary: 0xc4c4cc,
                text_muted: p.text_muted,
                text_on_accent: p.canvas,
                accent: p.accent,
                accent_hover: 0xbac6fe,
                accent_border: 0x636ca8,
                accent_tint: p.accent_tint,
                accent_tint_hover: 0x363857,
                success: DiffColors::DARK_INDIGO.added_marker,
                success_tint: p.green_tint,
                warning: 0xf0c37e,
                warning_bright: 0xf6d59a,
                warning_tint: 0x382d1f,
                danger: DiffColors::DARK_INDIGO.deleted_marker,
                danger_hover: 0xfab4b8,
                danger_tint: DiffColors::DARK_INDIGO.deleted_row,
                danger_tint_hover: DiffColors::DARK_INDIGO.deleted_word,
                panel_material: self.panel_material(),
                menu_material: self.menu_material(),
                glass_line: self.glass_line(),
            };
        }
        let amber = matches!(self, Self::DarkAmber);
        ThemeTokens {
            canvas: p.canvas,
            workspace: p.workspace,
            panel: p.panel,
            surface: p.surface,
            surface_subtle: p.surface_subtle,
            surface_hover: if amber {
                0x362d26
            } else if dark {
                0x34353a
            } else {
                0xf0f2f4
            },
            surface_muted: if dark { p.surface_subtle } else { 0xe8ebe8 },
            preview_start: p.preview_start,
            preview_end: p.preview_end,
            border: p.border,
            border_subtle: if dark { p.border } else { 0xe5e5ea },
            border_strong: if dark { p.border } else { 0xd5dae2 },
            text: p.text,
            text_secondary: if dark { p.text } else { 0x48484a },
            text_muted: p.text_muted,
            text_on_accent: if amber { 0x14100e } else { 0xffffff },
            accent: p.accent,
            accent_hover: if amber {
                0xe2ae69
            } else if dark {
                0x3d9bff
            } else {
                0x0874e8
            },
            accent_border: if amber {
                0xc8904a
            } else if dark {
                0x3d9bff
            } else {
                0x6aa9f4
            },
            accent_tint: p.accent_tint,
            accent_tint_hover: if amber {
                0x453422
            } else if dark {
                0x243b55
            } else {
                0xd4e8ff
            },
            success: if amber {
                0x8ac284
            } else if dark {
                0x5be07e
            } else {
                0x24864c
            },
            success_tint: p.green_tint,
            warning: if amber {
                0xe0a458
            } else if dark {
                0xffb340
            } else {
                0xb37716
            },
            warning_bright: if amber {
                0xebb36b
            } else if dark {
                0xffb340
            } else {
                0xff9500
            },
            warning_tint: if amber {
                0x3d2f1d
            } else if dark {
                0x3f3320
            } else {
                0xfff4e0
            },
            danger: if amber {
                0xd97378
            } else if dark {
                0xff6961
            } else {
                0xd9342b
            },
            danger_hover: if amber {
                0xe38489
            } else if dark {
                0xff7b73
            } else {
                0xf0443a
            },
            danger_tint: if amber {
                0x422528
            } else if dark {
                0x492b2d
            } else {
                0xffe9e7
            },
            danger_tint_hover: if amber {
                0x522e32
            } else if dark {
                0x593437
            } else {
                0xffdeda
            },
            panel_material: self.panel_material(),
            menu_material: self.menu_material(),
            glass_line: self.glass_line(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: u32) -> f64 {
        let channel = |shift: u32| {
            let value = ((color >> shift) & 255u32) as f64 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    #[test]
    fn theme_ids_round_trip_and_are_unique() {
        let mut ids = std::collections::HashSet::new();
        for theme in ThemePreset::ALL {
            assert!(ids.insert(theme.id()));
            assert_eq!(ThemePreset::from_id(theme.id()), Some(theme));
        }
        assert_eq!(ids.len(), 16);
        assert_eq!(ThemePreset::from_id("jetbrains-dark"), Some(ThemePreset::JetBrainsDark));
        assert_eq!(ThemePreset::from_id("jetbrains-light"), Some(ThemePreset::JetBrainsLight));
        assert_eq!(ThemePreset::from_id("dark-sage"), None);
        assert_eq!(ThemePreset::from_id("dark-unknown"), None);
        assert_eq!(ThemePreset::default(), ThemePreset::Sage);
    }

    #[test]
    fn jetbrains_dark_matches_new_ui_palette() {
        let theme = ThemePreset::JetBrainsDark;
        assert!(theme.is_dark());
        assert!(theme.is_solid_ide_dark());
        assert_eq!(theme.active_tab_bg(), Some(jetbrains::ACTIVE_TAB));
        let t = theme.tokens();
        let code = theme.code_colors();
        assert_eq!(
            (t.canvas, t.panel, t.workspace, t.surface, t.accent, t.accent_tint),
            (0x26282e, 0x1e1f22, 0x191a1c, 0x23252a, 0x548af7, jetbrains::ACTIVE_TAB)
        );
        assert_eq!(code.surface, t.workspace);
        assert_eq!(code.key, 0xcf8e6d);
        assert_eq!(code.string, 0x6aab73);
        assert_eq!(code.type_name, 0x6fafbd);
        assert_eq!(theme.wallpaper_colors(), [t.canvas; 4]);
    }

    #[test]
    fn jetbrains_light_matches_new_ui_palette() {
        let theme = ThemePreset::JetBrainsLight;
        assert!(!theme.is_dark());
        assert!(theme.is_jetbrains_islands());
        assert_eq!(theme.active_tab_bg(), Some(jetbrains::LIGHT_ACTIVE_TAB));
        let t = theme.tokens();
        let code = theme.code_colors();
        assert_eq!(
            (t.canvas, t.workspace, t.surface, t.accent, t.accent_tint),
            (0xf0f2f6, 0xffffff, 0xffffff, 0x3574f0, jetbrains::LIGHT_ACTIVE_TAB)
        );
        assert_eq!(code.surface, t.workspace);
        assert_eq!(code.key, 0x0033b3);
        assert_eq!(code.string, 0x067d17);
        assert_eq!(code.type_name, 0x00627a);
    }

    #[test]
    fn workbench_midnight_uses_the_same_colors_across_surfaces() {
        let theme = ThemePreset::DEFAULT_DARK;
        assert_eq!(theme, ThemePreset::DarkMidnight);
        assert_eq!(ThemePreset::DEFAULT_LIGHT, ThemePreset::Moonstone);
        let t = theme.tokens();
        let code = theme.code_colors();
        let diff = theme.diff_colors();
        assert_eq!(
            (t.canvas, t.workspace, t.accent),
            (0x0a0b0d, 0x101115, 0x8ebbff)
        );
        assert_eq!(code.surface, t.workspace);
        assert_eq!(code.selection, t.accent_tint);
        assert_eq!(diff.added_row, t.success_tint);
        assert_eq!(theme.diff_bridge_colors().deleted_accent, t.danger);
        assert_eq!(theme.wallpaper_colors(), [t.canvas; 4]);
        for (fg, bg) in [
            (t.text_on_accent, t.accent),
            (t.text, t.accent_tint),
            (t.success, diff.added_row),
            (t.danger, diff.deleted_row),
        ] {
            let a = luminance(fg);
            let b = luminance(bg);
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }

    #[test]
    fn dark_text_has_readable_contrast_on_all_surfaces() {
        for theme in ThemePreset::ALL.into_iter().filter(|theme| theme.is_dark()) {
            let p = theme.palette();
            for background in [p.canvas, p.workspace, p.panel, p.surface, p.surface_subtle] {
                for text in [p.text, p.text_muted] {
                    let contrast = (luminance(text) + 0.05) / (luminance(background) + 0.05);
                    assert!(contrast >= 4.5, "{} contrast: {contrast}", theme.id());
                }
            }
            assert_eq!(theme.color(0xfcfdfc), p.surface);
            assert_eq!(theme.color(0xfafcff), p.surface);
            assert_eq!(theme.color(0xd5dae2), p.border);
            assert_eq!(theme.color(0xdcecff), p.accent_tint);
            assert_eq!(theme.color(0x007aff), p.accent);
            assert_eq!(theme.color(0xffffff), 0xffffff); // white glyphs / switch knobs
        }
    }

    #[test]
    fn dark_menu_glass_is_per_preset_and_nearly_opaque() {
        let mut dark_hues = std::collections::HashSet::new();
        for theme in ThemePreset::ALL.into_iter().filter(|theme| theme.is_dark()) {
            let material = theme.menu_material();
            assert_eq!(material & 0xff, 0xf2, "{} alpha", theme.id());
            dark_hues.insert(material >> 8);
        }
        assert_eq!(dark_hues.len(), 9, "every dark preset needs its own hue");
        for theme in ThemePreset::ALL
            .into_iter()
            .filter(|theme| !theme.is_dark())
        {
            assert_eq!(theme.menu_material() & 0xff, 0xff);
        }
    }

    #[test]
    fn dark_indigo_tokens_match_reference_palette_and_contrast() {
        let theme = ThemePreset::DarkIndigo;
        let t = theme.tokens();
        let code = theme.code_colors();
        let diff = theme.diff_colors();
        assert_eq!(theme.id(), "dark-indigo");
        assert_eq!(
            (t.canvas, t.workspace, t.accent, t.accent_tint),
            (0x1a1a1e, 0x232327, 0xa5b4fd, 0x2b2c47)
        );
        assert_eq!(code.selection, t.accent_tint);
        assert_eq!(diff.added_row, t.success_tint);
        assert_eq!(theme.diff_bridge_colors().modified_accent, t.accent);
        assert_eq!(theme.wallpaper_colors(), [t.canvas; 4]);
        for (fg, bg) in [
            (t.text_on_accent, t.accent),
            (t.accent, t.accent_tint),
            (t.success, diff.added_row),
            (t.danger, diff.deleted_row),
        ] {
            let a = luminance(fg);
            let b = luminance(bg);
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }

    #[test]
    fn light_component_tokens_keep_their_original_colors() {
        for theme in ThemePreset::ALL
            .into_iter()
            .filter(|theme| !theme.is_dark())
        {
            for token in [0xfcfdfc, 0x007aff, 0xe1e5e2, 0x48484a, 0xdcecff] {
                assert_eq!(theme.color(token), token);
            }
        }
    }

    #[test]
    fn semantic_tokens_preserve_contrast_and_status_roles() {
        for theme in ThemePreset::ALL {
            let t = theme.tokens();
            let p = theme.palette();
            assert_eq!(t.canvas, p.canvas);
            assert_eq!(t.accent, p.accent);
            assert_eq!(t.success_tint, p.green_tint);
            assert_eq!(t.panel_material, theme.panel_material());
            assert_eq!(t.menu_material, theme.menu_material());
            assert_eq!(t.glass_line, theme.glass_line());
            let surfaces: &[u32] = if theme.is_dark() {
                &[t.canvas, t.workspace, t.panel, t.surface, t.surface_subtle]
            } else {
                &[t.canvas, t.workspace, t.panel, t.surface]
            };
            for &background in surfaces {
                for text in [t.text, t.text_muted] {
                    let contrast = if theme.is_dark() {
                        (luminance(text) + 0.05) / (luminance(background) + 0.05)
                    } else {
                        (luminance(background) + 0.05) / (luminance(text) + 0.05)
                    };
                    let min_contrast = if theme.is_dark() { 4.5 } else { 4.0 };
                    assert!(
                        contrast >= min_contrast,
                        "{} token contrast: {contrast}",
                        theme.id()
                    );
                }
            }
            assert_ne!(t.success, t.warning);
            assert_ne!(t.warning, t.danger);

            let code = theme.code_colors();
            let code_contrast = if theme.is_dark() {
                (luminance(code.text) + 0.05) / (luminance(code.surface) + 0.05)
            } else {
                (luminance(code.surface) + 0.05) / (luminance(code.text) + 0.05)
            };
            assert!(
                code_contrast >= 4.5,
                "{} code contrast: {code_contrast}",
                theme.id()
            );

            let bridge = theme.diff_bridge_colors();
            if theme.is_dark() {
                assert!(luminance(bridge.gutter_bg) < 0.2, "{}", theme.id());
                assert!(luminance(bridge.fold_bg) < 0.2, "{}", theme.id());
            } else {
                assert!(luminance(bridge.gutter_bg) > 0.7, "{}", theme.id());
                assert!(luminance(bridge.fold_bg) > 0.7, "{}", theme.id());
            }
        }
    }

    #[test]
    fn theme_names_and_descriptions_support_multiple_locales() {
        for theme in ThemePreset::ALL {
            assert_eq!(
                theme.name(),
                theme.name_in(crate::locale::GlintLocale::ZhCn)
            );
            assert_eq!(
                theme.description(),
                theme.description_in(crate::locale::GlintLocale::ZhCn)
            );
            assert!(!theme.name_in(crate::locale::GlintLocale::EnUs).is_empty());
            assert!(
                !theme
                    .description_in(crate::locale::GlintLocale::EnUs)
                    .is_empty()
            );
        }
        assert_eq!(
            ThemePreset::FogWhite.name_in(crate::locale::GlintLocale::EnUs),
            "Fog White"
        );
    }
}
