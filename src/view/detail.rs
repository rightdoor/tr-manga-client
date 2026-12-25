//! Right inspector for merged regions, OCR blocks and translation units.
use super::*;

#[derive(Clone)]
pub(super) struct EntryRowData {
    pub(super) id: String,
    pub(super) index: String,
    pub(super) has_region: bool,
    pub(super) ocr: String,
    pub(super) tgt: String,
    pub(super) ocr_status: String,
    pub(super) unit_status: String,
}

impl TrMangaView {
    pub(super) fn entry_rows_cached(&mut self) -> Rc<Vec<EntryRowData>> {
        let Some(entry) = self.cur_entry() else { return Rc::new(Vec::new()) };
        let rev = self.jobs.get(&entry.path).map(|j| j.rev).unwrap_or(0);
        if let Some((p, r, rows)) = &self.entries_cache {
            if p == &entry.path && *r == rev {
                return rows.clone();
            }
        }
        let rows = self.build_entry_rows();
        let rc = Rc::new(rows);
        self.entries_cache = Some((entry.path, rev, rc.clone()));
        rc
    }
    pub(super) fn build_entry_rows(&self) -> Vec<EntryRowData> {
        let Some(job) = self.cur_job() else { return Vec::new() };
        let mut ids: Vec<String> = Vec::new();
        for r in &job.regions {
            ids.push(r.id.clone());
        }
        for b in &job.blocks {
            if !ids.contains(&b.id) {
                ids.push(b.id.clone());
            }
        }
        for u in &job.units {
            if !ids.contains(&u.id) {
                ids.push(u.id.clone());
            }
        }
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                let b = job.blocks.iter().find(|b| &b.id == id);
                let u = job.units.iter().find(|u| &u.id == id);
                let r = job.regions.iter().find(|r| &r.id == id);
                EntryRowData {
                    id: id.clone(),
                    index: format!("{:02}", i + 1),
                    has_region: r.is_some(),
                    ocr: b.map(|b| b.text.clone()).unwrap_or_default(),
                    tgt: u.map(|u| u.tgt.clone()).unwrap_or_default(),
                    ocr_status: b.map(|b| b.status.clone()).unwrap_or_else(|| {
                        if r.is_some() {
                            "待OCR".into()
                        } else {
                            "-".into()
                        }
                    }),
                    unit_status: u.map(|u| u.status.clone()).unwrap_or_else(|| {
                        if b.is_some() {
                            "待翻译".into()
                        } else {
                            "-".into()
                        }
                    }),
                }
            })
            .collect()
    }
    pub(super) fn request_mode(&mut self, target: OcrMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(_entry) = self.cur_entry() else {
            self.status_text = "请先打开文件夹并选择图片".to_string();
            cx.notify();
            return;
        };
        let cur_mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        if cur_mode == target {
            return;
        }
        let has_work = self.cur_job().map(|j| j.has_work()).unwrap_or(false);
        if has_work {
            self.open_confirm(ConfirmKind::SwitchMode(target), self.confirm_batch_body.clone(), window, cx);
        } else {
            self.apply_switch_mode(target, cx);
        }
        cx.notify();
    }
    pub(super) fn take_over_detected_boxes(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.cur_entry() else { return };
        let path = entry.path.clone();
        let Some(img_size) = self.cur_job().and_then(|j| j.image_size) else {
            self.status_text = "图片尺寸读取中，请稍后重试".to_string();
            cx.notify();
            return;
        };
        let n;
        {
            let Some(job) = self.jobs.get_mut(&path) else { return };
            if job.mode != OcrMode::Page || job.blocks.is_empty() {
                return;
            }
            let regions: Vec<Region> = job
                .blocks
                .iter()
                .filter(|b| b.bbox.w > 0.0 && b.bbox.h > 0.0)
                .map(|b| Region { id: b.id.clone(), rect: bbox_to_norm(&b.bbox, img_size) })
                .collect();
            if regions.is_empty() {
                return;
            }
            n = regions.len();
            job.regions = regions;
            job.mode = OcrMode::Selection;
        }
        self.touch_job(&path);
        self.selected_region = self.cur_job().and_then(|j| j.regions.first().map(|r| r.id.clone()));
        self.view_mode = ViewMode::Original;
        self.wiper = false;
        self.status_text = format!("已接管 {n} 个检测框为手动选区；拖动/缩放/删除后点击「翻译」");
        cx.notify();
    }
    pub(super) fn apply_switch_mode(&mut self, target: OcrMode, cx: &mut Context<Self>) {
        if let Some(entry) = self.cur_entry() {
            let path = entry.path.clone();
            if let Some(job) = self.jobs.get_mut(&path) {
                job.clear_work();
                Self::drop_job_previews(job);
                job.mode = target;
            }
            self.mark_work_dirty();
        }
        self.selected_region = None;
        self.selected_block = None;
        self.selected_unit = None;
        self.ocr_edit_pending = Some(String::new());
        self.tgt_edit_pending = Some(String::new());
        self.view_mode = ViewMode::Original;
        self.wiper = false;
        self.drag = None;
        self.drag_current = None;
        self.fit_mode = true;
        self.pan = (0.0, 0.0);
        self.status_text = format!("已切换到{}模式（当前图片工作内容已清空；translates 文件保留）", mode_label(target));
        cx.notify();
    }
    pub(super) fn select_region(&mut self, id: &str) {
        self.selected_region = Some(id.to_string());
        let Some(entry) = self.cur_entry() else { return };
        let path = entry.path.clone();
        if let Some(job) = self.jobs.get(&path) {
            if let Some(b) = job.blocks.iter().find(|b| b.id == id) {
                self.selected_block = Some(b.id.clone());
                self.ocr_edit_pending = Some(b.text.clone());
            } else {
                self.selected_block = None;
                self.ocr_edit_pending = Some(String::new());
            }
            if let Some(u) = job.units.iter().find(|u| u.id == id) {
                self.selected_unit = Some(u.id.clone());
                self.tgt_edit_pending = Some(u.tgt.clone());
            } else {
                self.selected_unit = None;
                self.tgt_edit_pending = Some(String::new());
            }
        }
    }
    pub(super) fn retry_unit_translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_unit.clone() else { return };
        let Some(entry) = self.cur_entry() else { return };
        self.enqueue_task(
            TaskKind::Retranslate { path: entry.path, id },
            "重翻",
            entry.rel.display().to_string(),
            window,
            cx,
        );
    }
    pub(super) fn remove_region(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.cur_entry() {
            let path = entry.path.clone();
            {
                let job = self.job_mut_for(&path);
                job.regions.retain(|r| r.id != id);
                job.blocks.retain(|b| b.id != id && b.region_id.as_deref() != Some(id));
                job.units.retain(|u| u.id != id);
                job.mask_url = None;
                job.label = "选区已调整".into();
            }
            self.touch_job(&path);
            if self.selected_region.as_deref() == Some(id) {
                self.selected_region = None;
                self.selected_block = None;
                self.selected_unit = None;
                self.ocr_edit_pending = Some(String::new());
                self.tgt_edit_pending = Some(String::new());
            }
            self.wiper = false;
            self.status_text = format!("已删除选区 {id}（其 OCR/译文已移除，其它选区保留）");
            cx.notify();
        }
    }
    pub(super) fn request_clear_regions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.region_count();
        if n == 0 {
            return;
        }
        self.open_confirm(
            ConfirmKind::ClearRegions,
            format!("将清空当前图片的 {n} 个选区及其 OCR / 译文，不影响其它图片。继续？"),
            window,
            cx,
        );
    }
    pub(super) fn clear_regions(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.cur_entry() {
            let path = entry.path.clone();
            {
                let job = self.job_mut_for(&path);
                job.regions.clear();
                job.blocks.clear();
                job.units.clear();
                job.mask_url = None;
                job.label = "选区已调整".into();
            }
            self.touch_job(&path);
            self.selected_region = None;
            self.selected_block = None;
            self.selected_unit = None;
            self.ocr_edit_pending = Some(String::new());
            self.tgt_edit_pending = Some(String::new());
            self.drag = None;
            self.drag_current = None;
            self.wiper = false;
            self.view_mode = ViewMode::Original;
            self.status_text = "已清空选区".to_string();
            cx.notify();
        }
    }
}

impl TrMangaView {
    pub(super) fn preview_erased(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.cur_entry() else { return };
        self.enqueue_task(
            TaskKind::PreviewErased { path: entry.path },
            "抹字预览",
            entry.rel.display().to_string(),
            window,
            cx,
        );
    }
    pub(super) fn render_detail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let body = div().flex_1().min_h_0().w_full().child(self.render_entries_tab(cx));
        let body = if self.reduce_motion {
            body.into_any_element()
        } else {
            body.with_spring(
                format!("detail-body-{}", self.detail_epoch),
                SpringAnimation::new(motion::SOFT).to(true).from(false),
                |el, phase| el.mt(px(8.0 * (1.0 - phase.0))),
            )
            .into_any_element()
        };
        v_flex()
            .w(px(DETAIL_W))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(border_c)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .w_full()
                    .h(px(CANVAS_TOPBAR_H))
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(border_c)
                    .child(micro_label("详情").text_color(muted))
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .text_size(text::META)
                            .text_color(muted)
                            .child(div().w(px(4.)).h(px(4.)).rounded_full().bg(cx.theme().primary))
                            .child(format!(
                                "{}模式",
                                mode_label(self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page))
                            )),
                    )
                    .child(
                        Button::new("detail-close")
                            .focus(self.focus_for("detail-close", cx))
                            .small()
                            .icon(m_icon("icons/x.svg"))
                            .tooltip("隐藏详情栏")
                            .on_click(cx.listener(|this, _, _w, cx| {
                                this.toggle_detail(cx);
                            })),
                    ),
            )
            .child(body)
    }
    pub(super) fn selected_id(&self) -> Option<String> {
        self.selected_block.clone().or_else(|| self.selected_unit.clone()).or_else(|| self.selected_region.clone())
    }
    pub(super) fn render_entries_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().accent;
        let accent_fg = cx.theme().accent_foreground;
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().list_hover;
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let primary = cx.theme().primary;
        let busy = self.busy.is_some();
        let rows = self.entry_rows_cached();
        let row_count = rows.len();
        let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        let has_units = self.cur_job().map(|j| !j.units.is_empty()).unwrap_or(false);
        let can_takeover = mode == OcrMode::Page && self.cur_job().map(|j| !j.blocks.is_empty()).unwrap_or(false);
        let selected_id = self.selected_id();
        let view = cx.entity().downgrade();
        let status_color = move |s: &str| -> Hsla {
            if s.contains("fail") || s.contains("error") {
                danger
            } else if s.contains("ok") || s.contains("done") || s.contains("success") {
                success
            } else {
                accent_fg
            }
        };
        let rows_list = rows.clone();
        let selected_id_list = selected_id.clone();
        let list_area: AnyElement = if row_count == 0 {
            self.empty_panel(
                cx,
                "icons/select.svg",
                "暂无条目",
                if mode == OcrMode::Selection {
                    "在画布拖拽画框，或点击顶部「翻译」自动识别"
                } else {
                    "点击顶部「翻译」，整页自动识别与翻译"
                },
            )
            .into_any_element()
        } else {
            uniform_list("entry-rows", row_count, move |range, _window, _cx| {
                range
                    .map(|i| {
                        let data = rows_list[i].clone();
                        let is_sel = selected_id_list.as_deref() == Some(data.id.as_str());
                        let view = view.clone();
                        let id_click = data.id.clone();
                        let mut row = h_flex()
                            .w_full()
                            .h(px(48.))
                            .items_center()
                            .gap(px(8.))
                            .px(px(12.))
                            .cursor_pointer()
                            .id(format!("entry-row-{}", data.id))
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(move |_, _, cx| {
                                let id = id_click.clone();
                                let _ = view.update(cx, |this, cx| {
                                    let has_block =
                                        this.cur_job().map(|j| j.blocks.iter().any(|b| b.id == id)).unwrap_or(false);
                                    let has_unit =
                                        this.cur_job().map(|j| j.units.iter().any(|u| u.id == id)).unwrap_or(false);
                                    let has_region =
                                        this.cur_job().map(|j| j.regions.iter().any(|r| r.id == id)).unwrap_or(false);
                                    let (ocr_text, tgt_text) = this
                                        .cur_job()
                                        .map(|j| {
                                            (
                                                j.blocks
                                                    .iter()
                                                    .find(|b| b.id == id)
                                                    .map(|b| b.text.clone())
                                                    .unwrap_or_default(),
                                                j.units
                                                    .iter()
                                                    .find(|u| u.id == id)
                                                    .map(|u| u.tgt.clone())
                                                    .unwrap_or_default(),
                                            )
                                        })
                                        .unwrap_or_default();
                                    this.selected_block = has_block.then(|| id.clone());
                                    this.selected_unit = has_unit.then(|| id.clone());
                                    this.selected_region = has_region.then(|| id.clone());
                                    this.ocr_edit_pending = Some(ocr_text);
                                    this.tgt_edit_pending = Some(tgt_text);
                                    cx.notify();
                                });
                            });
                        if is_sel {
                            row = row.bg(accent).border_l_2().border_color(primary);
                        } else {
                            row = row.border_b_1().border_color(border_c.opacity(0.6));
                        }
                        let ocr_color = status_color(&data.ocr_status);
                        let unit_color = status_color(&data.unit_status);
                        let chip = |label: &str, color: Hsla| {
                            div()
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(radius::SM)
                                .bg(color.opacity(0.12))
                                .border_1()
                                .border_color(color.opacity(0.30))
                                .text_color(color)
                                .text_size(text::META)
                                .child(truncate_str(label, 6))
                        };
                        row.child(
                            m_icon(if data.has_region { "icons/select.svg" } else { "icons/text.svg" })
                                .w(px(14.))
                                .h(px(14.))
                                .flex_shrink_0()
                                .text_color(if is_sel { accent_fg } else { muted }),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(text::BODY)
                                        .text_color(if is_sel { accent_fg } else { fg })
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(if data.ocr.trim().is_empty() {
                                            "（无 OCR 文本）".to_string()
                                        } else {
                                            data.ocr.replace('\n', " ")
                                        }),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(text::SECONDARY)
                                        .text_color(muted)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(if data.tgt.trim().is_empty() {
                                            "未翻译".to_string()
                                        } else {
                                            data.tgt.replace('\n', " ")
                                        }),
                                ),
                        )
                        .child(
                            v_flex()
                                .items_end()
                                .gap(px(4.))
                                .child(chip(&data.ocr_status, ocr_color))
                                .child(chip(&data.unit_status, unit_color)),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .flex_1()
            .min_h_0()
            .w_full()
            .into_any_element()
        };

        let sel_row = rows.iter().find(|r| Some(r.id.as_str()) == selected_id.as_deref()).cloned();
        let editor_detail = match &sel_row {
            Some(r) => format!("#{} {} · OCR {} · 译文 {}", r.index, r.id, r.ocr_status, r.unit_status),
            None => "（未选择条目）".to_string(),
        };
        let has_region_sel = sel_row.as_ref().map(|r| r.has_region).unwrap_or(false);
        let has_sel = sel_row.is_some();
        let entry_delete = cx.listener(|this, _, _w, cx| {
            if let Some(id) = this.selected_region.clone() {
                this.remove_region(&id, cx);
            }
        });
        let compose = Button::new("entry-compose")
            .focus(self.focus_for("entry-compose", cx))
            .small()
            .w_full()
            .label("合成当前修订")
            .icon(m_icon("icons/image-check-outline.svg"))
            .disabled(busy || !has_units)
            .on_click(cx.listener(|this, _, window, cx| this.run_compose(window, cx)));
        let mut action_row = h_flex().gap(px(8.)).child(
            div().flex_1().child(
                Button::new("entry-delete")
                    .focus(self.focus_for("entry-delete", cx))
                    .danger()
                    .outline()
                    .small()
                    .w_full()
                    .label("删除")
                    .icon(m_icon("icons/trash.svg"))
                    .disabled(busy || !has_region_sel)
                    .on_click(entry_delete),
            ),
        );
        if can_takeover {
            action_row = action_row.child(
                div().flex_1().child(
                    Button::new("entry-takeover")
                        .focus(self.focus_for("entry-takeover", cx))
                        .small()
                        .outline()
                        .w_full()
                        .label("接管检测框")
                        .icon(m_icon("icons/direct-select.svg"))
                        .tooltip("把整页检测框转成可编辑选区（保留 OCR / 译文）")
                        .on_click(cx.listener(|this, _, _w, cx| this.take_over_detected_boxes(cx))),
                ),
            );
        }

        let footer = if row_count > 0 {
            Some(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(border_c)
                    .px_3()
                    .py(px(8.))
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .child(micro_label("条目").text_color(muted))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(text::META)
                                    .text_color(muted)
                                    .child(editor_detail),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(4.))
                            .child(div().text_size(text::META).text_color(muted).child("OCR 原文"))
                            .child(Input::new(&self.ocr_edit).w_full()),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(4.))
                            .child(div().text_size(text::META).text_color(muted).child("译文"))
                            .child(Input::new(&self.tgt_edit).w_full()),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                div().flex_1().child(
                                    Button::new("entry-save")
                                        .focus(self.focus_for("entry-save", cx))
                                        .primary()
                                        .small()
                                        .w_full()
                                        .label("保存修订")
                                        .icon(m_icon("icons/save.svg"))
                                        .disabled(busy || !has_sel)
                                        .on_click(cx.listener(|this, _, _w, cx| this.save_entry_edit_local(cx))),
                                ),
                            )
                            .child(
                                div().flex_1().child(
                                    Button::new("entry-retry")
                                        .focus(self.focus_for("entry-retry", cx))
                                        .small()
                                        .outline()
                                        .w_full()
                                        .label("重翻此条")
                                        .icon(m_icon("icons/refresh.svg"))
                                        .disabled(busy || !has_sel)
                                        .on_click(
                                            cx.listener(|this, _, window, cx| this.retry_unit_translate(window, cx)),
                                        ),
                                ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                div().flex_1().child(
                                    Button::new("entry-reocr")
                                        .focus(self.focus_for("entry-reocr", cx))
                                        .small()
                                        .outline()
                                        .w_full()
                                        .label("重识别")
                                        .icon(m_icon("icons/refresh.svg"))
                                        .disabled(busy || !has_sel)
                                        .on_click(cx.listener(|this, _, window, cx| this.retry_entry_ocr(window, cx))),
                                ),
                            )
                            .child(
                                div().flex_1().child(
                                    Button::new("entry-erased")
                                        .focus(self.focus_for("entry-erased", cx))
                                        .small()
                                        .outline()
                                        .w_full()
                                        .label("抹字预览")
                                        .icon(m_icon("icons/eraser.svg"))
                                        .disabled(busy || !has_sel)
                                        .on_click(cx.listener(|this, _, window, cx| this.preview_erased(window, cx))),
                                ),
                            ),
                    )
                    .child(action_row)
                    .child(compose),
            )
        } else {
            None
        };
        v_flex().size_full().child(list_area).children(footer)
    }
    pub(super) fn save_entry_edit_local(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id() else { return };
        let ocr_text = Self::input_value(&self.ocr_edit, cx);
        let tgt_text = Self::input_value(&self.tgt_edit, cx);
        if let Some(entry) = self.cur_entry() {
            let path = entry.path.clone();
            if let Some(job) = self.jobs.get_mut(&path) {
                let ocr_changed = job.blocks.iter().find(|b| b.id == id).map(|b| b.text != ocr_text).unwrap_or(false);
                let mut bbox = None;
                if let Some(b) = job.blocks.iter_mut().find(|b| b.id == id) {
                    b.text = ocr_text.clone();
                    if b.status == "empty" && !ocr_text.trim().is_empty() {
                        b.status = "edited".into();
                    }
                    bbox = Some(b.bbox.clone());
                }
                if let Some(u) = job.units.iter_mut().find(|u| u.id == id) {
                    u.src = ocr_text.clone();
                    if ocr_changed || !tgt_text.trim().is_empty() {
                        u.tgt = tgt_text.clone();
                    }
                    u.status = if ocr_changed { "待校对".into() } else { "edited".into() };
                } else if let Some(bbox) = bbox {
                    if !tgt_text.trim().is_empty() {
                        job.units.push(PipelineUnit {
                            id: id.clone(),
                            src: ocr_text.clone(),
                            tgt: tgt_text.clone(),
                            status: "edited".into(),
                            typeset_bbox: bbox,
                        });
                    }
                }
                job.label = "已修订".into();
            }
            self.touch_job(&path);
            self.status_text = format!("条目 {id} 已修订（本地）；点击「合成当前修订」后生效");
        }
        cx.notify();
    }
    pub(super) fn retry_entry_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id() else { return };
        let Some(entry) = self.cur_entry() else { return };
        self.enqueue_task(
            TaskKind::RetryOcr { path: entry.path, id },
            "重识别",
            entry.rel.display().to_string(),
            window,
            cx,
        );
    }
    pub(super) fn empty_panel(&self, cx: &App, icon: &'static str, title: &str, hint: &str) -> Div {
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .child(
                div()
                    .w(px(40.))
                    .h(px(40.))
                    .rounded(radius::LG)
                    .bg(cx.theme().muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(m_icon(icon).w(px(18.)).h(px(18.)).text_color(cx.theme().muted_foreground)),
            )
            .child(div().text_size(text::BODY).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
            .child(
                div()
                    .text_size(text::SECONDARY)
                    .text_color(cx.theme().muted_foreground)
                    .text_center()
                    .child(hint.to_string()),
            )
    }
}
