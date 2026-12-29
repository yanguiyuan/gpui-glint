use super::*;

impl RequestConfigView {
    fn render_setting_row(
        &self,
        title: &'static str,
        description: &'static str,
        control: impl IntoElement,
        cx: &App,
    ) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        gpui_glint::components::SettingRow::new(
            title,
            div()
                .w(px(180.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .child(control),
        )
        .description(description)
        .theme(theme)
        .render()
        .gap_5()
        .py_3()
        .border_b_1()
        .border_color(rgb(p.border))
    }

    fn render_body_configuration(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        if self.host.method == "WS" {
            return div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .child("待发送的文本消息 · 连接后点击发送消息"),
                )
                .child(
                    div()
                        .debug_selector(|| "request-body-editor".into())
                        .min_w_0()
                        .flex_shrink_0()
                        .child(self.body.clone()),
                );
        }
        let owner = cx.entity().downgrade();
        let mut head = div().flex().items_center().gap_3().child(
            SegmentedControl::new([
                SegmentOption::new("JSON / 原始"),
                SegmentOption::new("x-www-form-urlencoded"),
                SegmentOption::new("二进制文件"),
            ])
            .id("request-body-format")
            .selected(self.body_format.index())
            .theme(theme)
            .on_change(move |index, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.body_format = BodyFormat::from_index(index);
                    cx.notify();
                });
            })
            .render()
            .debug_selector(|| "request-body-format".into()),
        );
        if self.body_format == BodyFormat::Raw {
            head = head.child(div().flex_1());
            for entry in &self.host.upload_plugins {
                if !self.presigned_upload_active(
                    &self.host.active_request_id,
                    &self.host.method,
                    &self.host.url,
                    entry,
                ) {
                    continue;
                }
                let entry = entry.clone();
                let title = entry.title.clone();
                let busy = self.host.sending;
                let mut button = Button::new(title)
                    .icon(Icon::Upload)
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Mini)
                    .theme(theme);
                if busy {
                    button = button.disabled();
                }
                head = head.child(button.render().on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(RequestConfigEvent::StartPresignedUpload(entry.clone()));
                })));
            }
            head = head.child(
                Button::new("格式化 JSON")
                    .kind(ButtonKind::Plain)
                    .size(ButtonSize::Mini)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let valid = this.body.update(cx, |editor, cx| editor.format_json(cx));
                        let msg = if valid {
                            "已格式化 JSON"
                        } else {
                            "JSON 格式有误，请检查后重试"
                        };
                        cx.emit(RequestConfigEvent::Notice(msg.into()));
                        cx.notify();
                    })),
            );
        }
        // Editable code cards grow with their content. Keep their full height in
        // the configuration scroll area rather than shrinking a wrapper around
        // them, which hides the bottom of the card behind the response panel.
        let mut content = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(head.flex_shrink_0());
        if self.body_format == BodyFormat::Raw {
            if let Some(banner) = self.render_presigned_upload_banner(cx) {
                content = content.child(banner);
            }
        }
        if self.body_format == BodyFormat::UrlEncoded {
            content.child(self.form_table.clone()).child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("仅发送已启用字段，支持同名字段和模板变量；无需手动编码。自动使用 application/x-www-form-urlencoded，显式 Content-Type 优先。"),
            )
        } else if self.body_format == BodyFormat::Binary {
            let request_id = self.host.active_request_id.clone();
            let mut files = div().flex().flex_wrap().gap_2();
            for name in &self.host.collection_file_variables {
                let selected = self.binary_file_variable.as_ref() == Some(name);
                let name = name.clone();
                files = files.child(
                    Button::new(name.clone())
                        .kind(if selected {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Gray
                        })
                        .size(ButtonSize::Mini)
                        .theme(theme)
                        .render()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.binary_file_variable = Some(name.clone());
                            cx.notify();
                        })),
                );
            }
            let mut body = content
                .child(
                    div()
                        .text_size(px(10.))
                        .child("集合文件变量 · 在集合变量页添加文件"),
                )
                .child(files);
            if let Some(name) = &self.binary_file_variable {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(format!("已绑定：{name}"))
                        .child(
                            Button::new("解除绑定")
                                .kind(ButtonKind::Plain)
                                .theme(theme)
                                .render()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.binary_file_variable = None;
                                    cx.notify();
                                })),
                        ),
                );
            }
            body.child(binary_body_editor(
                self.binary_body.as_ref(),
                theme,
                move |this: &mut Self, body, cx| {
                    if this.host.active_request_id == request_id {
                        match body {
                            Ok(body) => {
                                if body.is_some() {
                                    this.binary_file_variable = None;
                                }
                                cx.emit(RequestConfigEvent::Notice(
                                    binary_body_description(body.as_ref()),
                                ));
                                this.binary_body = body;
                            }
                            Err(error) => cx.emit(RequestConfigEvent::Notice(error)),
                        }
                        cx.notify();
                    }
                },
                cx,
            ))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("直接发送文件字节，最大 16 MiB。默认使用 application/octet-stream。"),
            )
        } else {
            content.child(
                div()
                    .debug_selector(|| "request-body-editor".into())
                    .min_w_0()
                    .flex_shrink_0()
                    .child(self.body.clone()),
            )
        }
    }

    fn render_presigned_upload_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let upload = self
            .host
            .presigned_upload_status
            .as_ref()
            .filter(|u| u.request_id == self.host.active_request_id)?;
        let theme = gpui_glint::theme::active_theme(cx);
        let size_text = presigned_upload::format_file_size(upload.file_size);
        let weak_dismiss = cx.entity().downgrade();
        let banner = match &upload.state {
            presigned_upload::UploadPhase::Uploading => gpui_glint::components::InlineBanner::new(
                format!(
                    "{} · 正在上传 {}（{}）…",
                    upload.title, upload.file_name, size_text
                ),
            )
            .tone(gpui_glint::components::BannerTone::Neutral)
            .theme(theme),
            presigned_upload::UploadPhase::Succeeded {
                status,
                result_label,
                result_value,
            } => {
                let summary = match result_value {
                    Some(value) => format!(
                        "已上传 {}（{}）· HTTP {status} · {result_label}: {value}",
                        upload.file_name, size_text
                    ),
                    None => format!(
                        "已上传 {}（{}）· HTTP {status}",
                        upload.file_name, size_text
                    ),
                };
                let mut b = gpui_glint::components::InlineBanner::new(summary)
                    .tone(gpui_glint::components::BannerTone::Success)
                    .theme(theme);
                if let Some(value) = result_value.clone() {
                    let label = result_label.clone();
                    b = b.trailing(
                        Button::new(format!("复制 {label}"))
                            .icon(Icon::Copy)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(RequestConfigEvent::CopyText {
                                    text: value.clone(),
                                    notice: format!("已复制 {label}"),
                                });
                            })),
                    );
                }
                b.on_dismiss("dismiss-presigned-upload", move |_, cx| {
                    let _ = weak_dismiss.update(cx, |_, cx| {
                        cx.emit(RequestConfigEvent::DismissPresignedUploadStatus);
                    });
                })
            }
            presigned_upload::UploadPhase::Failed(error) => {
                gpui_glint::components::InlineBanner::new(format!(
                    "上传失败 · {} · {error}",
                    upload.file_name
                ))
                .tone(gpui_glint::components::BannerTone::Danger)
                .theme(theme)
                .on_dismiss("dismiss-presigned-upload-error", move |_, cx| {
                    let _ = weak_dismiss.update(cx, |_, cx| {
                        cx.emit(RequestConfigEvent::DismissPresignedUploadStatus);
                    });
                })
            }
        };
        Some(banner.render().flex_shrink_0())
    }

    fn render_post_action_configuration(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("提取环境变量"),
                    )
                    .child(
                        Tooltip::new(
                            div()
                                .size(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_size(px(9.))
                                .text_color(rgb(p.text_muted))
                                .child("?"),
                            "响应后写入所属集合在发送时环境下的变量，不修改全局变量；集合内同名变量覆盖。例：api_token → $.data.token。多个匹配保存为 JSON 数组；任一规则失败则不写入。有效期填响应中的 JSONPath（如 $.expires_in），单位秒，留空表示不过期。",
                        )
                        .theme(theme)
                        .render(cx)
                        .debug_selector(|| "extractors-help".into()),
                    ),
            )
            .child(self.extractors_table.clone());

        if !self.host.upload_plugins.is_empty() {
            let mut section = div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("预签名上传（后置插件）"),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("按请求规则自动识别，也可手动为当前请求开启"),
                        ),
                );
            for entry in &self.host.upload_plugins {
                let matched = entry
                    .spec
                    .matches_request(&self.host.method, &self.host.url);
                let active = self.presigned_upload_active(
                    &self.host.active_request_id,
                    &self.host.method,
                    &self.host.url,
                    entry,
                );
                let subtitle = if matched {
                    "已自动匹配当前请求 · 选文件后自动完成哈希、获取上传地址与流式 PUT 上传"
                        .to_owned()
                } else if let Some(rule) = entry.spec.match_description() {
                    format!("自动匹配规则：{rule} · 手动开启后即可在当前请求使用")
                } else {
                    "开启后即可在当前请求一键选择文件并完成预签名上传".to_owned()
                };
                let owner = cx.entity().downgrade();
                let toggle_req_id = self.host.active_request_id.clone();
                let toggle_key = entry.key.clone();
                let busy = self.host.sending;
                let mut row = div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(entry.title.clone()),
                                    )
                                    .when(matched, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded(px(4.))
                                                .bg(rgb(p.accent_tint))
                                                .text_size(px(10.))
                                                .text_color(rgb(p.accent))
                                                .child("已匹配"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(subtitle),
                            ),
                    );
                if active {
                    let action_entry = entry.clone();
                    let mut upload_btn = Button::new("选择文件并上传")
                        .icon(Icon::Upload)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Mini)
                        .theme(theme);
                    if busy {
                        upload_btn = upload_btn.disabled();
                    }
                    row = row.child(upload_btn.render().on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.emit(RequestConfigEvent::StartPresignedUpload(
                                action_entry.clone(),
                            ));
                        },
                    )));
                }
                row = row.child(
                    Switch::new("")
                        .checked(active)
                        .theme(theme)
                        .on_change(move |checked, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.presigned_upload_overrides
                                    .insert((toggle_req_id.clone(), toggle_key.clone()), checked);
                                cx.notify();
                            });
                        })
                        .render(),
                );
                section = section.child(row);
            }
            if let Some(banner) = self.render_presigned_upload_banner(cx) {
                section = section.child(banner);
            }
            panel = panel.child(section);
        }
        panel
    }
}

impl Render for RequestConfigView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let owner = cx.entity().downgrade();
        let is_oauth = self.config == 1 && self.host.auth_is_oauth;
        let view = match self.config {
            0 => self.render_pair_table(false, cx).into_any_element(),
            2 => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.render_pair_table(true, cx))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("Cookie 覆盖"),
                )
                .child(self.cookies_table.clone())
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child("将启用的 Cookie 键值合并到请求头 Cookie；同名键以此表为准，其余原始 Cookie 保留。禁用条目不参与覆盖。"),
                )
                .into_any_element(),
            1 => div()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.oauth.clone())
                .into_any_element(),
            5 => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_size(px(12.)).child("规则触发器"))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child("条件与动作独立配置，按行顺序执行。变量缺失、为空或过期时触发；动作失败停止发送。目标支持普通 HTTP 请求。"),
                )
                .child(self.triggers_table.clone())
                .child(self.before_actions.clone())
                .into_any_element(),
            6 => self.render_post_action_configuration(cx).into_any_element(),
            3 => self.render_body_configuration(cx).into_any_element(),
            _ => div()
                .w_full()
                .flex()
                .flex_col()
                .child(self.render_setting_row(
                    "跳过 TLS 证书校验",
                    "允许自签名、过期或域名不匹配的证书，仅作用于当前请求。",
                    Switch::new("")
                        .theme(theme)
                        .checked(self.skip_tls_verification)
                        .on_change(move |checked, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.skip_tls_verification = checked;
                                cx.notify();
                            });
                        })
                        .render()
                        .debug_selector(|| "skip-tls-verification".into()),
                    cx,
                ))
                .when(self.host.method == "WS", |settings| {
                    settings
                        .child(self.render_setting_row(
                            "事件解密插件",
                            "用于解密当前请求接收的 WebSocket 事件，配置随请求保存。",
                            div()
                                .id("websocket-event-decoder")
                                .debug_selector(|| "websocket-event-decoder".into())
                                .child(self.ws.read(cx).decoder_select.clone()),
                            cx,
                        ))
                        .child(self.render_setting_row(
                            "跟随最新事件",
                            "收到新事件时自动选中并滚动到最新一条；手动查看历史事件时临时暂停。",
                            Switch::new("")
                                .checked(self.host.ws_follow_latest)
                                .theme(theme)
                                .on_change({
                                    let owner = cx.entity().downgrade();
                                    move |follow, _, cx| {
                                        let _ = owner.update(cx, |_, cx| {
                                            cx.emit(RequestConfigEvent::SetWsFollowLatest(follow));
                                        });
                                    }
                                })
                                .render()
                                .id("websocket-follow-setting")
                                .debug_selector(|| "websocket-follow-setting".into()),
                            cx,
                        ))
                        .child(self.render_setting_row(
                            "事件显示格式",
                            "选择事件体的默认显示格式，原始事件和解密结果共用此设置。",
                            div()
                                .id("websocket-body-format")
                                .debug_selector(|| "websocket-body-format".into())
                                .child(self.ws.read(cx).format_select.clone()),
                            cx,
                        ))
                })
                .child(self.render_setting_row(
                    "连接超时",
                    "建立连接时的最长等待时间。",
                    div().text_size(px(12.)).child("10 秒"),
                    cx,
                ))
                .child(self.render_setting_row(
                    "请求超时",
                    "包含连接和接收响应的总等待时间。",
                    div().text_size(px(12.)).child("30 秒"),
                    cx,
                ))
                .child(self.render_setting_row(
                    "重定向",
                    "保留服务器返回的原始 3xx 响应。",
                    div().text_size(px(12.)).child("不自动跟随"),
                    cx,
                ))
                .child(self.render_setting_row(
                    "响应大小上限",
                    "接收响应内容的最大大小。",
                    div().text_size(px(12.)).child("16 MiB"),
                    cx,
                ))
                .into_any_element(),
        };
        div()
            .w_full()
            .when(is_oauth, |el| el.flex_1().min_h_0().flex().flex_col())
            .child(view)
    }
}
