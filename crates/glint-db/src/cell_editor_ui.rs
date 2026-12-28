use crate::driver::CellUpdate;
use crate::model::ConnectionConfig;
use crate::table_format::format_cell_detail;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, Focusable, Pixels, Point, Task,
    Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{Button, ButtonKind, ButtonSize, Checkbox, CodeCard, Dialog, FormDialog};
use gpui_glint::theme::active_theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellMenuSource {
    Browse,
    Structure,
    Query,
}

#[derive(Clone)]
pub(crate) struct CellContextMenuRequest {
    pub(crate) source: CellMenuSource,
    pub(crate) table: Option<String>,
    pub(crate) column_label: String,
    pub(crate) link_column: Option<String>,
    pub(crate) value: String,
    pub(crate) row_json: Option<String>,
    pub(crate) editable: Option<CellUpdate>,
    pub(crate) link_value: Option<String>,
    pub(crate) position: Point<Pixels>,
}

pub enum CellEditorEvent {
    Saved {
        config: ConnectionConfig,
        database: Option<String>,
        table: String,
    },
    Closed,
}

pub struct CellEditorDialog {
    config: ConnectionConfig,
    database: Option<String>,
    table: String,
    update: CellUpdate,
    input: Entity<CodeCard>,
    set_null: bool,
    saving: bool,
    error: Option<String>,
    _save_task: Option<Task<()>>,
}

impl EventEmitter<CellEditorEvent> for CellEditorDialog {}

impl CellEditorDialog {
    pub(crate) fn new(
        config: ConnectionConfig,
        database: Option<String>,
        table: String,
        update: CellUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let original = update.original_value(config.kind);
        let set_null = original.is_none();
        let input = cx.new(|cx| {
            let mut editor = CodeCard::new(cx, "text", original.unwrap_or_default());
            editor.set_show_header(false, cx);
            editor.set_read_only(set_null, cx);
            editor
        });
        window.focus(&input.read(cx).focus_handle(cx), cx);
        Self {
            config,
            database,
            table,
            update,
            input,
            set_null,
            saving: false,
            error: None,
            _save_task: None,
        }
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.saving
    }

    #[cfg(test)]
    pub(crate) fn input(&self) -> &Entity<CodeCard> {
        &self.input
    }

    fn set_null(&mut self, checked: bool, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.set_null = checked;
        self.input
            .update(cx, |input, cx| input.set_read_only(checked, cx));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        cx.emit(CellEditorEvent::Closed);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let value = (!self.set_null).then(|| self.input.read(cx).content().to_owned());
        if value.as_deref() == self.update.original_value(self.config.kind) {
            cx.emit(CellEditorEvent::Closed);
            return;
        }
        self.saving = true;
        self.error = None;
        self.input
            .update(cx, |input, cx| input.set_read_only(true, cx));
        let config = self.config.clone();
        let database = self.database.clone();
        let table = self.table.clone();
        let update = self.update.clone();
        self._save_task = Some(cx.spawn(async move |weak, cx| {
            let target = (config.clone(), database.clone(), table.clone());
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    update.save(&config, database.as_deref(), &table, value.as_deref())
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match outcome {
                    Ok(()) => {
                        this.saving = false;
                        let (config, database, table) = target;
                        cx.emit(CellEditorEvent::Saved {
                            config,
                            database,
                            table,
                        });
                    }
                    Err(error) => {
                        this.saving = false;
                        this.error = Some(error);
                        let read_only = this.set_null;
                        this.input
                            .update(cx, |input, cx| input.set_read_only(read_only, cx));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }
}

impl Render for CellEditorDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let palette = theme.palette();
        let mut null_checkbox = Checkbox::new("设为 NULL").checked(self.set_null).theme(theme);
        if !self.saving {
            let weak = cx.entity().downgrade();
            null_checkbox = null_checkbox.on_change(move |checked, _, cx| {
                let _ = weak.update(cx, |this, cx| this.set_null(checked, cx));
            });
        }

        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        let mut dialog = FormDialog::new("db-edit-cell-dialog", "编辑单元格")
            .theme(theme)
            .width(520.)
            .dismissible(!self.saving)
            .submit_label(if self.saving { "保存中…" } else { "保存" })
            .submit_disabled(self.saving)
            .cancel_disabled(self.saving)
            .submit_debug_selector("db-save-cell")
            .error(self.error.clone())
            .child(
                div()
                    .text_size(px(12.))
                    .font_family("Menlo")
                    .text_color(rgb(palette.text_muted))
                    .child(format!("{} · {}", self.table, self.update.column.name)),
            )
            .child(
                div()
                    .h(px(116.))
                    .overflow_hidden()
                    .rounded(px(6.))
                    .when(self.set_null, |d| d.opacity(0.5))
                    .child(self.input.clone()),
            );
        if self.update.column.nullable {
            dialog = dialog.child(null_checkbox.render());
        }
        dialog
            .on_cancel(move |_, cx| {
                let _ = weak_cancel.update(cx, |this, cx| this.cancel(cx));
            })
            .on_submit(move |_, cx| {
                let _ = weak_submit.update(cx, |this, cx| this.save(cx));
            })
            .render()
    }
}

pub enum CellDetailEvent {
    Closed,
    Copied,
}

pub struct CellDetailDialog {
    title: String,
    raw_value: String,
    viewer: Entity<CodeCard>,
}

impl EventEmitter<CellDetailEvent> for CellDetailDialog {}

impl CellDetailDialog {
    pub fn new(title: String, value: String, cx: &mut Context<Self>) -> Self {
        let (lang, display) = format_cell_detail(&value);
        let viewer = cx.new(|cx| CodeCard::new(cx, lang, display).read_only(true).viewport());
        Self {
            title,
            raw_value: value,
            viewer,
        }
    }
}

impl Render for CellDetailDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let raw = self.raw_value.clone();
        let weak_close = cx.entity().downgrade();
        let weak_copy = cx.entity().downgrade();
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
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .font_family("Menlo")
                            .child(self.title.clone()),
                    )
                    .child(
                        Button::new("复制全部")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(move |_, _, cx| {
                                let _ = weak_copy.update(cx, |_, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(raw.clone()));
                                    cx.emit(CellDetailEvent::Copied);
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(420.))
                    .overflow_hidden()
                    .rounded(px(8.))
                    .child(self.viewer.clone()),
            );
        Dialog::new("db-cell-detail-dialog", content)
            .width(640.)
            .theme(theme)
            .on_close(move |_, _, cx| {
                let _ = weak_close.update(cx, |_, cx| cx.emit(CellDetailEvent::Closed));
            })
            .render()
    }
}
