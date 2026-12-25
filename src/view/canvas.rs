//! Canvas rendering, zoom/pan and selection region editing.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ResizeHandle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

#[derive(Debug, Clone)]
pub(super) enum DragState {
    Draw { anchor: (f32, f32) },
    Move { region_id: String, start_rect: NormRect, anchor: (f32, f32), changed: bool },
    Resize { region_id: String, handle: ResizeHandle, start_rect: NormRect, changed: bool },
    MoveUnit { unit_id: String, start_rect: NormRect, start_bbox: BBox, anchor: (f32, f32), changed: bool },
    ResizeUnit { unit_id: String, handle: ResizeHandle, start_rect: NormRect, changed: bool },
    Pan { start_local: (f32, f32), start_pan: (f32, f32) },
    Wiper,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CanvasGeom {
    pub(super) x0: f32,
    pub(super) y0: f32,
    pub(super) cw: f32,
    pub(super) ch: f32,
    pub(super) zoom: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
    pub(super) img_w: f32,
    pub(super) img_h: f32,
    pub(super) fit: f32,
}

pub(super) fn canvas_geom(
    window_vw: f32,
    window_vh: f32,
    img_size: (u32, u32),
    fit_mode: bool,
    zoom: f32,
    pan: (f32, f32),
    panels: (f32, f32),
) -> CanvasGeom {
    let (sidebar_w, detail_w) = panels;
    let x0 = sidebar_w;
    let y0 = TOPBAR_H;
    let cw = (window_vw - x0 - detail_w).max(1.0);
    let ch = (window_vh - TOPBAR_H - STATUSBAR_H).max(1.0);
    let img_w = img_size.0.max(1) as f32;
    let img_h = img_size.1.max(1) as f32;
    let fit = (((cw - FIT_PAD).max(10.0)) / img_w).min(((ch - FIT_PAD - 96.0).max(10.0)) / img_h).clamp(0.01, MAX_ZOOM);
    let z = if fit_mode { fit } else { zoom.clamp(0.01, MAX_ZOOM) };
    let (pan_x, pan_y) = if fit_mode { (0.0, 0.0) } else { pan };
    CanvasGeom { x0, y0, cw, ch, zoom: z, pan_x, pan_y, img_w, img_h, fit }
}

impl CanvasGeom {
    pub(super) fn image_left(&self) -> f32 {
        self.cw / 2.0 + self.pan_x - self.img_w * self.zoom / 2.0
    }
    pub(super) fn image_top(&self) -> f32 {
        self.ch / 2.0 + self.pan_y - self.img_h * self.zoom / 2.0
    }
    pub(super) fn dw(&self) -> f32 {
        self.img_w * self.zoom
    }
    pub(super) fn dh(&self) -> f32 {
        self.img_h * self.zoom
    }
    pub(super) fn local(&self, pos: Point<Pixels>) -> (f32, f32) {
        (f32::from(pos.x) - self.x0, f32::from(pos.y) - self.y0)
    }
    pub(super) fn norm_from_local(&self, lx: f32, ly: f32) -> (f32, f32) {
        let il = self.image_left();
        let it = self.image_top();
        ((lx - il) / self.dw().max(0.001), (ly - it) / self.dh().max(0.001))
    }
    pub(super) fn rect_window(&self, r: NormRect) -> (f32, f32, f32, f32) {
        let il = self.x0 + self.image_left();
        let it = self.y0 + self.image_top();
        let x0 = il + r.x * self.dw();
        let y0 = it + r.y * self.dh();
        let x1 = il + (r.x + r.w) * self.dw();
        let y1 = it + (r.y + r.h) * self.dh();
        (x0, y0, x1, y1)
    }
}

pub(super) fn rect_contains(rect: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= rect.0 && x <= rect.2 && y >= rect.1 && y <= rect.3
}

pub(super) fn bbox_to_norm(bb: &BBox, img_size: (u32, u32)) -> NormRect {
    let w = img_size.0.max(1) as f32;
    let h = img_size.1.max(1) as f32;
    NormRect::new((bb.x as f32) / w, (bb.y as f32) / h, (bb.w as f32) / w, (bb.h as f32) / h).normalized()
}

pub(super) fn norm_to_bbox(rect: NormRect, img_size: (u32, u32)) -> BBox {
    let r = rect.normalized();
    let w = img_size.0.max(1) as f64;
    let h = img_size.1.max(1) as f64;
    BBox {
        x: (r.x as f64 * w).round(),
        y: (r.y as f64 * h).round(),
        w: ((r.w as f64 * w).round()).max(1.0),
        h: ((r.h as f64 * h).round()).max(1.0),
        angle: None,
    }
}

pub(super) fn bbox_nearly_equal(a: &BBox, b: &BBox) -> bool {
    (a.x - b.x).abs() <= 1.5 && (a.y - b.y).abs() <= 1.5 && (a.w - b.w).abs() <= 1.5 && (a.h - b.h).abs() <= 1.5
}

pub(super) fn handle_positions(rect: NormRect, geom: &CanvasGeom) -> [(ResizeHandle, f32, f32); 8] {
    let (x0, y0, x1, y1) = geom.rect_window(rect);
    let mx = (x0 + x1) / 2.0;
    let my = (y0 + y1) / 2.0;
    [
        (ResizeHandle::Nw, x0, y0),
        (ResizeHandle::N, mx, y0),
        (ResizeHandle::Ne, x1, y0),
        (ResizeHandle::E, x1, my),
        (ResizeHandle::Se, x1, y1),
        (ResizeHandle::S, mx, y1),
        (ResizeHandle::Sw, x0, y1),
        (ResizeHandle::W, x0, my),
    ]
}

pub(super) fn nearest_handle(rect: NormRect, geom: &CanvasGeom, x: f32, y: f32, max_dist: f32) -> Option<ResizeHandle> {
    let mut best: Option<(f32, ResizeHandle)> = None;
    for (h, hx, hy) in handle_positions(rect, geom) {
        let d = ((hx - x).powi(2) + (hy - y).powi(2)).sqrt();
        if d <= max_dist && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, h));
        }
    }
    best.map(|(_, h)| h)
}

pub(super) fn resize_rect(start: NormRect, handle: ResizeHandle, cur_x: f32, cur_y: f32) -> NormRect {
    let cx = cur_x.clamp(0.0, 1.0);
    let cy = cur_y.clamp(0.0, 1.0);
    let x1 = start.x;
    let y1 = start.y;
    let x2 = start.x + start.w;
    let y2 = start.y + start.h;
    let mut nx1 = x1;
    let mut nx2 = x2;
    let mut ny1 = y1;
    let mut ny2 = y2;
    match handle {
        ResizeHandle::Nw => {
            nx1 = cx.min(x2 - MIN_REGION);
            ny1 = cy.min(y2 - MIN_REGION);
        }
        ResizeHandle::N => {
            ny1 = cy.min(y2 - MIN_REGION);
        }
        ResizeHandle::Ne => {
            nx2 = cx.max(x1 + MIN_REGION);
            ny1 = cy.min(y2 - MIN_REGION);
        }
        ResizeHandle::E => {
            nx2 = cx.max(x1 + MIN_REGION);
        }
        ResizeHandle::Se => {
            nx2 = cx.max(x1 + MIN_REGION);
            ny2 = cy.max(y1 + MIN_REGION);
        }
        ResizeHandle::S => {
            ny2 = cy.max(y1 + MIN_REGION);
        }
        ResizeHandle::Sw => {
            nx1 = cx.min(x2 - MIN_REGION);
            ny2 = cy.max(y1 + MIN_REGION);
        }
        ResizeHandle::W => {
            nx1 = cx.min(x2 - MIN_REGION);
        }
    }
    NormRect::new(nx1, ny1, nx2 - nx1, ny2 - ny1).normalized()
}

impl TrMangaView {
    pub(super) fn on_canvas_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.cur_entry() else { return };
        window.focus(&self.focus_handle, cx);
        let Some(img_size) = self.cur_job().and_then(|j| j.image_size) else { return };
        let geom = self.geom(window, img_size);
        let (lx, ly) = geom.local(e.position);
        if lx < 0.0 || ly < 0.0 || lx > geom.cw || ly > geom.ch {
            return;
        }
        if self.wiper {
            if e.button == MouseButton::Left {
                self.wiper_x = (lx / geom.cw).clamp(0.0, 1.0);
                self.drag = Some(DragState::Wiper);
                cx.notify();
            } else if e.button == MouseButton::Middle {
                if self.fit_mode {
                    self.zoom = geom.zoom;
                    self.pan = (geom.pan_x, geom.pan_y);
                    self.fit_mode = false;
                }
                self.drag = Some(DragState::Pan { start_local: (lx, ly), start_pan: self.pan });
                cx.notify();
            }
            return;
        }
        let job_mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        let units = self.cur_job().map(|j| j.units.clone()).unwrap_or_default();
        let can_draw_regions = self.view_mode == ViewMode::Original && job_mode == OcrMode::Selection;
        let can_edit_units =
            self.view_mode != ViewMode::Original && self.show_boxes && units.iter().any(|u| !u.tgt.trim().is_empty());
        let (nx, ny) = geom.norm_from_local(lx, ly);
        let inside_img = (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny);

        let start_pan = |this: &mut Self, cx: &mut Context<Self>| {
            if this.fit_mode {
                this.zoom = geom.zoom;
                this.pan = (geom.pan_x, geom.pan_y);
                this.fit_mode = false;
            }
            this.drag = Some(DragState::Pan { start_local: (lx, ly), start_pan: this.pan });
            cx.notify();
        };

        if e.button == MouseButton::Middle {
            start_pan(self, cx);
            return;
        }
        if e.button != MouseButton::Left {
            return;
        }
        if !inside_img {
            start_pan(self, cx);
            return;
        }

        let px = f32::from(e.position.x);
        let py = f32::from(e.position.y);

        if can_draw_regions {
            if let Some(sel_id) = self.selected_region.clone() {
                let region = self.cur_job().and_then(|j| j.regions.iter().find(|r| r.id == sel_id).cloned());
                if let Some(r) = region {
                    if let Some(h) = nearest_handle(r.rect, &geom, px, py, HANDLE_HIT) {
                        self.drag = Some(DragState::Resize {
                            region_id: sel_id,
                            handle: h,
                            start_rect: r.rect,
                            changed: false,
                        });
                        self.touch_job(&entry.path);
                        cx.notify();
                        return;
                    }
                }
            }
            let regions = self.cur_job().map(|j| j.regions.clone()).unwrap_or_default();
            let mut hit: Option<Region> = None;
            for r in regions.iter().rev() {
                if rect_contains(geom.rect_window(r.rect), px, py) {
                    hit = Some(r.clone());
                    break;
                }
            }
            if let Some(r) = hit {
                let id = r.id.clone();
                self.select_region(&id);
                self.drag =
                    Some(DragState::Move { region_id: id, start_rect: r.rect, anchor: (nx, ny), changed: false });
                self.touch_job(&entry.path);
                cx.notify();
                return;
            }
            self.selected_region = None;
            self.selected_block = None;
            self.selected_unit = None;
            self.ocr_edit_pending = Some(String::new());
            self.tgt_edit_pending = Some(String::new());
            let anchor = (nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0));
            self.drag = Some(DragState::Draw { anchor });
            self.drag_current = Some(anchor);
            cx.notify();
            return;
        }

        if can_edit_units {
            let visible_units: Vec<PipelineUnit> = units
                .iter()
                .filter(|u| !u.tgt.trim().is_empty() && u.typeset_bbox.w > 0.0 && u.typeset_bbox.h > 0.0)
                .cloned()
                .collect();
            if let Some(sel_id) = self.selected_unit.clone() {
                if let Some(u) = visible_units.iter().find(|u| u.id == sel_id) {
                    let rect = bbox_to_norm(&u.typeset_bbox, img_size);
                    if let Some(h) = nearest_handle(rect, &geom, px, py, HANDLE_HIT) {
                        self.drag = Some(DragState::ResizeUnit {
                            unit_id: sel_id,
                            handle: h,
                            start_rect: rect,
                            changed: false,
                        });
                        self.touch_job(&entry.path);
                        cx.notify();
                        return;
                    }
                }
            }
            let mut hit: Option<PipelineUnit> = None;
            for u in visible_units.iter().rev() {
                let rect = bbox_to_norm(&u.typeset_bbox, img_size);
                if rect_contains(geom.rect_window(rect), px, py) {
                    hit = Some(u.clone());
                    break;
                }
            }
            if let Some(u) = hit {
                let uid = u.id.clone();
                self.selected_unit = Some(uid.clone());
                self.tgt_edit_pending = Some(u.tgt.clone());
                if let Some(entry) = self.cur_entry() {
                    let path = entry.path.clone();
                    if let Some(job) = self.jobs.get(&path) {
                        if let Some(b) = job.blocks.iter().find(|b| b.id == uid) {
                            self.selected_block = Some(b.id.clone());
                            self.ocr_edit_pending = Some(b.text.clone());
                            if let Some(r) = &b.region_id {
                                self.selected_region = Some(r.clone());
                            }
                        }
                    }
                }
                let rect = bbox_to_norm(&u.typeset_bbox, img_size);
                self.drag = Some(DragState::MoveUnit {
                    unit_id: uid,
                    start_rect: rect,
                    start_bbox: u.typeset_bbox.clone(),
                    anchor: (nx, ny),
                    changed: false,
                });
                self.touch_job(&entry.path);
                cx.notify();
                return;
            }
        }

        start_pan(self, cx);
    }
    pub(super) fn geom(&self, window: &Window, img_size: (u32, u32)) -> CanvasGeom {
        let vp = window.viewport_size();
        let sw = SIDEBAR_W * self.sidebar_motion.value().clamp(0.0, 1.0);
        let dw = DETAIL_W * self.detail_motion.value().clamp(0.0, 1.0);
        canvas_geom(f32::from(vp.width), f32::from(vp.height), img_size, self.fit_mode, self.zoom, self.pan, (sw, dw))
    }
    pub(super) fn drag_update(&mut self, window: &mut Window, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.clone() else { return };
        let Some(entry) = self.cur_entry() else { return };
        let Some(img_size) = self.cur_job().and_then(|j| j.image_size) else { return };
        let geom = self.geom(window, img_size);
        let (lx, ly) = geom.local(pos);
        match drag {
            DragState::Draw { anchor: _ } => {
                let (nx, ny) = geom.norm_from_local(lx, ly);
                let cur = (nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0));
                if self.drag_current.map(|(a, b)| (a - cur.0).abs() > 1e-4 || (b - cur.1).abs() > 1e-4).unwrap_or(true)
                {
                    self.drag_current = Some(cur);
                    cx.notify();
                }
            }
            DragState::Move { region_id, start_rect, anchor, changed } => {
                let (nx, ny) = geom.norm_from_local(lx, ly);
                let dx = nx - anchor.0;
                let dy = ny - anchor.1;
                let x = (start_rect.x + dx).clamp(0.0, (1.0 - start_rect.w).max(0.0));
                let y = (start_rect.y + dy).clamp(0.0, (1.0 - start_rect.h).max(0.0));
                let nr = NormRect::new(x, y, start_rect.w, start_rect.h);
                let mut ch = changed;
                if let Some(job) = self.jobs.get_mut(&entry.path) {
                    if let Some(r) = job.regions.iter_mut().find(|r| r.id == region_id) {
                        if r.rect != nr {
                            r.rect = nr;
                            ch = true;
                        }
                    }
                }
                if ch {
                    self.drag = Some(DragState::Move { region_id, start_rect, anchor, changed: true });
                    self.touch_job(&entry.path);
                    cx.notify();
                }
            }
            DragState::Resize { region_id, handle, start_rect, changed } => {
                let (nx, ny) = geom.norm_from_local(lx, ly);
                let nr = resize_rect(start_rect, handle, nx, ny);
                let mut ch = changed;
                if let Some(job) = self.jobs.get_mut(&entry.path) {
                    if let Some(r) = job.regions.iter_mut().find(|r| r.id == region_id) {
                        if r.rect != nr {
                            r.rect = nr;
                            ch = true;
                        }
                    }
                }
                if ch {
                    self.drag = Some(DragState::Resize { region_id, handle, start_rect, changed: true });
                    self.touch_job(&entry.path);
                    cx.notify();
                }
            }
            DragState::MoveUnit { unit_id, start_rect, start_bbox, anchor, changed } => {
                let (nx, ny) = geom.norm_from_local(lx, ly);
                let dx = nx - anchor.0;
                let dy = ny - anchor.1;
                let x = (start_rect.x + dx).clamp(0.0, (1.0 - start_rect.w).max(0.0));
                let y = (start_rect.y + dy).clamp(0.0, (1.0 - start_rect.h).max(0.0));
                let nr = NormRect::new(x, y, start_rect.w, start_rect.h);
                let nb = norm_to_bbox(nr, img_size);
                let mut ch = changed;
                if let Some(job) = self.jobs.get_mut(&entry.path) {
                    if let Some(u) = job.units.iter_mut().find(|u| u.id == unit_id) {
                        if !bbox_nearly_equal(&u.typeset_bbox, &nb) {
                            u.typeset_bbox = nb;
                            ch = true;
                        }
                    }
                }
                if ch {
                    self.drag = Some(DragState::MoveUnit { unit_id, start_rect, start_bbox, anchor, changed: true });
                    self.touch_job(&entry.path);
                    cx.notify();
                }
            }
            DragState::ResizeUnit { unit_id, handle, start_rect, changed } => {
                let (nx, ny) = geom.norm_from_local(lx, ly);
                let nr = resize_rect(start_rect, handle, nx, ny);
                let nb = norm_to_bbox(nr, img_size);
                let mut ch = changed;
                if let Some(job) = self.jobs.get_mut(&entry.path) {
                    if let Some(u) = job.units.iter_mut().find(|u| u.id == unit_id) {
                        if !bbox_nearly_equal(&u.typeset_bbox, &nb) {
                            u.typeset_bbox = nb;
                            ch = true;
                        }
                    }
                }
                if ch {
                    self.drag = Some(DragState::ResizeUnit { unit_id, handle, start_rect, changed: true });
                    self.touch_job(&entry.path);
                    cx.notify();
                }
            }
            DragState::Pan { start_local, start_pan } => {
                let dx = lx - start_local.0;
                let dy = ly - start_local.1;
                let np = (start_pan.0 + dx, start_pan.1 + dy);
                if np != self.pan {
                    self.pan = np;
                    cx.notify();
                }
            }
            DragState::Wiper => {
                let wx = (lx / geom.cw).clamp(0.0, 1.0);
                if (wx - self.wiper_x).abs() > 1e-4 {
                    self.wiper_x = wx;
                    cx.notify();
                }
            }
        }
    }
    pub(super) fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        match drag {
            DragState::Draw { anchor } => {
                if let Some((x1, y1)) = self.drag_current.take() {
                    let r = NormRect::new(anchor.0, anchor.1, x1 - anchor.0, y1 - anchor.1).normalized();
                    if !r.is_degenerate() {
                        if let Some(entry) = self.cur_entry() {
                            let path = entry.path.clone();
                            let (new_id, count) = {
                                let job = self.job_mut_for(&path);
                                let id = format!("r{}", job.next_region);
                                job.next_region += 1;
                                job.regions.push(Region { id: id.clone(), rect: r });
                                job.mask_url = None;
                                job.label = "选区已更新".into();
                                (id, job.regions.len())
                            };
                            self.select_region(&new_id);
                            self.status_text =
                                format!("已添加选区 {new_id}（共 {count} 个）；点击顶部「翻译」识别并翻译选区");
                            self.touch_job(&path);
                        }
                    }
                }
            }
            DragState::Move { region_id, start_rect, changed, .. }
            | DragState::Resize { region_id, start_rect, changed, .. } => {
                if changed {
                    if let Some(entry) = self.cur_entry() {
                        let path = entry.path.clone();
                        let img_size = self.jobs.get(&path).and_then(|j| j.image_size);
                        if let Some(job) = self.jobs.get_mut(&path) {
                            job.mask_url = None;
                            if let Some(sz) = img_size {
                                if let Some(r) = job.regions.iter().find(|r| r.id == region_id).cloned() {
                                    let old_bbox = norm_to_bbox(start_rect, sz);
                                    let new_bbox = norm_to_bbox(r.rect, sz);
                                    if let Some(b) = job.blocks.iter_mut().find(|b| b.id == region_id) {
                                        b.bbox = new_bbox.clone();
                                    }
                                    if let Some(u) = job.units.iter_mut().find(|u| u.id == region_id) {
                                        if bbox_nearly_equal(&u.typeset_bbox, &old_bbox) {
                                            u.typeset_bbox = new_bbox;
                                        }
                                    }
                                }
                            }
                            job.label = "选区已调整".into();
                        }
                        self.touch_job(&path);
                        self.wiper = false;
                        self.status_text = "选区已调整（OCR/译文保留）；抹字/合成将使用新位置".to_string();
                    }
                }
            }
            DragState::MoveUnit { changed, .. } | DragState::ResizeUnit { changed, .. } => {
                if changed {
                    if let Some(entry) = self.cur_entry() {
                        let path = entry.path.clone();
                        self.touch_job(&path);
                    }
                    self.status_text = "翻译框已调整；点击「合成当前修订」生成最终图片".to_string();
                }
            }
            DragState::Pan { .. } | DragState::Wiper => {}
        }
        self.drag_current = None;
        cx.notify();
    }
    pub(super) fn on_canvas_scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(img_size) = self.cur_job().and_then(|j| j.image_size) else { return };
        let geom = self.geom(window, img_size);
        let (lx, ly) = geom.local(e.position);
        if lx < 0.0 || ly < 0.0 || lx > geom.cw || ly > geom.ch {
            return;
        }
        let (dx, dy) = match e.delta {
            ScrollDelta::Lines(p) => (p.x * 20.0, p.y * 20.0),
            ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
        };
        if e.modifiers.control {
            if dy.abs() < f32::EPSILON {
                return;
            }
            let factor = if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
            let old_z = geom.zoom;
            let min_z = (geom.fit * 0.25).max(0.02);
            let new_z = (old_z * factor).clamp(min_z, MAX_ZOOM);
            if (new_z - old_z).abs() < 1e-6 {
                return;
            }
            let il_old = geom.image_left();
            let it_old = geom.image_top();
            let ix = (lx - il_old) / old_z;
            let iy = (ly - it_old) / old_z;
            self.fit_mode = false;
            self.zoom = new_z;
            self.pan.0 = lx - ix * new_z - geom.cw / 2.0 + geom.img_w * new_z / 2.0;
            self.pan.1 = ly - iy * new_z - geom.ch / 2.0 + geom.img_h * new_z / 2.0;
            cx.notify();
        } else {
            if dx.abs() < f32::EPSILON && dy.abs() < f32::EPSILON {
                return;
            }
            if self.fit_mode {
                self.zoom = geom.zoom;
                self.pan = (geom.pan_x, geom.pan_y);
                self.fit_mode = false;
            }
            self.pan.0 += dx;
            self.pan.1 += dy;
            cx.notify();
        }
    }
    pub(super) fn reset_fit(&mut self, cx: &mut Context<Self>) {
        self.fit_mode = true;
        self.pan = (0.0, 0.0);
        cx.notify();
    }
    pub(super) fn zoom_step(&mut self, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(img_size) = self.cur_job().and_then(|j| j.image_size) else { return };
        let geom = self.geom(window, img_size);
        let min_z = (geom.fit * 0.25).max(0.02);
        let new_z = (geom.zoom * factor).clamp(min_z, MAX_ZOOM);
        if (new_z - geom.zoom).abs() < 1e-6 {
            return;
        }
        self.fit_mode = false;
        self.zoom = new_z;
        self.pan = (geom.pan_x, geom.pan_y);
        cx.notify();
    }
    pub(super) fn render_overlays(
        &self,
        job: &JobState,
        img_size: (u32, u32),
        drag_rect: Option<NormRect>,
        theme: &Theme,
    ) -> Div {
        let mut ov = div().absolute().inset_0();
        let orig_view = self.view_mode == ViewMode::Original;
        let handle_fill = theme.background;
        let handle_edge = theme.primary;
        let sq = || {
            div()
                .absolute()
                .w(px(7.))
                .h(px(7.))
                .rounded(radius::SM)
                .bg(handle_fill)
                .border_1()
                .border_color(handle_edge)
        };
        let idle = theme.ring;
        let active = theme.primary;
        if orig_view {
            if job.mode == OcrMode::Selection {
                for r in &job.regions {
                    let is_sel = self.selected_region.as_deref() == Some(r.id.as_str());
                    let target = if is_sel { 2.0 } else { 1.0 };
                    let mut bd = div()
                        .absolute()
                        .left(relative(r.rect.x))
                        .top(relative(r.rect.y))
                        .w(relative(r.rect.w.max(0.002)))
                        .h(relative(r.rect.h.max(0.002)))
                        .rounded(radius::SM)
                        .border_2();
                    if is_sel {
                        bd = bd
                            .child(sq().left(px(-4.)).top(px(-4.)))
                            .child(sq().left(relative(0.5)).ml(px(-4.)).top(px(-4.)))
                            .child(sq().right(px(-4.)).top(px(-4.)))
                            .child(sq().left(px(-4.)).top(relative(0.5)).mt(px(-4.)))
                            .child(sq().right(px(-4.)).top(relative(0.5)).mt(px(-4.)))
                            .child(sq().left(px(-4.)).bottom(px(-4.)))
                            .child(sq().left(relative(0.5)).ml(px(-4.)).bottom(px(-4.)))
                            .child(sq().right(px(-4.)).bottom(px(-4.)));
                    }
                    let bd = if self.reduce_motion {
                        let color = if is_sel { active } else { idle };
                        bd.border_color(color).bg(color.opacity(if is_sel { 0.10 } else { 0.05 })).into_any_element()
                    } else {
                        bd.with_spring(
                            format!("region-{}", r.id),
                            SpringAnimation::new(motion::JELLY).to(target).from(0.0),
                            move |el, phase| {
                                let appear = phase.clamp(0.0, 1.0);
                                let sel = (phase - 1.0).clamp(0.0, 1.0);
                                let color = Hsla::interpolate(idle, active, sel);
                                el.border_color(color.opacity(appear)).bg(color.opacity((0.05 + 0.05 * sel) * appear))
                            },
                        )
                        .into_any_element()
                    };
                    ov = ov.child(bd);
                }
            } else {
                let (iw, ih) = (img_size.0.max(1) as f64, img_size.1.max(1) as f64);
                for b in &job.blocks {
                    if b.bbox.w <= 0.0 || b.bbox.h <= 0.0 {
                        continue;
                    }
                    let is_sel = self.selected_block.as_deref() == Some(b.id.as_str());
                    if !is_sel && !self.show_boxes {
                        continue;
                    }
                    let fx = (b.bbox.x / iw) as f32;
                    let fy = (b.bbox.y / ih) as f32;
                    let fw = (b.bbox.w / iw) as f32;
                    let fh = (b.bbox.h / ih) as f32;
                    let bd = div()
                        .absolute()
                        .left(relative(fx.max(0.0)))
                        .top(relative(fy.max(0.0)))
                        .w(relative(fw.max(0.001)))
                        .h(relative(fh.max(0.001)))
                        .rounded(radius::SM)
                        .border_1()
                        .border_color(if is_sel { active } else { idle.opacity(0.8) })
                        .bg(if is_sel { active.opacity(0.08) } else { idle.opacity(0.05) });
                    ov = ov.child(bd);
                }
            }
        } else if self.show_boxes {
            for u in &job.units {
                if u.tgt.trim().is_empty() || u.typeset_bbox.w <= 0.0 || u.typeset_bbox.h <= 0.0 {
                    continue;
                }
                let r = bbox_to_norm(&u.typeset_bbox, img_size);
                let is_sel = self.selected_unit.as_deref() == Some(u.id.as_str());
                let mut bd = div()
                    .absolute()
                    .left(relative(r.x))
                    .top(relative(r.y))
                    .w(relative(r.w.max(0.002)))
                    .h(relative(r.h.max(0.002)))
                    .rounded(radius::SM)
                    .border_2()
                    .border_color(if is_sel { active } else { idle.opacity(0.9) })
                    .bg(if is_sel { active.opacity(0.08) } else { idle.opacity(0.05) });
                if is_sel {
                    bd = bd
                        .child(sq().left(px(-4.)).top(px(-4.)))
                        .child(sq().left(relative(0.5)).ml(px(-4.)).top(px(-4.)))
                        .child(sq().right(px(-4.)).top(px(-4.)))
                        .child(sq().left(px(-4.)).top(relative(0.5)).mt(px(-4.)))
                        .child(sq().right(px(-4.)).top(relative(0.5)).mt(px(-4.)))
                        .child(sq().left(px(-4.)).bottom(px(-4.)))
                        .child(sq().left(relative(0.5)).ml(px(-4.)).bottom(px(-4.)))
                        .child(sq().right(px(-4.)).bottom(px(-4.)));
                }
                ov = ov.child(bd);
            }
        }
        if let Some(r) = drag_rect {
            ov = ov.child(
                div()
                    .absolute()
                    .left(relative(r.x))
                    .top(relative(r.y))
                    .w(relative(r.w.max(0.001)))
                    .h(relative(r.h.max(0.001)))
                    .rounded(radius::SM)
                    .border_2()
                    .border_color(theme.primary)
                    .bg(theme.primary.opacity(0.12)),
            );
        }
        ov
    }
}

impl TrMangaView {
    pub(super) fn render_canvas_topbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let busy = self.busy.is_some();
        let has_entry = self.cur_entry().is_some();
        let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        let region_count = self.region_count();
        let need_regions = mode == OcrMode::Selection;
        let can_direct = !busy && has_entry && (!need_regions || region_count > 0);

        let seg_enabled = !busy && has_entry;
        let theme = cx.theme().clone();
        let tab_colors = |is_cur: bool| {
            if is_cur {
                (theme.foreground, theme.primary)
            } else {
                (theme.muted_foreground, theme.muted_foreground)
            }
        };
        let seg_item =
            |id: &'static str, target: OcrMode, label: &'static str, icon: &'static str, cx: &mut Context<Self>| {
                let is_cur = mode == target;
                let (fg, icon_color) = tab_colors(is_cur);
                let hover_bg = theme.list_hover;
                let mut el = div()
                    .id(id)
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(radius::MD)
                    .bg(if is_cur { theme.accent } else { gpui::transparent_black() })
                    .text_size(text::BODY)
                    .text_color(fg)
                    .child(m_icon(icon).w(px(14.)).h(px(14.)).text_color(icon_color))
                    .child(div().child(label));
                if seg_enabled {
                    el = el
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg.opacity(0.7)))
                        .active(|s| s.opacity(0.8))
                        .tooltip(tooltip_content(match target {
                            OcrMode::Page => "整页模式：服务端自动检测文字（切换会清空当前图片工作区）",
                            OcrMode::Selection => "选区模式：自己画框，逐框识别（切换会清空当前图片工作区）",
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| this.request_mode(target, window, cx)));
                } else {
                    el = el.opacity(0.55);
                }
                el
            };
        let seg = h_flex()
            .items_center()
            .child(seg_item("mode-page", OcrMode::Page, "整页", "icons/grid.svg", cx))
            .child(seg_item("mode-selection", OcrMode::Selection, "选区", "icons/select.svg", cx));

        let mut bar = h_flex()
            .h(px(36.))
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .rounded(radius::LG)
            .border_1()
            .border_color(border_c)
            .bg(theme.popover)
            .shadow(theme.shadow_overlay.clone())
            .child(seg)
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(border_c))
            .child(
                Button::new("act-direct-translate")
                    .focus(self.focus_for("act-direct-translate", cx))
                    .small()
                    .primary()
                    .rounded_full()
                    .label("翻译")
                    .icon(m_icon("icons/translate.svg"))
                    .tooltip(match mode {
                        OcrMode::Page => "直接翻译整页（OCR → 翻译 → 抹字+排版 → 保存成图）",
                        OcrMode::Selection => "翻译选区（逐框 OCR → 翻译 → 抹字+排版 → 保存成图）",
                    })
                    .disabled(!can_direct)
                    .on_click(cx.listener(|this, _, window, cx| this.run_direct_translate(window, cx))),
            );
        if mode == OcrMode::Selection {
            bar = bar.child(div().w(px(1.)).h(px(14.)).mx(px(4.)).bg(border_c)).child(
                div().px(px(4.)).text_size(text::SECONDARY).text_color(muted).child(if region_count == 0 {
                    "在画布拖拽画框".to_string()
                } else {
                    format!("已画 {region_count} 个选区")
                }),
            );
        }
        if mode == OcrMode::Selection {
            bar = bar.child(div().w(px(1.)).h(px(16.)).mx_1().bg(border_c)).child(
                Button::new("clear-regions")
                    .focus(self.focus_for("clear-regions", cx))
                    .small()
                    .icon(m_icon("icons/trash.svg"))
                    .tooltip(format!("清空选区 ({region_count})"))
                    .disabled(busy || region_count == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.request_clear_regions(window, cx))),
            );
        }
        div().absolute().top(px(10.)).left_0().right_0().flex().justify_center().child(bar)
    }
    pub(super) fn render_dock(
        &self,
        entry: &ImageEntry,
        job: Option<&JobState>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_final = self.translated_view_path(entry, job).is_some();
        let has_erased = self.erased_view_path(job).is_some();
        let wiper = self.wiper;
        let vm = self.view_mode;
        let dock = h_flex()
            .items_center()
            .gap(px(4.))
            .child(
                Button::new("dock-orig")
                    .focus(self.focus_for("dock-orig", cx))
                    .small()
                    .label("原图")
                    .icon(m_icon("icons/image.svg"))
                    .selected(!wiper && vm == ViewMode::Original)
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.view_mode = ViewMode::Original;
                        this.wiper = false;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("dock-final")
                    .focus(self.focus_for("dock-final", cx))
                    .small()
                    .label("成图")
                    .icon(m_icon("icons/image-check-outline.svg"))
                    .selected(!wiper && vm == ViewMode::Translated)
                    .disabled(!has_final)
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.view_mode = ViewMode::Translated;
                        this.wiper = false;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("dock-erased")
                    .focus(self.focus_for("dock-erased", cx))
                    .small()
                    .label("抹字底图")
                    .icon(m_icon("icons/eraser.svg"))
                    .selected(!wiper && vm == ViewMode::Erased)
                    .disabled(!has_erased)
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.view_mode = ViewMode::Erased;
                        this.wiper = false;
                        cx.notify();
                    })),
            )
            .child(div().w(px(1.)).h(px(14.)).mx_1().bg(cx.theme().border))
            .child(
                Button::new("dock-wiper")
                    .focus(self.focus_for("dock-wiper", cx))
                    .small()
                    .label("雨刮对比")
                    .icon(m_icon("icons/compare.svg"))
                    .selected(wiper)
                    .disabled(!has_final)
                    .on_click(cx.listener(|this, _, _w, cx| {
                        if this.wiper {
                            this.wiper = false;
                        } else if this.has_final_for_current() {
                            this.wiper = true;
                            this.drag = None;
                        }
                        cx.notify();
                    })),
            )
            .child(div().w(px(1.)).h(px(14.)).mx_1().bg(cx.theme().border))
            .child(
                Button::new("dock-toggle-boxes")
                    .focus(self.focus_for("dock-toggle-boxes", cx))
                    .small()
                    .icon(m_icon(if self.show_boxes { "icons/eye.svg" } else { "icons/eye-off.svg" }))
                    .selected(self.show_boxes)
                    .tooltip(if self.show_boxes { "隐藏覆盖框" } else { "显示覆盖框" })
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.show_boxes = !this.show_boxes;
                        cx.notify();
                    })),
            );
        dock
    }
    pub(super) fn render_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entry = self.cur_entry();
        let canvas_bg = cx.theme().canvas;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let mut container = div().relative().flex_1().min_h_0().w_full().overflow_hidden().bg(canvas_bg);

        let mut canvas = div()
            .id("canvas-pane")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .cursor({
                if matches!(self.drag, Some(DragState::Pan { .. })) {
                    CursorStyle::ClosedHand
                } else if self.wiper {
                    CursorStyle::ResizeLeftRight
                } else if self.view_mode == ViewMode::Original
                    && self.cur_job().map(|j| j.mode) == Some(OcrMode::Selection)
                {
                    CursorStyle::Crosshair
                } else {
                    CursorStyle::Arrow
                }
            })
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| this.on_canvas_down(e, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, e: &MouseDownEvent, window, cx| this.on_canvas_down(e, window, cx)),
            )
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| this.on_canvas_scroll(e, window, cx)));

        if entry.is_none() {
            canvas = canvas.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(84.))
                            .h(px(84.))
                            .rounded(radius::XL)
                            .bg(cx.theme().muted)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child({
                                let logo = m_icon("icons/logo.svg").w(px(44.)).h(px(44.)).text_color(muted);
                                if self.reduce_motion {
                                    logo.into_any_element()
                                } else {
                                    logo.with_animation(
                                        "empty-canvas-breath",
                                        Animation::new(Duration::from_millis(2600))
                                            .repeat()
                                            .with_max_fps(10.0)
                                            .with_easing(pulsating_between(0.6, 1.0)),
                                        |el, t| el.opacity(t),
                                    )
                                    .into_any_element()
                                }
                            }),
                    )
                    .child(
                        div().text_size(text::TITLE).font_weight(FontWeight::SEMIBOLD).text_color(fg).child("空白画布"),
                    )
                    .child(
                        div()
                            .text_size(text::BODY)
                            .text_color(muted)
                            .child("打开一个图片文件夹，选中图片后即可查看、缩放与框选"),
                    )
                    .child(
                        Button::new("empty-open-folder")
                            .focus(self.focus_for("empty-open-folder", cx))
                            .small()
                            .outline()
                            .label("打开目录")
                            .icon(m_icon("icons/folder-open.svg"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_folder(window, cx);
                            })),
                    ),
            );
        }

        if let Some(e) = &entry {
            let img_size = self.jobs.get(&e.path).and_then(|j| j.image_size);
            let job = self.jobs.get(&e.path);
            let translated_path = self.translated_view_path(e, job);
            let erased_path = self.erased_view_path(job);
            let orig_path = e.path.clone();
            let view_mode = self.view_mode;
            let wiper_active = self.wiper && translated_path.is_some();

            match img_size {
                Some(sz) => {
                    let geom = self.geom(window, sz);
                    let il = geom.image_left();
                    let it = geom.image_top();
                    let dw = geom.dw();
                    let dh = geom.dh();
                    if wiper_active {
                        let tp = translated_path.clone().unwrap_or_else(|| orig_path.clone());
                        let orig_wrap =
                            div().absolute().left(px(il)).top(px(it)).w(px(dw)).h(px(dh)).overflow_hidden().child(
                                img(orig_path.clone())
                                    .id("wiper-original")
                                    .w_full()
                                    .h_full()
                                    .object_fit(ObjectFit::Contain),
                            );
                        canvas = canvas.child(orig_wrap);
                        let cut = (self.wiper_x * geom.cw).clamp(0.0, geom.cw);
                        let final_inner = div()
                            .absolute()
                            .left(px(il - cut))
                            .top(px(it))
                            .w(px(dw))
                            .h(px(dh))
                            .overflow_hidden()
                            .child(img(tp).id("wiper-final").w_full().h_full().object_fit(ObjectFit::Contain));
                        let clip = div()
                            .absolute()
                            .left(px(cut))
                            .top(px(0.))
                            .w(px((geom.cw - cut).max(0.0)))
                            .h(px(geom.ch))
                            .overflow_hidden()
                            .child(final_inner);
                        canvas = canvas.child(clip);
                        let line =
                            div().absolute().left(px(cut - 1.0)).top(px(0.)).w(px(2.)).h(px(geom.ch)).bg(rgb(0xffffff));
                        let handle = div()
                            .absolute()
                            .left(px(cut - 16.0))
                            .top(px(geom.ch / 2.0 - 16.0))
                            .w(px(32.))
                            .h(px(32.))
                            .rounded_full()
                            .bg(cx.theme().background)
                            .border_2()
                            .border_color(cx.theme().primary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(m_icon("icons/compare.svg").w(px(18.)).h(px(18.)).text_color(cx.theme().primary));
                        canvas = canvas.child(line).child(handle);
                    } else {
                        let (shown_path, fb_label) = match view_mode {
                            ViewMode::Original => (orig_path.clone(), "原图"),
                            ViewMode::Translated => {
                                (translated_path.clone().unwrap_or_else(|| orig_path.clone()), "成图")
                            }
                            ViewMode::Erased => (erased_path.clone().unwrap_or_else(|| orig_path.clone()), "抹字底图"),
                        };
                        let drag_rect = match &self.drag {
                            Some(DragState::Draw { anchor }) => self
                                .drag_current
                                .map(|(x1, y1)| {
                                    NormRect::new(anchor.0, anchor.1, x1 - anchor.0, y1 - anchor.1).normalized()
                                })
                                .filter(|r| !r.is_degenerate()),
                            _ => None,
                        };
                        let overlays_allowed = view_mode == ViewMode::Original || self.show_boxes;
                        let viewer_id = format!("viewer-{}", shown_path.display());
                        let img_el = img(shown_path)
                            .id("viewer-image")
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Contain)
                            .with_fallback(move || {
                                h_flex()
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .text_size(text::MODAL)
                                            .text_color(fg)
                                            .child(format!("图片加载失败（{fb_label}）")),
                                    )
                                    .into_any_element()
                            });
                        let mut wrap = div()
                            .absolute()
                            .left(px(il))
                            .top(px(it))
                            .w(px(dw))
                            .h(px(dh))
                            .overflow_hidden()
                            .child(img_el)
                            .child(div().absolute().inset_0().border_1().border_color(cx.theme().border));
                        if overlays_allowed {
                            if let Some(j) = job {
                                wrap = wrap.child(self.render_overlays(j, sz, drag_rect, cx.theme()));
                            }
                        } else if let Some(r) = drag_rect {
                            wrap = wrap.child(
                                div()
                                    .absolute()
                                    .left(relative(r.x))
                                    .top(relative(r.y))
                                    .w(relative(r.w.max(0.001)))
                                    .h(relative(r.h.max(0.001)))
                                    .border_2()
                                    .border_color(cx.theme().primary)
                                    .bg(cx.theme().primary.opacity(0.12)),
                            );
                        }
                        canvas = canvas.child(if self.reduce_motion {
                            wrap.into_any_element()
                        } else {
                            wrap.with_spring(
                                viewer_id,
                                SpringAnimation::new(motion::SOFT).to(true).from(false),
                                move |el, phase| {
                                    let p = phase.0;
                                    el.opacity((0.35 + 0.65 * p).clamp(0.0, 1.0)).top(px(it + 10.0 * (1.0 - p)))
                                },
                            )
                            .into_any_element()
                        });
                    }
                }
                None => {
                    canvas = canvas.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().text_size(text::BODY).text_color(muted).child("正在读取图片尺寸…")),
                    );
                }
            }
        }

        container = container.child(canvas);
        container = container.child(self.render_canvas_topbar(window, cx));

        let zoom_pct =
            self.cur_job().and_then(|j| j.image_size).map(|sz| self.geom(window, sz).zoom * 100.0).unwrap_or(100.0);

        if let Some(e) = &entry {
            let job = self.jobs.get(&e.path);
            let dock = self.render_dock(e, job, cx);
            container = container.child(
                div().absolute().left_0().right_0().bottom(px(14.)).flex().justify_center().child(
                    h_flex()
                        .p(px(4.))
                        .rounded(radius::LG)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().popover)
                        .text_color(cx.theme().popover_foreground)
                        .shadow(cx.theme().shadow_overlay.clone())
                        .child(dock),
                ),
            );
        }

        let zoom_cluster = h_flex()
            .items_center()
            .h(px(30.))
            .px(px(4.))
            .gap(px(4.))
            .rounded(radius::LG)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow(cx.theme().shadow_overlay.clone())
            .child(
                Button::new("float-zoom-out")
                    .small()
                    .icon(m_icon("icons/zoom-out.svg"))
                    .tooltip("缩小")
                    .on_click(cx.listener(|this, _, window, cx| this.zoom_step(1.0 / 1.2, window, cx))),
            )
            .child(
                div()
                    .w(px(42.))
                    .text_size(text::SECONDARY)
                    .text_color(muted)
                    .text_center()
                    .child(format!("{:.0}%", zoom_pct)),
            )
            .child(
                Button::new("float-zoom-in")
                    .small()
                    .icon(m_icon("icons/zoom-in.svg"))
                    .tooltip("放大")
                    .on_click(cx.listener(|this, _, window, cx| this.zoom_step(1.2, window, cx))),
            )
            .child(div().w(px(1.)).h(px(12.)).mx(px(4.)).bg(cx.theme().border))
            .child(
                Button::new("float-fit")
                    .small()
                    .icon(m_icon("icons/fit.svg"))
                    .tooltip("恢复适应窗口")
                    .on_click(cx.listener(|this, _, _w, cx| this.reset_fit(cx))),
            );
        if entry.is_some() {
            container = container.child(div().absolute().right(px(14.)).bottom(px(14.)).child(zoom_cluster));
        }

        container
    }
}
