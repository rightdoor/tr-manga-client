//! Sidebar page list, thumbnails and batch selection.
use super::*;

#[derive(Clone)]
pub(super) struct PageRowData {
    pub(super) idx: usize,
    pub(super) name: SharedString,
    pub(super) checked: bool,
    pub(super) selected: bool,
    pub(super) has_translation: bool,
    pub(super) thumb: Option<Arc<RenderImage>>,
    pub(super) dims: Option<(u32, u32)>,
    pub(super) regions: usize,
    pub(super) units: usize,
}

pub(super) fn make_thumbnail(path: &Path, max_w: u32, max_h: u32) -> Option<(Arc<RenderImage>, (u32, u32))> {
    let bytes = std::fs::read(path).ok()?;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let decoded = reader.decode().ok()?;
    let dims = (decoded.width(), decoded.height());
    let small = decoded.thumbnail(max_w, max_h).to_rgba8();
    Some((Arc::new(RenderImage::new([image::Frame::new(small)])), dims))
}

impl TrMangaView {
    pub(super) fn sidebar_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.images.len().hash(&mut h);
        self.selected.hash(&mut h);
        self.thumb_rev.hash(&mut h);
        self.image_filter.hash(&mut h);
        for &i in &self.batch_checked {
            i.hash(&mut h);
        }
        for (i, img) in self.images.iter().enumerate() {
            img.has_translation.hash(&mut h);
            img.rel.hash(&mut h);
            self.thumbnails.get(i).map(|t| t.is_some()).hash(&mut h);
            self.image_dims.get(i).map(|d| d.is_some()).hash(&mut h);
            if let Some(j) = self.jobs.get(&img.path) {
                j.rev.hash(&mut h);
                j.regions.len().hash(&mut h);
                j.units.len().hash(&mut h);
            }
        }
        h.finish()
    }
    pub(super) fn sidebar_rows(&mut self) -> Rc<Vec<PageRowData>> {
        let fp = self.sidebar_fingerprint();
        if let Some((cached_fp, rows)) = &self.sidebar_cache {
            if *cached_fp == fp {
                return rows.clone();
            }
        }
        let rows: Vec<PageRowData> = self
            .sidebar_indices()
            .into_iter()
            .map(|i| {
                let img = &self.images[i];
                let name: SharedString = img.rel.file_name().and_then(|n| n.to_str()).unwrap_or_default().into();
                let job = self.jobs.get(&img.path);
                PageRowData {
                    idx: i,
                    name,
                    checked: self.batch_checked.contains(&i),
                    selected: self.selected == Some(i),
                    has_translation: img.has_translation,
                    thumb: self.thumbnails.get(i).cloned().flatten(),
                    dims: self.image_dims.get(i).copied().flatten(),
                    regions: job.map(|j| j.regions.len()).unwrap_or(0),
                    units: job.map(|j| j.units.len()).unwrap_or(0),
                }
            })
            .collect();
        let rc = Rc::new(rows);
        self.sidebar_cache = Some((fp, rc.clone()));
        rc
    }
    pub(super) fn sidebar_indices(&self) -> Vec<usize> {
        let filter = self.image_filter.trim().to_lowercase();
        self.images
            .iter()
            .enumerate()
            .filter(|(_, img)| filter.is_empty() || img.rel.to_string_lossy().to_lowercase().contains(&filter))
            .map(|(i, _)| i)
            .collect()
    }
    pub(super) fn spawn_thumbnail_pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.images.len();
        self.thumbnails = vec![None; n];
        self.image_dims = vec![None; n];
        self.thumb_attempted = vec![false; n];
        self.thumb_gen = self.thumb_gen.wrapping_add(1);
        let generation = self.thumb_gen;
        let visible = self.thumb_visible.clone();
        let paths: Vec<PathBuf> = self.images.iter().map(|e| e.path.clone()).collect();
        let task = cx.spawn_in(window, async move |view, cx| loop {
            let (start, end) = visible.get();
            let mut pending: Vec<usize> = Vec::new();
            let alive = view
                .update(cx, |this, _| {
                    if this.thumb_gen != generation {
                        return false;
                    }
                    let idxs = this.sidebar_indices();
                    let lo = start.saturating_sub(4).min(idxs.len());
                    let hi = (end + 4).min(idxs.len()).max(lo);
                    pending = idxs[lo..hi]
                        .iter()
                        .copied()
                        .filter(|&i| {
                            this.thumbnails.get(i).map(|t| t.is_none()).unwrap_or(false)
                                && !this.thumb_attempted.get(i).copied().unwrap_or(true)
                        })
                        .collect();
                    true
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
            if pending.is_empty() {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                continue;
            }
            let batch: Vec<usize> = pending.iter().copied().take(6).collect();
            let decodes: Vec<_> = batch
                .iter()
                .map(|&i| {
                    let p = paths[i].clone();
                    (i, cx.background_executor().spawn(async move { make_thumbnail(&p, 96, 132) }))
                })
                .collect();
            let mut made: Vec<(usize, Arc<RenderImage>, (u32, u32))> = Vec::new();
            for (i, decode) in decodes {
                if let Some((img, dims)) = decode.await {
                    made.push((i, img, dims));
                }
            }
            let _ = view.update(cx, |this, cx| {
                if this.thumb_gen != generation {
                    return;
                }
                for &i in &batch {
                    if let Some(a) = this.thumb_attempted.get_mut(i) {
                        *a = true;
                    }
                }
                let mut changed = false;
                for (i, img, dims) in made {
                    if i < this.thumbnails.len() {
                        this.thumbnails[i] = Some(img);
                        if i < this.image_dims.len() {
                            this.image_dims[i] = Some(dims);
                        }
                        changed = true;
                    }
                }
                if changed {
                    this.evict_thumbs_far_from(visible.get());
                    this.thumb_rev = this.thumb_rev.wrapping_add(1);
                    cx.notify();
                }
            });
        });
        self.spawned_tasks.push(task);
    }
    pub(super) fn evict_thumbs_far_from(&mut self, (start, end): (usize, usize)) {
        let loaded = self.thumbnails.iter().filter(|t| t.is_some()).count();
        if loaded <= 256 {
            return;
        }
        for i in 0..self.thumbnails.len() {
            if i + 64 < start || i > end + 64 {
                self.thumbnails[i] = None;
                if let Some(a) = self.thumb_attempted.get_mut(i) {
                    *a = false;
                }
            }
        }
    }
    pub(super) fn on_image_row_click(
        &mut self,
        idx: usize,
        shift: bool,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shift {
            if let Some(anchor) = self.batch_anchor {
                let (lo, hi) = (anchor.min(idx), anchor.max(idx));
                for k in lo..=hi {
                    self.batch_checked.insert(k);
                }
            } else {
                self.batch_checked.insert(idx);
                self.batch_anchor = Some(idx);
            }
        } else if toggle {
            if !self.batch_checked.remove(&idx) {
                self.batch_checked.insert(idx);
            }
            self.batch_anchor = Some(idx);
        } else {
            self.batch_anchor = Some(idx);
        }
        self.select_image(idx);
        self.ensure_size_requested(window, cx);
    }
    pub(super) fn on_batch_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let entries: Vec<ImageEntry> = self.batch_checked.iter().filter_map(|&i| self.images.get(i).cloned()).collect();
        if entries.is_empty() {
            self.status_text = "请先点击图片前的方框勾选要批量翻译的图片（Ctrl/Shift 可多选）".to_string();
            cx.notify();
            return;
        }
        let already = entries
            .iter()
            .filter(|e| {
                e.has_translation || self.jobs.get(&e.path).map(|j| j.translated_preview.is_some()).unwrap_or(false)
            })
            .count();
        if already > 0 {
            self.pending_batch = entries.iter().map(|e| e.path.clone()).collect();
            self.open_confirm(
                ConfirmKind::BatchTranslate,
                format!(
                    "已选 {} 张图片批量整页翻译，其中 {} 张已有成图，重新翻译将覆盖原成图。是否继续？",
                    entries.len(),
                    already
                ),
                window,
                cx,
            );
            return;
        }
        self.start_batch_translate(window, cx, entries);
    }
}

impl TrMangaView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent_bg = cx.theme().accent;
        let fg = cx.theme().foreground;
        let bg = cx.theme().background;
        let primary = cx.theme().primary;
        let primary_fg = cx.theme().primary_foreground;
        let accent_fg = cx.theme().accent_foreground;
        let checked_n = self.batch_checked.len();
        let busy = self.busy.is_some();
        let mut col = v_flex()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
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
                    .child(micro_label("图片目录").text_color(muted))
                    .child(
                        div()
                            .min_w(px(18.))
                            .h(px(16.))
                            .px_1()
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .text_size(text::SECONDARY)
                            .text_color(muted)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.images.len().to_string()),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("sidebar-refresh")
                            .focus(self.focus_for("sidebar-refresh", cx))
                            .small()
                            .icon(m_icon("icons/refresh.svg"))
                            .tooltip("刷新目录")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_folder(window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-folder-header")
                            .focus(self.focus_for("open-folder-header", cx))
                            .small()
                            .icon(m_icon("icons/folder-open.svg"))
                            .tooltip("打开目录")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_folder(window, cx);
                            })),
                    ),
            );
        if self.root_folder.is_none() {
            col = col.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .px_4()
                    .child(
                        div()
                            .text_size(text::BODY)
                            .text_color(muted)
                            .text_center()
                            .child("选择图片文件夹后即可开始翻译"),
                    )
                    .child(
                        Button::new("open-folder-empty")
                            .focus(self.focus_for("open-folder-empty", cx))
                            .small()
                            .outline()
                            .label("打开目录")
                            .icon(m_icon("icons/folder-open.svg"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_folder(window, cx);
                            })),
                    ),
            );
        } else {
            let root_disp = self.root_folder.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            col = col
                .child(
                    div()
                        .w_full()
                        .h(px(26.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_3()
                        .border_b_1()
                        .border_color(border_c)
                        .text_size(text::SECONDARY)
                        .text_color(muted)
                        .child(m_icon("icons/folder.svg").w(px(12.)).h(px(12.)).text_color(muted))
                        .child(
                            div().min_w_0().overflow_hidden().whitespace_nowrap().child(truncate_str(&root_disp, 40)),
                        ),
                )
                .child(div().w_full().flex_shrink_0().px_2().py_1().child(Input::new(&self.filter_input).w_full()))
                .child(
                    h_flex()
                        .w_full()
                        .h(px(38.))
                        .flex_shrink_0()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .border_b_1()
                        .border_color(border_c)
                        .child(
                            div().flex_1().child(
                                Button::new("open-folder-side")
                                    .focus(self.focus_for("open-folder-side", cx))
                                    .small()
                                    .outline()
                                    .w_full()
                                    .label("打开目录")
                                    .icon(m_icon("icons/folder-open.svg"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_folder(window, cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("batch-translate")
                                    .focus(self.focus_for("batch-translate", cx))
                                    .small()
                                    .w_full()
                                    .label(if checked_n == 0 {
                                        "批量翻译".to_string()
                                    } else {
                                        format!("批量翻译 ({checked_n})")
                                    })
                                    .icon(m_icon("icons/translate.svg"))
                                    .tooltip("勾选左侧图片后批量翻译；Ctrl/Shift 可多选")
                                    .disabled(busy || checked_n == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.on_batch_click(window, cx);
                                    })),
                            ),
                        ),
                );
            let rows = self.sidebar_rows();
            let view = cx.entity().downgrade();
            let muted_bg = cx.theme().muted;
            let hover_bg = cx.theme().list_hover;
            let active_bg = cx.theme().list_active;
            let list_area: AnyElement = if rows.is_empty() {
                div().p_4().text_size(text::BODY).text_color(muted).child("该文件夹下没有图片").into_any_element()
            } else {
                let vis = self.thumb_visible.clone();
                let rows_list = rows.clone();
                uniform_list("image-rows", rows.len(), move |range, _w, _cx| {
                    vis.set((range.start, range.end));
                    range
                        .map(|i| {
                            let data = rows_list[i].clone();
                            let idx = data.idx;
                            let name = data.name.clone();
                            let is_checked = data.checked;
                            let is_sel = data.selected;
                            let has_translation = data.has_translation;
                            let view = view.clone();
                            let view_check = view.clone();
                            let mut row = h_flex()
                                .relative()
                                .w_full()
                                .h(px(56.))
                                .items_center()
                                .gap(px(8.))
                                .px(px(8.))
                                .rounded(radius::LG)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .id(format!("img-row-{idx}"))
                                .active(move |s| s.bg(active_bg))
                                .on_click(move |event: &ClickEvent, window, cx: &mut App| {
                                    let m = event.modifiers();
                                    let (shift, ctrl) = (m.shift, m.control || m.platform);
                                    let _ = view.update(cx, |this, cx| {
                                        this.on_image_row_click(idx, shift, ctrl, window, cx);
                                        cx.notify();
                                    });
                                });
                            if is_checked {
                                row = row.bg(muted_bg);
                            } else if is_sel {
                                row = row.bg(accent_bg).border_l_2().border_color(primary);
                            }
                            let indicator = div()
                                .w(px(13.))
                                .h(px(13.))
                                .flex_shrink_0()
                                .border_1()
                                .rounded_sm()
                                .border_color(if is_checked { primary } else { border_c })
                                .bg(if is_checked { primary } else { bg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    m_icon("icons/check.svg")
                                        .w(px(11.))
                                        .h(px(11.))
                                        .text_color(primary_fg)
                                        .opacity(if is_checked { 1.0 } else { 0.0 }),
                                );
                            let check_box = div()
                                .id(format!("img-check-{idx}"))
                                .w(px(22.))
                                .h(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .tooltip(tooltip_content(if is_checked {
                                    "取消勾选"
                                } else {
                                    "勾选用于批量翻译"
                                }))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_e: &ClickEvent, _w, cx: &mut App| {
                                    cx.stop_propagation();
                                    let _ = view_check.update(cx, |this, cx| {
                                        if !this.batch_checked.remove(&idx) {
                                            this.batch_checked.insert(idx);
                                        }
                                        this.batch_anchor = Some(idx);
                                        cx.notify();
                                    });
                                })
                                .child(indicator);
                            row = row.child(check_box);
                            let mut thumb_cell = div()
                                .w(px(36.))
                                .h(px(48.))
                                .flex_shrink_0()
                                .rounded(radius::SM)
                                .overflow_hidden()
                                .border_1()
                                .border_color(if is_sel { primary.opacity(0.45) } else { border_c })
                                .bg(muted_bg);
                            thumb_cell = match data.thumb.clone() {
                                Some(t) => thumb_cell.child(img(t).w_full().h_full().object_fit(ObjectFit::Cover)),
                                None => thumb_cell.child(
                                    div()
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(m_icon("icons/image.svg").w(px(12.)).h(px(12.)).text_color(muted)),
                                ),
                            };
                            row = row.child(thumb_cell);
                            let dims = match data.dims {
                                Some((w, h)) => format!("{w} × {h}"),
                                None => "-".to_string(),
                            };
                            let state = if has_translation { "已成图" } else { "未处理" };
                            let meta = format!("{dims} · {state}");
                            let counts = (data.regions > 0 || data.units > 0)
                                .then(|| format!("{} 框 · {} 译", data.regions, data.units));
                            let mut info = v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(text::STRONG)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(name),
                                )
                                .child(
                                    div().text_size(text::SECONDARY).text_color(muted).whitespace_nowrap().child(meta),
                                );
                            if let Some(counts) = counts {
                                info = info.child(
                                    div()
                                        .text_size(text::SECONDARY)
                                        .text_color(accent_fg)
                                        .whitespace_nowrap()
                                        .child(counts),
                                );
                            }
                            row = row.child(info);
                            div().w_full().h(px(60.)).px_1().py(px(2.)).child(row)
                        })
                        .collect::<Vec<_>>()
                })
                .track_scroll(&self.image_scroll)
                .flex_1()
                .min_h_0()
                .w_full()
                .into_any_element()
            };
            col = col.child(list_area);
        }
        col
    }
}
