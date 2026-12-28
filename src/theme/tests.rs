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
fn preset_table_indices_match_enum_discriminants_and_gradient_flags() {
    for (expected, theme) in ThemePreset::ALL.into_iter().enumerate() {
        assert_eq!(theme.index(), expected, "{}", theme.id());
        assert_eq!(theme.spec().id, theme.id());
    }
    assert!(!ThemePreset::DarkMidnight.has_gradient_wallpaper());
    assert!(!ThemePreset::JetBrainsDark.has_gradient_wallpaper());
    assert!(!ThemePreset::DarkIndigo.has_gradient_wallpaper());
    assert!(ThemePreset::LiquidGlassLight.has_gradient_wallpaper());
    assert!(ThemePreset::LiquidGlassDark.has_gradient_wallpaper());
    assert!(ThemePreset::JetBrainsLight.has_gradient_wallpaper());
    assert!(ThemePreset::DarkObsidian.has_gradient_wallpaper());
}

#[test]
fn theme_ids_round_trip_and_are_unique() {
    let mut ids = std::collections::HashSet::new();
    for theme in ThemePreset::ALL {
        assert!(ids.insert(theme.id()));
        assert_eq!(ThemePreset::from_id(theme.id()), Some(theme));
    }
    assert_eq!(ids.len(), 18);
    assert_eq!(ThemePreset::from_id("jetbrains-dark"), Some(ThemePreset::JetBrainsDark));
    assert_eq!(ThemePreset::from_id("jetbrains-light"), Some(ThemePreset::JetBrainsLight));
    assert_eq!(ThemePreset::from_id("liquid-glass-light"), Some(ThemePreset::LiquidGlassLight));
    assert_eq!(ThemePreset::from_id("liquid-glass-dark"), Some(ThemePreset::LiquidGlassDark));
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
    assert_eq!(dark_hues.len(), 10, "every dark preset needs its own hue");
    for theme in ThemePreset::ALL
        .into_iter()
        .filter(|theme| !theme.is_dark())
    {
        if theme == ThemePreset::LiquidGlassLight {
            assert_eq!(theme.menu_material() & 0xff, 0xde);
        } else {
            assert_eq!(theme.menu_material() & 0xff, 0xff);
        }
    }
}

#[test]
fn liquid_glass_light_and_dark_materials_and_palette() {
    for theme in [ThemePreset::LiquidGlassLight, ThemePreset::LiquidGlassDark] {
        assert!(theme.is_liquid_glass());
        assert!(theme.uses_floating_islands());
        assert!(!theme.is_jetbrains_islands());
        assert!(theme.has_wallpaper());
        assert!(theme.uses_glass_blur());
        assert_eq!(theme.island_radius(), 16.);
        assert!((theme.panel_material() & 0xff) < 0xff);
        assert!((theme.workspace_material() & 0xff) < 0xff);
        assert!((theme.menu_material() & 0xff) < 0xff);
        assert!((theme.glass_rim_highlight() & 0xff) > 0);
        assert!((theme.glass_shadow_color() & 0xff) > 0);

        let t = theme.tokens();
        let code = theme.code_colors();
        assert_eq!(code.surface, t.workspace);
        let a = luminance(t.text);
        let b = luminance(t.workspace);
        assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        let c = luminance(t.text_muted);
        assert!((c.max(b) + 0.05) / (c.min(b) + 0.05) >= 4.5);
    }
    assert!(!ThemePreset::LiquidGlassLight.is_dark());
    assert!(ThemePreset::LiquidGlassDark.is_dark());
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

#[gpui::test]
fn global_active_theme_defaults_updates_and_notifies_observers(cx: &mut gpui::TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    let observed = Rc::new(Cell::new(None));
    let observed_ref = observed.clone();

    cx.update(|cx| {
        assert_eq!(active_theme(cx), ThemePreset::default());
        cx.observe_global::<ActiveTheme>(move |cx| {
            observed_ref.set(Some(active_theme(cx)));
        })
        .detach();

        set_active_theme(cx, ThemePreset::DarkMidnight);
        assert_eq!(active_theme(cx), ThemePreset::DarkMidnight);
        assert_eq!(cx.active_theme(), ThemePreset::DarkMidnight);
        assert_eq!(
            cx.theme_palette().canvas,
            ThemePreset::DarkMidnight.palette().canvas
        );
        assert_eq!(
            cx.theme_tokens().accent,
            ThemePreset::DarkMidnight.tokens().accent
        );
    });
    assert_eq!(observed.get(), Some(ThemePreset::DarkMidnight));

    // Re-setting the same theme is a no-op and does not fire another notification.
    observed.set(None);
    cx.update(|cx| {
        set_active_theme(cx, ThemePreset::DarkMidnight);
    });
    assert_eq!(observed.get(), None);

    // desktop re-exports share the exact same Global type.
    cx.update(|cx| {
        crate::desktop::set_active_theme(cx, ThemePreset::Moonstone);
        assert_eq!(active_theme(cx), ThemePreset::Moonstone);
    });
    assert_eq!(observed.get(), Some(ThemePreset::Moonstone));
}

#[gpui::test]
fn stateful_components_follow_global_theme_respect_override_and_clear_theme(
    cx: &mut gpui::TestAppContext,
) {
    use crate::components::{
        CodeCard, DataTable, RoundedCard, Select, SelectOption, TableCell, TableColumn, TableRow,
        TextEntry,
    };
    use gpui::{AppContext, Context, Entity, IntoElement, ParentElement, Render, Window, div};

    struct Host {
        entry: Entity<TextEntry>,
        select: Entity<Select>,
        table: Entity<DataTable>,
        code: Entity<CodeCard>,
        pinned_code: Entity<CodeCard>,
        dark_code: Entity<CodeCard>,
        #[cfg(feature = "markdown")]
        doc: Entity<crate::components::DocumentEditor>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut root = div()
                .child(self.entry.clone())
                .child(self.select.clone())
                .child(self.table.clone())
                .child(self.code.clone())
                .child(self.pinned_code.clone())
                .child(self.dark_code.clone())
                .child(RoundedCard::new().child("card"));
            #[cfg(feature = "markdown")]
            {
                root = root.child(self.doc.clone());
            }
            root
        }
    }

    let (host, window) = cx.add_window_view(|_, cx| Host {
        entry: cx.new(|cx| TextEntry::new(cx, "placeholder", "hello")),
        select: cx.new(|cx| Select::new([SelectOption::new("a", "A")], cx)),
        table: cx.new(|cx| {
            DataTable::new(
                cx,
                [TableColumn::new("Col", 120.)],
                [TableRow::new("r1", [TableCell::text("val")])],
            )
        }),
        code: cx.new(|cx| CodeCard::new(cx, "rust", "fn main() {}")),
        pinned_code: cx.new(|cx| {
            CodeCard::new(cx, "rust", "fn main() {}").theme(ThemePreset::DarkObsidian)
        }),
        dark_code: cx.new(|cx| CodeCard::new(cx, "rust", "fn main() {}").dark(true)),
        #[cfg(feature = "markdown")]
        doc: cx.new(|cx| crate::components::DocumentEditor::new(cx, "# Title\n\nBody")),
    });

    window.update(|_, cx| {
        set_active_theme(cx, ThemePreset::DarkMidnight);
    });
    window.run_until_parked();

    host.read_with(window, |host, cx| {
        assert_eq!(active_theme(cx), ThemePreset::DarkMidnight);
        assert_eq!(
            resolve_theme(None, cx),
            ThemePreset::DarkMidnight
        );
        assert_eq!(
            resolve_theme(Some(ThemePreset::DarkObsidian), cx),
            ThemePreset::DarkObsidian
        );
        // Ensure child entities remain usable and render without panic across switches.
        assert_eq!(host.entry.read(cx).value(), "hello");
        assert_eq!(host.select.read(cx).value(), None);
        assert_eq!(host.table.read(cx).selected_ids().count(), 0);
        assert_eq!(host.code.read(cx).content(), "fn main() {}");
        assert_eq!(host.pinned_code.read(cx).content(), "fn main() {}");
        assert_eq!(host.dark_code.read(cx).content(), "fn main() {}");
    });

    // Switch back to a light preset; dark_code stays dark via dark_override, pinned_code stays DarkObsidian.
    window.update(|_, cx| {
        set_active_theme(cx, ThemePreset::Moonstone);
    });
    window.run_until_parked();

    host.update(window, |host, cx| {
        host.pinned_code.update(cx, |card, cx| {
            card.clear_theme(cx);
        });
        host.dark_code.update(cx, |card, cx| {
            card.clear_theme(cx);
        });
        #[cfg(feature = "markdown")]
        host.doc.update(cx, |doc, cx| {
            doc.set_theme(ThemePreset::JetBrainsDark, cx);
            doc.clear_theme(cx);
        });
    });
    window.run_until_parked();

    window.update(|_, cx| {
        set_active_theme(cx, ThemePreset::JetBrainsLight);
    });
    window.run_until_parked();
}
