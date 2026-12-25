//! Task queue runner and result merging.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskStatus {
    Queued,
    Running,
    Cancelling,
    Done,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub(super) fn label(self) -> &'static str {
        match self {
            TaskStatus::Queued => "排队中",
            TaskStatus::Running => "运行中",
            TaskStatus::Cancelling => "停止中",
            TaskStatus::Done => "已完成",
            TaskStatus::Failed => "失败",
            TaskStatus::Cancelled => "已取消",
        }
    }
    pub(super) fn is_active(self) -> bool {
        matches!(self, TaskStatus::Queued | TaskStatus::Running | TaskStatus::Cancelling)
    }
}

#[derive(Clone)]
pub(super) enum TaskKind {
    Translate { path: PathBuf, mode: OcrMode, force_all: bool },
    Compose { path: PathBuf, mode: OcrMode },
    DirectTranslate { path: PathBuf, mode: OcrMode },
    Batch { entries: Vec<ImageEntry> },
    RetryOcr { path: PathBuf, id: String },
    Retranslate { path: PathBuf, id: String },
    PreviewErased { path: PathBuf },
}

#[derive(Clone)]
pub(super) struct TaskEntry {
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) stage: String,
    pub(super) done: usize,
    pub(super) total: usize,
    pub(super) status: TaskStatus,
    pub(super) error: Option<String>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) started: Option<Instant>,
    pub(super) finished: Option<Instant>,
}

pub(super) struct TaskJob {
    pub(super) id: u64,
    pub(super) kind: TaskKind,
}

#[derive(Clone)]
pub(super) struct BatchItemRun {
    pub(super) path: PathBuf,
    pub(super) translated_path: PathBuf,
    pub(super) mode: OcrMode,
    pub(super) regions: Vec<Region>,
    pub(super) existing_fid: Option<String>,
    pub(super) blocks: Vec<PipelineBlock>,
    pub(super) units: Vec<PipelineUnit>,
    pub(super) mask: Option<String>,
    pub(super) snap: TaskSnap,
}

pub(super) struct BatchItemDone {
    pub(super) path: PathBuf,
    pub(super) snap: TaskSnap,
    pub(super) result: Result<ComposeOutcome, String>,
}

#[derive(Clone)]
pub(super) struct TaskSnap {
    pub(super) path: PathBuf,
    pub(super) mode: OcrMode,
    pub(super) rev: u64,
    pub(super) region_rects: Vec<(String, NormRect)>,
    pub(super) block_bboxes: Vec<(String, BBox)>,
    pub(super) block_texts: Vec<(String, String)>,
    pub(super) unit_tgts: Vec<(String, String)>,
}

impl TaskSnap {
    pub(super) fn of(job: &JobState, path: &Path, mode: OcrMode) -> Self {
        Self {
            path: path.to_path_buf(),
            mode,
            rev: job.rev,
            region_rects: job.regions.iter().map(|r| (r.id.clone(), r.rect)).collect(),
            block_bboxes: job.blocks.iter().map(|b| (b.id.clone(), b.bbox.clone())).collect(),
            block_texts: job.blocks.iter().map(|b| (b.id.clone(), b.text.clone())).collect(),
            unit_tgts: job.units.iter().map(|u| (u.id.clone(), u.tgt.clone())).collect(),
        }
    }
}

pub(super) enum TaskRun {
    Translate {
        path: PathBuf,
        act: String,
        force_all: bool,
        mode: OcrMode,
        regions: Vec<Region>,
        existing_fid: Option<String>,
        blocks: Vec<PipelineBlock>,
        units: Vec<PipelineUnit>,
        mask: Option<String>,
        settings: PipelineSettings,
        snap: TaskSnap,
    },
    Compose {
        path: PathBuf,
        translated_path: PathBuf,
        mode: OcrMode,
        regions: Vec<Region>,
        existing_fid: Option<String>,
        blocks: Vec<PipelineBlock>,
        units: Vec<PipelineUnit>,
        mask: Option<String>,
        settings: PipelineSettings,
        force_save: bool,
        snap: TaskSnap,
    },
    Batch {
        items: Vec<BatchItemRun>,
        settings: PipelineSettings,
    },
    DirectTranslate {
        path: PathBuf,
        translated_path: PathBuf,
        mode: OcrMode,
        regions: Vec<Region>,
        existing_fid: Option<String>,
        blocks: Vec<PipelineBlock>,
        units: Vec<PipelineUnit>,
        mask: Option<String>,
        settings: PipelineSettings,
        force_save: bool,
        snap: TaskSnap,
    },
    RetryOcr {
        snap: TaskSnap,
        id: String,
        rect: NormRect,
        settings: PipelineSettings,
    },
    Retranslate {
        snap: TaskSnap,
        id: String,
        src: String,
        settings: PipelineSettings,
    },
    PreviewErased {
        snap: TaskSnap,
        file_id: Option<String>,
        blocks: Vec<PipelineBlock>,
        mask: Option<String>,
        settings: PipelineSettings,
    },
}

pub(super) enum TaskDone {
    Translate { path: PathBuf, act: String, result: Result<TranslateOnlyOutcome, String>, snap: TaskSnap },
    Compose { path: PathBuf, result: Result<ComposeOutcome, String>, snap: TaskSnap },
    Batch { items: Vec<BatchItemDone>, cancelled: bool, total: usize },
    RetryOcr { snap: TaskSnap, id: String, result: Result<ReOcrOutcome, String> },
    Retranslate { snap: TaskSnap, id: String, result: Result<(String, String), String> },
    PreviewErased { snap: TaskSnap, result: Result<PathBuf, String> },
}

pub(super) fn batch_stopped(ok: usize, total: usize, cancelled: bool, cancel_flag: bool) -> bool {
    ok < total && (cancelled || cancel_flag)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ApplyMode {
    Full,
    Merge,
    Discard,
}

pub(super) fn rects_nearly_equal(a: NormRect, b: NormRect) -> bool {
    (a.x - b.x).abs() <= 1e-4 && (a.y - b.y).abs() <= 1e-4 && (a.w - b.w).abs() <= 1e-4 && (a.h - b.h).abs() <= 1e-4
}

pub(super) fn classify_apply(job: &JobState, snap: &TaskSnap) -> ApplyMode {
    if job.mode != snap.mode {
        return ApplyMode::Discard;
    }
    if job.rev == snap.rev {
        return ApplyMode::Full;
    }
    let same_regions = job.regions.len() == snap.region_rects.len()
        && job
            .regions
            .iter()
            .zip(&snap.region_rects)
            .all(|(r, (id, rect))| &r.id == id && rects_nearly_equal(r.rect, *rect));
    let same_blocks = job.blocks.len() == snap.block_bboxes.len()
        && job.blocks.iter().zip(&snap.block_bboxes).all(|(b, (id, bb))| &b.id == id && bbox_nearly_equal(&b.bbox, bb));
    if same_regions && same_blocks {
        ApplyMode::Merge
    } else {
        ApplyMode::Discard
    }
}

pub(super) fn merge_translate_result(
    job: &mut JobState,
    snap: &TaskSnap,
    blocks: &[PipelineBlock],
    units: &[PipelineUnit],
    mask_url: &Option<String>,
    file_id: &str,
) -> bool {
    let mut changed = false;
    let snap_text = |id: &str| snap.block_texts.iter().find(|(i, _)| i == id).map(|(_, t)| t.as_str());
    let snap_tgt = |id: &str| snap.unit_tgts.iter().find(|(i, _)| i == id).map(|(_, t)| t.as_str());

    for nb in blocks {
        if let Some(cb) = job.blocks.iter_mut().find(|b| b.id == nb.id) {
            if snap_text(&nb.id) == Some(cb.text.as_str())
                && (cb.text != nb.text
                    || cb.status != nb.status
                    || cb.model != nb.model
                    || !bbox_nearly_equal(&cb.bbox, &nb.bbox))
            {
                cb.text = nb.text.clone();
                cb.status = nb.status.clone();
                cb.model = nb.model.clone();
                cb.bbox = nb.bbox.clone();
                changed = true;
            }
        } else {
            job.blocks.push(nb.clone());
            changed = true;
        }
    }
    for nu in units {
        if let Some(cu) = job.units.iter_mut().find(|u| u.id == nu.id) {
            let user_edited =
                cu.status == "edited" || cu.status == "待校对" || snap_tgt(&nu.id) != Some(cu.tgt.as_str());
            if !user_edited && (cu.tgt != nu.tgt || cu.status != nu.status) {
                cu.tgt = nu.tgt.clone();
                cu.status = nu.status.clone();
                changed = true;
            }
        } else {
            let src_ok = job.blocks.iter().find(|b| b.id == nu.id).map(|b| b.text == nu.src).unwrap_or(false);
            if src_ok {
                let mut u = nu.clone();
                if let Some(b) = job.blocks.iter().find(|b| b.id == nu.id) {
                    u.typeset_bbox = b.bbox.clone();
                }
                job.units.push(u);
                changed = true;
            }
        }
    }
    if job.mask_url.is_none() {
        job.mask_url = mask_url.clone();
        changed = true;
    }
    if job.file_id.is_none() {
        job.file_id = Some(file_id.to_string());
        changed = true;
    }
    changed
}

impl TrMangaView {
    pub(super) fn blocks_match_regions(mode: OcrMode, regions: &[Region], blocks: &[PipelineBlock]) -> bool {
        match mode {
            OcrMode::Page => !blocks.is_empty(),
            OcrMode::Selection => {
                if regions.is_empty() || blocks.len() != regions.len() {
                    return false;
                }
                regions.iter().all(|r| blocks.iter().any(|b| b.id == r.id))
                    && blocks.iter().all(|b| regions.iter().any(|r| r.id == b.id))
            }
        }
    }
    pub(super) fn enqueue_task(
        &mut self,
        kind: TaskKind,
        title: &str,
        detail: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.task_entries.iter().all(|t| !t.status.is_active()) {
            self.task_entries.clear();
        }
        self.next_task_id += 1;
        let id = self.next_task_id;
        self.task_entries.push(TaskEntry {
            id,
            title: title.to_string(),
            detail,
            stage: String::new(),
            done: 0,
            total: 0,
            status: TaskStatus::Queued,
            error: None,
            cancel: Arc::new(AtomicBool::new(false)),
            started: None,
            finished: None,
        });
        self.task_queue.push_back(TaskJob { id, kind });
        cx.notify();
        self.pump_tasks(window, cx);
    }
    pub(super) fn build_task_run(&self, kind: &TaskKind, cx: &App) -> Result<TaskRun, String> {
        let settings = self.pipeline_settings(cx);
        match kind {
            TaskKind::Translate { path, mode, force_all, .. } => {
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                let snap = TaskSnap::of(job, path, *mode);
                let regions = job.regions.clone();
                if *mode == OcrMode::Selection && regions.is_empty() {
                    return Err("选区模式：请先在画布拖拽画框".into());
                }
                let blocks = if Self::blocks_match_regions(*mode, &regions, &job.blocks) {
                    job.blocks.clone()
                } else {
                    Vec::new()
                };
                Ok(TaskRun::Translate {
                    path: path.clone(),
                    act: if *force_all { "全部重翻".into() } else { "翻译".into() },
                    force_all: *force_all,
                    mode: *mode,
                    regions,
                    existing_fid: job.file_id.clone(),
                    blocks,
                    units: job.units.clone(),
                    mask: job.mask_url.clone(),
                    settings,
                    snap,
                })
            }
            TaskKind::Compose { path, mode, .. } => {
                let entry =
                    self.images.iter().find(|e| &e.path == path).ok_or_else(|| "图片不在当前目录".to_string())?;
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                let snap = TaskSnap::of(job, path, *mode);
                let regions = job.regions.clone();
                if *mode == OcrMode::Selection && regions.is_empty() {
                    return Err("选区模式：请先在画布拖拽画框".into());
                }
                let blocks_ok = Self::blocks_match_regions(*mode, &regions, &job.blocks);
                let has_translated = job.units.iter().any(|u| !u.tgt.trim().is_empty());
                if !blocks_ok || !has_translated {
                    return Err("请先点击顶部「翻译」生成译文（且选区与 OCR 匹配），再点击「合成当前修订」".into());
                }
                Ok(TaskRun::Compose {
                    path: path.clone(),
                    translated_path: entry.translated_path.clone(),
                    mode: *mode,
                    regions,
                    existing_fid: job.file_id.clone(),
                    blocks: job.blocks.clone(),
                    units: job.units.clone(),
                    mask: job.mask_url.clone(),
                    settings,
                    force_save: self.settings.force_save_layout,
                    snap,
                })
            }
            TaskKind::DirectTranslate { path, mode } => {
                let entry =
                    self.images.iter().find(|e| &e.path == path).ok_or_else(|| "图片不在当前目录".to_string())?;
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                let snap = TaskSnap::of(job, path, *mode);
                let regions = job.regions.clone();
                if *mode == OcrMode::Selection && regions.is_empty() {
                    return Err("选区模式：请先在画布拖拽画框".into());
                }
                let blocks = if Self::blocks_match_regions(*mode, &regions, &job.blocks) {
                    job.blocks.clone()
                } else {
                    Vec::new()
                };
                Ok(TaskRun::DirectTranslate {
                    path: path.clone(),
                    translated_path: entry.translated_path.clone(),
                    mode: *mode,
                    regions,
                    existing_fid: job.file_id.clone(),
                    blocks,
                    units: job.units.clone(),
                    mask: job.mask_url.clone(),
                    settings,
                    force_save: self.settings.force_save_layout,
                    snap,
                })
            }
            TaskKind::Batch { entries } => {
                if entries.is_empty() {
                    return Err("没有勾选图片".into());
                }
                let default_job = JobState::default();
                let items: Vec<BatchItemRun> = entries
                    .iter()
                    .map(|e| {
                        let job = self.jobs.get(&e.path).unwrap_or(&default_job);
                        let mode = job.mode;
                        let regions = job.regions.clone();
                        let blocks = if Self::blocks_match_regions(mode, &regions, &job.blocks) {
                            job.blocks.clone()
                        } else {
                            Vec::new()
                        };
                        BatchItemRun {
                            path: e.path.clone(),
                            translated_path: e.translated_path.clone(),
                            mode,
                            regions,
                            existing_fid: job.file_id.clone(),
                            blocks,
                            units: job.units.clone(),
                            mask: job.mask_url.clone(),
                            snap: TaskSnap::of(job, &e.path, mode),
                        }
                    })
                    .collect();
                Ok(TaskRun::Batch { items, settings })
            }
            TaskKind::RetryOcr { path, id } => {
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                let rect = if let Some(r) = job.regions.iter().find(|r| &r.id == id) {
                    r.rect
                } else if let Some(b) = job.blocks.iter().find(|b| &b.id == id) {
                    match job.image_size {
                        Some((w, h)) if w > 0 && h > 0 => NormRect::new(
                            (b.bbox.x / w as f64) as f32,
                            (b.bbox.y / h as f64) as f32,
                            (b.bbox.w / w as f64) as f32,
                            (b.bbox.h / h as f64) as f32,
                        ),
                        _ => return Err("缺少图片尺寸，无法重识别".into()),
                    }
                } else {
                    return Err("该条目没有可重识别的边框".into());
                };
                Ok(TaskRun::RetryOcr { snap: TaskSnap::of(job, path, job.mode), id: id.clone(), rect, settings })
            }
            TaskKind::Retranslate { path, id } => {
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                let src = job.unit_for(id).map(|u| u.src.clone()).unwrap_or_default();
                if src.trim().is_empty() {
                    return Err("该条目原文为空，无法重翻".into());
                }
                Ok(TaskRun::Retranslate { snap: TaskSnap::of(job, path, job.mode), id: id.clone(), src, settings })
            }
            TaskKind::PreviewErased { path } => {
                let job = self.jobs.get(path).ok_or_else(|| "图片状态不存在".to_string())?;
                if job.blocks.is_empty() {
                    return Err("请先 OCR / 翻译，再预览抹字".into());
                }
                Ok(TaskRun::PreviewErased {
                    snap: TaskSnap::of(job, path, job.mode),
                    file_id: job.file_id.clone(),
                    blocks: job.blocks.clone(),
                    mask: job.mask_url.clone(),
                    settings,
                })
            }
        }
    }
    pub(super) fn pump_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running_task.is_some() {
            return;
        }
        loop {
            let Some(job) = self.task_queue.pop_front() else { return };
            let Some(pos) = self.task_entries.iter().position(|t| t.id == job.id) else { continue };
            if matches!(self.task_entries[pos].status, TaskStatus::Cancelled | TaskStatus::Cancelling) {
                continue;
            }
            match self.build_task_run(&job.kind, cx) {
                Ok(run) => {
                    let cancel = Arc::new(AtomicBool::new(false));
                    {
                        let t = &mut self.task_entries[pos];
                        t.status = TaskStatus::Running;
                        t.stage = "准备中".into();
                        t.done = 0;
                        t.total = 0;
                        t.started = Some(Instant::now());
                        t.cancel = cancel.clone();
                    }
                    self.running_task = Some(job.id);
                    let title = self.task_entries[pos].title.clone();
                    let detail = self.task_entries[pos].detail.clone();
                    self.status_text = format!("任务开始：{title} · {detail}");
                    self.spawn_task_run(window, cx, job.id, cancel, run);
                    cx.notify();
                    return;
                }
                Err(e) => {
                    let title = self.task_entries[pos].title.clone();
                    let t = &mut self.task_entries[pos];
                    t.status = TaskStatus::Failed;
                    t.stage = "未执行".into();
                    t.error = Some(e.clone());
                    t.finished = Some(Instant::now());
                    cx.notify();
                    self.status_text = format!("{title} 未执行：{e}");
                }
            }
        }
    }
    pub(super) fn spawn_task_run(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        task_id: u64,
        cancel: Arc<AtomicBool>,
        run: TaskRun,
    ) {
        let api = self.api.clone();
        let (tx, rx) = mpsc::channel::<TaskMsg>();
        let cancel_bg = cancel;
        let task = cx.spawn_in(window, async move |view, cx| {
            let bg = cx.background_executor().spawn(async move {
                let done_tx = tx.clone();
                let done = {
                    let ctx = TaskCtx { task_id, cancel: cancel_bg, tx, prefix: String::new() };
                    match run {
                        TaskRun::Translate {
                            path,
                            act,
                            force_all,
                            mode,
                            regions,
                            existing_fid,
                            blocks,
                            units,
                            mask,
                            settings,
                            snap,
                        } => {
                            let result = blocking_translate_only(
                                &api,
                                &path,
                                existing_fid,
                                mode,
                                &regions,
                                &blocks,
                                &units,
                                mask,
                                force_all,
                                &settings,
                                &ctx,
                            );
                            TaskDone::Translate { path, act, result, snap }
                        }
                        TaskRun::Compose {
                            path,
                            translated_path,
                            mode,
                            regions,
                            existing_fid,
                            blocks,
                            units,
                            mask,
                            settings,
                            force_save,
                            snap,
                        } => {
                            let result = blocking_compose_stage(
                                &api,
                                &path,
                                Some(translated_path.as_path()),
                                existing_fid,
                                mode,
                                &regions,
                                &blocks,
                                &units,
                                mask,
                                &settings,
                                force_save,
                                &ctx,
                            );
                            TaskDone::Compose { path, result, snap }
                        }
                        TaskRun::DirectTranslate {
                            path,
                            translated_path,
                            mode,
                            regions,
                            existing_fid,
                            blocks,
                            units,
                            mask,
                            settings,
                            force_save,
                            snap,
                        } => {
                            let result = blocking_direct_pipeline(
                                &api,
                                &path,
                                &translated_path,
                                existing_fid,
                                mode,
                                &regions,
                                &blocks,
                                &units,
                                mask,
                                false,
                                &settings,
                                force_save,
                                &ctx,
                            );
                            TaskDone::Compose { path, result, snap }
                        }
                        TaskRun::Batch { items, settings } => {
                            let total = items.len();
                            let n = total.max(1);
                            let mut done_items: Vec<BatchItemDone> = Vec::new();
                            let mut cancelled = false;
                            for (i, item) in items.into_iter().enumerate() {
                                if ctx.check().is_err() {
                                    cancelled = true;
                                    break;
                                }
                                ctx.progress(&format!("批量翻译 {}/{}", i + 1, n), i, n);
                                let sub = ctx.sub(format!("第 {}/{} 张 · ", i + 1, n));
                                let result = blocking_direct_pipeline(
                                    &api,
                                    &item.path,
                                    &item.translated_path,
                                    item.existing_fid,
                                    item.mode,
                                    &item.regions,
                                    &item.blocks,
                                    &item.units,
                                    item.mask,
                                    true,
                                    &settings,
                                    true,
                                    &sub,
                                );
                                let stop = matches!(&result, Err(e) if e == TASK_CANCELLED);
                                done_items.push(BatchItemDone { path: item.path, snap: item.snap, result });
                                ctx.progress("批量翻译", i + 1, n);
                                if stop {
                                    cancelled = true;
                                    break;
                                }
                            }
                            TaskDone::Batch { items: done_items, cancelled, total }
                        }
                        TaskRun::RetryOcr { snap, id, rect, settings } => {
                            let result = (|| -> Result<ReOcrOutcome, String> {
                                let page = PageImage::open(&snap.path).map_err(|e| e.to_string())?;
                                let (crop_bytes, bbox) = page.crop_png(rect).map_err(|e| e.to_string())?;
                                let crop_name = format!(
                                    "{}-{}.png",
                                    snap.path.file_stem().and_then(|s| s.to_str()).unwrap_or("crop"),
                                    id
                                );
                                let ocr = api
                                    .sync_ocr(&crop_name, &crop_bytes, "crop", &settings.profile, &settings.ocr_model)
                                    .map_err(|e| e.to_string())?;
                                let (text, status) = match ocr.blocks.first() {
                                    Some(b) => (
                                        b.text.clone(),
                                        if b.status.is_empty() { "ok".to_string() } else { b.status.clone() },
                                    ),
                                    None => (String::new(), "empty".to_string()),
                                };
                                let model = ocr.blocks.first().and_then(|b| b.model.clone()).or(ocr.model.clone());
                                Ok(ReOcrOutcome { text, status, model, bbox })
                            })();
                            TaskDone::RetryOcr { snap, id, result }
                        }
                        TaskRun::Retranslate { snap, id, src, settings } => {
                            let result = api
                                .sync_translate(
                                    &[(id.clone(), src)],
                                    &settings.profile,
                                    &settings.tx_model,
                                    &settings.context,
                                    &settings.glossary,
                                    settings.temperature,
                                )
                                .map_err(|e| e.to_string())
                                .map(|tr| {
                                    let tgt = tr.units.first().map(|u| u.tgt.clone()).unwrap_or_default();
                                    let st = tr.units.first().map(|u| u.status.clone()).unwrap_or_default();
                                    (tgt, st)
                                });
                            TaskDone::Retranslate { snap, id, result }
                        }
                        TaskRun::PreviewErased { snap, file_id, blocks, mask, settings } => {
                            let result = (|| -> Result<PathBuf, String> {
                                let mut fid = ensure_file_id(&api, &snap.path, file_id)?;
                                let mut mask = resolve_mask_url(&api, &snap.path, mask, &blocks)?;
                                let rr = render_with_recovery(
                                    &api,
                                    &snap.path,
                                    &mut fid,
                                    &mut mask,
                                    "inpaint_only",
                                    &[],
                                    &blocks,
                                    false,
                                    &settings.output_format,
                                    settings.quality,
                                    "抹字预览失败",
                                )?;
                                let url = rr
                                    .erased_url
                                    .clone()
                                    .or(rr.url.clone())
                                    .ok_or_else(|| "服务端未返回抹字图".to_string())?;
                                let bytes = api.download_path(&url).map_err(|e| format!("下载抹字图失败: {e}"))?;
                                write_preview(&snap.path, "erased", 0, &bytes).map_err(|e| format!("保存预览失败: {e}"))
                            })();
                            TaskDone::PreviewErased { snap, result }
                        }
                    }
                };
                let _ = done_tx.send(TaskMsg::Done(Box::new(done)));
            });
            bg.detach();
            let mut final_done: Option<TaskDone> = None;
            let mut bg_dead = false;
            loop {
                cx.background_executor().timer(Duration::from_millis(80)).await;
                loop {
                    match rx.try_recv() {
                        Ok(TaskMsg::Progress(msg)) => {
                            if msg.task_id == task_id {
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(t) = this.task_entries.iter_mut().find(|t| t.id == task_id) {
                                        if t.status == TaskStatus::Running {
                                            t.stage = msg.stage;
                                            t.done = msg.done;
                                            t.total = msg.total;
                                            cx.notify();
                                        }
                                    }
                                });
                            }
                        }
                        Ok(TaskMsg::Done(done)) => {
                            final_done = Some(*done);
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            bg_dead = true;
                            break;
                        }
                    }
                }
                if final_done.is_some() || bg_dead {
                    break;
                }
            }
            let _ = view.update_in(cx, |this, window, cx| {
                match final_done {
                    Some(done) => this.finish_task(task_id, done, cx),
                    None => {
                        this.set_task_done_status(
                            task_id,
                            TaskStatus::Failed,
                            "异常终止",
                            Some("后台任务异常退出（可能 panic），请重试".into()),
                        );
                        this.status_text = "任务异常终止".into();
                    }
                }
                this.running_task = None;
                this.pump_tasks(window, cx);
                cx.notify();
            });
        });
        self.spawned_tasks.push(task);
    }
    pub(super) fn set_task_done_status(
        &mut self,
        task_id: u64,
        status: TaskStatus,
        stage: &str,
        error: Option<String>,
    ) {
        if let Some(t) = self.task_entries.iter_mut().find(|t| t.id == task_id) {
            t.status = status;
            t.stage = stage.to_string();
            t.error = error;
            t.finished = Some(Instant::now());
            if status == TaskStatus::Done {
                t.done = t.total.max(t.done);
            }
        }
    }
    fn apply_compose_outcome(
        &mut self,
        path: &Path,
        snap: &TaskSnap,
        out: ComposeOutcome,
        ensure_job: bool,
    ) -> Option<ApplyMode> {
        if ensure_job && !self.jobs.contains_key(path) {
            self.jobs.insert(path.to_path_buf(), JobState::new());
        }
        let ComposeOutcome { file_id, blocks, units, mask_url, preview, erased_preview, saved, failed } = out;
        let blocks2 = blocks.clone();
        let units2 = units.clone();
        let failed_n = failed.len();
        let is_current = self.cur_entry().map(|e| e.path == path).unwrap_or(false);
        match self.jobs.get(path).map(|job| classify_apply(job, snap)) {
            None => None,
            Some(ApplyMode::Full) => {
                {
                    let job = self.job_mut_for(path);
                    job.file_id = Some(file_id);
                    job.blocks = blocks2.clone();
                    job.units = units2.clone();
                    job.mask_url = mask_url;
                    replace_preview(&mut job.translated_preview, preview);
                    replace_preview(&mut job.erased_preview, erased_preview);
                    job.downloads += 1;
                    job.label = if failed_n == 0 {
                        "已成图".into()
                    } else if saved.is_some() {
                        format!("已成图（排版失败{failed_n}条）")
                    } else {
                        format!("排版失败{failed_n}条")
                    };
                }
                if let Some(saved) = &saved {
                    if let Some(img) = self.images.iter_mut().find(|i| i.path == path) {
                        img.translated_path = saved.clone();
                        img.has_translation = true;
                    }
                }
                if is_current {
                    self.view_mode = ViewMode::Translated;
                    self.wiper = false;
                    self.drag = None;
                    self.drag_current = None;
                    self.selected_block = blocks2.first().map(|b| b.id.clone());
                    self.ocr_edit_pending = Some(blocks2.first().map(|b| b.text.clone()).unwrap_or_default());
                    self.selected_unit = units2.first().map(|u| u.id.clone());
                    self.tgt_edit_pending = Some(units2.first().map(|u| u.tgt.clone()).unwrap_or_default());
                }
                self.touch_job(path);
                Some(ApplyMode::Full)
            }
            Some(ApplyMode::Merge) => {
                {
                    let job = self.jobs.get_mut(path).unwrap();
                    let _ = merge_translate_result(job, snap, &blocks, &units, &mask_url, &file_id);
                    replace_preview(&mut job.translated_preview, preview);
                    replace_preview(&mut job.erased_preview, erased_preview);
                    job.downloads += 1;
                    job.label = "已成图（任务期间的修订未纳入）".into();
                }
                if let Some(saved) = &saved {
                    if let Some(img) = self.images.iter_mut().find(|i| i.path == path) {
                        img.translated_path = saved.clone();
                        img.has_translation = true;
                    }
                }
                self.touch_job(path);
                Some(ApplyMode::Merge)
            }
            Some(ApplyMode::Discard) => Some(ApplyMode::Discard),
        }
    }
    pub(super) fn finish_task(&mut self, task_id: u64, done: TaskDone, cx: &mut Context<Self>) {
        let cancel_flag = self
            .task_entries
            .iter()
            .find(|t| t.id == task_id)
            .map(|t| t.cancel.load(Ordering::Relaxed))
            .unwrap_or(false);
        if let TaskDone::Batch { items, cancelled, total } = done {
            let mut ok_n = 0usize;
            let mut failed: Vec<String> = Vec::new();
            let mut forced: Vec<String> = Vec::new();
            for BatchItemDone { path, snap, result } in items {
                let rel = self
                    .images
                    .iter()
                    .find(|e| e.path == path)
                    .map(|e| e.rel.display().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                match result {
                    Ok(out) => {
                        if let Some(saved) = &out.saved {
                            ok_n += 1;
                            if let Some(img) = self.images.iter_mut().find(|i| i.path == path) {
                                img.translated_path = saved.clone();
                                img.has_translation = true;
                            }
                        }
                        if !out.failed.is_empty() {
                            if out.saved.is_some() {
                                forced.push(format!("{}：{} 条排版失败，已强制保存", rel, out.failed.len()));
                            } else {
                                failed.push(format!("{}：{} 条排版失败，未覆盖成图", rel, out.failed.len()));
                            }
                        }
                        let _ = self.apply_compose_outcome(&path, &snap, out, true);
                    }
                    Err(e) if e == TASK_CANCELLED => {}
                    Err(e) => failed.push(format!("{rel}：{e}")),
                }
            }
            if let Err(e) = self.flush_work_save_sync() {
                failed.push(format!("工作区自动保存失败：{e}"));
            }
            self.batch_checked.clear();
            self.pending_batch.clear();
            let forced_note = if forced.is_empty() {
                String::new()
            } else {
                format!("，其中 {} 张有排版失败但已强制保存", forced.len())
            };
            if batch_stopped(ok_n, total, cancelled, cancel_flag) {
                self.set_task_done_status(
                    task_id,
                    TaskStatus::Cancelled,
                    "已取消",
                    Some(format!("已完成 {}/{} 张", ok_n, total)),
                );
                self.status_text = if total == 1 {
                    "翻译已停止".to_string()
                } else {
                    format!("批量翻译已停止：已完成 {} 张，取消前保存的成图保留", ok_n)
                };
            } else if failed.is_empty() {
                self.set_task_done_status(task_id, TaskStatus::Done, "完成", None);
                self.status_text = if total == 1 {
                    format!("翻译完成，已成图并保存{forced_note}")
                } else {
                    format!("批量翻译完成：成功 {} 张{forced_note}", ok_n)
                };
            } else {
                self.set_task_done_status(task_id, TaskStatus::Failed, "完成（有失败）", Some(failed.join("; ")));
                self.status_text = if total == 1 {
                    format!("翻译完成但未保存成图：[{}]", failed.join("; "))
                } else {
                    format!(
                        "批量翻译完成：成功 {} 张，失败 {} 张 [{}]{forced_note}",
                        ok_n,
                        failed.len(),
                        failed.join("; ")
                    )
                };
            }
            cx.notify();
            return;
        }
        match done {
            TaskDone::Translate { path, act, snap, result } => match result {
                Ok(out) => {
                    let TranslateOnlyOutcome { file_id, blocks, units, mask_url, translated } = out;
                    let blocks2 = blocks.clone();
                    let units2 = units.clone();
                    let is_current = self.cur_entry().map(|e| e.path == path).unwrap_or(false);
                    let apply = self.jobs.get(&snap.path).map(|job| classify_apply(job, &snap));
                    match apply {
                        None => {
                            self.set_task_done_status(
                                task_id,
                                TaskStatus::Done,
                                "完成（结果已丢弃）",
                                Some("该图片已不在工作区，旧结果未应用".into()),
                            );
                            self.status_text = "任务完成，但图片已不在工作区，结果已丢弃".to_string();
                        }
                        Some(ApplyMode::Full) => {
                            {
                                let job = self.job_mut_for(&path);
                                job.file_id = Some(file_id);
                                job.blocks = blocks2.clone();
                                job.units = units2.clone();
                                job.mask_url = mask_url;
                                job.label = "已翻译".into();
                            }
                            if is_current {
                                if self.selected_block.is_none() {
                                    self.selected_block = blocks2.first().map(|b| b.id.clone());
                                    self.ocr_edit_pending =
                                        Some(blocks2.first().map(|b| b.text.clone()).unwrap_or_default());
                                }
                                if self.selected_unit.is_none() {
                                    self.selected_unit = units2.first().map(|u| u.id.clone());
                                    self.tgt_edit_pending =
                                        Some(units2.first().map(|u| u.tgt.clone()).unwrap_or_default());
                                }
                            }
                            let stage = if cancel_flag { "完成（取消迟到）" } else { "完成" };
                            self.set_task_done_status(task_id, TaskStatus::Done, stage, None);
                            let n = units2.len();
                            self.status_text = if translated > 0 {
                                format!("{act} 完成：{n} 条（新译 {translated} 条）；可在右侧详情栏修订译文后点击「合成当前修订」")
                            } else {
                                format!("{act} 完成：{n} 条（无新增译文，沿用已有）")
                            };
                            if cancel_flag {
                                self.status_text.push_str("；取消请求到达时任务已完成，结果已保留");
                            }
                            self.touch_job(&snap.path);
                        }
                        Some(ApplyMode::Merge) => {
                            let changed = merge_translate_result(
                                self.jobs.get_mut(&snap.path).unwrap(),
                                &snap,
                                &blocks,
                                &units,
                                &mask_url,
                                &file_id,
                            );
                            let _ = changed;
                            self.status_text = format!("{act} 完成，但任务期间有本地修订：已按条目合并，保留你的修改");
                            self.set_task_done_status(task_id, TaskStatus::Done, "完成（已合并）", None);
                            self.touch_job(&snap.path);
                        }
                        Some(ApplyMode::Discard) => {
                            self.set_task_done_status(
                                task_id,
                                TaskStatus::Done,
                                "完成（结果已丢弃）",
                                Some("任务期间该图片已切换模式或增删选区，旧结果未应用".into()),
                            );
                            self.status_text = "任务完成，但图片结构已变化，结果已丢弃；请重新执行".to_string();
                        }
                    }
                }
                Err(e) => {
                    let cancelled = e == TASK_CANCELLED;
                    if cancelled {
                        self.set_task_done_status(task_id, TaskStatus::Cancelled, "已取消", None);
                        self.status_text = format!("{act} 已取消");
                    } else {
                        self.set_task_done_status(task_id, TaskStatus::Failed, "失败", Some(e.clone()));
                        self.status_text = format!("{act} 失败：{e}");
                    }
                }
            },
            TaskDone::Compose { path, snap, result } => match result {
                Ok(out) => {
                    let failed_list: Vec<String> = out.failed.iter().map(|(id, err)| format!("{id}({err})")).collect();
                    let failed_n = failed_list.len();
                    let saved_display = out.saved.as_ref().map(|p| p.display().to_string());
                    match self.apply_compose_outcome(&path, &snap, out, false) {
                        None => {
                            self.set_task_done_status(
                                task_id,
                                TaskStatus::Done,
                                "完成（结果已丢弃）",
                                Some("该图片已不在工作区，旧结果未应用".into()),
                            );
                            self.status_text = "任务完成，但图片已不在工作区，结果已丢弃".to_string();
                        }
                        Some(ApplyMode::Full) => {
                            if failed_n > 0 {
                                if saved_display.is_some() {
                                    self.set_task_done_status(
                                        task_id,
                                        TaskStatus::Done,
                                        "完成（强制保存）",
                                        Some(failed_list.join("; ")),
                                    );
                                    self.status_text = format!(
                                        "合成完成，已强制保存（{failed_n} 条排版失败）：{}",
                                        failed_list.join("; ")
                                    );
                                } else {
                                    self.set_task_done_status(
                                        task_id,
                                        TaskStatus::Failed,
                                        "排版失败",
                                        Some(failed_list.join("; ")),
                                    );
                                    self.status_text = format!(
                                        "合成完成，但 {failed_n} 条排版失败，未覆盖 translates 成图：{}",
                                        failed_list.join("; ")
                                    );
                                }
                            } else {
                                let stage = if cancel_flag { "完成（取消迟到）" } else { "完成" };
                                self.set_task_done_status(task_id, TaskStatus::Done, stage, None);
                                self.status_text = match &saved_display {
                                    Some(sp) => format!("合成完成，已保存到 {sp}"),
                                    None => "合成完成".to_string(),
                                };
                                if cancel_flag {
                                    self.status_text.push_str("；取消请求到达时任务已完成，结果已保留");
                                }
                            }
                        }
                        Some(ApplyMode::Merge) => {
                            self.status_text = "合成完成并已写盘，但任务期间的修订未纳入，请重新合成".to_string();
                            self.set_task_done_status(task_id, TaskStatus::Done, "完成（已合并）", None);
                        }
                        Some(ApplyMode::Discard) => {
                            self.set_task_done_status(
                                task_id,
                                TaskStatus::Done,
                                "完成（结果已丢弃）",
                                Some("任务期间该图片已切换模式或增删选区，旧结果未应用".into()),
                            );
                            self.status_text = "任务完成，但图片结构已变化，结果已丢弃；请重新执行".to_string();
                        }
                    }
                }
                Err(e) => {
                    let cancelled = e == TASK_CANCELLED;
                    if cancelled {
                        self.set_task_done_status(task_id, TaskStatus::Cancelled, "已取消", None);
                        self.status_text = "合成已取消".to_string();
                    } else {
                        self.set_task_done_status(task_id, TaskStatus::Failed, "失败", Some(e.clone()));
                        self.status_text = format!("合成失败：{e}");
                    }
                }
            },
            TaskDone::RetryOcr { snap, id, result } => match result {
                Ok(out) => {
                    let is_current = self.cur_entry().map(|e| e.path == snap.path).unwrap_or(false);
                    let can_apply = self.jobs.get(&snap.path).map(|j| j.rev == snap.rev).unwrap_or(false);
                    if can_apply {
                        if let Some(job) = self.jobs.get_mut(&snap.path) {
                            let old_bbox = job.blocks.iter().find(|b| b.id == id).map(|b| b.bbox.clone());
                            if let Some(b) = job.blocks.iter_mut().find(|b| b.id == id) {
                                b.text = out.text.clone();
                                b.status = out.status.clone();
                                b.model = out.model.clone();
                                b.bbox = out.bbox.clone();
                            } else {
                                let region_id = job.regions.iter().any(|r| r.id == id).then(|| id.clone());
                                job.blocks.push(PipelineBlock {
                                    id: id.clone(),
                                    region_id,
                                    bbox: out.bbox.clone(),
                                    text: out.text.clone(),
                                    status: out.status.clone(),
                                    model: out.model.clone(),
                                });
                            }
                            let bbox_changed =
                                old_bbox.as_ref().map(|o| !bbox_nearly_equal(o, &out.bbox)).unwrap_or(true);
                            if bbox_changed {
                                job.mask_url = None;
                            }
                            job.units.retain(|u| u.id != id);
                            job.label = "已重识别".into();
                        }
                        if is_current {
                            self.ocr_edit_pending = Some(out.text.clone());
                            self.tgt_edit_pending = Some(String::new());
                        }
                        self.touch_job(&snap.path);
                        self.set_task_done_status(task_id, TaskStatus::Done, "完成", None);
                        self.status_text = format!("条目 {id} 已重识别（本地）；翻译后生效");
                    } else {
                        self.set_task_done_status(
                            task_id,
                            TaskStatus::Done,
                            "完成（结果已丢弃）",
                            Some("任务期间该图片已有本地修订，旧结果未应用".into()),
                        );
                        self.status_text =
                            "重识别完成，但任务期间该图片已有本地修订，结果已丢弃；请重新执行".to_string();
                    }
                }
                Err(e) => {
                    if e == TASK_CANCELLED {
                        self.set_task_done_status(task_id, TaskStatus::Cancelled, "已取消", None);
                        self.status_text = "重识别已取消".to_string();
                    } else {
                        self.set_task_done_status(task_id, TaskStatus::Failed, "失败", Some(e.clone()));
                        self.status_text = format!("重识别失败：{e}");
                    }
                }
            },
            TaskDone::Retranslate { snap, id, result } => match result {
                Ok((tgt, st)) => {
                    let is_current = self.cur_entry().map(|e| e.path == snap.path).unwrap_or(false);
                    let can_apply = self.jobs.get(&snap.path).map(|j| j.rev == snap.rev).unwrap_or(false);
                    let mut applied = false;
                    if can_apply {
                        if let Some(job) = self.jobs.get_mut(&snap.path) {
                            if let Some(u) = job.units.iter_mut().find(|u| u.id == id) {
                                u.tgt = tgt.clone();
                                u.status = if st.is_empty() { "ok".into() } else { st.clone() };
                                applied = true;
                            }
                        }
                    }
                    if applied {
                        if is_current {
                            self.tgt_edit_pending = Some(tgt);
                        }
                        self.touch_job(&snap.path);
                        self.set_task_done_status(task_id, TaskStatus::Done, "完成", None);
                        self.status_text = format!("条目 {id} 已重翻（本地更新，点击「合成当前修订」生效）");
                    } else {
                        self.set_task_done_status(
                            task_id,
                            TaskStatus::Done,
                            "完成（结果已丢弃）",
                            Some("任务期间该图片已有本地修订或该条目已不存在，旧结果未应用".into()),
                        );
                        self.status_text =
                            "重翻完成，但任务期间该图片已有本地修订或该条目已删除，结果已丢弃；请重新执行".to_string();
                    }
                }
                Err(e) => {
                    if e == TASK_CANCELLED {
                        self.set_task_done_status(task_id, TaskStatus::Cancelled, "已取消", None);
                        self.status_text = "重翻已取消".to_string();
                    } else {
                        self.set_task_done_status(task_id, TaskStatus::Failed, "失败", Some(e.clone()));
                        self.status_text = format!("重翻失败：{e}");
                    }
                }
            },
            TaskDone::PreviewErased { snap, result } => match result {
                Ok(preview) => {
                    let is_current = self.cur_entry().map(|e| e.path == snap.path).unwrap_or(false);
                    let can_apply = self.jobs.get(&snap.path).map(|j| j.rev == snap.rev).unwrap_or(false);
                    if can_apply {
                        if let Some(job) = self.jobs.get_mut(&snap.path) {
                            replace_preview(&mut job.erased_preview, Some(preview));
                        }
                        if is_current {
                            self.view_mode = ViewMode::Erased;
                            self.wiper = false;
                        }
                        self.set_task_done_status(task_id, TaskStatus::Done, "完成", None);
                        self.status_text = "抹字预览已生成".to_string();
                    } else {
                        let _ = std::fs::remove_file(&preview);
                        self.set_task_done_status(
                            task_id,
                            TaskStatus::Done,
                            "完成（结果已丢弃）",
                            Some("任务期间该图片已有本地修订，旧预览未应用".into()),
                        );
                        self.status_text =
                            "抹字预览已生成，但任务期间该图片已有本地修订，预览已丢弃；请重新执行".to_string();
                    }
                }
                Err(e) => {
                    if e == TASK_CANCELLED {
                        self.set_task_done_status(task_id, TaskStatus::Cancelled, "已取消", None);
                        self.status_text = "抹字预览已取消".to_string();
                    } else {
                        self.set_task_done_status(task_id, TaskStatus::Failed, "失败", Some(e.clone()));
                        self.status_text = format!("抹字预览失败：{e}");
                    }
                }
            },
            TaskDone::Batch { .. } => unreachable!(),
        }
        cx.notify();
    }
    pub(super) fn stop_task(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut was_queued = false;
        if let Some(t) = self.task_entries.iter_mut().find(|t| t.id == id) {
            match t.status {
                TaskStatus::Queued => {
                    if self.running_task.is_none() {
                        was_queued = true;
                    }
                    t.status = TaskStatus::Cancelled;
                    t.stage = "已取消".into();
                    t.finished = Some(Instant::now());
                }
                TaskStatus::Running => {
                    t.cancel.store(true, Ordering::Relaxed);
                    t.status = TaskStatus::Cancelling;
                    t.stage = "正在停止（等待当前请求返回）…".into();
                }
                _ => {}
            }
        }
        if was_queued {
            self.task_queue.retain(|j| j.id != id);
        } else {
            self.task_queue.retain(|j| j.id != id || self.running_task == Some(id));
            if let Some(t) = self.task_entries.iter_mut().find(|t| t.id == id) {
                if t.status == TaskStatus::Cancelled {
                    self.task_queue.retain(|j| j.id != id);
                }
            }
        }
        cx.notify();
        self.pump_tasks(window, cx);
    }
    pub(super) fn clear_task(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.task_entries.iter().find(|t| t.id == id) {
            if t.status.is_active() {
                return;
            }
        }
        self.task_entries.retain(|t| t.id != id);
        cx.notify();
    }
    pub(super) fn stop_queue(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.running_task {
            if let Some(t) = self.task_entries.iter_mut().find(|t| t.id == id) {
                if t.status == TaskStatus::Running {
                    t.cancel.store(true, Ordering::Relaxed);
                    t.status = TaskStatus::Cancelling;
                    t.stage = "正在停止（等待当前请求返回）…".into();
                }
            }
        }
        let queued_ids: Vec<u64> = self.task_queue.drain(..).map(|j| j.id).collect();
        for id in queued_ids {
            if let Some(t) = self.task_entries.iter_mut().find(|t| t.id == id) {
                if t.status == TaskStatus::Queued {
                    t.status = TaskStatus::Cancelled;
                    t.stage = "已取消".into();
                    t.finished = Some(Instant::now());
                }
            }
        }
        self.status_text = "已请求停止队列".to_string();
        cx.notify();
    }
    pub(super) fn run_translate(&mut self, window: &mut Window, cx: &mut Context<Self>, force_all: bool) {
        if self.busy.is_some() {
            return;
        }
        let Some(entry) = self.cur_entry() else {
            self.status_text = "请先打开文件夹并选择图片".to_string();
            cx.notify();
            return;
        };
        let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        let regions = self.cur_job().map(|j| j.regions.clone()).unwrap_or_default();
        if mode == OcrMode::Selection && regions.is_empty() {
            self.status_text = "选区模式：请先在画布拖拽画框".to_string();
            cx.notify();
            return;
        }
        let title = if force_all { "全部重翻" } else { "翻译" };
        let detail = entry.rel.display().to_string();
        self.enqueue_task(TaskKind::Translate { path: entry.path, mode, force_all }, title, detail, window, cx);
    }
    pub(super) fn run_direct_translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(entry) = self.cur_entry() else {
            self.status_text = "请先打开文件夹并选择图片".to_string();
            cx.notify();
            return;
        };
        let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        if mode == OcrMode::Selection && self.region_count() == 0 {
            self.status_text = "选区模式：请先在画布拖拽画框".to_string();
            cx.notify();
            return;
        }
        let already = entry.has_translation
            || self.jobs.get(&entry.path).map(|j| j.translated_preview.is_some()).unwrap_or(false);
        if already {
            self.pending_batch = vec![entry.path.clone()];
            self.open_confirm(
                ConfirmKind::DirectTranslate,
                "该图片已有成图，直接翻译将覆盖原成图。是否继续？".to_string(),
                window,
                cx,
            );
            return;
        }
        self.enqueue_direct_translate(window, cx, entry.path);
    }
    pub(super) fn enqueue_direct_translate(&mut self, window: &mut Window, cx: &mut Context<Self>, path: PathBuf) {
        let mode = self.jobs.get(&path).map(|j| j.mode).unwrap_or(OcrMode::Page);
        let detail =
            self.images.iter().find(|e| e.path == path).map(|e| e.rel.display().to_string()).unwrap_or_default();
        self.enqueue_task(TaskKind::DirectTranslate { path, mode }, "翻译", detail, window, cx);
    }
    pub(super) fn run_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(entry) = self.cur_entry() else {
            self.status_text = "请先打开文件夹并选择图片".to_string();
            cx.notify();
            return;
        };
        let mode = self.cur_job().map(|j| j.mode).unwrap_or(OcrMode::Page);
        let regions = self.cur_job().map(|j| j.regions.clone()).unwrap_or_default();
        if mode == OcrMode::Selection && regions.is_empty() {
            self.status_text = "选区模式：请先在画布拖拽画框".to_string();
            cx.notify();
            return;
        }
        let blocks = self.cur_job().map(|j| j.blocks.clone()).unwrap_or_default();
        let has_translated = self.cur_job().map(|j| j.units.iter().any(|u| !u.tgt.trim().is_empty())).unwrap_or(false);
        if !Self::blocks_match_regions(mode, &regions, &blocks) || !has_translated {
            self.status_text = "请先点击顶部「翻译」生成译文（且选区与 OCR 匹配），再点击「合成当前修订」".to_string();
            cx.notify();
            return;
        }
        let detail = entry.rel.display().to_string();
        self.enqueue_task(TaskKind::Compose { path: entry.path, mode }, "合成", detail, window, cx);
    }
    pub(super) fn start_batch_translate(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        entries: Vec<ImageEntry>,
    ) {
        if entries.is_empty() {
            return;
        }
        let total = entries.len();
        let (title, detail) = if total == 1 {
            ("翻译", "整页直接翻译（OCR → 翻译 → 抹字+排版 → 保存）".to_string())
        } else {
            ("批量翻译", format!("共 {total} 张（OCR → 翻译 → 抹字+排版 → 保存）"))
        };
        self.enqueue_task(TaskKind::Batch { entries }, title, detail, window, cx);
    }
}

impl TrMangaView {
    pub(super) fn render_tasks_modal(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let modal_bg = cx.theme().background;
        let modal_fg = cx.theme().foreground;
        let primary = cx.theme().primary;
        let track_bg = cx.theme().muted;
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let entries = self.task_entries.clone();
        let any_active = entries.iter().any(|t| t.status.is_active());
        let mut rows = v_flex().w_full();
        if entries.is_empty() {
            rows = rows.child(div().p_4().text_size(text::BODY).text_color(muted).child("暂无任务"));
        }
        for t in entries {
            let id = t.id;
            let pct = if t.total > 0 { (t.done.min(t.total) as f32 / t.total as f32).clamp(0.0, 1.0) } else { 0.0 };
            let can_stop = matches!(t.status, TaskStatus::Queued | TaskStatus::Running);
            let can_clear = !t.status.is_active();
            let status_color = match t.status {
                TaskStatus::Done => success,
                TaskStatus::Failed => danger,
                TaskStatus::Cancelled => muted,
                _ => modal_fg,
            };
            let status_bg = match t.status {
                TaskStatus::Done => success.opacity(0.12),
                TaskStatus::Failed => danger.opacity(0.12),
                TaskStatus::Cancelled => muted.opacity(0.2),
                TaskStatus::Running => primary.opacity(0.14),
                TaskStatus::Cancelling => danger.opacity(0.1),
                TaskStatus::Queued => muted.opacity(0.3),
            };
            let mut row = v_flex()
                .w_full()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(border_c)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(div().text_size(text::STRONG).child(format!("{} · {}", t.title, t.detail)))
                        .child(div().flex_1())
                        .child(
                            div()
                                .px_2()
                                .py(px(4.))
                                .rounded_full()
                                .bg(status_bg)
                                .text_size(text::META)
                                .text_color(status_color)
                                .child(t.status.label()),
                        )
                        .child(
                            Button::new(format!("task-stop-{id}"))
                                .small()
                                .label("停止")
                                .icon(m_icon("icons/stop.svg"))
                                .disabled(!can_stop)
                                .on_click(cx.listener(move |this, _, window, cx| this.stop_task(id, window, cx))),
                        )
                        .child(
                            Button::new(format!("task-clear-{id}"))
                                .small()
                                .label("清除")
                                .icon(m_icon("icons/x.svg"))
                                .disabled(!can_clear)
                                .on_click(cx.listener(move |this, _, _w, cx| this.clear_task(id, cx))),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_3()
                        .child(div().text_size(text::SECONDARY).text_color(muted).child(if t.stage.is_empty() {
                            "—".to_string()
                        } else {
                            t.stage.clone()
                        }))
                        .child(div().text_size(text::SECONDARY).text_color(muted).child(if t.total > 0 {
                            format!("{:.0}% ({}/{})", pct * 100.0, t.done.min(t.total), t.total)
                        } else {
                            String::new()
                        })),
                );
            if let Some(err) = &t.error {
                if !err.is_empty() {
                    row = row.child(div().text_size(text::SECONDARY).text_color(danger).child(err.clone()));
                }
            }
            let mut bar = div().relative().w_full().h(px(4.)).rounded_full().bg(track_bg).overflow_hidden();
            if t.total > 0 {
                let fill = div().absolute().left_0().top_0().h_full().rounded_full().bg(primary);
                bar = bar.child(if self.reduce_motion {
                    fill.w(relative(pct.clamp(0.0, 1.0))).into_any_element()
                } else {
                    fill.with_spring(
                        format!("task-progress-{id}"),
                        SpringAnimation::new(motion::SETTLE).to(pct).from(0.0),
                        |el, p| el.w(relative(p.clamp(0.0, 1.0))),
                    )
                    .into_any_element()
                });
            }
            row = row.child(bar);
            rows = rows.child(row);
        }

        let footer = h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(border_c)
            .child(
                Button::new("tasks-stop-queue")
                    .focus(self.focus_for("tasks-stop-queue", cx))
                    .danger()
                    .outline()
                    .label("停止队列")
                    .icon(m_icon("icons/stop.svg"))
                    .disabled(!any_active)
                    .on_click(cx.listener(|this, _, _w, cx| this.stop_queue(cx))),
            )
            .child(Button::new("tasks-close").focus(self.focus_for("tasks-close", cx)).label("关闭").on_click(
                cx.listener(|this, _, window, cx| {
                    this.tasks_open = false;
                    this.leave_modal(window, cx);
                    cx.notify();
                }),
            ));

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(modal_backdrop("tasks-backdrop", self.reduce_motion))
            .child({
                let card = v_flex()
                    .w(px(720.))
                    .h(px(480.))
                    .max_w(relative(0.92))
                    .max_h(relative(0.86))
                    .border_1()
                    .border_color(border_c)
                    .bg(modal_bg)
                    .text_color(modal_fg)
                    .rounded_lg()
                    .overflow_hidden()
                    .shadow(cx.theme().shadow_modal.clone())
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .items_center()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(border_c)
                            .child(
                                div().flex_1().text_size(text::TITLE).font_weight(FontWeight::SEMIBOLD).child("任务"),
                            )
                            .child(
                                div()
                                    .text_size(text::SECONDARY)
                                    .text_color(muted)
                                    .child(format!("共 {} 条", self.task_entries.len())),
                            ),
                    )
                    .child(div().id("tasks-scroll").flex_1().min_h_0().w_full().overflow_y_scroll().child(rows))
                    .child(footer);
                modal_pop("tasks-modal-pop", card, self.reduce_motion)
            })
            .into_any_element()
    }
}
