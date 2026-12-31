//! Optional Markdown integration and external file routing.
use super::*;
pub(crate) use glint_mdeditor::{MarkdownWorkspace, bind_workspace_keys};

pub(super) const DESCRIPTOR: ModuleDescriptor = ModuleDescriptor {
    id: "glint.markdown",
    home: Route::Markdown,
    split_fallback: Route::Agent(glint_agent::Page::Chat),
    window_title: None,
    register: |registry| registry.register(glint_mdeditor::NAVIGATION, |_| Route::Markdown),
    mount: |host, cx| ensure(host, cx).into(),
};

pub(crate) fn ensure(
    host: &mut Workbench,
    cx: &mut Context<Workbench>,
) -> Entity<glint_mdeditor::MarkdownWorkspace> {
    if let Some(markdown) = &host.markdown {
        return markdown.clone();
    }
    let workbench = cx.entity().downgrade();
    let agent_handle = host.agent.clone();
    let toc_style = host.toc_style;
    let content_width = host.content_width;
    let shell = host.make_module_shell(ModuleKind::Markdown, cx);
    let markdown = cx.new(|cx| {
        let mut markdown = glint_mdeditor::MarkdownWorkspace::hosted(shell, cx);
        markdown.set_host_toc_style(toc_style, cx);
        markdown.set_host_content_width(content_width, cx);
        markdown.set_send_to_agent(std::rc::Rc::new(move |title, content, window, cx| {
            let _ = workbench.update(cx, |this, cx| {
                this.dispatch(
                    Action::Navigate(Route::Agent(glint_agent::Page::Chat)),
                    window,
                    cx,
                );
            });
            agent_handle.update(cx, |agent, cx| {
                agent.attach_document_context(&title, &content, window, cx);
            });
        }));
        #[cfg(target_os = "windows")]
        markdown.set_register_default_app(std::rc::Rc::new(|_, _| {
            match md_association::register_current_exe(true)? {
                md_association::RegisterOutcome::Registered => {
                    Ok("已将 Glint Workbench 绑定为 .md / .markdown 默认打开方式".to_owned())
                }
                md_association::RegisterOutcome::RegisteredNeedsUserChoice => Ok(
                    "已注册 .md 文件关联，请在打开的 Windows 默认应用设置中确认设为默认".to_owned(),
                ),
            }
        }));
        markdown
    });
    let sub = cx.observe(&markdown, |this, _, cx| {
        if let Some(markdown) = &this.markdown {
            let content_width = markdown.read(cx).host_content_width();
            if content_width != this.content_width {
                this.content_width = content_width;
                this.agent.update(cx, |agent, cx| {
                    agent.set_host_content_width(content_width, cx)
                });
                cx.notify();
            }
        }
    });
    host._subscriptions.push(sub);
    host.markdown = Some(markdown.clone());
    markdown
}

pub(crate) fn open(
    host: &mut Workbench,
    paths: Vec<std::path::PathBuf>,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    host.deactivate_leaving_route(Route::Markdown, window, cx);
    host.set_route_and_persist(Route::Markdown, true, cx);
    let markdown = ensure(host, cx);
    for path in paths {
        glint_mdeditor::open_external(&markdown, path, cx);
    }
    let focus = markdown.read(cx).focus.clone();
    window.focus(&focus, cx);
    host.sync_navigation(cx);
    cx.notify();
}
