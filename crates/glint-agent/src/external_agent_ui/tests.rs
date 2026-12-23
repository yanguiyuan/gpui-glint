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
