use super::*;

#[test]
fn terminal_external_model_round_trip() {
    use crate::external_agent::{ExternalAgentCatalog, ExternalAgentConfig, ExternalModelOption};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("providers.json");
    std::fs::write(&path, r#"{"providers":[],"active":null,"active_model":""}"#).unwrap();
    let mut catalog = provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
    let mut agents = ExternalAgentCatalog::default();
    let agent = ExternalAgentConfig {
        command: "agy".into(),
        models: vec![ExternalModelOption {
            id: "test:one/2".into(),
            name: "Test".into(),
        }],
        ..Default::default()
    };
    agents.agents.insert("antigravity".into(), agent.clone());
    agents.agents.insert(
        "disabled".into(),
        ExternalAgentConfig {
            enabled: false,
            ..agent
        },
    );
    let options = terminal_ai_options(&catalog, &agents);
    assert_eq!(options.len(), 2);
    assert!(options[1].label.contains("agy"));
    catalog.select_terminal(&options[1].value, &agents).unwrap();
    catalog.save(&path).unwrap();
    let mut loaded = provider_catalog::ProviderCatalog::load(&path, &[]).unwrap();
    assert_eq!(loaded.terminal_selection_value(), options[1].value.as_ref());
    assert_eq!(loaded.terminal_model, "test:one/2");
    agents.agents.clear();
    assert!(terminal_ai_options(&loaded, &agents)[1].disabled);
    assert!(loaded.select_terminal(&options[1].value, &agents).is_err());
    loaded.select_terminal("", &agents).unwrap();
    assert!(loaded.terminal_external_agent.is_none());
    assert_eq!(loaded.terminal_selection_value(), "");
}

#[cfg(test)]
mod context_tests {
    use super::*;

    #[gpui::test]
    fn provider_response_timeout_setting_validates_persists_and_loads(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let config = provider::Config {
            name: "Timeout test".into(),
            model: "test-model".into(),
            models: vec!["test-model".into()],
            ..Default::default()
        };
        let id = config.id;
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            h.page = crate::Page::Settings;
            h.catalog.providers.push(config.clone());
            h.provider_settings.load(config, String::new(), false, cx);
            h.provider_settings.section = Section::Provider;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();
        assert!(window.debug_bounds("provider-response-timeout").is_none());
        assert!(window.debug_bounds("provider-max-output-tokens").is_none());
        for selector in [
            "provider-auth-env",
            "provider-auth-key",
            "provider-protocol-anthropic",
            "provider-protocol-openai",
            "provider-tab-models",
            "provider-tab-connection",
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
            window.run_until_parked();
            host.read_with(window, |h, _| match selector {
                "provider-auth-env" => assert!(h.provider_settings.use_env),
                "provider-auth-key" => assert!(!h.provider_settings.use_env),
                "provider-protocol-anthropic" => {
                    assert!(h.provider_settings.protocol == provider::Protocol::Anthropic)
                }
                "provider-protocol-openai" => {
                    assert!(h.provider_settings.protocol == provider::Protocol::OpenAi)
                }
                "provider-tab-models" => assert!(h.provider_settings.tab == ProviderTab::Models),
                "provider-tab-connection" => {
                    assert!(h.provider_settings.tab == ProviderTab::Connection)
                }
                _ => unreachable!(),
            });
        }
        let trigger = window.debug_bounds("glass-collapse-panel-trigger").unwrap();
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(window.debug_bounds("provider-response-timeout").is_some());
        assert!(window.debug_bounds("provider-max-output-tokens").is_some());
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window
            .background_executor
            .advance_clock(std::time::Duration::from_millis(300));
        window.run_until_parked();
        assert!(window.debug_bounds("provider-response-timeout").is_none());
        assert!(window.debug_bounds("provider-max-output-tokens").is_none());
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.update(window, |h, cx| {
            for invalid in ["", "0", "86401", "1.5", "abc"] {
                h.provider_settings
                    .response_timeout
                    .update(cx, |e, cx| e.set_value(invalid, cx));
                h.save_provider(false, cx);
                assert!(
                    h.provider_settings
                        .message
                        .as_deref()
                        .unwrap()
                        .contains("1–86400")
                );
                assert_eq!(
                    h.catalog
                        .providers
                        .iter()
                        .find(|p| p.id == id)
                        .unwrap()
                        .response_timeout_seconds,
                    180
                );
            }
            h.provider_settings
                .response_timeout
                .update(cx, |e, cx| e.set_value("600", cx));
            for invalid in ["0", "1000001", "abc"] {
                h.provider_settings
                    .max_output_tokens
                    .update(cx, |e, cx| e.set_value(invalid, cx));
                h.save_provider(false, cx);
                assert!(
                    h.provider_settings
                        .message
                        .as_deref()
                        .unwrap()
                        .contains("1–1000000")
                );
                assert_eq!(
                    h.catalog
                        .providers
                        .iter()
                        .find(|p| p.id == id)
                        .unwrap()
                        .max_output_tokens,
                    None
                );
            }
            h.provider_settings
                .max_output_tokens
                .update(cx, |e, cx| e.set_value("16K", cx));
            h.save_provider(false, cx);
            let catalog =
                crate::provider_catalog::ProviderCatalog::load(&h.catalog_path(), &[]).unwrap();
            let saved = catalog.providers.into_iter().find(|p| p.id == id).unwrap();
            assert_eq!(saved.response_timeout_seconds, 600);
            assert_eq!(saved.max_output_tokens, Some(16000));
            h.provider_settings
                .load(provider::Config::default(), String::new(), false, cx);
            assert_eq!(h.provider_settings.response_timeout.read(cx).value(), "180");
            assert_eq!(h.provider_settings.max_output_tokens.read(cx).value(), "");
            h.provider_settings.load(saved, String::new(), false, cx);
            assert_eq!(h.provider_settings.response_timeout.read(cx).value(), "600");
            assert_eq!(
                h.provider_settings.max_output_tokens.read(cx).value(),
                "16000"
            );
            h.provider_settings
                .max_output_tokens
                .update(cx, |e, cx| e.set_value("", cx));
            h.save_provider(false, cx);
            let catalog =
                crate::provider_catalog::ProviderCatalog::load(&h.catalog_path(), &[]).unwrap();
            let cleared = catalog.providers.into_iter().find(|p| p.id == id).unwrap();
            assert_eq!(cleared.max_output_tokens, None);
            h.provider_settings.load(cleared, String::new(), false, cx);
            assert_eq!(h.provider_settings.max_output_tokens.read(cx).value(), "");
            assert!(!h.provider_settings.more_settings.read(cx).is_expanded());
        });
    }

    struct ModelRows {
        added: Vec<String>,
    }
    impl Render for ModelRows {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(600.))
                .flex()
                .flex_col()
                .children(["gpt-a", "gpt-b"].into_iter().map(|model| {
                    available_model_row(
                        model,
                        self.added.iter().any(|added| added == model),
                        ThemePreset::Moonstone,
                        cx.listener(move |this, _, _, cx| {
                            this.added.push(model.into());
                            cx.notify();
                        }),
                    )
                }))
        }
    }
    #[gpui::test]
    fn compaction_settings_validate_and_persist_custom_percentage(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            h.page = crate::Page::Settings;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();
        for (input, expected) in [("90", 90), ("100", 90), ("75%", 75)] {
            host.update(window, |h, cx| {
                h.provider_settings
                    .compaction_threshold
                    .update(cx, |e, cx| e.set_value(input, cx));
                cx.notify();
            });
            window.run_until_parked();
            let save = window.debug_bounds("save-compaction-settings").unwrap();
            window.simulate_click(save.center(), gpui::Modifiers::default());
            window.run_until_parked();
            host.read_with(window, |h, _| {
                assert_eq!(h.history.compaction_settings.threshold_percent, expected)
            });
        }
        host.read_with(window, |h, _| {
            h.history.save(&h.path).unwrap();
            assert_eq!(
                History::load(&h.path)
                    .unwrap()
                    .compaction_settings
                    .threshold_percent,
                75
            );
        });
    }

    #[test]
    fn appearance_segments_map_every_preset_to_light_or_dark() {
        for theme in ThemePreset::ALL {
            assert_eq!(
                appearance_segment(theme),
                usize::from(theme.is_dark()),
                "{}",
                theme.name()
            );
        }
        assert_eq!(appearance_segment(ThemePreset::Sage), 0);
        assert_eq!(appearance_segment(ThemePreset::Moonstone), 0);
        assert_eq!(appearance_segment(ThemePreset::DarkLinen), 1);
        assert_eq!(appearance_segment(ThemePreset::DarkObsidian), 1);
        assert_eq!(appearance_segment(ThemePreset::DarkAmber), 1);
    }

    #[gpui::test]
    fn appearance_segments_switch_the_window_theme(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            gpui_glint::theme::set_active_theme(cx, ThemePreset::Moonstone);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();
        let dark = window.debug_bounds("theme-appearance-dark").unwrap();
        window.simulate_click(dark.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::DarkMidnight);
            assert!(h.theme(cx).is_dark());
        });
        let light = window.debug_bounds("theme-appearance-light").unwrap();
        window.simulate_click(light.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert!(h.theme(cx) == ThemePreset::Moonstone);
            assert!(!h.theme(cx).is_dark());
        });
    }

    #[gpui::test]
    fn theme_selector_switches_to_any_available_preset(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(directory.path().join("sessions.json"), cx);
            gpui_glint::theme::set_active_theme(cx, ThemePreset::Moonstone);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            h
        });
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(
                h.provider_settings.theme_selector.read(cx).available_themes(),
                &ThemePreset::ALL
            );
        });
        host.update(window, |h, cx| {
            h.provider_settings.theme_selector.update(cx, |_, cx| {
                cx.emit(ThemeSelectorEvent::Changed(ThemePreset::DarkIndigo));
            });
        });
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::DarkIndigo);
            assert_eq!(
                h.provider_settings.theme_selector.read(cx).selected_theme(),
                ThemePreset::DarkIndigo
            );
        });
    }

    #[gpui::test]
    fn separate_light_and_dark_theme_cards_link_with_day_night_toggle_and_persist(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(path.clone(), cx);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            h
        });
        window.simulate_resize(size(px(1440.), px(1400.)));
        window.run_until_parked();

        // Pick JetBrains Light under Light themes
        let light_card = window.debug_bounds("theme-card-jetbrains-light").unwrap();
        window.simulate_click(light_card.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsLight);
            assert_eq!(h.host_light_theme(), ThemePreset::JetBrainsLight);
            assert_eq!(h.host_dark_theme(), ThemePreset::DEFAULT_DARK);
        });

        // Pick JetBrains Dark under Dark themes
        let dark_card = window.debug_bounds("theme-card-jetbrains-dark").unwrap();
        window.simulate_click(dark_card.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsDark);
            assert_eq!(h.host_light_theme(), ThemePreset::JetBrainsLight);
            assert_eq!(h.host_dark_theme(), ThemePreset::JetBrainsDark);
        });

        // Day/night toggle switches between JetBrains Dark <-> JetBrains Light
        host.update(window, |h, cx| {
            let next = h.toggle_host_theme(cx);
            assert_eq!(next, ThemePreset::JetBrainsLight);
        });
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsLight);
        });

        host.update(window, |h, cx| {
            let next = h.toggle_host_theme(cx);
            assert_eq!(next, ThemePreset::JetBrainsDark);
        });
        window.run_until_parked();

        // Appearance segmented control also respects the chosen light/dark pair
        let light_seg = window.debug_bounds("theme-appearance-light").unwrap();
        window.simulate_click(light_seg.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsLight);
        });

        let dark_seg = window.debug_bounds("theme-appearance-dark").unwrap();
        window.simulate_click(dark_seg.center(), gpui::Modifiers::default());
        window.run_until_parked();
        host.read_with(window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsDark);
        });

        // Persisted history restores both choices and the active mode across relaunch
        host.read_with(window, |h, _| {
            assert_eq!(
                h.history.theme_preferences.light_theme(),
                ThemePreset::JetBrainsLight
            );
            assert_eq!(
                h.history.theme_preferences.dark_theme(),
                ThemePreset::JetBrainsDark
            );
            assert_eq!(
                h.history.theme_preferences.active_theme(),
                ThemePreset::JetBrainsDark
            );
            h.history.save(&path).unwrap();
        });
        let saved = crate::model::History::load(&path).unwrap();
        assert_eq!(
            saved.theme_preferences.light_theme(),
            ThemePreset::JetBrainsLight
        );
        assert_eq!(
            saved.theme_preferences.dark_theme(),
            ThemePreset::JetBrainsDark
        );
        assert_eq!(
            saved.theme_preferences.active_theme(),
            ThemePreset::JetBrainsDark
        );

        let (reloaded, reloaded_window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(path.clone(), cx));
        reloaded.read_with(reloaded_window, |h, cx| {
            assert_eq!(h.theme(cx), ThemePreset::JetBrainsDark);
            assert_eq!(h.host_light_theme(), ThemePreset::JetBrainsLight);
            assert_eq!(h.host_dark_theme(), ThemePreset::JetBrainsDark);
        });
    }

    #[gpui::test]
    fn repeated_add_labels_dispatch_to_the_correct_model_once(cx: &mut gpui::TestAppContext) {
        let (view, window) = cx.add_window_view(|_, _| ModelRows { added: Vec::new() });
        view.update(window, |_, cx| cx.notify());
        for model in ["add-model:gpt-b", "add-model:gpt-a"] {
            let button = window.debug_bounds(model).unwrap();
            window.simulate_click(button.center(), gpui::Modifiers::default());
        }
        let button = window.debug_bounds("add-model:gpt-b").unwrap();
        window.simulate_click(button.center(), gpui::Modifiers::default());
        view.read_with(window, |view, _| assert_eq!(view.added, ["gpt-b", "gpt-a"]));
    }

    #[test]
    fn manual_context_windows_validate_and_empty_means_auto() {
        assert_eq!(parse_context_window(""), Ok(None));
        assert_eq!(parse_context_window("1,048,576"), Ok(Some(1048576)));
        assert_eq!(parse_context_window("128_000"), Ok(Some(128000)));
        assert_eq!(parse_context_window("1M"), Ok(Some(1_000_000)));
        assert_eq!(parse_context_window("256K"), Ok(Some(256_000)));
        assert_eq!(parse_context_window("1.5m"), Ok(Some(1_500_000)));
        assert_eq!(parse_context_window("1.25k"), Ok(Some(1_250)));
        for invalid in [
            "0",
            "-1",
            "128G",
            "1.5",
            "unknown",
            "18446744073709551615M",
            "0.0000001M",
        ] {
            assert!(parse_context_window(invalid).is_err());
        }
    }

    #[gpui::test]
    fn appearance_diff_style_persists_and_updates_open_cards(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            let card = cx.new(|cx| gpui_glint::components::DiffCard::new(cx, "rust", "a\n", "b\n"));
            h.git_ui.diff = Some(crate::git_ui::CommitDiff {
                fallback: None,
                commit: "abc12345".into(),
                base: None,
                path: "src/lib.rs".into(),
                stash_untracked: None,
                card: Some(card),
                error: None,
            });
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();

        for (selector, expected) in [
            (
                "diff-style-bridge",
                gpui_glint::components::DiffStyle::Bridge,
            ),
            ("diff-style-split", gpui_glint::components::DiffStyle::Split),
            (
                "diff-style-classic",
                gpui_glint::components::DiffStyle::Classic,
            ),
        ] {
            let option = window.debug_bounds(selector).unwrap();
            window.simulate_click(option.center(), gpui::Modifiers::default());
            window.run_until_parked();
            host.read_with(window, |h, cx| {
                assert_eq!(h.history.diff_style, expected);
                let card = h.git_ui.diff.as_ref().unwrap().card.as_ref().unwrap();
                assert_eq!(card.read(cx).diff_style_mode(), expected);
                h.history.save(&sessions_path).unwrap();
            });
            assert_eq!(
                crate::model::History::load(&sessions_path)
                    .unwrap()
                    .diff_style,
                expected
            );
        }
    }

    #[gpui::test]
    fn appearance_toc_style_persists_in_settings(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            h
        });
        window.simulate_resize(size(px(1440.), px(1600.)));
        window.run_until_parked();

        for (selector, expected) in [
            (
                "toc-style-floating",
                gpui_glint::components::DocumentTocStyle::Floating,
            ),
            (
                "toc-style-classic",
                gpui_glint::components::DocumentTocStyle::Classic,
            ),
        ] {
            let option = window.debug_bounds(selector).unwrap();
            window.simulate_click(option.center(), gpui::Modifiers::default());
            window.run_until_parked();
            host.read_with(window, |h, _| {
                assert_eq!(h.history.toc_style, expected);
                assert_eq!(h.host_toc_style(), expected);
                h.history.save(&sessions_path).unwrap();
            });
            assert_eq!(
                crate::model::History::load(&sessions_path)
                    .unwrap()
                    .toc_style,
                expected
            );
        }
    }

    #[gpui::test]
    fn appearance_content_width_persists_in_settings(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Appearance;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();

        for (selector, expected) in [
            (
                "content-width-wide",
                gpui_glint::components::DocumentContentWidth::Wide,
            ),
            (
                "content-width-full",
                gpui_glint::components::DocumentContentWidth::Full,
            ),
            (
                "content-width-standard",
                gpui_glint::components::DocumentContentWidth::Standard,
            ),
        ] {
            let option = window.debug_bounds(selector).unwrap();
            window.simulate_click(option.center(), gpui::Modifiers::default());
            window.run_until_parked();
            host.read_with(window, |h, _| {
                assert_eq!(h.history.content_width, expected);
                assert_eq!(h.host_content_width(), expected);
                h.history.save(&sessions_path).unwrap();
            });
            assert_eq!(
                crate::model::History::load(&sessions_path)
                    .unwrap()
                    .content_width,
                expected
            );
        }
    }

    #[gpui::test]
    fn chat_markdown_expands_when_content_width_changes_to_wide(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.layout.show_sessions = false;
            h.layout.show_auxiliary_sidebar = false;
            h.history.active_mut().push(
                crate::model::Role::Agent,
                "| 列1 | 列2 | 列3 | 列4 |\n| --- | --- | --- | --- |\n| 内容A | 内容B | 内容C | 内容D |"
                    .into(),
            );
            h
        });
        window.simulate_resize(size(px(1600.), px(900.)));
        window.run_until_parked();

        let standard_width = window.debug_bounds("document-paper").unwrap().size.width;
        assert!(
            standard_width <= px(821.),
            "expected Standard chat markdown <= 820px, got {standard_width:?}"
        );

        host.update(window, |h, cx| {
            h.set_host_content_width(gpui_glint::components::DocumentContentWidth::Wide, cx);
        });
        window.run_until_parked();

        let wide_width = window.debug_bounds("document-paper").unwrap().size.width;
        assert!(
            wide_width > px(950.),
            "expected Wide chat markdown > 950px, got {wide_width:?}"
        );

        host.update(window, |h, cx| {
            h.set_host_content_width(gpui_glint::components::DocumentContentWidth::Full, cx);
        });
        window.run_until_parked();

        let full_width = window.debug_bounds("document-paper").unwrap().size.width;
        assert!(
            full_width > wide_width + px(100.),
            "expected Full chat markdown wider than Wide ({wide_width:?}), got {full_width:?}"
        );
    }

    #[gpui::test]
    fn web_search_settings_validate_persist_and_clear_key(cx: &mut gpui::TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.page = crate::Page::Settings;
            h.provider_settings.section = Section::Tools;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();
        assert!(window.debug_bounds("save-web-search-settings").is_some());
        assert!(window.debug_bounds("clear-web-search-key").is_some());

        host.update(window, |h, cx| {
            h.provider_settings
                .web_search_base_url
                .update(cx, |e, cx| e.set_value("ftp://invalid", cx));
            h.save_web_search_settings(cx);
            assert!(
                h.provider_settings
                    .web_search_message
                    .as_deref()
                    .unwrap()
                    .contains("HTTP(S)")
            );
            assert_eq!(
                crate::web_search::Config::load(&sessions_path).unwrap().base_url,
                ""
            );

            h.provider_settings
                .web_search_base_url
                .update(cx, |e, cx| e.set_value("https://proxy.example.com", cx));
            h.provider_settings
                .web_search_api_key
                .update(cx, |e, cx| e.set_value("sk-ws-test", cx));
            h.save_web_search_settings(cx);
            assert_eq!(
                crate::web_search::Config::load(&sessions_path).unwrap().base_url,
                "https://proxy.example.com"
            );
            assert_eq!(
                h.provider_settings.web_search_api_key.read(cx).value(),
                ""
            );
            assert_eq!(
                crate::web_search::key_source(
                    &sessions_path,
                    None,
                    &crate::web_search::Config::load(&sessions_path).unwrap(),
                ),
                crate::web_search::KeySource::Dedicated
            );

            h.clear_web_search_key(cx);
            assert_eq!(
                crate::web_search::key_source(
                    &sessions_path,
                    None,
                    &crate::web_search::Config::load(&sessions_path).unwrap(),
                ),
                crate::web_search::KeySource::Missing
            );
        });
    }

    #[gpui::test]
    fn deepseek_provider_shows_balance_row_and_hides_for_other_providers(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let sessions_path = directory.path().join("sessions.json");
        std::fs::write(
            directory.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let deepseek = provider::Config {
            name: "DeepSeek".into(),
            base_url: "https://api.deepseek.com/anthropic".into(),
            protocol: provider::Protocol::Anthropic,
            model: "deepseek-flash".into(),
            models: vec!["deepseek-flash".into()],
            ..Default::default()
        };
        let other = provider::Config {
            name: "OpenAI".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o".into(),
            models: vec!["gpt-4o".into()],
            ..Default::default()
        };
        let ds_id = deepseek.id;
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut h = AgentWorkspace::with_path(sessions_path.clone(), cx);
            h.page = crate::Page::Settings;
            h.catalog.providers.push(deepseek.clone());
            h.catalog.providers.push(other.clone());
            h.provider_settings
                .load(deepseek, String::new(), false, cx);
            h.provider_settings.deepseek_balances.insert(
                ds_id,
                Ok(provider::DeepSeekBalance {
                    is_available: true,
                    balance_infos: vec![provider::DeepSeekBalanceInfo {
                        currency: "CNY".into(),
                        total_balance: "110.00".into(),
                        granted_balance: "10.00".into(),
                        topped_up_balance: "100.00".into(),
                    }],
                }),
            );
            h.provider_settings.section = Section::Provider;
            h
        });
        window.simulate_resize(size(px(1440.), px(1200.)));
        window.run_until_parked();
        assert!(window.debug_bounds("provider-deepseek-balance").is_some());
        assert!(window.debug_bounds("provider-refresh-balance").is_some());

        host.update(window, |h, cx| {
            h.provider_settings.load(other, String::new(), false, cx);
            cx.notify();
        });
        window.run_until_parked();
        assert!(window.debug_bounds("provider-deepseek-balance").is_none());
        assert!(window.debug_bounds("provider-refresh-balance").is_none());
    }
}

