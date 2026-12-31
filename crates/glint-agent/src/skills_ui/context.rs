//! Composer `@` context picker and skill/partner/session context synchronization.
use super::*;

pub(super) fn context_sections(catalog: Option<&skills::Catalog>) -> Vec<ComposerContextSection> {
    let mut entries: Vec<_> = catalog
        .into_iter()
        .flat_map(|catalog| catalog.skills.iter())
        .filter(|skill| skill.enabled)
        .map(|skill| {
            ComposerContextEntry::new(format!("skill:{}", skill.name), skill.name.clone())
                .icon(Icon::Workflow)
                .description(skill.description.clone())
                .insert_mention(false)
        })
        .collect();
    entries.push(
        ComposerContextEntry::new("manage-skills", "管理技能")
            .icon(Icon::Settings)
            .description("配置技能目录和启停")
            .insert_mention(false),
    );
    vec![
        ComposerContextSection::untitled([
            ComposerContextEntry::new("file", "文件")
                .icon(Icon::Text)
                .description("选择文件作为上下文")
                .insert_mention(false),
            ComposerContextEntry::new("directory", "目录")
                .icon(Icon::Folder)
                .description("选择目录作为上下文")
                .insert_mention(false),
        ]),
        ComposerContextSection::new("技能", entries),
    ]
}

impl AgentWorkspace {
    pub fn sync_skill_context(&mut self, cx: &mut Context<Self>) {
        let catalog = self.skills_ui.read(cx).catalog.clone();
        let mut sections = context_sections(catalog.as_deref());
        if let Some(files) = self.project_context.section() {
            sections.insert(1, files);
        }
        if let Some(sessions) = self.session_context_section() {
            sections.insert(1, sessions);
        }
        let partners = self.cached_partners(cx);
        sections.insert(
            1,
            crate::partner_chat::context_section(&partners, self.history.active().partner_id),
        );
        let mut partner_chip =
            crate::partner_chat::selector_chip(&partners, self.history.active().partner_id);
        for partner in partners.iter() {
            partner_chip = partner_chip
                .option_avatar(partner.id.to_string(), self.partners_ui.view.read(cx).partner_avatar_model(partner));
        }
        let color = self.theme(cx).palette().accent;
        let tokens: Vec<_> = catalog
            .as_ref()
            .into_iter()
            .flat_map(|catalog| catalog.skills.iter())
            .filter(|skill| skill.enabled)
            .map(|skill| (SharedString::from(format!("${}", skill.name)), color))
            .collect();
        let has_partner = self.history.active().partner_id.is_some();
        let available = self
            .session_model(self.history.active, self.provider.clone())
            .is_ok_and(|config| config.enabled);
        self.composer.update(cx, |composer, cx| {
            composer.set_menu_chip_visible("model", !has_partner, cx);
            composer.set_menu_chip_visible("thinking", !has_partner, cx);
            composer.set_disabled(
                !available
                    || self.active_run().preparing.is_some()
                    || self.edits_ui.undo_task.is_some(),
                cx,
            );
            composer.set_context_sections(sections, cx);
            composer.set_menu_chip(partner_chip, cx);
            composer.register_context_tokens(tokens, cx);
        });
        self.sync_context_usage(cx);
    }

    pub fn reset_skill_context(&mut self, cx: &mut Context<Self>) {
        self.skills_ui.update(cx, |view, _| view.clear_catalog());
        self.sync_skill_context(cx);
        self.reload_skills(cx);
    }

    pub fn select_skill_context(&mut self, name: &str, cx: &mut Context<Self>) {
        let available = self
            .skills_ui
            .read(cx)
            .catalog
            .as_ref()
            .is_some_and(|catalog| {
                catalog
                    .skills
                    .iter()
                    .any(|skill| skill.name == name && skill.enabled)
            });
        if !available {
            self.provider_error = Some("此技能已不可用，请刷新技能列表".into());
            cx.notify();
            return;
        }
        let token = format!("${name}");
        let color = self.theme(cx).palette().accent;
        self.composer.update(cx, |composer, cx| {
            composer.add_context_token(token, color, cx)
        });
        self.capture_draft(cx);
        self.save(cx);
    }

    pub fn reload_skills(&mut self, cx: &mut Context<Self>) {
        let project = self.history.active().project.clone();
        self.skills_ui.update(cx, |view, cx| {
            view.set_active_project(project);
            view.reload_skills(cx);
        });
    }
}
