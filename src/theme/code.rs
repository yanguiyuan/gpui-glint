use super::ThemePreset;
use super::palette::{jetbrains, midnight};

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

    pub const LIQUID_GLASS_LIGHT: Self = Self {
        surface: 0xf9fbfe,
        head: 0xf0f4fa,
        border: 0xd2dce9,
        text: 0x16191f,
        key: 0x0066cc,
        string: 0xb8332a,
        number: 0x5e42c2,
        type_name: 0x0b7285,
        comment: 0x637083,
        selection: 0xcce4ff,
    };

    pub const LIQUID_GLASS_DARK: Self = Self {
        surface: 0x1d1d1e,
        head: 0x212122,
        border: 0x3a3a3c,
        text: 0xf2f2f5,
        key: 0x64b5ff,
        string: 0xff9482,
        number: 0xc4a7ff,
        type_name: 0x5ce1e6,
        comment: 0x98989e,
        selection: 0x243b57,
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

    pub const LIQUID_GLASS_LIGHT: Self = Self {
        deleted_row: 0xfdecee,
        added_row: 0xe6f8ec,
        deleted_word: 0xf8c4cb,
        added_word: 0xb8e9c6,
        deleted_marker: 0xd93025,
        added_marker: 0x1f9d4c,
        number: 0x6b778a,
        expander_bg: 0xf0f4fa,
        expander_border: 0xd2dce9,
        whitespace_row: 0xf2f6fb,
        whitespace_marker: 0xa4b0c2,
        whitespace_text: 0x637083,
    };

    pub const LIQUID_GLASS_DARK: Self = Self {
        deleted_row: 0x382025,
        added_row: 0x1b3326,
        deleted_word: 0x592b34,
        added_word: 0x284f39,
        deleted_marker: 0xff5e57,
        added_marker: 0x32d74b,
        number: 0x8a8a90,
        expander_bg: 0x242426,
        expander_border: 0x3a3a3c,
        whitespace_row: 0x212123,
        whitespace_marker: 0x6e6e73,
        whitespace_text: 0x9e9ea4,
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

    pub const LIQUID_GLASS_LIGHT: Self = Self {
        added_row: DiffColors::LIQUID_GLASS_LIGHT.added_row,
        added_word: DiffColors::LIQUID_GLASS_LIGHT.added_word,
        added_border: 0x7fd49a,
        added_accent: DiffColors::LIQUID_GLASS_LIGHT.added_marker,
        deleted_row: DiffColors::LIQUID_GLASS_LIGHT.deleted_row,
        deleted_word: DiffColors::LIQUID_GLASS_LIGHT.deleted_word,
        deleted_border: 0xf09aa5,
        deleted_accent: DiffColors::LIQUID_GLASS_LIGHT.deleted_marker,
        modified_row: 0xe6f2ff,
        modified_word: 0xc4dfff,
        modified_border: 0x8cc2ff,
        modified_accent: 0x007aff,
        gutter_bg: 0xf4f8fd,
        fold_bg: 0xedf3fb,
        fold_border: 0xd2dce9,
    };

    pub const LIQUID_GLASS_DARK: Self = Self {
        added_row: DiffColors::LIQUID_GLASS_DARK.added_row,
        added_word: DiffColors::LIQUID_GLASS_DARK.added_word,
        added_border: 0x2f7556,
        added_accent: DiffColors::LIQUID_GLASS_DARK.added_marker,
        deleted_row: DiffColors::LIQUID_GLASS_DARK.deleted_row,
        deleted_word: DiffColors::LIQUID_GLASS_DARK.deleted_word,
        deleted_border: 0x873f4d,
        deleted_accent: DiffColors::LIQUID_GLASS_DARK.deleted_marker,
        modified_row: 0x18304d,
        modified_word: 0x224670,
        modified_border: 0x3e74b5,
        modified_accent: 0x409cff,
        gutter_bg: 0x1d1d1e,
        fold_bg: 0x252527,
        fold_border: 0x3a3a3c,
    };

    pub const fn for_theme(theme: ThemePreset) -> Self {
        theme.diff_bridge_colors()
    }
}
