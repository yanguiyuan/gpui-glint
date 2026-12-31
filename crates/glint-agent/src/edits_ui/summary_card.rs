use super::*;

impl AgentWorkspace {
    pub fn edit_diff(
        &self,
        scope: &str,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> Entity<DiffCard> {
        let key = format!("{scope}:{}", change.path.display());
        let mut cache = self.edits_ui.diffs.borrow_mut();
        let entry = cache.entry(key).or_insert_with(|| {
            let card = cx.new(|cx| {
                DiffCard::from_lines(cx, edits::language(&change.path), change.lines())
                    .name(change.label.clone())
                    .title_clickable(true)
            });
            let path = change.path.clone();
            cx.subscribe(&card, move |this, _, _: &DiffCardEvent, cx| {
                this.open_edits(Some(path.clone()), cx)
            })
            .detach();
            (change.id, card)
        });
        if entry.0 != change.id {
            entry
                .1
                .update(cx, |card, cx| card.set_lines(change.lines(), cx));
            entry.0 = change.id;
        }
        let card = &entry.1;
        card.clone()
    }

    pub fn edits_summary(
        &self,
        key: &str,
        records: &[tools::ToolRecord],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let files = self.cached_edits(key, records.iter().collect());
        if files.is_empty() {
            self.edits_ui.summaries.borrow_mut().remove(key);
            return div();
        }
        let ids = files.iter().map(|file| file.id).collect::<Vec<_>>();
        let mut cache = self.edits_ui.summaries.borrow_mut();
        let mut created = None;
        let entry = cache.entry(key.into()).or_insert_with(|| {
            let summary = cx.new(|_| Summary {
                key: key.to_owned(),
                files: Rc::new(Vec::new()),
                expanded: false,
                expand_generation: 0,
            });
            created = Some(summary.clone());
            (Vec::new(), summary)
        });
        let changed = entry.0 != ids;
        let summary_entity = entry.1.clone();
        if changed {
            entry.0 = ids;
        }
        drop(cache);
        if let Some(summary) = created {
            cx.subscribe(&summary, |this, _, event: &SummaryEvent, cx| match event {
                SummaryEvent::ReviewTurnFiles { files, path } => {
                    this.review_turn_files(files.clone(), path.clone(), cx);
                }
            })
            .detach();
        }
        if changed {
            summary_entity.update(cx, |summary, cx| {
                summary.files = files;
                cx.notify();
            });
        }
        div().w_full().child(summary_entity)
    }

    pub fn edits_button(&self, cx: &mut Context<Self>) -> gpui::Div {
        let files = self.session_edits();
        let p = self.theme(cx).palette();
        // Quiet unless there is something to look at; hover carries the accent.
        let foreground = if files.is_empty() {
            p.text_muted
        } else {
            p.text
        };
        div().flex_shrink_0().child(
            Button::new(format!("变更 {}", files.len()))
                .icon(Icon::Pencil)
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Compact)
                .foreground(foreground)
                .theme(self.theme(cx))
                .render()
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.edits_ui.open {
                        this.edits_ui.open = false;
                        cx.notify();
                    } else {
                        this.open_edits(None, cx);
                    }
                })),
        )
    }
}
