//! Local settings, folder scanning, images and per-image pipeline state.
use crate::api::{
    normalize_output_format, parse_output_quality, BBox, DEFAULT_BASE, DEFAULT_OUTPUT_FORMAT, DEFAULT_OUTPUT_QUALITY,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"];

#[derive(Debug, Clone)]
pub struct ImageEntry {
    pub path: PathBuf,
    pub rel: PathBuf,
    pub translated_path: PathBuf,
    pub has_translation: bool,
    pub mtime_ms: u64,
    pub size: u64,
}

fn mtime_ms(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn is_image_file(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => IMAGE_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext)),
        None => false,
    }
}

pub fn translated_path_for(root: &Path, image: &Path) -> PathBuf {
    let rel = match image.strip_prefix(root) {
        Ok(r) => r.to_path_buf(),
        Err(_) => image.file_name().map(PathBuf::from).unwrap_or_default(),
    };
    root.join("translates").join(rel)
}

pub fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.starts_with(b"BM") {
        return Some("bmp");
    }
    None
}

pub fn existing_translated_path(root: &Path, image: &Path) -> Option<PathBuf> {
    let same = translated_path_for(root, image);
    if same.exists() {
        return Some(same);
    }
    for ext in ["png", "jpg", "jpeg", "webp"] {
        let cand = same.with_extension(ext);
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

pub fn scan_folder(root: &Path) -> Vec<ImageEntry> {
    scan_folder_recursive(root, false)
}

pub fn scan_folder_recursive(root: &Path, recursive: bool) -> Vec<ImageEntry> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let rd = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if recursive {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    if name != "translates" && !name.starts_with('.') {
                        dirs.push(p);
                    }
                }
                continue;
            }
            if !is_image_file(&p) {
                continue;
            }
            let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            let translated = existing_translated_path(root, &p).unwrap_or_else(|| translated_path_for(root, &p));
            let has_translation = translated.exists();
            let meta = std::fs::metadata(&p).ok();
            out.push(ImageEntry {
                has_translation,
                translated_path: translated,
                mtime_ms: meta.as_ref().map(mtime_ms).unwrap_or(0),
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                path: p,
                rel,
            });
        }
    }
    out.sort_by(|a, b| a.rel.to_string_lossy().cmp(&b.rel.to_string_lossy()));
    out
}

pub fn preview_path_for(original: &Path, tag: &str, salt: u64) -> PathBuf {
    let stem = original.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let ext = original.extension().and_then(|e| e.to_str()).unwrap_or("png");
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    std::env::temp_dir().join("trmanga_preview").join(format!("{stem}_{tag}_{salt}_{nanos}.{ext}"))
}

pub fn write_preview(original: &Path, tag: &str, salt: u64, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let p = preview_path_for(original, tag, salt);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, bytes)?;
    Ok(p)
}

pub fn cleanup_old_previews(max_age: std::time::Duration) -> usize {
    let dir = std::env::temp_dir().join("trmanga_preview");
    let Ok(rd) = std::fs::read_dir(&dir) else { return 0 };
    let now = SystemTime::now();
    let mut removed = 0;
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let old = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .map(|age| age >= max_age)
            .unwrap_or(false);
        if old && std::fs::remove_file(&p).is_ok() {
            removed += 1;
        }
    }
    removed
}

pub fn parse_glossary(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let norm = text.replace(['；', ';'], "\n");
    for line in norm.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

pub fn unique_ids(raw: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    raw.iter()
        .enumerate()
        .map(|(i, r)| {
            let base = if r.trim().is_empty() { format!("b{i}") } else { r.trim().to_string() };
            let mut id = base.clone();
            let mut suffix = i;
            while !seen.insert(id.clone()) {
                id = format!("{base}-{suffix}");
                suffix += 1;
            }
            id
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Original,
    Translated,
    Erased,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Ocr,
    Translation,
    Boxes,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_server_url")]
    pub server_url: String,
    #[serde(default)]
    pub ocr_model: String,
    #[serde(default)]
    pub translator: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub glossary: String,
    #[serde(default = "default_temperature")]
    pub temperature: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub recursive_scan: bool,
    #[serde(default)]
    pub force_save_layout: bool,
    #[serde(default = "default_output_format")]
    pub output_format: String,
    #[serde(default = "default_output_quality")]
    pub output_quality: String,
    #[serde(default)]
    pub window: Option<WindowRect>,
}

fn default_server_url() -> String {
    DEFAULT_BASE.to_string()
}
fn default_temperature() -> String {
    "0.3".to_string()
}
fn default_theme() -> String {
    "system".to_string()
}
fn default_output_format() -> String {
    DEFAULT_OUTPUT_FORMAT.to_string()
}
fn default_output_quality() -> String {
    DEFAULT_OUTPUT_QUALITY.to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            server_url: default_server_url(),
            ocr_model: String::new(),
            translator: String::new(),
            profile: String::new(),
            context: String::new(),
            glossary: String::new(),
            temperature: default_temperature(),
            theme: default_theme(),
            recursive_scan: false,
            force_save_layout: false,
            output_format: default_output_format(),
            output_quality: default_output_quality(),
            window: None,
        }
    }
}

pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("TrManga").join("settings.json")
}

fn normalize_settings(mut s: AppSettings) -> AppSettings {
    if s.server_url.trim().is_empty() {
        s.server_url = default_server_url();
    }
    if s.temperature.trim().is_empty() {
        s.temperature = default_temperature();
    }
    if s.theme.trim().is_empty() {
        s.theme = default_theme();
    }
    s.output_format = normalize_output_format(&s.output_format).unwrap_or(DEFAULT_OUTPUT_FORMAT).to_string();
    s.output_quality = parse_output_quality(&s.output_quality).unwrap_or(DEFAULT_OUTPUT_QUALITY).to_string();
    s
}

pub fn load_settings_from(path: &Path) -> (AppSettings, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (AppSettings::default(), None);
    };
    match serde_json::from_str::<AppSettings>(&text) {
        Ok(s) => (normalize_settings(s), None),
        Err(e) => {
            let bak = path.with_extension("json.bak");
            if let Ok(t2) = std::fs::read_to_string(&bak) {
                if let Ok(s) = serde_json::from_str::<AppSettings>(&t2) {
                    return (normalize_settings(s), Some(format!("设置文件损坏（{e}），已从备份恢复")));
                }
            }
            let s = normalize_settings(AppSettings::default());
            (s, Some(format!("设置文件损坏（{e}），已使用默认值；原文件保留在 {}", path.display())))
        }
    }
}

pub fn load_settings() -> (AppSettings, Option<String>) {
    load_settings_from(&settings_path())
}

pub fn save_settings_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| format!("序列化设置失败: {e}"))?;
    if path.exists() {
        let _ = std::fs::copy(path, path.with_extension("json.bak"));
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &text).map_err(|e| format!("写入设置失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换设置文件失败: {e}"))
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    save_settings_to(&settings_path(), settings)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn normalized(self) -> Self {
        let x1 = self.x.min(self.x + self.w);
        let y1 = self.y.min(self.y + self.h);
        let x2 = self.x.max(self.x + self.w);
        let y2 = self.y.max(self.y + self.h);
        let x1 = x1.clamp(0.0, 1.0);
        let y1 = y1.clamp(0.0, 1.0);
        let x2 = x2.clamp(0.0, 1.0);
        let y2 = y2.clamp(0.0, 1.0);
        Self { x: x1, y: y1, w: (x2 - x1).max(0.0), h: (y2 - y1).max(0.0) }
    }
    pub fn is_degenerate(self) -> bool {
        self.w < 0.01 || self.h < 0.01
    }
    pub fn to_bbox(self, img_w: u32, img_h: u32) -> BBox {
        let r = self.normalized();
        BBox {
            x: (r.x * img_w as f32) as f64,
            y: (r.y * img_h as f32) as f64,
            w: (r.w * img_w as f32) as f64,
            h: (r.h * img_h as f32) as f64,
            angle: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Region {
    pub id: String,
    pub rect: NormRect,
}

#[derive(Debug, Clone)]
pub struct PipelineBlock {
    pub id: String,
    pub region_id: Option<String>,
    pub bbox: BBox,
    pub text: String,
    pub status: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PipelineUnit {
    pub id: String,
    pub src: String,
    pub tgt: String,
    pub status: String,
    pub typeset_bbox: BBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrMode {
    #[default]
    Page,
    Selection,
}

#[derive(Debug, Clone)]
pub struct JobState {
    pub file_id: Option<String>,
    pub image_size: Option<(u32, u32)>,
    pub next_region: u64,
    pub regions: Vec<Region>,
    pub mode: OcrMode,
    pub blocks: Vec<PipelineBlock>,
    pub units: Vec<PipelineUnit>,
    pub mask_url: Option<String>,
    pub translated_preview: Option<PathBuf>,
    pub erased_preview: Option<PathBuf>,
    pub label: String,
    pub downloads: u64,
    pub rev: u64,
}

impl Default for JobState {
    fn default() -> Self {
        Self {
            file_id: None,
            image_size: None,
            next_region: 0,
            regions: Vec::new(),
            mode: OcrMode::Page,
            blocks: Vec::new(),
            units: Vec::new(),
            mask_url: None,
            translated_preview: None,
            erased_preview: None,
            label: "未翻译".to_string(),
            downloads: 0,
            rev: 0,
        }
    }
}

impl JobState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_work(&mut self) {
        self.next_region = 0;
        self.regions.clear();
        self.blocks.clear();
        self.units.clear();
        self.mask_url = None;
        self.translated_preview = None;
        self.erased_preview = None;
        self.label = "未翻译".to_string();
        self.downloads = 0;
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn has_work(&self) -> bool {
        !self.regions.is_empty()
            || !self.blocks.is_empty()
            || !self.units.is_empty()
            || self.mask_url.is_some()
            || self.translated_preview.is_some()
            || self.erased_preview.is_some()
    }

    pub fn unit_for(&self, block_id: &str) -> Option<&PipelineUnit> {
        self.units.iter().find(|u| u.id == block_id)
    }
}

pub const WORK_FILE_NAME: &str = ".trmanga-work.json";
pub const WORK_FILE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct WorkFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub saved_at_ms: u64,
    #[serde(default)]
    pub images: BTreeMap<String, ImageWork>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ImageWork {
    #[serde(default)]
    pub mtime_ms: u64,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mode: OcrMode,
    #[serde(default)]
    pub next_region: u64,
    #[serde(default)]
    pub regions: Vec<WorkRegion>,
    #[serde(default)]
    pub blocks: Vec<WorkBlock>,
    #[serde(default)]
    pub units: Vec<WorkUnit>,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkRegion {
    pub id: String,
    pub rect: NormRect,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkBlock {
    pub id: String,
    pub region_id: Option<String>,
    pub bbox: BBox,
    pub text: String,
    pub status: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkUnit {
    pub id: String,
    pub src: String,
    pub tgt: String,
    pub status: String,
    pub typeset_bbox: BBox,
}

pub fn work_file_path(root: &Path) -> PathBuf {
    root.join("translates").join(WORK_FILE_NAME)
}

pub fn load_work_file(root: &Path) -> Option<WorkFile> {
    let text = std::fs::read_to_string(work_file_path(root)).ok()?;
    let wf: WorkFile = serde_json::from_str(&text).ok()?;
    if wf.version > WORK_FILE_VERSION {
        return None;
    }
    Some(wf)
}

pub fn save_work_file(root: &Path, wf: &WorkFile) -> Result<(), String> {
    let path = work_file_path(root);
    let dir = path.parent().ok_or_else(|| "工作区路径无效".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("创建工作区目录失败: {e}"))?;
    let text = serde_json::to_string_pretty(wf).map_err(|e| format!("序列化工作区失败: {e}"))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &text).map_err(|e| format!("写入工作区失败: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("替换工作区文件失败: {e}"))
}

pub fn snapshot_work_file(_root: &Path, images: &[ImageEntry], jobs: &HashMap<PathBuf, JobState>) -> WorkFile {
    let mut images_out = BTreeMap::new();
    for img in images {
        let Some(job) = jobs.get(&img.path) else { continue };
        if !job.has_work() && job.mode == OcrMode::Page && job.next_region == 0 {
            continue;
        }
        let key = img.rel.to_string_lossy().replace('\\', "/");
        images_out.insert(
            key,
            ImageWork {
                mtime_ms: img.mtime_ms,
                size: img.size,
                mode: job.mode,
                next_region: job.next_region,
                regions: job.regions.iter().map(|r| WorkRegion { id: r.id.clone(), rect: r.rect }).collect(),
                blocks: job
                    .blocks
                    .iter()
                    .map(|b| WorkBlock {
                        id: b.id.clone(),
                        region_id: b.region_id.clone(),
                        bbox: b.bbox.clone(),
                        text: b.text.clone(),
                        status: b.status.clone(),
                        model: b.model.clone(),
                    })
                    .collect(),
                units: job
                    .units
                    .iter()
                    .map(|u| WorkUnit {
                        id: u.id.clone(),
                        src: u.src.clone(),
                        tgt: u.tgt.clone(),
                        status: u.status.clone(),
                        typeset_bbox: u.typeset_bbox.clone(),
                    })
                    .collect(),
                label: job.label.clone(),
            },
        );
    }
    let saved_at_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    WorkFile { version: WORK_FILE_VERSION, app: "TrManga".into(), saved_at_ms, images: images_out }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RestoreStats {
    pub restored: usize,
    pub skipped_changed: usize,
}

pub fn restore_jobs(
    jobs: &mut HashMap<PathBuf, JobState>,
    images: &[ImageEntry],
    wf: Option<&WorkFile>,
) -> RestoreStats {
    let mut stats = RestoreStats::default();
    let Some(wf) = wf else { return stats };
    for img in images {
        let key = img.rel.to_string_lossy().replace('\\', "/");
        let Some(iw) = wf.images.get(&key) else { continue };
        if iw.mtime_ms != img.mtime_ms || iw.size != img.size {
            stats.skipped_changed += 1;
            continue;
        }
        let job = JobState {
            mode: iw.mode,
            next_region: iw.next_region,
            label: iw.label.clone(),
            regions: iw.regions.iter().map(|r| Region { id: r.id.clone(), rect: r.rect }).collect(),
            blocks: iw
                .blocks
                .iter()
                .map(|b| PipelineBlock {
                    id: b.id.clone(),
                    region_id: b.region_id.clone(),
                    bbox: b.bbox.clone(),
                    text: b.text.clone(),
                    status: b.status.clone(),
                    model: b.model.clone(),
                })
                .collect(),
            units: iw
                .units
                .iter()
                .map(|u| PipelineUnit {
                    id: u.id.clone(),
                    src: u.src.clone(),
                    tgt: u.tgt.clone(),
                    status: u.status.clone(),
                    typeset_bbox: u.typeset_bbox.clone(),
                })
                .collect(),
            ..Default::default()
        };
        jobs.insert(img.path.clone(), job);
        stats.restored += 1;
    }
    stats
}

fn open_image_any(path: &Path) -> Result<image::DynamicImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("打开图片失败: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("识别图片格式失败: {e}"))?;
    reader.decode().map_err(|e| format!("解码图片失败: {e}"))
}

pub fn load_image_size(path: &Path) -> Option<(u32, u32)> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    reader.into_dimensions().ok()
}

pub struct PageImage {
    img: image::DynamicImage,
}

impl PageImage {
    pub fn open(path: &Path) -> Result<Self, String> {
        Ok(Self { img: open_image_any(path)? })
    }

    pub fn crop_png(&self, rect: NormRect) -> Result<(Vec<u8>, BBox), String> {
        crop_png_from(&self.img, rect)
    }

    pub fn fine_mask_png(&self, bboxes: &[BBox]) -> Result<Vec<u8>, String> {
        fine_mask_png_from(&self.img, bboxes)
    }
}

pub fn crop_image_bytes_and_bbox(path: &Path, rect: NormRect) -> Result<(Vec<u8>, BBox), String> {
    crop_png_from(&open_image_any(path)?, rect)
}

fn crop_png_from(img: &image::DynamicImage, rect: NormRect) -> Result<(Vec<u8>, BBox), String> {
    let rect = rect.normalized();
    if rect.is_degenerate() {
        return Err("选区过小".into());
    }
    let (w, h) = (img.width(), img.height());
    if w < 1 || h < 1 {
        return Err("图片尺寸无效".into());
    }
    let px = ((rect.x * w as f32).round() as i32).clamp(0, w as i32 - 1) as u32;
    let py = ((rect.y * h as f32).round() as i32).clamp(0, h as i32 - 1) as u32;
    let px2 = ((rect.x + rect.w) * w as f32).round() as i32;
    let py2 = ((rect.y + rect.h) * h as f32).round() as i32;
    let pw = (px2 - px as i32).clamp(1, w as i32 - px as i32) as u32;
    let ph = (py2 - py as i32).clamp(1, h as i32 - py as i32) as u32;
    let cropped = img.crop_imm(px, py, pw, ph);
    let mut buf = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut buf);
        cropped.write_to(&mut cursor, image::ImageFormat::Png).map_err(|e| format!("编码失败: {e}"))?;
    }
    let bbox = BBox { x: px as f64, y: py as f64, w: pw as f64, h: ph as f64, angle: None };
    Ok((buf, bbox))
}

fn otsu_threshold(hist: &[u32; 256], total: u64) -> u8 {
    if total == 0 {
        return 128;
    }
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let mut sum_b = 0.0;
    let mut w_b: u64 = 0;
    let mut max_var = -1.0;
    let mut thresh: u8 = 128;
    for (i, &count) in hist.iter().enumerate() {
        w_b += count as u64;
        if w_b == 0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0 {
            break;
        }
        sum_b += i as f64 * count as f64;
        let m_b = sum_b / w_b as f64;
        let m_f = (sum_all - sum_b) / w_f as f64;
        let var = w_b as f64 * w_f as f64 * (m_b - m_f) * (m_b - m_f);
        if var > max_var {
            max_var = var;
            thresh = i as u8;
        }
    }
    thresh
}

fn component_filter(raw: &[bool], rw: usize, rh: usize) -> Vec<bool> {
    let n = rw * rh;
    let mut labels = vec![0u32; n];
    let mut kept = vec![false; n];
    let mut next_label = 0u32;
    let mut stack: Vec<usize> = Vec::new();
    let mut comp: Vec<usize> = Vec::new();
    for start in 0..n {
        if !raw[start] || labels[start] != 0 {
            continue;
        }
        next_label += 1;
        labels[start] = next_label;
        stack.clear();
        comp.clear();
        stack.push(start);
        let mut area = 0usize;
        let mut minx = rw;
        let mut maxx = 0usize;
        let mut miny = rh;
        let mut maxy = 0usize;
        while let Some(idx) = stack.pop() {
            comp.push(idx);
            area += 1;
            let xx = idx % rw;
            let yy = idx / rw;
            if xx < minx {
                minx = xx;
            }
            if xx > maxx {
                maxx = xx;
            }
            if yy < miny {
                miny = yy;
            }
            if yy > maxy {
                maxy = yy;
            }
            let mut visit = |nb: usize| {
                if raw[nb] && labels[nb] == 0 {
                    labels[nb] = next_label;
                    stack.push(nb);
                }
            };
            if xx > 0 {
                visit(idx - 1);
            }
            if xx + 1 < rw {
                visit(idx + 1);
            }
            if yy > 0 {
                visit(idx - rw);
            }
            if yy + 1 < rh {
                visit(idx + rw);
            }
        }
        let bw = maxx - minx + 1;
        let bh = maxy - miny + 1;
        let frame_like = bw * 100 >= rw * 85 && bh * 100 >= rh * 85;
        let long_line = (bw * 100 >= rw * 95 && bh <= 3) || (bh * 100 >= rh * 95 && bw <= 3);
        if area >= 2 && !frame_like && !long_line {
            for idx in comp.iter() {
                kept[*idx] = true;
            }
        }
    }
    kept
}

fn dilate_square(mask: &[bool], rw: usize, rh: usize, rad: usize) -> Vec<bool> {
    if rad == 0 {
        return mask.to_vec();
    }
    let mut tmp = vec![false; rw * rh];
    for y in 0..rh {
        let row = y * rw;
        for x in 0..rw {
            if mask[row + x] {
                let x0 = x.saturating_sub(rad);
                let x1 = (x + rad).min(rw - 1);
                for xx in x0..=x1 {
                    tmp[row + xx] = true;
                }
            }
        }
    }
    let mut out = vec![false; rw * rh];
    for y in 0..rh {
        let row = y * rw;
        for x in 0..rw {
            if tmp[row + x] {
                let y0 = y.saturating_sub(rad);
                let y1 = (y + rad).min(rh - 1);
                for yy in y0..=y1 {
                    out[yy * rw + x] = true;
                }
            }
        }
    }
    out
}

enum ChosenMask {
    FillAll,
    Pixels(Vec<bool>),
    Skip,
}

fn choose_region_mask(
    primary: &[bool],
    p_n: usize,
    secondary: &[bool],
    s_n: usize,
    rw: usize,
    rh: usize,
) -> ChosenMask {
    let area = rw * rh;
    if p_n * 100 > area * 92 {
        return ChosenMask::FillAll;
    }
    if p_n >= 2 {
        let filtered = component_filter(primary, rw, rh);
        if filtered.iter().any(|&v| v) {
            return ChosenMask::Pixels(filtered);
        }
        return ChosenMask::Pixels(primary.to_vec());
    }
    if s_n * 100 > area * 92 {
        return ChosenMask::FillAll;
    }
    if s_n >= 2 {
        let filtered = component_filter(secondary, rw, rh);
        if filtered.iter().any(|&v| v) {
            return ChosenMask::Pixels(filtered);
        }
        return ChosenMask::Pixels(secondary.to_vec());
    }
    ChosenMask::Skip
}

pub fn build_fine_mask_png(image_path: &Path, bboxes: &[BBox]) -> Result<Vec<u8>, String> {
    fine_mask_png_from(&open_image_any(image_path)?, bboxes)
}

fn fine_mask_png_from(img: &image::DynamicImage, bboxes: &[BBox]) -> Result<Vec<u8>, String> {
    let rgb = img.to_rgb8();
    let (w, h) = (rgb.width(), rgb.height());
    if w == 0 || h == 0 {
        return Err("图片尺寸无效".into());
    }
    let w_us = w as usize;
    let mut gray = vec![0u8; w_us * h as usize];
    for (i, px) in rgb.pixels().enumerate() {
        let [r, g, b] = px.0;
        gray[i] = ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8;
    }
    let mut mask = vec![0u8; w_us * h as usize];
    let mut masked_any = 0usize;
    for bb in bboxes {
        if bb.w <= 0.0 || bb.h <= 0.0 {
            continue;
        }
        let x0 = bb.x.floor().max(0.0) as u32;
        let y0 = bb.y.floor().max(0.0) as u32;
        let x1 = ((bb.x + bb.w).ceil().max(0.0) as u32).min(w);
        let y1 = ((bb.y + bb.h).ceil().max(0.0) as u32).min(h);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let rw = (x1 - x0) as usize;
        let rh = (y1 - y0) as usize;
        let mut hist = [0u32; 256];
        for yy in y0..y1 {
            let row = yy as usize * w_us;
            for xx in x0..x1 {
                hist[gray[row + xx as usize] as usize] += 1;
            }
        }
        let total = (rw * rh) as u64;
        let min_g = hist.iter().position(|&c| c > 0).unwrap_or(0) as u8;
        let max_g = hist.iter().rposition(|&c| c > 0).unwrap_or(255) as u8;
        if max_g.saturating_sub(min_g) < 20 {
            continue;
        }
        let th = otsu_threshold(&hist, total);
        let mut acc: u64 = 0;
        let half = total / 2;
        let mut median = 0u8;
        for (i, &count) in hist.iter().enumerate() {
            acc += count as u64;
            if acc >= half {
                median = i as u8;
                break;
            }
        }
        let prefer_light = median < 110;
        let dark_cut = (th as u32).clamp(96, 200);
        let light_cut = (th as u32).max(80);
        let mut dark = vec![false; rw * rh];
        let mut light = vec![false; rw * rh];
        let mut dark_n = 0usize;
        let mut light_n = 0usize;
        for yy in 0..rh {
            let grow = (y0 as usize + yy) * w_us;
            let lrow = yy * rw;
            for xx in 0..rw {
                let g = gray[grow + (x0 as usize + xx)] as u32;
                if g < dark_cut {
                    dark[lrow + xx] = true;
                    dark_n += 1;
                } else if g > light_cut {
                    light[lrow + xx] = true;
                    light_n += 1;
                }
            }
        }
        let (p_mask, p_n, s_mask, s_n) =
            if prefer_light { (&light, light_n, &dark, dark_n) } else { (&dark, dark_n, &light, light_n) };
        let chosen = choose_region_mask(p_mask, p_n, s_mask, s_n, rw, rh);
        match chosen {
            ChosenMask::FillAll => {
                for yy in y0..y1 {
                    let row = yy as usize * w_us;
                    for xx in x0..x1 {
                        mask[row + xx as usize] = 255;
                    }
                }
                masked_any += rw * rh;
            }
            ChosenMask::Pixels(raw) => {
                let rad = (((rw.min(rh) as f32) * 0.015).round() as usize).clamp(2, 5);
                let dilated = dilate_square(&raw, rw, rh, rad);
                for yy in 0..rh {
                    let mrow = (y0 as usize + yy) * w_us;
                    let rrow = yy * rw;
                    for xx in 0..rw {
                        if dilated[rrow + xx] {
                            mask[mrow + (x0 as usize + xx)] = 255;
                            masked_any += 1;
                        }
                    }
                }
            }
            ChosenMask::Skip => {}
        }
    }
    if masked_any == 0 {
        return Err("抹字 mask 为空：选区内未检测到文字像素，请调整选区或检查图片".into());
    }
    let gray_img = image::GrayImage::from_raw(w, h, mask).ok_or_else(|| "构造 mask 图片失败".to_string())?;
    let mut buf = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut buf);
        gray_img.write_to(&mut cursor, image::ImageFormat::Png).map_err(|e| format!("编码 mask 失败: {e}"))?;
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("trmanga_test_{tag}_{nanos}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    static PREVIEW_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn unique_ids_dedupes_and_fills_empty() {
        let raw = vec!["b0".to_string(), "b0".to_string(), "".to_string(), "b2".to_string()];
        assert_eq!(unique_ids(&raw), vec!["b0", "b0-1", "b2", "b2-3"]);
        let ids = unique_ids(&["".to_string(), "".to_string()]);
        assert_eq!(ids, vec!["b0", "b1"]);
    }

    fn sample_work_job() -> JobState {
        let mut job = JobState::new();
        job.mode = OcrMode::Selection;
        job.next_region = 1;
        job.regions.push(Region { id: "r0".into(), rect: NormRect::new(0.1, 0.1, 0.2, 0.2) });
        job.blocks.push(PipelineBlock {
            id: "r0".into(),
            region_id: Some("r0".into()),
            bbox: BBox { x: 1.0, y: 2.0, w: 3.0, h: 4.0, angle: None },
            text: "原文".into(),
            status: "ok".into(),
            model: Some("m".into()),
        });
        job.units.push(PipelineUnit {
            id: "r0".into(),
            src: "原文".into(),
            tgt: "译文".into(),
            status: "edited".into(),
            typeset_bbox: BBox { x: 5.0, y: 6.0, w: 7.0, h: 8.0, angle: None },
        });
        job.label = "已修订".into();
        job
    }

    #[test]
    fn work_file_roundtrip_restores_jobs() {
        let root = tmpdir("work_roundtrip");
        std::fs::write(root.join("01.png"), b"a").unwrap();
        std::fs::write(root.join("02.png"), b"bb").unwrap();
        let images = scan_folder(&root);
        assert_eq!(images.len(), 2);
        let mut jobs: HashMap<PathBuf, JobState> = HashMap::new();
        for img in &images {
            jobs.insert(img.path.clone(), sample_work_job());
        }
        let wf = snapshot_work_file(&root, &images, &jobs);
        save_work_file(&root, &wf).unwrap();
        let loaded = load_work_file(&root).expect("work file");
        let mut restored: HashMap<PathBuf, JobState> = HashMap::new();
        let stats = restore_jobs(&mut restored, &images, Some(&loaded));
        assert_eq!(stats.restored, 2);
        assert_eq!(stats.skipped_changed, 0);
        for img in &images {
            let a = &jobs[&img.path];
            let b = &restored[&img.path];
            assert_eq!(a.mode, b.mode);
            assert_eq!(a.next_region, b.next_region);
            assert_eq!(a.label, b.label);
            assert_eq!(a.regions.len(), b.regions.len());
            assert_eq!(a.regions[0].id, b.regions[0].id);
            assert_eq!(a.regions[0].rect, b.regions[0].rect);
            assert_eq!(a.blocks.len(), b.blocks.len());
            assert_eq!(a.blocks[0].id, b.blocks[0].id);
            assert_eq!(a.blocks[0].region_id, b.blocks[0].region_id);
            assert_eq!(a.blocks[0].text, b.blocks[0].text);
            assert_eq!(a.blocks[0].status, b.blocks[0].status);
            assert_eq!(a.blocks[0].model, b.blocks[0].model);
            assert_eq!(a.blocks[0].bbox, b.blocks[0].bbox);
            assert_eq!(a.units.len(), b.units.len());
            assert_eq!(a.units[0].id, b.units[0].id);
            assert_eq!(a.units[0].src, b.units[0].src);
            assert_eq!(a.units[0].tgt, b.units[0].tgt);
            assert_eq!(a.units[0].status, b.units[0].status);
            assert_eq!(a.units[0].typeset_bbox, b.units[0].typeset_bbox);
        }
    }

    #[test]
    fn work_file_skips_changed_image() {
        let root = tmpdir("work_changed");
        std::fs::write(root.join("01.png"), b"a").unwrap();
        std::fs::write(root.join("02.png"), b"bb").unwrap();
        let images = scan_folder(&root);
        let mut jobs: HashMap<PathBuf, JobState> = HashMap::new();
        for img in &images {
            jobs.insert(img.path.clone(), sample_work_job());
        }
        let wf = snapshot_work_file(&root, &images, &jobs);
        save_work_file(&root, &wf).unwrap();
        std::fs::write(root.join("02.png"), b"bbbbbbbb").unwrap();
        let images2 = scan_folder(&root);
        let mut restored: HashMap<PathBuf, JobState> = HashMap::new();
        let stats = restore_jobs(&mut restored, &images2, load_work_file(&root).as_ref());
        assert_eq!(stats.restored, 1);
        assert_eq!(stats.skipped_changed, 1);
    }

    #[test]
    fn work_file_atomic_write_leaves_no_tmp() {
        let root = tmpdir("work_atomic");
        let wf =
            WorkFile { version: WORK_FILE_VERSION, app: "TrManga".into(), saved_at_ms: 0, images: BTreeMap::new() };
        save_work_file(&root, &wf).unwrap();
        assert!(!root.join("translates").join(".trmanga-work.tmp").exists());
        assert!(root.join("translates").join(".trmanga-work.json").exists());
    }

    #[test]
    fn work_file_rejects_future_version() {
        let root = tmpdir("work_version");
        std::fs::create_dir_all(root.join("translates")).unwrap();
        std::fs::write(work_file_path(&root), r#"{"version":999}"#).unwrap();
        assert!(load_work_file(&root).is_none());
    }

    #[test]
    fn translated_path_same_name_same_format() {
        let root = Path::new("manga/A");
        assert_eq!(
            translated_path_for(root, Path::new("manga/A/01.jpeg")),
            PathBuf::from("manga/A/translates/01.jpeg")
        );
        assert_eq!(
            translated_path_for(root, Path::new("manga/A/ch1/02.png")),
            PathBuf::from("manga/A/translates/ch1/02.png")
        );
    }

    #[test]
    fn sniff_ext_recognizes_containers() {
        assert_eq!(sniff_image_ext(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]), Some("png"));
        assert_eq!(sniff_image_ext(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]), Some("jpg"));
        assert_eq!(sniff_image_ext(b"RIFF____WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_image_ext(b"GIF89a"), Some("gif"));
        assert_eq!(sniff_image_ext(b"BM______"), Some("bmp"));
        assert_eq!(sniff_image_ext(b"not-an-image"), None);
    }

    #[test]
    fn scan_folder_finds_png_output_for_jpeg_original() {
        let root = tmpdir("scan_png_output");
        std::fs::write(root.join("01.jpeg"), b"orig").unwrap();
        std::fs::create_dir_all(root.join("translates")).unwrap();
        std::fs::write(root.join("translates").join("01.png"), b"out").unwrap();
        let images = scan_folder(&root);
        assert_eq!(images.len(), 1);
        assert!(images[0].has_translation);
        assert_eq!(images[0].translated_path.extension().and_then(|e| e.to_str()), Some("png"));
    }

    #[test]
    fn scan_top_level_only_skips_translates() {
        let root = tmpdir("scan");
        std::fs::write(root.join("01.jpeg"), b"x").unwrap();
        std::fs::write(root.join("note.txt"), b"x").unwrap();
        std::fs::create_dir_all(root.join("ch1")).unwrap();
        std::fs::write(root.join("ch1").join("02.PNG"), b"x").unwrap();
        std::fs::create_dir_all(root.join("translates")).unwrap();
        std::fs::write(root.join("translates").join("01.jpeg"), b"x").unwrap();
        let imgs = scan_folder(&root);
        let rels: Vec<String> = imgs.iter().map(|i| i.rel.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(rels, vec!["01.jpeg".to_string()]);
        assert!(imgs[0].has_translation);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_recursive_lists_subfolders_and_skips_translates() {
        let root = tmpdir("scan_recursive");
        std::fs::write(root.join("00.jpeg"), b"x").unwrap();
        std::fs::create_dir_all(root.join("ch1")).unwrap();
        std::fs::write(root.join("ch1").join("01.png"), b"x").unwrap();
        std::fs::create_dir_all(root.join("ch2")).unwrap();
        std::fs::write(root.join("ch2").join("02.png"), b"x").unwrap();
        std::fs::create_dir_all(root.join("translates").join("ch1")).unwrap();
        std::fs::write(root.join("translates").join("ch1").join("01.png"), b"out").unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join(".hidden").join("03.png"), b"x").unwrap();
        let imgs = scan_folder_recursive(&root, true);
        let rels: Vec<String> = imgs.iter().map(|i| i.rel.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(rels, vec!["00.jpeg".to_string(), "ch1/01.png".to_string(), "ch2/02.png".to_string()]);
        assert!(imgs[1].has_translation);
        let out = imgs[1].translated_path.to_string_lossy().replace('\\', "/");
        assert!(out.ends_with("/translates/ch1/01.png"), "unexpected output path: {out}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn glossary_parse() {
        let m = parse_glossary("ユグドラシル=世界树\n\nfoo=bar\nbadline\n=emptykey\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m.get("ユグドラシル").map(|s| s.as_str()), Some("世界树"));
    }

    #[test]
    fn cleanup_previews_removes_files_when_max_age_zero() {
        let _guard = PREVIEW_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join("trmanga_preview");
        std::fs::create_dir_all(&dir).unwrap();
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let file = dir.join(format!("trmanga_test_cleanup_{nanos}.png"));
        std::fs::write(&file, b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        cleanup_old_previews(std::time::Duration::from_millis(1));
        assert!(!file.exists());
    }

    #[test]
    fn preview_path_unique_and_writable() {
        let _guard = PREVIEW_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let orig = Path::new("01.jpeg");
        let p1 = write_preview(orig, "final", 1, b"PNG1").unwrap();
        let p2 = write_preview(orig, "final", 2, b"PNG2").unwrap();
        assert_ne!(p1, p2);
        assert_eq!(std::fs::read(&p1).unwrap(), b"PNG1");
        let _ = std::fs::remove_file(&p1);
        let _ = std::fs::remove_file(&p2);
    }

    #[test]
    fn normrect_to_bbox_and_normalize() {
        let r = NormRect::new(0.5, 0.5, -0.25, -0.25).normalized();
        assert!((r.x - 0.25).abs() < 1e-6 && (r.y - 0.25).abs() < 1e-6);
        assert!((r.w - 0.25).abs() < 1e-6 && (r.h - 0.25).abs() < 1e-6);
        let bb = r.to_bbox(400, 200);
        assert_eq!((bb.x, bb.y, bb.w, bb.h), (100.0, 50.0, 100.0, 50.0));
    }

    #[test]
    fn fine_mask_light_text_on_dark_box() {
        let dir = tmpdir("darkmask");
        let p = dir.join("dark.png");
        let mut im = image::RgbImage::from_pixel(120, 60, image::Rgb([20, 20, 20]));
        for y in 20..32 {
            for x in 20..44 {
                im.put_pixel(x, y, image::Rgb([245, 245, 245]));
            }
        }
        im.save(&p).unwrap();
        let bb = BBox { x: 15.0, y: 14.0, w: 38.0, h: 24.0, angle: None };
        let mask_png = build_fine_mask_png(&p, &[bb]).unwrap();
        let mask_img = image::load_from_memory(&mask_png).unwrap().to_luma8();
        assert!(mask_img.get_pixel(25, 25).0[0] > 127, "light text on dark box should be masked");
        assert_eq!(mask_img.get_pixel(5, 5).0[0], 0, "far outside should stay 0");
        assert_eq!(mask_img.get_pixel(110, 55).0[0], 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_selection_mask_is_error() {
        let dir = tmpdir("emptymask");
        let p = dir.join("blank.png");
        image::RgbImage::from_pixel(60, 40, image::Rgb([255, 255, 255])).save(&p).unwrap();
        let bb = BBox { x: 10.0, y: 10.0, w: 30.0, h: 20.0, angle: None };
        assert!(build_fine_mask_png(&p, &[bb]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_atomic_save_and_load() {
        let dir = tmpdir("settings_atomic");
        let path = dir.join("s.json");
        let s = AppSettings { ocr_model: "ocr-x".into(), ..Default::default() };
        save_settings_to(&path, &s).unwrap();
        let (loaded, warn) = load_settings_from(&path);
        assert!(warn.is_none());
        assert_eq!(loaded.ocr_model, "ocr-x");
        assert_eq!(loaded.server_url, s.server_url);
        assert!(!dir.join("s.json.tmp").exists());
        assert!(!dir.join("s.json.bak").exists());
        save_settings_to(&path, &s).unwrap();
        assert!(dir.join("s.json.bak").exists());
        assert!(!dir.join("s.json.tmp").exists());
    }

    #[test]
    fn settings_corrupt_falls_back_to_bak() {
        let dir = tmpdir("settings_bak");
        let path = dir.join("s.json");
        let first = AppSettings { ocr_model: "first".into(), ..Default::default() };
        save_settings_to(&path, &first).unwrap();
        let second = AppSettings { ocr_model: "second".into(), ..Default::default() };
        save_settings_to(&path, &second).unwrap();
        std::fs::write(&path, "{bad").unwrap();
        let (loaded, warn) = load_settings_from(&path);
        assert_eq!(loaded.ocr_model, "first");
        assert!(warn.is_some());
    }

    #[test]
    fn settings_corrupt_without_bak_keeps_file() {
        let dir = tmpdir("settings_nobak");
        let path = dir.join("s.json");
        std::fs::write(&path, "{bad").unwrap();
        let (loaded, warn) = load_settings_from(&path);
        assert_eq!(loaded.server_url, default_server_url());
        assert!(warn.is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{bad");
    }

    #[test]
    fn settings_json_roundtrip() {
        let s = AppSettings {
            server_url: "http://127.0.0.1:9000".into(),
            ocr_model: "hayai".into(),
            translator: "murasaki-4b".into(),
            profile: "acgn-ja-zh".into(),
            context: "ctx".into(),
            glossary: "A=B".into(),
            temperature: "0.5".into(),
            theme: "dark".into(),
            recursive_scan: false,
            force_save_layout: true,
            output_format: "jpeg".into(),
            output_quality: "80".into(),
            window: None,
        };
        let text = serde_json::to_string(&s).unwrap();
        let back: AppSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.server_url, s.server_url);
        assert_eq!(back.ocr_model, s.ocr_model);
        assert_eq!(back.translator, s.translator);
        assert_eq!(back.profile, s.profile);
        assert_eq!(back.context, s.context);
        assert_eq!(back.glossary, s.glossary);
        assert_eq!(back.temperature, s.temperature);
        assert_eq!(back.theme, s.theme);
        assert_eq!(back.recursive_scan, s.recursive_scan);
        assert_eq!(back.force_save_layout, s.force_save_layout);
        assert_eq!(back.output_format, s.output_format);
        assert_eq!(back.output_quality, s.output_quality);
        assert_eq!(back.window, s.window);
    }

    #[test]
    fn settings_output_defaults_and_normalization() {
        assert_eq!(AppSettings::default().output_format, "original");
        assert_eq!(AppSettings::default().output_quality, "95");
        let (loaded, warn) = load_settings_from(Path::new("nonexistent-trmanga-settings.json"));
        assert!(warn.is_none());
        assert_eq!(loaded.output_format, "original");
        assert_eq!(loaded.output_quality, "95");

        let dir = tmpdir("settings_output");
        let path = dir.join("s.json");
        std::fs::write(&path, r#"{"output_format":"webp","output_quality":"70"}"#).unwrap();
        let (s, _) = load_settings_from(&path);
        assert_eq!(s.output_format, "webp");
        assert_eq!(s.output_quality, "70");

        std::fs::write(&path, r#"{"output_format":"gif","output_quality":"999"}"#).unwrap();
        let (s, _) = load_settings_from(&path);
        assert_eq!(s.output_format, "original");
        assert_eq!(s.output_quality, "95");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crop_and_fine_mask_on_synthetic_image() {
        let dir = tmpdir("cropmask");
        let p = dir.join("syn.png");
        let mut im = image::RgbImage::from_pixel(100, 50, image::Rgb([255, 255, 255]));
        for y in 10..20 {
            for x in 10..30 {
                im.put_pixel(x, y, image::Rgb([0, 0, 0]));
            }
        }
        im.save(&p).unwrap();

        let rect = NormRect::new(0.10, 0.20, 0.20, 0.20);
        let (png, bb) = crop_image_bytes_and_bbox(&p, rect).unwrap();
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!((bb.x, bb.y, bb.w, bb.h), (10.0, 10.0, 20.0, 10.0));

        let mask_bb = BBox { x: 6.0, y: 6.0, w: 28.0, h: 18.0, angle: None };
        let mask_png = build_fine_mask_png(&p, &[mask_bb]).unwrap();
        let mask_img = image::load_from_memory(&mask_png).unwrap().to_luma8();
        assert_eq!(mask_img.dimensions(), (100, 50));
        assert!(mask_img.get_pixel(15, 15).0[0] > 127, "text pixel should be masked");
        assert_eq!(mask_img.get_pixel(80, 40).0[0], 0, "far outside should stay 0");
        assert!(mask_img.get_pixel(10, 10).0[0] > 127);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
