use super::context::context_sections;
use super::*;
#[test]
fn preview_separates_metadata_without_changing_markdown_instructions() {
    assert_eq!(
        skill_instructions("\u{feff}---\r\nname: review\r\n---\r\n# Review\r\n\r\n---\r\nBody"),
        "# Review\r\n\r\n---\r\nBody"
    );
    assert_eq!(skill_instructions("# Plain"), "# Plain");
    assert_eq!(
        skill_instructions("---\nname: incomplete"),
        "---\nname: incomplete"
    );
}
struct SkillPage(Entity<AgentWorkspace>);
impl Render for SkillPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(1100.))
            .h(px(700.))
            .child(self.0.update(cx, |workspace, _| div().size_full().child(workspace.skills_ui.clone())))
    }
}

#[gpui::test]
fn long_skill_uses_bounded_preview_and_switching_replaces_its_view(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let anchor = directory.path().join("sessions.json");
    std::fs::write(
        directory.path().join("providers.json"),
        r#"{"providers":[],"active":null,"active_model":""}"#,
    )
    .unwrap();
    let manager = skills::Manager::new(anchor.clone());
    let root = manager.user_root().join("long-skill");
    std::fs::create_dir_all(&root).unwrap();
    let instructions = (0..120).map(|index| format!("## Section {index}\n\nText **details** {index}.\n\n| Key | Value |\n| --- | --- |\n| Row | {index} |")).collect::<Vec<_>>().join("\n\n");
    std::fs::write(
        root.join("SKILL.md"),
        format!("---\nname: long-skill\ndescription: Long document\n---\n{instructions}"),
    )
    .unwrap();
    let catalog = manager.catalog_with_home(None, None).unwrap();
    let id = catalog
        .skills
        .iter()
        .find(|skill| skill.name == "long-skill")
        .unwrap()
        .id
        .clone();
    let workspace = cx.new(|cx| {
        let workspace = AgentWorkspace::with_path(anchor, cx);
        workspace.skills_ui.update(cx, |view, cx| {
            view.catalog = Some(Arc::new(catalog));
            view.open_skill_preview(id.clone(), cx);
        });
        workspace
    });
    let (_, window) = cx.add_window_view(|_, _| SkillPage(workspace.clone()));
    window.run_until_parked();
    let viewport = window
        .debug_bounds("glass-document-scroll-preview")
        .unwrap();
    assert!(viewport.size.height > px(100.) && viewport.size.height < px(700.));
    assert!(window.debug_bounds("glass-document-preview").is_none());
    let first = workspace.update(window, |workspace, cx| {
        let editor = workspace.skills_ui.update(cx, |view, cx| view.preview_editor(&instructions, cx));
        assert!(editor.read(cx).markdown().contains("Section 119"));
        editor
    });
    window.simulate_event(gpui::ScrollWheelEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1800.))),
        ..Default::default()
    });
    window.run_until_parked();
    workspace.update(window, |workspace, cx| {
        let cached = workspace.skills_ui.update(cx, |view, cx| view.preview_editor(&instructions, cx));
        assert_eq!(cached.entity_id(), first.entity_id());
        workspace.skills_ui.update(cx, |view, cx| view.open_skill_preview(id, cx));
        let reopened = workspace.skills_ui.update(cx, |view, cx| view.preview_editor(&instructions, cx));
        assert_ne!(reopened.entity_id(), first.entity_id());
    });
}

struct Preview {
    composer: Entity<Composer>,
    _subscription: Subscription,
}
impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(650.)).pt(px(320.)).child(self.composer.clone())
    }
}
#[gpui::test]
fn context_panel_selects_enabled_skill_replaces_at_and_live_refresh_removes_disabled(
    cx: &mut gpui::TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let anchor = directory.path().join("sessions.json");
    let manager = skills::Manager::new(anchor);
    let root = manager.user_root().join("review");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("SKILL.md"),
        "---\nname: review\ndescription: Review code changes\n---\nRead the diff first.\n",
    )
    .unwrap();
    let catalog = manager.catalog_with_home(None, None).unwrap();
    let id = catalog.skills[0].id.clone();
    let (preview, window) = cx.add_window_view(|_, cx| {
        let composer = cx.new(|cx| {
            Composer::new("Message", cx)
                .context_panel("attach", "添加上下文", context_sections(Some(&catalog)))
                .context_on_at(true)
        });
        let subscription = cx.subscribe(
            &composer,
            |this: &mut Preview, _, event: &ComposerEvent, cx| {
                if let ComposerEvent::ContextSelected { id, .. } = event
                    && let Some(name) = id.strip_prefix("skill:")
                {
                    this.composer.update(cx, |composer, cx| {
                        composer.add_context_token(format!("${name}"), 0x007aff, cx)
                    });
                }
            },
        );
        Preview {
            composer,
            _subscription: subscription,
        }
    });
    let composer = preview.read_with(window, |this, _| this.composer.clone());
    composer.update(window, |composer, cx| composer.set_value("检查 @", cx));
    let row = window
        .debug_bounds("composer-context:skill:review")
        .unwrap();
    window.simulate_click(row.center(), gpui::Modifiers::default());
    composer.read_with(window, |composer, cx| {
        assert_eq!(composer.value(cx).as_ref(), "检查 $review ");
        assert!(!composer.context_panel_open());
    });
    composer.update(window, |composer, cx| composer.open_context_panel(cx));
    manager.set_enabled(&id, false).unwrap();
    let disabled = manager.catalog_with_home(None, None).unwrap();
    composer.update(window, |composer, cx| {
        composer.set_context_sections(context_sections(Some(&disabled)), cx)
    });
    assert!(composer.read_with(window, |composer, _| composer.context_panel_open()));
    assert!(
        window
            .debug_bounds("composer-context:skill:review")
            .is_none()
    );
    assert!(
        window
            .debug_bounds("composer-context:manage-skills")
            .is_some()
    );
}
