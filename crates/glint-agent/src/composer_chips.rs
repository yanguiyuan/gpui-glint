//! Pure UI helpers for composer model/thinking chips and session title previews.
use super::*;

pub(crate) fn short_model_name(model: &str) -> &str {
    model
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(model)
}

pub(crate) fn model_chip(
    catalog: &provider_catalog::ProviderCatalog,
    external_agents: &external_agent::ExternalAgentCatalog,
    active_external: Option<&str>,
    active_external_model: Option<&str>,
) -> ComposerChip {
    let mut chip = ComposerChip::new("model").label("选择模型").chevron();

    let push_builtin = |mut chip: ComposerChip| -> ComposerChip {
        for profile in catalog
            .providers
            .iter()
            .filter(|profile| profile.enabled && profile.validate().is_ok())
        {
            let models = if profile.models.is_empty() && profile.kind == provider::Kind::ChatGpt {
                vec![String::new()]
            } else {
                profile.models.clone()
            };
            for model in models {
                let display_model = if model.is_empty() {
                    "默认模型"
                } else {
                    &model
                };
                let short = short_model_name(display_model);
                let badge = (short != display_model)
                    .then(|| {
                        display_model
                            .split('/')
                            .next()
                            .unwrap_or("")
                            .to_owned()
                    })
                    .filter(|s| !s.is_empty())
                    .map(Into::into);
                chip = chip.grouped_option_with_meta(
                    "内置模型",
                    profile.name.clone(),
                    format!("{}:{model}", profile.id),
                    short.to_owned(),
                    short.to_owned(),
                    badge,
                );
            }
        }
        chip
    };

    let push_external = |mut chip: ComposerChip| -> (ComposerChip, Option<String>) {
        let mut external_selected = None;
        for (id, config) in external_agents.enabled_agents() {
            if config.validate(id).is_err() {
                continue;
            }
            let badge: SharedString = config.protocol.short_badge().into();
            if config.models.is_empty() {
                let value = format!("external:{id}");
                if active_external == Some(id) {
                    external_selected = Some(value.clone());
                }
                chip = chip.grouped_option_with_meta(
                    "外部 Agent",
                    "外部 Agent",
                    value,
                    id.to_owned(),
                    id.to_owned(),
                    Some(badge),
                );
            } else {
                let group = format!("{id} · {}", config.protocol.short_badge());
                let mut matched_selected = None;
                let mut default_candidate = None;
                let mut first_candidate = None;
                for model in &config.models {
                    let value = format!("external:{id}:{}", model.id);
                    if first_candidate.is_none() {
                        first_candidate = Some(value.clone());
                    }
                    if config.default_model.as_deref() == Some(model.id.as_str()) {
                        default_candidate = Some(value.clone());
                    }
                    if active_external == Some(id)
                        && active_external_model == Some(model.id.as_str())
                    {
                        matched_selected = Some(value.clone());
                    }
                    let model_name = model.display_name().to_owned();
                    let short = short_model_name(&model_name);
                    let row_badge = (short != model_name)
                        .then(|| {
                            model_name
                                .split('/')
                                .next()
                                .unwrap_or("")
                                .to_owned()
                        })
                        .filter(|s| !s.is_empty())
                        .map(Into::into);
                    let compact_chip = format!("{id} · {short}");
                    chip = chip.grouped_option_with_meta(
                        "外部 Agent",
                        group.clone(),
                        value,
                        short.to_owned(),
                        compact_chip,
                        row_badge,
                    );
                }
                if active_external == Some(id) {
                    external_selected = matched_selected.or(default_candidate).or(first_candidate);
                }
            }
        }
        (chip, external_selected)
    };

    // Place the active category first so the currently selected model/agent is immediately visible.
    let external_selected = if active_external.is_some() {
        let (c, ext_sel) = push_external(chip);
        chip = push_builtin(c);
        ext_sel
    } else {
        chip = push_builtin(chip);
        let (c, ext_sel) = push_external(chip);
        chip = c;
        ext_sel
    };

    if let Some(selected) = external_selected {
        chip = chip.default_selected(selected);
    } else if let Some(id) = catalog.active {
        chip = chip.default_selected(format!("{id}:{}", catalog.active_model));
    }
    chip
}

/// Cleans an AI-generated session title: first line only, wrapping quotes and
/// markdown markers stripped, bounded length.
pub(crate) fn session_title(raw: &str) -> Option<String> {
    let line = raw.trim().lines().next().unwrap_or("").trim();
    let line = line.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\u{201c}' | '\u{201d}' | '\'' | '`' | '*' | '#' | ' '
        )
    });
    (!line.is_empty()).then(|| truncate_chars(line, 24))
}

/// First non-empty line of a message, truncated to `limit` characters.
pub(crate) fn preview_line(text: &str, limit: usize) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    truncate_chars(line, limit)
}

pub(crate) fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        format!("{}…", text.chars().take(limit).collect::<String>())
    } else {
        text.to_string()
    }
}

/// Reasoning-effort selector: the default leaves the provider's own behavior
/// untouched, the other levels map to DeepSeek's documented `thinking` /
/// `output_config.effort` fields.
pub(crate) fn thinking_chip() -> ComposerChip {
    ComposerChip::new("thinking")
        .icon(Icon::Pulse)
        .label("默认")
        .chevron()
        .option_with_chip_label("default", "思考 · 默认", "默认")
        .option_with_chip_label("off", "思考 · 关闭", "关闭")
        .option_with_chip_label("low", "思考 · 低", "低")
        .option_with_chip_label("medium", "思考 · 中", "中")
        .option_with_chip_label("high", "思考 · 高", "高")
        .option_with_chip_label("max", "思考 · 最大", "最大")
        .default_selected("default")
}
