//! Standalone GPUI modal dialog entities (`Entity<T> + Render + EventEmitter`)
//! for `ReviewWorkspace`, following `AGENTS.md` L2 decoupling rules.

use crate::model::{ReviewRule, RuleEngine, RuleScope, Severity};
use crate::rule_wizard::GeneratedRuleDraft;
use crate::sarif::ExternalScannerPreset;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FontWeight, Render, Window, div, px, rgb};
use gpui_glint::components::{
    BannerTone, Button, ButtonKind, ButtonSize, Dialog, Icon, IconButton, InlineBanner,
    SegmentOption, SegmentedControl, Separator, TextEntry,
};
use gpui_glint::theme::ThemePreset;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// 1. RuleEditorDialog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(super) struct RuleEditorSubmission {
    pub id: String,
    pub title: String,
    pub paths_raw: String,
    pub content: String,
    pub engine: RuleEngine,
    pub severity: Severity,
    pub scope_project: bool,
    pub editing_source_path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub(super) enum RuleEditorDialogEvent {
    Close,
    GenerateAi {
        prompt: String,
        preferred_engine: RuleEngine,
    },
    Submit(RuleEditorSubmission),
}

pub(super) struct RuleEditorDialog {
    theme: ThemePreset,
    ai_prompt: Entity<TextEntry>,
    ai_generating: bool,
    id: Entity<TextEntry>,
    title: Entity<TextEntry>,
    paths: Entity<TextEntry>,
    content: Entity<TextEntry>,
    engine: RuleEngine,
    severity: Severity,
    scope_project: bool,
    editing_source_path: Option<PathBuf>,
    error: Option<String>,
}

impl EventEmitter<RuleEditorDialogEvent> for RuleEditorDialog {}

impl RuleEditorDialog {
    pub(super) fn new_create(
        theme: ThemePreset,
        default_project_scope: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let ai_prompt = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                "用自然语言描述你想拦截的问题（例如：禁止在 L3 层引入 gpui）...",
                "",
            );
            e.set_theme(theme, cx);
            e
        });
        let id = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则 ID，例如 team/no-raw-sql", "");
            e.set_theme(theme, cx);
            e
        });
        let title = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则标题，例如 禁止拼接原生 SQL", "");
            e.set_theme(theme, cx);
            e
        });
        let paths = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "路径 glob（逗号分隔），例如 src/**/*.rs", "**/*");
            e.set_theme(theme, cx);
            e
        });
        let content = cx.new(|cx| {
            let mut e = TextEntry::new(
                cx,
                "Pattern 填正则；AST 填 ast-grep pattern 或完整 YAML；AI 填检查要点...",
                "",
            );
            e.set_theme(theme, cx);
            e
        });
        Self {
            theme,
            ai_prompt,
            ai_generating: false,
            id,
            title,
            paths,
            content,
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            scope_project: default_project_scope,
            editing_source_path: None,
            error: None,
        }
    }

    pub(super) fn new_edit(
        theme: ThemePreset,
        rule: &ReviewRule,
        has_project_fingerprint: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let ai_prompt = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "可选：用自然语言让 AI 重新生成该规则内容...", "");
            e.set_theme(theme, cx);
            e
        });
        let id = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则 ID", &rule.id);
            e.set_theme(theme, cx);
            e
        });
        let title = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则标题", &rule.title);
            e.set_theme(theme, cx);
            e
        });
        let paths_val = if rule.paths.is_empty() {
            "**/*".to_owned()
        } else {
            rule.paths.join(", ")
        };
        let paths = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "路径 glob（逗号分隔）", &paths_val);
            e.set_theme(theme, cx);
            e
        });
        let content_val = match rule.engine {
            RuleEngine::Pattern => rule.pattern.clone().unwrap_or_default(),
            RuleEngine::Ast => rule.ast_yaml.clone().unwrap_or_default(),
            RuleEngine::Ai | RuleEngine::External => {
                if rule.body.is_empty() {
                    rule.message.clone()
                } else {
                    rule.body.clone()
                }
            }
        };
        let content = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "规则内容", &content_val);
            e.set_theme(theme, cx);
            e
        });
        let (scope_project, editing_source_path) = match rule.scope {
            RuleScope::Project => (true, rule.source_path.clone()),
            RuleScope::Global => (false, rule.source_path.clone()),
            RuleScope::Builtin | RuleScope::Profile(_) | RuleScope::Adhoc => {
                (has_project_fingerprint, None)
            }
        };
        Self {
            theme,
            ai_prompt,
            ai_generating: false,
            id,
            title,
            paths,
            content,
            engine: rule.engine,
            severity: rule.severity,
            scope_project,
            editing_source_path,
            error: None,
        }
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.ai_prompt.update(cx, |e, cx| e.set_theme(theme, cx));
        self.id.update(cx, |e, cx| e.set_theme(theme, cx));
        self.title.update(cx, |e, cx| e.set_theme(theme, cx));
        self.paths.update(cx, |e, cx| e.set_theme(theme, cx));
        self.content.update(cx, |e, cx| e.set_theme(theme, cx));
        cx.notify();
    }

    pub(super) fn set_ai_generating(&mut self, generating: bool, cx: &mut Context<Self>) {
        self.ai_generating = generating;
        cx.notify();
    }

    pub(super) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(super) fn apply_generated_draft(
        &mut self,
        generated: GeneratedRuleDraft,
        cx: &mut Context<Self>,
    ) {
        self.ai_generating = false;
        self.id.update(cx, |e, cx| e.set_value(generated.id, cx));
        self.title
            .update(cx, |e, cx| e.set_value(generated.title, cx));
        self.paths
            .update(cx, |e, cx| e.set_value(generated.paths, cx));
        self.content
            .update(cx, |e, cx| e.set_value(generated.content, cx));
        self.engine = generated.engine;
        self.severity = generated.severity;
        self.error = None;
        cx.notify();
    }

    fn trigger_ai_generate(&mut self, cx: &mut Context<Self>) {
        if self.ai_generating {
            return;
        }
        let prompt = self.ai_prompt.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            self.error = Some("请先输入自然语言规则描述".to_owned());
            cx.notify();
            return;
        }
        self.ai_generating = true;
        self.error = None;
        cx.emit(RuleEditorDialogEvent::GenerateAi {
            prompt,
            preferred_engine: self.engine,
        });
        cx.notify();
    }

    fn trigger_submit(&mut self, cx: &mut Context<Self>) {
        let id = self.id.read(cx).value().trim().to_owned();
        let title = self.title.read(cx).value().trim().to_owned();
        let paths_raw = self.paths.read(cx).value().trim().to_owned();
        let content = self.content.read(cx).value().trim().to_owned();

        if id.is_empty() || title.is_empty() || content.is_empty() {
            self.error = Some("请完整填写规则 ID、标题与规则内容".to_owned());
            cx.notify();
            return;
        }
        if self.engine == RuleEngine::Pattern && regex::Regex::new(&content).is_err() {
            self.error = Some("Pattern 规则的正则表达式语法无效".to_owned());
            cx.notify();
            return;
        }
        self.error = None;
        cx.emit(RuleEditorDialogEvent::Submit(RuleEditorSubmission {
            id,
            title,
            paths_raw,
            content,
            engine: self.engine,
            severity: self.severity,
            scope_project: self.scope_project,
            editing_source_path: self.editing_source_path.clone(),
        }));
    }
}

impl Render for RuleEditorDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let weak = cx.entity().downgrade();
        let is_edit = self.editing_source_path.is_some();

        let eng_idx = match self.engine {
            RuleEngine::Pattern | RuleEngine::External => 0,
            RuleEngine::Ast => 1,
            RuleEngine::Ai => 2,
        };
        let sev_idx = match self.severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Info => 2,
        };
        let scope_idx = if self.scope_project { 0 } else { 1 };

        let weak_eng = weak.clone();
        let weak_sev = weak.clone();
        let weak_scope = weak.clone();
        let weak_close = weak.clone();

        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(if is_edit {
                                "编辑审查规则"
                            } else {
                                "新增审查规则"
                            }),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RuleEditorDialogEvent::Close);
                            })),
                    ),
            )
            .when(!is_edit, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(self.ai_prompt.clone()))
                        .child(
                            Button::new(if self.ai_generating {
                                "生成中…"
                            } else {
                                "AI 生成"
                            })
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .when(self.ai_generating, |b| b.disabled())
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_ai_generate(cx);
                            })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("Pattern"),
                            SegmentOption::new("AST"),
                            SegmentOption::new("AI"),
                        ])
                        .id("review-dlg-engine")
                        .selected(eng_idx)
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = weak_eng.update(cx, |this, cx| {
                                this.engine = match index {
                                    1 => RuleEngine::Ast,
                                    2 => RuleEngine::Ai,
                                    _ => RuleEngine::Pattern,
                                };
                                cx.notify();
                            });
                        })
                        .render(),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("Error"),
                            SegmentOption::new("Warning"),
                            SegmentOption::new("Info"),
                        ])
                        .id("review-dlg-sev")
                        .selected(sev_idx)
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = weak_sev.update(cx, |this, cx| {
                                this.severity = match index {
                                    0 => Severity::Error,
                                    2 => Severity::Info,
                                    _ => Severity::Warning,
                                };
                                cx.notify();
                            });
                        })
                        .render(),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("当前项目"),
                            SegmentOption::new("全局"),
                        ])
                        .id("review-dlg-scope")
                        .selected(scope_idx)
                        .theme(self.theme)
                        .on_change(move |index, _, cx| {
                            let _ = weak_scope.update(cx, |this, cx| {
                                this.scope_project = index == 0;
                                cx.notify();
                            });
                        })
                        .render(),
                    ),
            )
            .child(self.id.clone())
            .child(self.title.clone())
            .child(self.paths.clone())
            .child(self.content.clone())
            .when_some(self.error.as_ref(), |el, err| {
                el.child(
                    InlineBanner::new(err.clone())
                        .tone(BannerTone::Danger)
                        .theme(self.theme)
                        .render(),
                )
            })
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("取消")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RuleEditorDialogEvent::Close);
                            })),
                    )
                    .child(
                        Button::new("保存规则")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_submit(cx);
                            })),
                    ),
            );

        Dialog::new("review-rule-dialog", content)
            .width(560.)
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak_close.update(cx, |_, cx| {
                    cx.emit(RuleEditorDialogEvent::Close);
                });
            })
            .render()
    }
}

// ---------------------------------------------------------------------------
// 2. ImportSarifDialog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(super) enum ImportSarifDialogEvent {
    Close,
    RunPreset(ExternalScannerPreset),
    ImportFile(String),
    OpenToolManager(String),
}

pub(super) struct ImportSarifDialog {
    theme: ThemePreset,
    sarif_input: Entity<TextEntry>,
    running: bool,
}

impl EventEmitter<ImportSarifDialogEvent> for ImportSarifDialog {}

impl ImportSarifDialog {
    pub(super) fn new(theme: ThemePreset, running: bool, cx: &mut Context<Self>) -> Self {
        let sarif_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "SARIF / Clippy JSON 路径，例如 report.sarif", "");
            e.set_theme(theme, cx);
            e
        });
        Self {
            theme,
            sarif_input,
            running,
        }
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.sarif_input.update(cx, |e, cx| e.set_theme(theme, cx));
        cx.notify();
    }

    #[allow(dead_code)]
    pub(super) fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.running = running;
        cx.notify();
    }
}

impl Render for ImportSarifDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let weak = cx.entity().downgrade();

        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("外部扫描与 SARIF 2.1.0 导入"),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ImportSarifDialogEvent::Close);
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("结果将自动按当前 Git Diff 变更行过滤，仅展示本次改动引入的新问题。"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("cargo clippy")
                                    .kind(ButtonKind::Glass)
                                    .size(ButtonSize::Small)
                                    .when(self.running, |b| b.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ImportSarifDialogEvent::RunPreset(
                                            ExternalScannerPreset::CargoClippy,
                                        ));
                                    })),
                            )
                            .child(
                                Button::new("golangci-lint")
                                    .kind(ButtonKind::Glass)
                                    .size(ButtonSize::Small)
                                    .when(self.running, |b| b.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ImportSarifDialogEvent::RunPreset(
                                            ExternalScannerPreset::GolangciLint,
                                        ));
                                    })),
                            )
                            .child(
                                Button::new("semgrep")
                                    .kind(ButtonKind::Glass)
                                    .size(ButtonSize::Small)
                                    .when(self.running, |b| b.disabled())
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ImportSarifDialogEvent::RunPreset(
                                            ExternalScannerPreset::Semgrep,
                                        ));
                                    })),
                            ),
                    )
                    .child(
                        Button::new("在应用管理中安装/修复")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ImportSarifDialogEvent::OpenToolManager(
                                    "golangci-lint".to_owned(),
                                ));
                            })),
                    ),
            )
            .child(Separator::horizontal().theme(self.theme).render())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.sarif_input.clone()))
                    .child(
                        Button::new("导入文件")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .when(self.running, |b| b.disabled())
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.sarif_input.read(cx).value().trim().to_owned();
                                cx.emit(ImportSarifDialogEvent::ImportFile(path));
                            })),
                    ),
            );

        Dialog::new("review-sarif-dialog", content)
            .width(480.)
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| {
                    cx.emit(ImportSarifDialogEvent::Close);
                });
            })
            .render()
    }
}

// ---------------------------------------------------------------------------
// 3. PackSyncDialog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(super) enum PackSyncDialogEvent {
    Close,
    Subscribe(String),
    SyncPack(String),
    Unsubscribe(String),
}

pub(super) struct PackSyncDialog {
    theme: ThemePreset,
    pack_url_input: Entity<TextEntry>,
    syncing: bool,
    packs: Vec<String>,
}

impl EventEmitter<PackSyncDialogEvent> for PackSyncDialog {}

impl PackSyncDialog {
    pub(super) fn new(
        theme: ThemePreset,
        syncing: bool,
        packs: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let pack_url_input = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "团队规则包 Git URL 或本地仓库路径...", "");
            e.set_theme(theme, cx);
            e
        });
        Self {
            theme,
            pack_url_input,
            syncing,
            packs,
        }
    }

    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.pack_url_input
            .update(cx, |e, cx| e.set_theme(theme, cx));
        cx.notify();
    }

    pub(super) fn set_syncing(&mut self, syncing: bool, cx: &mut Context<Self>) {
        self.syncing = syncing;
        cx.notify();
    }

    pub(super) fn set_packs(&mut self, packs: Vec<String>, cx: &mut Context<Self>) {
        self.packs = packs;
        cx.notify();
    }

    pub(super) fn clear_input(&mut self, cx: &mut Context<Self>) {
        self.pack_url_input
            .update(cx, |e, cx| e.set_value(String::new(), cx));
        cx.notify();
    }
}

impl Render for PackSyncDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let weak = cx.entity().downgrade();

        let mut content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child("团队 Git 规则包订阅"),
                    )
                    .child(
                        IconButton::new(Icon::Close, "关闭")
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(PackSyncDialogEvent::Close);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.pack_url_input.clone()))
                    .child(
                        Button::new(if self.syncing {
                            "同步中…"
                        } else {
                            "订阅"
                        })
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .when(self.syncing, |b| b.disabled())
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let url = this.pack_url_input.read(cx).value().trim().to_owned();
                            cx.emit(PackSyncDialogEvent::Subscribe(url));
                        })),
                    ),
            );

        if !self.packs.is_empty() {
            let mut list = div().flex().flex_col().gap_1();
            for pack in self.packs.clone() {
                let p_sync = pack.clone();
                let p_unbind = pack.clone();
                list = list.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(rgb(p.surface_subtle))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_family("Menlo")
                                .text_color(rgb(p.text))
                                .child(pack),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("同步")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(PackSyncDialogEvent::SyncPack(p_sync.clone()));
                                        })),
                                )
                                .child(
                                    Button::new("解绑")
                                        .kind(ButtonKind::Ghost)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(PackSyncDialogEvent::Unsubscribe(
                                                p_unbind.clone(),
                                            ));
                                        })),
                                ),
                        ),
                );
            }
            content = content.child(list);
        }

        Dialog::new("review-pack-dialog", content)
            .width(480.)
            .theme(self.theme)
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| {
                    cx.emit(PackSyncDialogEvent::Close);
                });
            })
            .render()
    }
}
