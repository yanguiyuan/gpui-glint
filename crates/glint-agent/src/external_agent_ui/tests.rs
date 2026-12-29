    use super::*;

    #[test]
    fn form_validation_accepts_valid_acp_and_rejects_bad_inputs() {
        let (id, cfg) = parse_agent_form(
            " claude-code ",
            " claude-agent-acp ",
            "[\"--acp\"]",
            "{\"FOO\":\"bar\"}",
            " oauth-personal ",
            "  reviewer  ",
            "600",
            true,
        )
        .unwrap();
        assert_eq!(id, "claude-code");
        assert_eq!(cfg.command, "claude-agent-acp");
        assert_eq!(cfg.args, vec!["--acp"]);
        assert_eq!(cfg.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(cfg.auth_method.as_deref(), Some("oauth-personal"));
        assert_eq!(cfg.description, "reviewer");
        assert_eq!(cfg.timeout_seconds, 600);
        assert!(cfg.enabled);

        let (_, empty_auth) =
            parse_agent_form("agy", "agy", "[\"acp\"]", "{}", "   ", "", "300", true).unwrap();
        assert_eq!(empty_auth.auth_method, None);

        assert!(parse_agent_form("a", "", "[]", "{}", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "not-json", "{}", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "not-json", "", "", "300", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "{}", "", "", "0", true).is_err());
        assert!(parse_agent_form("a", "cmd", "[]", "{}", "", "", "3601", true).is_err());
        assert!(parse_agent_form("a/b", "cmd", "[]", "{}", "", "", "300", true).is_err());
    }

    #[test]
    fn install_recipes_match_known_cli_and_acp_commands() {
        let codex = install_recipe_for("codex").unwrap();
        assert_eq!(codex.package, Some("@openai/codex"));
        assert!(codex.prefer_npm_on_windows);
        assert_eq!(
            codex.command_for(Some(PackageManager::Bun)).as_deref(),
            Some("bun add -g @openai/codex")
        );
        assert_eq!(
            codex.command_for(Some(PackageManager::Npm)).as_deref(),
            Some("npm install -g @openai/codex")
        );
        let claude = install_recipe_for("C:\\Users\\demo\\claude.cmd").unwrap();
        assert_eq!(claude.package, Some("@anthropic-ai/claude-code"));
        assert!(!claude.prefer_npm_on_windows);
        assert_eq!(
            install_recipe_for("/usr/local/bin/opencode").and_then(|r| r.package),
            Some("opencode-ai")
        );
        assert!(install_recipe_for("agy").is_some_and(|r| r.package.is_none()));
        assert_eq!(
            install_recipe_for("claude-agent-acp").and_then(|r| r.package),
            Some("@zed-industries/claude-agent-acp")
        );
        assert!(install_recipe_for("my-custom-agent").is_none());
        assert_eq!(
            crate::external_agent::installer::tail_install_output("a\nb\nc", "d\ne", 3),
            "a\nb\nc"
        );
    }

    #[gpui::test]
    fn external_agent_view_renders_profile_strip_and_switches_default_model(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        let mut catalog = ExternalAgentCatalog::default();
        catalog.agents.insert(
            "antigravity".into(),
            ExternalAgentConfig {
                protocol: Protocol::Acp,
                command: "agy".into(),
                args: vec!["acp".into()],
                models: vec![
                    ExternalModelOption {
                        id: "m1".into(),
                        name: "Model One".into(),
                    },
                    ExternalModelOption {
                        id: "m2".into(),
                        name: "Model Two".into(),
                    },
                ],
                default_model: Some("m1".into()),
                ..Default::default()
            },
        );
        catalog.agents.insert(
            "codex".into(),
            ExternalAgentConfig {
                protocol: Protocol::CodexCli,
                command: "codex".into(),
                models: vec![ExternalModelOption {
                    id: "o1".into(),
                    name: "Codex One".into(),
                }],
                default_model: Some("o1".into()),
                ..Default::default()
            },
        );
        let cfg_path = crate::external_agent::config_path(&anchor);
        catalog.save(&cfg_path).unwrap();

        let cached_default: std::rc::Rc<std::cell::RefCell<Option<String>>> = Default::default();
        let sink = cached_default.clone();
        struct Harness {
            view: Entity<ExternalAgentView>,
            _sub: gpui::Subscription,
        }
        impl gpui::Render for Harness {
            fn render(
                &mut self,
                _window: &mut gpui::Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full().text_size(px(12.)).child(self.view.clone())
            }
        }

        let (host, window) = cx.add_window_view(|_, cx| {
            let view = cx.new(|cx| {
                let mut v = ExternalAgentView::new(anchor.clone(), catalog, cx);
                v.select_external_agent(Some("antigravity".into()), cx);
                v
            });
            let _sub = cx.subscribe(&view, move |_, _, ev: &ExternalAgentViewEvent, _| {
                if let ExternalAgentViewEvent::ModelsCached { default_model, .. } = ev {
                    *sink.borrow_mut() = default_model.clone();
                }
            });
            Harness { view, _sub }
        });
        window.simulate_resize(gpui::size(px(1280.), px(960.)));
        window.run_until_parked();

        assert!(window.debug_bounds("external-agent-model-m1").is_some());
        assert!(window.debug_bounds("external-agent-model-m2").is_some());
        assert!(window.debug_bounds("external-agent-advanced-fields").is_none());

        // Clicking model chip m2 sets it as default, persists, and emits ModelsCached
        let m2_bounds = window.debug_bounds("external-agent-model-m2").unwrap();
        window.simulate_click(m2_bounds.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |h, cx| {
            assert_eq!(
                h.view.read(cx).default_model.as_deref(),
                Some("m2")
            );
        });
        assert_eq!(cached_default.borrow().as_deref(), Some("m2"));
        let reloaded = ExternalAgentCatalog::load(&cfg_path).unwrap();
        assert_eq!(
            reloaded.agents["antigravity"].default_model.as_deref(),
            Some("m2")
        );

        // Toggle advanced settings disclosure
        let adv = window.debug_bounds("external-agent-advanced-toggle").unwrap();
        window.simulate_click(adv.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(window.debug_bounds("external-agent-advanced-fields").is_some());
    }
