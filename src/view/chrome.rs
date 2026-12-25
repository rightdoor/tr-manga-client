//! Top status chrome and titlebar controls.
use super::*;

impl TrMangaView {
    pub(super) fn maybe_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.toast_primed {
            self.toast_primed = true;
            self.last_status_seen = self.status_text.clone();
            return;
        }
        if self.status_text == self.last_status_seen {
            return;
        }
        self.last_status_seen = self.status_text.clone();
        if self.busy.is_some() || self.status_text.trim().is_empty() {
            return;
        }
        let message = truncate_str(&self.status_text, 88);
        self.toast = Some((message, Instant::now()));
        self.toast_gen = self.toast_gen.wrapping_add(1);
        let generation = self.toast_gen;
        let task = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = view.update_in(cx, |this, _window, cx| {
                if this.toast_gen == generation {
                    this.toast = None;
                    cx.notify();
                }
            });
        });
        task.detach();
    }
}

impl TrMangaView {
    pub(super) fn render_topbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().title_bar_border;
        let bg = cx.theme().title_bar;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let server_color = if self.server_connected { cx.theme().success } else { cx.theme().danger };
        let pref = self.theme_pref;

        let drag_left = h_flex()
            .id("titlebar-drag-left")
            .h_full()
            .items_center()
            .gap_2()
            .pl(px(12.))
            .pr(px(12.))
            .window_control_area(WindowControlArea::Drag)
            .child(m_icon("icons/logo.svg").w(px(20.)).h(px(20.)).text_color(cx.theme().primary))
            .child(div().text_size(text::TITLE).font_weight(FontWeight::SEMIBOLD).child("TrManga"))
            .child(div().text_size(text::SECONDARY).text_color(muted).child("漫画翻译"));
        let doc_title = self.cur_entry().map(|e| e.rel.display().to_string()).unwrap_or_default();
        let drag_mid = h_flex()
            .id("titlebar-drag-mid")
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .min_w_0()
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(text::SECONDARY)
                    .text_color(muted)
                    .child(doc_title),
            );
        let right_buttons = h_flex()
            .h_full()
            .items_center()
            .gap_1()
            .pr(px(8.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(4.))
                    .px_2()
                    .py(px(4.))
                    .mr_1()
                    .rounded_full()
                    .border_1()
                    .border_color(server_color.opacity(0.25))
                    .bg(server_color.opacity(0.07))
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(server_color))
                    .child(div().text_size(text::SECONDARY).text_color(server_color).child(if self.server_connected {
                        "已连接"
                    } else {
                        "未连接"
                    })),
            )
            .child(
                Button::new("open-settings")
                    .focus(self.focus_for("open-settings", cx))
                    .small()
                    .icon(m_icon("icons/settings.svg"))
                    .tooltip("设置")
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
            .child(
                Button::new("cycle-theme")
                    .focus(self.focus_for("cycle-theme", cx))
                    .small()
                    .icon(m_icon(pref.icon()))
                    .tooltip(format!("主题：{}（点击循环）", pref.label()))
                    .on_click(cx.listener(|this, _, window, cx| this.cycle_theme(window, cx))),
            );

        let win_btn = |id: &'static str, icon: &'static str, area: WindowControlArea, close: bool, cx: &App| {
            let default_fg = cx.theme().muted_foreground;
            let hover_bg = if close { cx.theme().danger } else { cx.theme().secondary_hover };
            let hover_fg = if close { cx.theme().danger_foreground } else { cx.theme().foreground };
            div()
                .id(id)
                .flex()
                .w(px(34.))
                .h_full()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .window_control_area(area)
                .text_color(default_fg)
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .active(|s| s.opacity(0.72))
                .child(m_icon(icon).w(px(13.)).h(px(13.)))
        };
        let max_icon = if window.is_maximized() { "icons/window-restore.svg" } else { "icons/window-maximize.svg" };

        h_flex()
            .w_full()
            .h(px(TOPBAR_H))
            .flex_shrink_0()
            .items_center()
            .border_b_1()
            .border_color(border_c)
            .bg(bg)
            .text_color(fg)
            .child(drag_left)
            .child(
                h_flex()
                    .h_full()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .child(
                        Button::new("toggle-sidebar")
                            .focus(self.focus_for("toggle-sidebar", cx))
                            .small()
                            .icon(m_icon("icons/panel-left.svg").text_color(if self.sidebar_open {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            }))
                            .tooltip(if self.sidebar_open { "隐藏图片目录" } else { "显示图片目录" })
                            .on_click(cx.listener(|this, _, _w, cx| {
                                this.toggle_sidebar(cx);
                            })),
                    )
                    .child(
                        Button::new("toggle-detail")
                            .focus(self.focus_for("toggle-detail", cx))
                            .small()
                            .icon(m_icon("icons/panel-right.svg").text_color(if self.detail_open {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            }))
                            .tooltip(if self.detail_open { "隐藏详情栏" } else { "显示详情栏" })
                            .on_click(cx.listener(|this, _, _w, cx| {
                                this.toggle_detail(cx);
                            })),
                    ),
            )
            .child(drag_mid)
            .child(right_buttons)
            .child(win_btn("win-min", "icons/window-minimize.svg", WindowControlArea::Min, false, cx))
            .child(win_btn("win-max", max_icon, WindowControlArea::Max, false, cx))
            .child(win_btn("win-close", "icons/window-close.svg", WindowControlArea::Close, true, cx))
    }
    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(v_flex().flex_1().min_w_0().h_full().child(self.render_viewer(window, cx)));
        let detail_w = px(DETAIL_W * self.detail_motion.value().clamp(0.0, 1.0));
        row = row.child(div().w(detail_w).h_full().flex_shrink_0().overflow_hidden().child(self.render_detail(cx)));
        row
    }
    pub(super) fn render_statusbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let info = if let Some(e) = self.cur_entry() {
            let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
            format!(
                "{} · {} · {}模式",
                e.rel.display(),
                if self.wiper { "雨刮对比" } else { view_label(self.view_mode) },
                mode_label(mode)
            )
        } else {
            String::new()
        };
        let running = self.running_task.and_then(|id| self.task_entries.iter().find(|t| t.id == id)).cloned();
        let active_count = self.task_entries.iter().filter(|t| t.status.is_active()).count();
        let has_tasks = !self.task_entries.is_empty();
        let task_text = if let Some(t) = &running {
            let progress = if t.total > 0 { format!(" {}/{}", t.done.min(t.total), t.total) } else { String::new() };
            format!("任务：{} · {}{} · 点击查看", t.title, t.stage, progress)
        } else if active_count > 0 {
            format!("任务：排队 {active_count} 个 · 点击查看")
        } else if has_tasks {
            format!("任务记录 ({}) · 点击查看", self.task_entries.len())
        } else {
            String::new()
        };
        let mut bar = h_flex()
            .w_full()
            .h(px(STATUSBAR_H))
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_3()
            .border_t_1()
            .border_color(border_c)
            .bg(cx.theme().background)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text::SECONDARY)
                    .text_color(muted)
                    .child(truncate_str(&self.status_text, 150)),
            )
            .child(div().text_size(text::SECONDARY).text_color(muted).child(info));
        if has_tasks {
            let pill = div()
                .id("status-task-indicator")
                .cursor_pointer()
                .px_2()
                .py(px(4.))
                .rounded_full()
                .bg(cx.theme().accent)
                .text_color(cx.theme().accent_foreground)
                .text_size(text::SECONDARY)
                .hover(|s| s.opacity(0.85))
                .child(task_text)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_tasks(window, cx);
                }));
            bar = bar.child(if self.reduce_motion {
                pill.into_any_element()
            } else {
                pill.with_spring(
                    "status-task-pill",
                    SpringAnimation::new(motion::POP).to(true).from(false),
                    |el, phase| {
                        let p = phase.0;
                        el.opacity(p.clamp(0.0, 1.0)).mt(px(4.0 * (1.0 - p)))
                    },
                )
                .into_any_element()
            });
        }
        bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(4.))
                .rounded_full()
                .bg(cx.theme().muted)
                .text_size(text::SECONDARY)
                .text_color(muted)
                .child({
                    let dot = div().w(px(6.)).h(px(6.)).rounded_full().bg(if self.busy.is_some() {
                        cx.theme().primary
                    } else {
                        muted.opacity(0.6)
                    });
                    if self.busy.is_some() && !self.reduce_motion {
                        dot.with_animation(
                            "busy-breath",
                            Animation::new(Duration::from_millis(1500))
                                .repeat()
                                .with_max_fps(5.0)
                                .with_easing(pulsating_between(0.35, 1.0)),
                            |el, t| el.opacity(t),
                        )
                        .into_any_element()
                    } else {
                        dot.into_any_element()
                    }
                })
                .child(match &self.busy {
                    Some(b) => format!("{b}…"),
                    None => "空闲".to_string(),
                }),
        )
    }
}
