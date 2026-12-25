//! Background pipeline stages and task progress messages.
use super::*;

pub(super) struct ReOcrOutcome {
    pub(super) text: String,
    pub(super) status: String,
    pub(super) model: Option<String>,
    pub(super) bbox: BBox,
}

#[derive(Debug, Clone)]
pub(super) struct PipelineSettings {
    pub(super) ocr_model: String,
    pub(super) tx_model: String,
    pub(super) profile: String,
    pub(super) context: String,
    pub(super) glossary: BTreeMap<String, String>,
    pub(super) temperature: f64,
    pub(super) output_format: String,
    pub(super) quality: u32,
}

#[derive(Debug)]
pub(super) struct TaskProgressMsg {
    pub(super) task_id: u64,
    pub(super) stage: String,
    pub(super) done: usize,
    pub(super) total: usize,
}

pub(super) enum TaskMsg {
    Progress(TaskProgressMsg),
    Done(Box<TaskDone>),
}

#[derive(Clone)]
pub(super) struct TaskCtx {
    pub(super) task_id: u64,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) tx: mpsc::Sender<TaskMsg>,
    pub(super) prefix: String,
}

impl TaskCtx {
    pub(super) fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(TASK_CANCELLED.to_string())
        } else {
            Ok(())
        }
    }
    pub(super) fn progress(&self, stage: &str, done: usize, total: usize) {
        let _ = self.tx.send(TaskMsg::Progress(TaskProgressMsg {
            task_id: self.task_id,
            stage: format!("{}{}", self.prefix, stage),
            done,
            total,
        }));
    }
    pub(super) fn sub(&self, prefix: impl Into<String>) -> TaskCtx {
        TaskCtx { task_id: self.task_id, cancel: self.cancel.clone(), tx: self.tx.clone(), prefix: prefix.into() }
    }
}

pub(super) struct OcrOutcome {
    pub(super) file_id: String,
    pub(super) blocks: Vec<PipelineBlock>,
    pub(super) mask_url: Option<String>,
}

pub(super) fn upload_original(api: &ApiClient, path: &Path) -> Result<String, String> {
    let orig = std::fs::read(path).map_err(|e| format!("读取原图失败: {e}"))?;
    let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png").to_string();
    Ok(api.upload_file(&filename, &orig).map_err(|e| format!("上传原图失败: {e}"))?.file_id)
}

pub(super) fn ensure_file_id(api: &ApiClient, path: &Path, existing: Option<String>) -> Result<String, String> {
    if let Some(fid) = existing {
        if !fid.trim().is_empty() {
            return Ok(fid);
        }
    }
    upload_original(api, path)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blocking_ocr(
    api: &ApiClient,
    path: &Path,
    existing_file_id: Option<String>,
    mode: OcrMode,
    regions: &[Region],
    settings: &PipelineSettings,
    ctx: &TaskCtx,
) -> Result<OcrOutcome, String> {
    ctx.check()?;
    let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png").to_string();
    ctx.progress("准备图片", 0, 1);
    let mut file_id = ensure_file_id(api, path, existing_file_id)?;
    ctx.check()?;
    match mode {
        OcrMode::Page => {
            ctx.progress("OCR 识别中（整页）", 0, 1);
            let ocr = match api.sync_ocr_file(&file_id, "page", &settings.profile, &settings.ocr_model) {
                Ok(o) => o,
                Err(e) if e.http == 404 => {
                    file_id = upload_original(api, path)?;
                    api.sync_ocr_file(&file_id, "page", &settings.profile, &settings.ocr_model)
                        .map_err(|e| format!("OCR 失败: {e}"))?
                }
                Err(e) => return Err(format!("OCR 失败: {e}")),
            };
            ctx.check()?;
            let model = ocr.model.clone();
            let ids = unique_ids(&ocr.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>());
            let blocks: Vec<PipelineBlock> = ocr
                .blocks
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let id = ids[i].clone();
                    let bbox = b.bbox.clone().unwrap_or(BBox { x: 0.0, y: 0.0, w: 0.0, h: 0.0, angle: None });
                    PipelineBlock {
                        id,
                        region_id: None,
                        bbox,
                        text: b.text.clone(),
                        status: b.status.clone(),
                        model: b.model.clone().or(model.clone()),
                    }
                })
                .collect();
            let mask_url = if !ocr.mask.trim().is_empty() { Some(ocr.mask.clone()) } else { None };
            Ok(OcrOutcome { file_id, blocks, mask_url })
        }
        OcrMode::Selection => {
            let mut blocks: Vec<PipelineBlock> = Vec::new();
            let stem = Path::new(&filename).file_stem().and_then(|s| s.to_str()).unwrap_or("crop").to_string();
            let total_regions = regions.len().max(1);
            let page = PageImage::open(path)?;
            for (ri, r) in regions.iter().enumerate() {
                ctx.check()?;
                ctx.progress("OCR 选区", ri, total_regions);
                let (crop_bytes, bbox) = page.crop_png(r.rect)?;
                let crop_name = format!("{stem}-{}.png", r.id);
                ctx.check()?;
                let ocr = api
                    .sync_ocr(&crop_name, &crop_bytes, "crop", &settings.profile, &settings.ocr_model)
                    .map_err(|e| format!("选区 {} OCR 失败: {e}", r.id))?;
                ctx.check()?;
                ctx.progress("OCR 选区", ri + 1, total_regions);
                let (text, status) = match ocr.blocks.first() {
                    Some(b) => (b.text.clone(), if b.status.is_empty() { "ok".to_string() } else { b.status.clone() }),
                    None => (String::new(), "empty".to_string()),
                };
                let block_model = ocr.blocks.first().and_then(|b| b.model.clone()).or(ocr.model.clone());
                blocks.push(PipelineBlock {
                    id: r.id.clone(),
                    region_id: Some(r.id.clone()),
                    bbox,
                    text,
                    status,
                    model: block_model,
                });
            }
            let bboxes: Vec<BBox> = blocks.iter().map(|b| b.bbox.clone()).collect();
            ctx.check()?;
            ctx.progress("生成抹字 mask", 0, 1);
            let mask_bytes = page.fine_mask_png(&bboxes)?;
            let mask_rec = api.upload_file("mask.png", &mask_bytes).map_err(|e| format!("上传 mask 失败: {e}"))?;
            let mask_url = Some(format!("/v1/files/{}", mask_rec.file_id));
            ctx.check()?;
            Ok(OcrOutcome { file_id, blocks, mask_url })
        }
    }
}

pub(super) fn translate_units_reuse(
    api: &ApiClient,
    blocks: &[PipelineBlock],
    existing: &[PipelineUnit],
    force_all: bool,
    settings: &PipelineSettings,
    ctx: &TaskCtx,
) -> Result<(Vec<PipelineUnit>, usize), String> {
    ctx.check()?;
    let existing_valid = |b: &PipelineBlock| -> Option<&PipelineUnit> {
        existing.iter().find(|u| {
            u.id == b.id
                && u.src == b.text
                && (u.status == "ok" || u.status == "edited")
                && (u.status == "edited" || !u.tgt.trim().is_empty())
        })
    };
    let need: Vec<(String, String)> = blocks
        .iter()
        .filter(|b| !b.text.trim().is_empty() && b.status != "failed")
        .filter(|b| force_all || existing_valid(b).is_none())
        .map(|b| (b.id.clone(), b.text.clone()))
        .collect();
    let mut results: HashMap<String, (String, String)> = HashMap::new();
    let chunks: Vec<&[(String, String)]> = need.chunks(100).collect();
    let total_chunks = chunks.len().max(1);
    for (ci, chunk) in chunks.iter().enumerate() {
        ctx.check()?;
        ctx.progress("翻译", ci, total_chunks);
        let tr = api
            .sync_translate(
                chunk,
                &settings.profile,
                &settings.tx_model,
                &settings.context,
                &settings.glossary,
                settings.temperature,
            )
            .map_err(|e| format!("翻译失败: {e}"))?;
        ctx.check()?;
        for u in tr.units {
            results.insert(u.id, (u.tgt, u.status));
        }
        ctx.progress("翻译", ci + 1, total_chunks);
    }
    ctx.check()?;
    let mut translated = 0usize;
    let units: Vec<PipelineUnit> = blocks
        .iter()
        .map(|b| {
            let keep_bbox = |unit_id: &str| -> BBox {
                existing
                    .iter()
                    .find(|u| u.id == unit_id)
                    .map(|u| u.typeset_bbox.clone())
                    .unwrap_or_else(|| b.bbox.clone())
            };
            if b.status == "failed" {
                return PipelineUnit {
                    id: b.id.clone(),
                    src: b.text.clone(),
                    tgt: String::new(),
                    status: "failed".into(),
                    typeset_bbox: keep_bbox(&b.id),
                };
            }
            if b.text.trim().is_empty() {
                return PipelineUnit {
                    id: b.id.clone(),
                    src: b.text.clone(),
                    tgt: String::new(),
                    status: "empty".into(),
                    typeset_bbox: keep_bbox(&b.id),
                };
            }
            if !force_all {
                if let Some(u) = existing_valid(b) {
                    return u.clone();
                }
            }
            match results.get(&b.id) {
                Some((tgt, st)) => {
                    translated += 1;
                    PipelineUnit {
                        id: b.id.clone(),
                        src: b.text.clone(),
                        tgt: tgt.clone(),
                        status: if st.trim().is_empty() { "ok".into() } else { st.clone() },
                        typeset_bbox: keep_bbox(&b.id),
                    }
                }
                None => PipelineUnit {
                    id: b.id.clone(),
                    src: b.text.clone(),
                    tgt: String::new(),
                    status: "missing".into(),
                    typeset_bbox: keep_bbox(&b.id),
                },
            }
        })
        .collect();
    Ok((units, translated))
}

pub(super) fn resolve_mask_url(
    api: &ApiClient,
    path: &Path,
    mask_url: Option<String>,
    blocks: &[PipelineBlock],
) -> Result<Option<String>, String> {
    if let Some(m) = mask_url {
        if !m.trim().is_empty() {
            return Ok(Some(m));
        }
    }
    let bboxes: Vec<BBox> = blocks.iter().map(|b| b.bbox.clone()).collect();
    if bboxes.is_empty() {
        return Err("没有可用的抹字 mask（OCR 结果为空，避免服务端整页自动抹除）".into());
    }
    let bytes = build_fine_mask_png(path, &bboxes)?;
    let rec = api.upload_file("mask.png", &bytes).map_err(|e| format!("上传 mask 失败: {e}"))?;
    Ok(Some(format!("/v1/files/{}", rec.file_id)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_with_recovery(
    api: &ApiClient,
    path: &Path,
    file_id: &mut String,
    mask: &mut Option<String>,
    mode: &str,
    translations: &[(String, BBox, String)],
    blocks: &[PipelineBlock],
    constrain: bool,
    output_format: &str,
    quality: u32,
    label: &str,
) -> Result<RenderResult, String> {
    match api.sync_render(file_id, mode, mask.as_deref(), translations, constrain, output_format, quality) {
        Ok(rr) => Ok(rr),
        Err(e) if e.http == 404 => {
            *file_id = upload_original(api, path)?;
            if mask.is_some() {
                *mask = resolve_mask_url(api, path, None, blocks)?;
            }
            api.sync_render(file_id, mode, mask.as_deref(), translations, constrain, output_format, quality)
                .map_err(|e| format!("{label}: {e}"))
        }
        Err(e) if e.is_mask_rejected() && mask.is_some() => {
            *mask = resolve_mask_url(api, path, None, blocks)?;
            api.sync_render(file_id, mode, mask.as_deref(), translations, constrain, output_format, quality)
                .map_err(|e| format!("{label}: {e}"))
        }
        Err(e) => Err(format!("{label}: {e}")),
    }
}

pub(super) struct TranslateOnlyOutcome {
    pub(super) file_id: String,
    pub(super) blocks: Vec<PipelineBlock>,
    pub(super) units: Vec<PipelineUnit>,
    pub(super) mask_url: Option<String>,
    pub(super) translated: usize,
}

pub(super) struct ComposeOutcome {
    pub(super) file_id: String,
    pub(super) blocks: Vec<PipelineBlock>,
    pub(super) units: Vec<PipelineUnit>,
    pub(super) mask_url: Option<String>,
    pub(super) preview: Option<PathBuf>,
    pub(super) erased_preview: Option<PathBuf>,
    pub(super) saved: Option<PathBuf>,
    pub(super) failed: Vec<(String, String)>,
}

pub(super) fn translations_from_units(blocks: &[PipelineBlock], units: &[PipelineUnit]) -> Vec<(String, BBox, String)> {
    let umap: HashMap<&str, &PipelineUnit> = units.iter().map(|u| (u.id.as_str(), u)).collect();
    blocks
        .iter()
        .map(|b| match umap.get(b.id.as_str()) {
            Some(u) => (b.id.clone(), u.typeset_bbox.clone(), u.tgt.clone()),
            None => (b.id.clone(), b.bbox.clone(), String::new()),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blocking_translate_only(
    api: &ApiClient,
    path: &Path,
    existing_file_id: Option<String>,
    mode: OcrMode,
    regions: &[Region],
    existing_blocks: &[PipelineBlock],
    existing_units: &[PipelineUnit],
    existing_mask: Option<String>,
    force_all: bool,
    settings: &PipelineSettings,
    ctx: &TaskCtx,
) -> Result<TranslateOnlyOutcome, String> {
    ctx.check()?;
    let (file_id, blocks, mask_url) = if existing_blocks.is_empty() {
        let ocr = blocking_ocr(api, path, existing_file_id, mode, regions, settings, ctx)?;
        (ocr.file_id, ocr.blocks, ocr.mask_url)
    } else {
        ctx.progress("准备图片", 0, 1);
        let fid = ensure_file_id(api, path, existing_file_id)?;
        ctx.check()?;
        (fid, existing_blocks.to_vec(), existing_mask)
    };
    let has_text = blocks.iter().any(|b| !b.text.trim().is_empty() && b.status != "failed");
    if !has_text {
        return Err("OCR 结果为空，没有可翻译的文本".into());
    }
    let (units, translated) = translate_units_reuse(api, &blocks, existing_units, force_all, settings, ctx)?;
    ctx.check()?;
    Ok(TranslateOnlyOutcome { file_id, blocks, units, mask_url, translated })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blocking_compose_stage(
    api: &ApiClient,
    path: &Path,
    translated_path: Option<&Path>,
    existing_file_id: Option<String>,
    mode: OcrMode,
    regions: &[Region],
    existing_blocks: &[PipelineBlock],
    existing_units: &[PipelineUnit],
    existing_mask: Option<String>,
    settings: &PipelineSettings,
    force_save: bool,
    ctx: &TaskCtx,
) -> Result<ComposeOutcome, String> {
    ctx.check()?;
    if existing_units.is_empty() {
        return Err("尚无译文：请先点击顶部「翻译」".into());
    }
    let (mut file_id, blocks, mask_url, units) = if existing_blocks.is_empty() {
        let ocr = blocking_ocr(api, path, existing_file_id, mode, regions, settings, ctx)?;
        (ocr.file_id, ocr.blocks, ocr.mask_url, existing_units.to_vec())
    } else {
        ctx.progress("准备图片", 0, 1);
        let fid = ensure_file_id(api, path, existing_file_id)?;
        ctx.check()?;
        (fid, existing_blocks.to_vec(), existing_mask, existing_units.to_vec())
    };
    let has_text = blocks.iter().any(|b| !b.text.trim().is_empty() && b.status != "failed");
    if !has_text {
        return Err("OCR 结果为空，没有可翻译的文本".into());
    }
    ctx.progress("准备抹字 mask", 0, 1);
    let mut mask = resolve_mask_url(api, path, mask_url.clone(), &blocks)?;
    ctx.check()?;
    let trs = translations_from_units(&blocks, &units);
    ctx.progress("合成渲染中（服务端抹字+排版）", 0, 1);
    let rr = render_with_recovery(
        api,
        path,
        &mut file_id,
        &mut mask,
        "inpaint_and_typeset",
        &trs,
        &blocks,
        true,
        &settings.output_format,
        settings.quality,
        "合成失败",
    )?;
    ctx.check()?;
    let failed: Vec<(String, String)> = rr
        .items
        .iter()
        .filter(|it| it.status == "failed")
        .map(|it| (it.id.clone(), it.error.clone().unwrap_or_else(|| "排版失败".to_string())))
        .collect();
    let url = rr.url.clone().ok_or_else(|| "合成未返回成图 URL".to_string())?;
    ctx.progress("下载成图", 0, 1);
    let bytes = api.download_path(&url).map_err(|e| format!("下载成图失败: {e}"))?;
    ctx.check()?;
    let ext = sniff_image_ext(&bytes)
        .map(|e| e.to_string())
        .unwrap_or_else(|| path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_string());
    let preview = Some(write_preview(path, "final", 0, &bytes).map_err(|e| format!("保存预览失败: {e}"))?);
    let mut saved = None;
    if failed.is_empty() || force_save {
        ctx.check()?;
        if let Some(tp) = translated_path {
            let out_path = tp.with_extension(&ext);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
            }
            std::fs::write(&out_path, &bytes).map_err(|e| format!("保存成图失败: {e}"))?;
            saved = Some(out_path);
        }
    }
    let erased_preview = match rr.erased_url.as_deref() {
        Some(u) => api.download_path(u).ok().and_then(|b| write_preview(path, "erased", 0, &b).ok()),
        None => None,
    };
    Ok(ComposeOutcome { file_id, blocks, units, mask_url: mask, preview, erased_preview, saved, failed })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blocking_direct_pipeline(
    api: &ApiClient,
    path: &Path,
    translated_path: &Path,
    existing_file_id: Option<String>,
    mode: OcrMode,
    regions: &[Region],
    existing_blocks: &[PipelineBlock],
    existing_units: &[PipelineUnit],
    existing_mask: Option<String>,
    force_all: bool,
    settings: &PipelineSettings,
    force_save: bool,
    ctx: &TaskCtx,
) -> Result<ComposeOutcome, String> {
    ctx.check()?;
    let (file_id, blocks, mask_url) = if existing_blocks.is_empty() {
        let ocr = blocking_ocr(api, path, existing_file_id, mode, regions, settings, ctx)?;
        (ocr.file_id, ocr.blocks, ocr.mask_url)
    } else {
        ctx.progress("准备图片", 0, 1);
        let fid = ensure_file_id(api, path, existing_file_id)?;
        ctx.check()?;
        (fid, existing_blocks.to_vec(), existing_mask)
    };
    let has_text = blocks.iter().any(|b| !b.text.trim().is_empty() && b.status != "failed");
    if !has_text {
        return Err("OCR 结果为空，没有可翻译的文本".into());
    }
    let (units, _translated) = translate_units_reuse(api, &blocks, existing_units, force_all, settings, ctx)?;
    ctx.check()?;
    blocking_compose_stage(
        api,
        path,
        Some(translated_path),
        Some(file_id),
        mode,
        regions,
        &blocks,
        &units,
        mask_url,
        settings,
        force_save,
        ctx,
    )
}
