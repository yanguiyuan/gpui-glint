//! LSP go-to-definition, hover modifier, and reference navigation for ProjectFiles.

use super::*;

impl ProjectFiles {
    pub(super) fn definitions(&mut self, server: Server, path: &Path) -> Result<&GoDefinitions, String> {
        let root = self.root.clone().ok_or("项目目录不可用")?;
        let session = match self.servers.entry(server.extension.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(GoDefinitions::start(server, root, path.to_owned())?)
            }
        };
        Ok(session)
    }

    pub(super) fn warm_definitions(&mut self, cx: &mut Context<Self>) {
        if !crate::settings::active_feature_toggles(cx).lsp_enabled {
            return;
        }
        if self
            .root()
            .is_some_and(|root| !ssh_project::is_remote(root))
            && let Some(index) = self.active
            && let document = &self.documents[index]
            && matches!(document.view, DocumentView::File(_))
            && let Some(server) = self.tools.server(Path::new(&document.path))
        {
            let path = PathBuf::from(&document.path);
            let _ = self.definitions(server, &path);
            self.ensure_diagnostics_poller(cx);
            self.push_diagnostics_to_active_editor(cx);
            self.sync_lsp_notifications(cx);
        }
        if self.p2.blame_enabled {
            self.refresh_active_git_blame(cx);
        }
    }

    pub(super) fn definition_lookup(
        &mut self,
        path: String,
        source: SharedString,
        range: Range<usize>,
    ) -> Result<crate::async_job::Job<(String, usize)>, String> {
        let root = self.root.clone().ok_or("项目目录不可用")?;
        let ident = source[range.clone()].to_owned();
        let language_server = if let Some(server) = self.tools.server(Path::new(&path)) {
            let go = server.extension == "go";
            let job = self
                .definitions(server, Path::new(&path))
                .and_then(|session| session.lookup(path.clone(), source, range.start));
            if go {
                return job;
            }
            job.ok()
        } else {
            None
        };
        crate::async_job::Job::start(async move {
            if let Some(job) = language_server
                && let Ok(target) = job.result().await
            {
                return Ok(target);
            }
            tokio::task::spawn_blocking(move || {
                symbol_definition::find(&root, Path::new(&path), &ident)
            })
            .await
            .map_err(|_| "查找定义已中断".to_owned())?
        })
    }

    pub(super) fn go_symbol_at(&self, position: gpui::Point<gpui::Pixels>, cx: &App) -> Option<GoSymbol> {
        if self.root.as_deref().is_none_or(ssh_project::is_remote) {
            return None;
        }
        let DocumentView::File(view) = &self.documents[self.active?].view else {
            return None;
        };
        let (path, source, offset) = view.read(cx).go_source_at(position, cx)?;
        Some(Self::symbol(view.clone(), path, source, offset))
    }

    pub(super) fn symbol(
        view: Entity<FilePreview>,
        path: String,
        source: SharedString,
        offset: usize,
    ) -> GoSymbol {
        let identifier = |ch: char| ch == '_' || ch.is_alphanumeric();
        let start = source[..offset]
            .char_indices()
            .rev()
            .take_while(|(_, ch)| identifier(*ch))
            .last()
            .map_or(offset, |(index, _)| index);
        let end = offset
            + source[offset..]
                .find(|ch| !identifier(ch))
                .unwrap_or(source.len() - offset);
        GoSymbol {
            view,
            path,
            source,
            range: start..end,
        }
    }

    pub fn set_definition_modifier(
        &mut self,
        modifier: DefinitionModifier,
        cx: &mut Context<Self>,
    ) {
        if self.definition_modifier != modifier {
            self.definition_modifier = modifier;
            self.clear_definition_hover(cx);
        }
    }


    pub(super) fn clear_definition_hover(&mut self, cx: &mut Context<Self>) {
        if let Some(hover) = self.definition_hover.take() {
            hover
                .view
                .update(cx, |view, cx| view.set_source_underline(None, cx));
        }
    }

    pub fn update_definition_hover(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !self.definition_modifier.matches(modifiers) {
            self.clear_definition_hover(cx);
            return;
        }
        let Some(symbol) = self.go_symbol_at(position, cx) else {
            self.clear_definition_hover(cx);
            return;
        };
        if self
            .definition_hover
            .as_ref()
            .is_some_and(|hover| hover.view == symbol.view && hover.range == symbol.range)
        {
            return;
        };
        self.clear_definition_hover(cx);
        let GoSymbol {
            view,
            path,
            source,
            range,
        } = symbol;
        let range_for_lookup = range.clone();
        let task = cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(75))
                .await;
            let job = weak.update(cx, |this, _| {
                this.definition_lookup(path, source, range_for_lookup)
            });
            let Ok(Ok(job)) = job else { return };
            if let Ok(target) = job.result().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(hover) = &mut this.definition_hover {
                        hover.target = Some(target);
                        let range = hover.range.clone();
                        hover
                            .view
                            .update(cx, |view, cx| view.set_source_underline(Some(range), cx));
                    }
                });
            }
        });
        self.definition_hover = Some(DefinitionHover {
            view,
            range,
            target: None,
            _task: task,
        });
    }

    pub(super) fn jump_to_go_definition(&mut self, event: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if !self.definition_modifier.matches(event.modifiers)
            || event.button != gpui::MouseButton::Left
        {
            return;
        }
        let Some(symbol) = self.go_symbol_at(event.position, cx) else {
            return;
        };
        cx.stop_propagation();
        self.jump_to_symbol(symbol, cx);
    }

    pub(super) fn find_references(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.clear_definition_hover(cx);
        self.definition_task = None;
        self.definition_error = None;
        let query = symbol.source[symbol.range.clone()].to_owned();
        let path = Path::new(&symbol.path);
        let job = self
            .tools
            .server(path)
            .and_then(|server| self.definitions(server, path).ok())
            .and_then(|session| {
                session
                    .references(symbol.path.clone(), symbol.source, symbol.range.start, root)
                    .ok()
            });
        self.show_references(query, job, cx);
    }

    pub(super) fn jump_to_symbol(&mut self, symbol: GoSymbol, cx: &mut Context<Self>) {
        self.definition_task = None;
        self.definition_error = None;
        let prefix = &symbol.source[..symbol.range.start];
        let origin = Location {
            path: symbol.path.clone(),
            line: 1 + prefix.bytes().filter(|byte| *byte == b'\n').count(),
            column: prefix.rsplit('\n').next().unwrap_or_default().len(),
        };
        let target = self
            .definition_hover
            .as_ref()
            .filter(|hover| hover.view == symbol.view && hover.range == symbol.range)
            .and_then(|hover| hover.target.clone());
        self.clear_definition_hover(cx);
        if let Some((path, line)) = target {
            self.jump_from(Some(origin), path, Some(line), cx);
            return;
        }
        let GoSymbol {
            path,
            source,
            range,
            ..
        } = symbol;
        match self.definition_lookup(path, source, range) {
            Ok(job) => {
                self.definition_task = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(task) = this.definition_task.take() {
                            task.detach();
                        }
                        match result {
                            Ok((path, line)) => this.jump_from(Some(origin), path, Some(line), cx),
                            Err(error) => this.definition_error = Some(error),
                        }
                        cx.notify();
                    });
                }));
            }
            Err(error) => self.definition_error = Some(error),
        }
        cx.notify();
    }

}
