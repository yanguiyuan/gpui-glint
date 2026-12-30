//! Connect to a remote directory without mounting or copying the workspace.
use super::*;
use gpui_glint::components::{InputField, TaskSlot};

pub(super) enum SshEvent {
    Connected(PathBuf),
    Cancelled,
}

impl gpui::EventEmitter<SshEvent> for SshDialog {}

pub(super) struct SshDialog {
    return_focus: Option<gpui::FocusHandle>,
    host: Entity<TextEntry>,
    directory: Entity<TextEntry>,
    task: TaskSlot,
    error: Option<String>,
}
impl SshDialog {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            return_focus: None,
            host: cx.new(|cx| TextEntry::new(cx, "ssh user@example.com", "")),
            directory: cx.new(|cx| TextEntry::new(cx, "远程目录，例如 ~/projects/demo", "~")),
            task: TaskSlot::default(),
            error: None,
        }
    }
    pub(super) fn is_open(&self) -> bool {
        self.return_focus.is_some()
    }

    pub(super) fn open(
        &mut self,
        focus: gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.return_focus = Some(focus);
        self.error = None;
        window.focus(&self.host.focus_handle(cx), cx);
        cx.notify();
    }

    fn close_ssh_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.task.cancel();
        if let Some(focus) = self.return_focus.take() {
            window.focus(&focus, cx);
            cx.emit(SshEvent::Cancelled);
        }
        cx.notify();
    }

    fn connect_ssh_project(&mut self, cx: &mut Context<Self>) {
        if !self.is_open() || self.task.is_loading() {
            return;
        }
        let remote = match ssh_project::Remote::parse(
            self.host.read(cx).value(),
            self.directory.read(cx).value(),
        ) {
            Ok(remote) => remote,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let job = match provider::Job::start(remote.connect()) {
            Ok(job) => job,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        self.error = None;
        let generation = self.task.begin();
        let task = cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if !this.task.finish(generation) {
                    return;
                }
                match result {
                    Ok(remote) => {
                        this.return_focus = None;
                        cx.emit(SshEvent::Connected(remote.uri()));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        });
        self.task.attach(generation, task);
        cx.notify();
    }
}

impl Render for SshDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        let busy = self.task.is_loading();
        gpui_glint::components::FormDialog::new("ssh-project-dialog", "打开 SSH 项目")
            .width(520.)
            .theme(theme)
            .child(
                InputField::new("SSH 连接")
                    .label("SSH 连接")
                    .control(self.host.clone())
                    .theme(theme)
                    .render(),
            )
            .child(
                InputField::new("远程项目目录")
                    .label("远程项目目录")
                    .control(self.directory.clone())
                    .theme(theme)
                    .render(),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme.palette().text_muted))
                    .child("使用系统 SSH 密钥、ssh-agent 和 ~/.ssh/config。远端需要 python3；留空目录或填写 ~ 将打开远程主目录。"),
            )
            .error(self.error.clone())
            .submit_label(if busy { "连接中…" } else { "连接并打开" })
            .submit_disabled(busy)
            .cancel_debug_selector("cancel-ssh-project")
            .submit_debug_selector("connect-ssh-project")
            .focus_handles([
                self.host.focus_handle(cx),
                self.directory.focus_handle(cx),
            ])
            .on_cancel(move |window, cx| {
                let _ = weak_cancel.update(cx, |this, cx| this.close_ssh_project(window, cx));
            })
            .on_submit(move |_, cx| {
                let _ = weak_submit.update(cx, |this, cx| this.connect_ssh_project(cx));
            })
            .render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn ssh_project_dialog_opens_validates_and_cancels_without_losing_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let host = AgentWorkspace::with_path(dir.path().join("sessions.json"), cx);
            host.composer
                .update(cx, |c, cx| c.set_value("keep draft", cx));
            host
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.run_until_parked();
        let open = window.debug_bounds("open-ssh-project").unwrap();
        window.simulate_click(open.center(), gpui::Modifiers::default());
        window.run_until_parked();
        let dialog = host.read_with(window, |h, _| h.ssh_dialog.clone());
        dialog.update(window, |d, cx| {
            assert!(d.is_open());
            d.host.update(cx, |input, cx| {
                input.set_value("ssh -o Bad=option host", cx)
            })
        });
        let connect = window.debug_bounds("connect-ssh-project").unwrap();
        window.simulate_click(connect.center(), gpui::Modifiers::default());
        window.run_until_parked();
        dialog.read_with(window, |d, _| {
            assert!(d.error.is_some());
            assert!(!d.task.is_loading());
        });
        // Simulate an in-flight connection without contacting a remote host.
        let pending = dialog.update(window, |d, _| d.task.begin());
        let cancel = window.debug_bounds("cancel-ssh-project").unwrap();
        window.simulate_click(cancel.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(window.debug_bounds("connect-ssh-project").is_none());
        dialog.update(window, |d, _| assert!(!d.task.finish(pending)));
        host.read_with(window, |h, cx| {
            assert!(!h.ssh_dialog.read(cx).is_open());
            assert_eq!(h.composer.read(cx).value(cx).as_ref(), "keep draft");
            assert!(h.history.active().project.is_none());
        });
    }

    #[test]
    fn remote_project_identity_is_saved_and_grouped_with_its_host() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        let remote = ssh_project::Remote::parse("ssh user@example.com", "/home/user/demo").unwrap();
        let mut h = History::default();
        h.projects.push(remote.uri());
        h.active_mut().project = Some(remote.uri());
        h.save(&path).unwrap();
        let restored = History::load(&path).unwrap();
        assert_eq!(restored.active().project.as_ref(), Some(&remote.uri()));
        assert_eq!(
            ssh_project::Remote::from_path(&restored.projects[0]).unwrap(),
            remote
        );
        let groups = project_ui::session_groups(&restored, "", None);
        assert!(
            groups
                .iter()
                .any(|g| g.header.label.contains("example.com"))
        );
    }
}
