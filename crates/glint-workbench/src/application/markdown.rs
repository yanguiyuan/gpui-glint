//! Optional Markdown integration and external file routing.
use super::*;
pub(crate) use glint_mdeditor::{MarkdownWorkspace, bind_workspace_keys};

pub(super) const DESCRIPTOR: ModuleDescriptor = ModuleDescriptor {
    id: "glint.markdown",
    home: Route::Markdown,
    #[cfg(feature = "agent")]
    split_fallback: Route::Agent(glint_agent::Page::Chat),
    #[cfg(not(feature = "agent"))]
    split_fallback: Route::Settings,
    window_title: None,
    register: |registry| registry.register(glint_mdeditor::NAVIGATION, |_| Route::Markdown),
    mount: factory,
};

fn factory(services: &Services, shell: ShellRenderer) -> ViewFactory {
    #[cfg(feature = "agent")]
    let send = {
        let navigate = services.navigate.clone();
        let agent = services.agent.clone();
        std::rc::Rc::new(move |title: String, content: String, window: &mut Window, cx: &mut App| {
            navigate(Route::Agent(glint_agent::Page::Chat), window, cx);
            agent.update(cx, |agent, cx| {
                agent.attach_document_context(&title, &content, window, cx)
            });
        })
    };
    #[cfg(not(feature = "agent"))]
    let _ = services;
    Box::new(move |cx| {
        cx.new(|cx| {
            let mut markdown = MarkdownWorkspace::hosted(shell, cx);
            #[cfg(feature = "agent")]
            markdown.set_send_to_agent(send);
            #[cfg(target_os = "windows")]
            markdown.set_register_default_app(std::rc::Rc::new(|_, _| {
                match md_association::register_current_exe(true)? {
                    md_association::RegisterOutcome::Registered => {
                        Ok("已将 Glint Workbench 绑定为 .md / .markdown 默认打开方式".to_owned())
                    }
                    md_association::RegisterOutcome::RegisteredNeedsUserChoice => Ok(
                        "已注册 .md 文件关联，请在打开的 Windows 默认应用设置中确认设为默认"
                            .to_owned(),
                    ),
                }
            }));
            markdown
        })
        .into()
    })
}

pub(crate) fn connect(host: &mut Workbench, cx: &mut Context<Workbench>) {
    let Some(markdown) = host
        .views
        .get::<MarkdownWorkspace>(ModuleKind::Markdown)
    else {
        return;
    };
    markdown.update(cx, |md, cx| {
        md.set_host_toc_style(host.toc_style, cx);
        md.set_host_content_width(host.content_width, cx);
    });
    let sub = cx.observe(&markdown, |this, _, cx| {
        if let Some(markdown) = this
            .views
            .get::<application::markdown::MarkdownWorkspace>(ModuleKind::Markdown)
        {
            let content_width = markdown.read(cx).host_content_width();
            if content_width != this.content_width {
                this.content_width = content_width;
                #[cfg(feature = "agent")]
                this.agent.update(cx, |agent, cx| {
                    agent.set_host_content_width(content_width, cx)
                });
                cx.notify();
            }
        }
    });
    host._subscriptions.push(sub);
}

pub(crate) fn open(
    host: &mut Workbench,
    paths: Vec<std::path::PathBuf>,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    host.deactivate_leaving_route(Route::Markdown, window, cx);
    host.set_route_and_persist(Route::Markdown, true, cx);
    let markdown = host.module_entity::<MarkdownWorkspace>(ModuleKind::Markdown, cx);
    for path in paths {
        glint_mdeditor::open_external(&markdown, path, cx);
    }
    let focus = markdown.read(cx).focus.clone();
    window.focus(&focus, cx);
    host.sync_navigation(cx);
    cx.notify();
}
