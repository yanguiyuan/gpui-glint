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
