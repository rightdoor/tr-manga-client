//! Main view and stateless OCR -> translate -> render pipeline.
use crate::ui::{
    h_flex, micro_label, motion, radius, text, tooltip_content, v_flex, ActiveTheme as _, Button, Icon, Input,
    InputState, Label, Select, SelectEvent, SelectState, Textarea, Theme, ThemeMode,
};
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use tr_manga_client::api::{
    normalize_server_url, parse_output_quality, ApiClient, BBox, Capabilities, Health, RenderResult, DEFAULT_BASE,
    DEFAULT_OUTPUT_QUALITY,
};
use tr_manga_client::state::{
    build_fine_mask_png, cleanup_old_previews, load_image_size, load_settings, load_work_file, parse_glossary,
    restore_jobs, save_settings, save_work_file, scan_folder_recursive, snapshot_work_file, sniff_image_ext,
    unique_ids, write_preview, AppSettings, ImageEntry, JobState, NormRect, OcrMode, PageImage, PipelineBlock,
    PipelineUnit, Region, ViewMode, WindowRect, WorkFile, WORK_FILE_NAME,
};

mod pipeline;
use pipeline::*;

mod tasks;
use tasks::*;

mod sidebar;
use sidebar::*;

mod canvas;
use canvas::*;

mod detail;
use detail::*;

mod settings;
use settings::*;

mod chrome;

const TOPBAR_H: f32 = 40.0;
const CANVAS_TOPBAR_H: f32 = 40.0;
const STATUSBAR_H: f32 = 26.0;
const SIDEBAR_W: f32 = 264.0;
const DETAIL_W: f32 = 360.0;
const FIT_PAD: f32 = 24.0;
const MIN_REGION: f32 = 0.01;
const HANDLE_HIT: f32 = 9.0;
const MAX_ZOOM: f32 = 32.0;
const MAX_JOBS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmKind {
    UnloadAll,
    BatchTranslate,
    DirectTranslate,
    ClearRegions,
    SwitchMode(OcrMode),
    CloseApp,
}

pub struct DevOptions {
    pub initial_folder: Option<PathBuf>,
    pub auto_translate_model: Option<String>,
}

fn mode_label(mode: OcrMode) -> &'static str {
    match mode {
        OcrMode::Page => "整页",
        OcrMode::Selection => "选区",
    }
}

fn view_label(view: ViewMode) -> &'static str {
    match view {
        ViewMode::Original => "原图",
        ViewMode::Translated => "成图",
        ViewMode::Erased => "抹字底图",
    }
}

pub struct TrMangaView {
    api: ApiClient,
    server_connected: bool,
    server_detail: String,
    health: Option<Health>,
    capabilities: Option<Capabilities>,
    root_folder: Option<PathBuf>,
    images: Vec<ImageEntry>,
    selected: Option<usize>,
    view_mode: ViewMode,
    jobs: HashMap<PathBuf, JobState>,
    size_probe_inflight: std::collections::HashSet<PathBuf>,
    entries_cache: Option<(PathBuf, u64, Rc<Vec<EntryRowData>>)>,
    sidebar_cache: Option<(u64, Rc<Vec<PageRowData>>)>,
    image_filter: String,
    filter_input: Entity<InputState>,
    reduce_motion: bool,
    busy: Option<String>,
    status_text: String,
    confirm: Option<ConfirmKind>,
    confirm_batch_body: String,
    batch_checked: BTreeSet<usize>,
    batch_anchor: Option<usize>,
    pending_batch: Vec<PathBuf>,
    work_dirty: bool,
    work_dirty_at: Instant,
    close_confirmed: bool,
    ocr_select: Entity<SelectState<Vec<SharedString>>>,
    translator_select: Entity<SelectState<Vec<SharedString>>>,
    profile_select: Entity<SelectState<Vec<SharedString>>>,
    unload_select: Entity<SelectState<Vec<SharedString>>>,
    theme_select: Entity<SelectState<Vec<SharedString>>>,
    output_format_select: Entity<SelectState<Vec<SharedString>>>,
    ocr_model_items: Vec<SharedString>,
    translator_items: Vec<SharedString>,
    profile_items: Vec<SharedString>,
    unload_model_items: Vec<SharedString>,
    ocr_model_desired: String,
    translator_desired: String,
    profile_desired: String,
    theme_desired: String,
    ocr_model_items_dirty: bool,
    translator_items_dirty: bool,
    profile_items_dirty: bool,
    unload_items_dirty: bool,
    theme_items_dirty: bool,
    _subs: Vec<Subscription>,
    ocr_edit: Entity<InputState>,
    tgt_edit: Entity<InputState>,
    context_edit: Entity<InputState>,
    glossary_edit: Entity<InputState>,
    temperature_input: Entity<InputState>,
    output_quality_input: Entity<InputState>,
    server_url_input: Entity<InputState>,
    ocr_edit_pending: Option<String>,
    tgt_edit_pending: Option<String>,
    settings_inputs_dirty: bool,
    settings: AppSettings,
    settings_open: bool,
    settings_msg: Option<String>,
    settings_testing: bool,
    theme_pref: ThemePref,
    theme_pref_cell: Rc<Cell<ThemePref>>,
    selected_block: Option<String>,
    selected_unit: Option<String>,
    selected_region: Option<String>,
    detail_epoch: u64,
    drag: Option<DragState>,
    drag_current: Option<(f32, f32)>,
    zoom: f32,
    pan: (f32, f32),
    fit_mode: bool,
    wiper: bool,
    wiper_x: f32,
    show_boxes: bool,
    tasks_open: bool,
    next_task_id: u64,
    running_task: Option<u64>,
    task_entries: Vec<TaskEntry>,
    task_queue: VecDeque<TaskJob>,
    spawned_tasks: Vec<Task<()>>,
    focus_handle: FocusHandle,
    btn_focus: RefCell<HashMap<&'static str, FocusHandle>>,
    modal_return_focus: Option<FocusHandle>,
    image_scroll: UniformListScrollHandle,
    sidebar_open: bool,
    detail_open: bool,
    sidebar_motion: motion::SpringValue,
    detail_motion: motion::SpringValue,
    motion_gen: u64,
    last_motion_tick: Instant,
    kick_pending: bool,
    toast: Option<(String, Instant)>,
    toast_gen: u64,
    toast_primed: bool,
    last_status_seen: String,
    thumbnails: Vec<Option<Arc<RenderImage>>>,
    image_dims: Vec<Option<(u32, u32)>>,
    thumb_attempted: Vec<bool>,
    thumb_gen: u64,
    thumb_rev: u64,
    thumb_visible: Rc<Cell<(usize, usize)>>,
}

fn ss(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}

fn m_icon(path: &str) -> Icon {
    Icon::new(path)
}

fn modal_backdrop(id: &'static str, reduce_motion: bool) -> AnyElement {
    let el = div().absolute().inset_0().bg(rgb(0x000000));
    if reduce_motion {
        return el.opacity(0.55).into_any_element();
    }
    el.with_spring(id, SpringAnimation::new(motion::SNAPPY).to(true).from(false), |el, phase| {
        el.opacity(phase.0.clamp(0.0, 1.0) * 0.55)
    })
    .into_any_element()
}

fn modal_pop(id: &'static str, el: Div, reduce_motion: bool) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_spring(id, SpringAnimation::new(motion::MODAL).to(true).from(false), |el, phase| {
        let p = phase.0;
        el.opacity(p.clamp(0.0, 1.0)).mt(px(22.0 * (1.0 - p)))
    })
    .into_any_element()
}

fn async_set(view: &WeakEntity<TrMangaView>, cx: &mut AsyncWindowContext, text: String, busy: Option<String>) {
    let _ = view.update(cx, |this, cx| {
        this.status_text = text;
        this.busy = busy;
        cx.notify();
    });
}

fn truncate_str(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn replace_preview(slot: &mut Option<PathBuf>, new: Option<PathBuf>) {
    if let Some(old) = slot.take() {
        if new.as_ref() != Some(&old) {
            let _ = std::fs::remove_file(old);
        }
    }
    *slot = new;
}

const TASK_CANCELLED: &str = "已取消";

impl TrMangaView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, dev: DevOptions) -> Self {
        let (settings, settings_warn) = load_settings();
        let api = ApiClient::new(&settings.server_url);
        let focus_handle = cx.focus_handle();
        let image_scroll = UniformListScrollHandle::new();
        let empty_items: Vec<SharedString> = Vec::new();
        let ocr_select = cx.new(|cx| SelectState::new(empty_items.clone(), None, window, cx));
        let translator_select = cx.new(|cx| SelectState::new(empty_items.clone(), None, window, cx));
        let profile_select = cx.new(|cx| SelectState::new(empty_items.clone(), None, window, cx));
        let unload_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let theme_items: Vec<SharedString> = THEME_LABELS.iter().map(|s| ss(s)).collect();
        let theme_select = cx.new(|cx| SelectState::new(theme_items, None, window, cx));
        let output_format_items: Vec<SharedString> = OUTPUT_FORMAT_LABELS.iter().map(|s| ss(s)).collect();
        let output_format_initial = ss(output_format_label(&settings.output_format));
        let output_format_select =
            cx.new(|cx| SelectState::new(output_format_items, Some(output_format_initial), window, cx));
        let sub_ocr =
            cx.subscribe_in(&ocr_select, window, |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            });
        let sub_tr = cx.subscribe_in(
            &translator_select,
            window,
            |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            },
        );
        let sub_pr =
            cx.subscribe_in(&profile_select, window, |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            });
        let sub_un =
            cx.subscribe_in(&unload_select, window, |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            });
        let sub_theme =
            cx.subscribe_in(&theme_select, window, |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            });
        let sub_output_format = cx.subscribe_in(
            &output_format_select,
            window,
            |_this, _s, _event: &SelectEvent<Vec<SharedString>>, _w, cx| {
                cx.notify();
            },
        );

        let ocr_edit = cx.new(|cx| InputState::new(window, cx).placeholder("选择 OCR 条目后在此修订日文原文"));
        let tgt_edit = cx.new(|cx| InputState::new(window, cx).placeholder("选择翻译条目后在此修订译文"));
        let context_edit = cx.new(|cx| {
            InputState::textarea(window, cx)
                .placeholder("上下文（如：校园漫画，主角语气活泼）")
                .default_value(settings.context.clone())
        });
        let glossary_edit = cx.new(|cx| {
            InputState::textarea(window, cx)
                .placeholder("术语表：每行一条，格式 原文=译文（如 ユグドラシル=世界树）")
                .default_value(settings.glossary.clone())
        });
        let temperature_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.temperature.clone()).placeholder("温度（0-2，默认 0.3）")
        });
        let output_quality_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.output_quality.clone())
                .placeholder("质量（1-95，默认 95）")
        });
        let server_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.server_url.clone())
                .placeholder("服务端地址，如 http://127.0.0.1:8080")
        });
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("过滤文件名 / 章节"));
        let sub_filter = cx.observe_in(&filter_input, window, |this, state, _w, cx| {
            this.image_filter = state.read(cx).value().to_string();
            this.sidebar_cache = None;
            cx.notify();
        });

        let theme_pref = ThemePref::from_key(&settings.theme);
        let theme_pref_cell = Rc::new(Cell::new(theme_pref));
        let pref_for_cb = theme_pref_cell.clone();
        let appearance_sub = window.observe_window_appearance(move |window, cx| {
            if pref_for_cb.get() == ThemePref::System {
                apply_theme_effective(ThemePref::System, Some(window), cx);
            }
        });

        let mut view = Self {
            api,
            server_connected: false,
            server_detail: "服务端未连接".to_string(),
            health: None,
            capabilities: None,
            root_folder: None,
            images: Vec::new(),
            selected: None,
            view_mode: ViewMode::Original,
            jobs: HashMap::new(),
            size_probe_inflight: std::collections::HashSet::new(),
            entries_cache: None,
            sidebar_cache: None,
            image_filter: String::new(),
            filter_input,
            reduce_motion: cx.reduce_motion(),
            busy: None,
            status_text: settings_warn.clone().unwrap_or_else(|| "点击“打开文件夹”选择图片文件夹".to_string()),
            confirm: None,
            confirm_batch_body: String::new(),
            batch_checked: BTreeSet::new(),
            batch_anchor: None,
            pending_batch: Vec::new(),
            work_dirty: false,
            work_dirty_at: Instant::now(),
            close_confirmed: false,
            ocr_select,
            translator_select,
            profile_select,
            unload_select,
            theme_select,
            output_format_select,
            ocr_model_items: Vec::new(),
            translator_items: Vec::new(),
            profile_items: Vec::new(),
            unload_model_items: Vec::new(),
            ocr_model_desired: settings.ocr_model.clone(),
            translator_desired: settings.translator.clone(),
            profile_desired: settings.profile.clone(),
            theme_desired: theme_pref.label().to_string(),
            ocr_model_items_dirty: false,
            translator_items_dirty: false,
            profile_items_dirty: false,
            unload_items_dirty: false,
            theme_items_dirty: true,
            _subs: vec![sub_ocr, sub_tr, sub_pr, sub_un, sub_theme, sub_output_format, sub_filter, appearance_sub],
            ocr_edit,
            tgt_edit,
            context_edit,
            glossary_edit,
            temperature_input,
            output_quality_input,
            server_url_input,
            ocr_edit_pending: None,
            tgt_edit_pending: None,
            settings_inputs_dirty: false,
            settings,
            settings_open: false,
            settings_msg: None,
            settings_testing: false,
            theme_pref,
            theme_pref_cell,
            selected_block: None,
            selected_unit: None,
            selected_region: None,
            detail_epoch: 0,
            drag: None,
            drag_current: None,
            zoom: 1.0,
            pan: (0.0, 0.0),
            fit_mode: true,
            wiper: false,
            wiper_x: 0.5,
            show_boxes: false,
            tasks_open: false,
            next_task_id: 0,
            running_task: None,
            task_entries: Vec::new(),
            task_queue: VecDeque::new(),
            spawned_tasks: Vec::new(),
            focus_handle,
            btn_focus: RefCell::new(HashMap::new()),
            modal_return_focus: None,
            image_scroll,
            sidebar_open: true,
            detail_open: true,
            sidebar_motion: motion::SpringValue::new(1.0, motion::JELLY),
            detail_motion: motion::SpringValue::new(1.0, motion::JELLY),
            motion_gen: 0,
            last_motion_tick: Instant::now(),
            kick_pending: false,
            toast: None,
            toast_gen: 0,
            toast_primed: false,
            last_status_seen: String::new(),
            thumbnails: Vec::new(),
            image_dims: Vec::new(),
            thumb_attempted: Vec::new(),
            thumb_gen: 0,
            thumb_rev: 0,
            thumb_visible: Rc::new(Cell::new((0, 0))),
        };

        apply_theme_effective(theme_pref, Some(window), cx);
        window.focus(&view.focus_handle, cx);
        let focus_task = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = view.update_in(cx, |this, window, cx| {
                if window.focused(cx).is_none() {
                    window.focus(&this.focus_handle, cx);
                }
            });
        });
        view.spawned_tasks.push(focus_task);

        if let Some(folder) = &dev.initial_folder {
            view.set_root_folder(folder.clone());
            view.spawn_thumbnail_pump(window, cx);
            view.ensure_size_requested(window, cx);
        }
        view.refresh_server(window, cx);
        if dev.auto_translate_model.is_some() {
            let task = cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(Duration::from_millis(1200)).await;
                let _ = view.update_in(cx, |this, window, cx| {
                    if let Some(entry) = this.cur_entry() {
                        if entry.has_translation {
                            this.view_mode = ViewMode::Translated;
                            this.status_text = format!("已显示成图：{}", entry.translated_path.display());
                        } else {
                            this.run_translate(window, cx, false);
                            return;
                        }
                    }
                    cx.notify();
                });
            });
            view.spawned_tasks.push(task);
        }
        view.spawn_work_saver(window, cx);
        cx.background_executor().spawn(async move { cleanup_old_previews(Duration::from_secs(24 * 3600)) }).detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(&*cx, move |window, cx| {
            let Some(view) = weak.upgrade() else { return true };
            view.update(cx, |this, cx| {
                this.save_window_bounds(window);
                if this.close_confirmed || !this.has_any_work() {
                    return true;
                }
                let err = this.flush_work_save_sync().err();
                let n = this.jobs.values().filter(|j| j.has_work()).count();
                this.confirm = Some(ConfirmKind::CloseApp);
                this.confirm_batch_body = match err {
                    Some(e) => {
                        format!("有 {n} 张图片的工作区修订，但自动保存失败（{e}）。仍要关闭吗？未保存的修订会丢失。")
                    }
                    None => {
                        format!("有 {n} 张图片的工作区修订，已写入 translates/{WORK_FILE_NAME}。确定关闭 TrManga？")
                    }
                };
                cx.notify();
                false
            })
        });
        view
    }

    fn cur_entry(&self) -> Option<ImageEntry> {
        self.selected.and_then(|i| self.images.get(i).cloned())
    }

    fn cur_job(&self) -> Option<&JobState> {
        let e = self.cur_entry()?;
        self.jobs.get(&e.path)
    }

    fn job_mut_for(&mut self, path: &Path) -> &mut JobState {
        self.jobs.entry(path.to_path_buf()).or_default()
    }

    fn touch_job(&mut self, path: &Path) {
        if let Some(j) = self.jobs.get_mut(path) {
            j.rev = j.rev.wrapping_add(1);
        }
        self.mark_work_dirty();
    }

    fn mark_work_dirty(&mut self) {
        self.work_dirty = true;
        self.work_dirty_at = Instant::now();
    }

    fn save_window_bounds(&mut self, window: &Window) {
        let WindowBounds::Windowed(bounds) = window.window_bounds() else {
            return;
        };
        self.settings.window = Some(WindowRect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            w: f32::from(bounds.size.width),
            h: f32::from(bounds.size.height),
        });
        let _ = save_settings(&self.settings);
    }

    fn drop_job_previews(job: &mut JobState) {
        for slot in [&mut job.translated_preview, &mut job.erased_preview] {
            if let Some(p) = slot.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn has_any_work(&self) -> bool {
        self.jobs.values().any(|j| j.has_work())
    }

    fn flush_work_save_sync(&mut self) -> Result<(), String> {
        let Some(root) = self.root_folder.clone() else { return Ok(()) };
        if !self.work_dirty {
            return Ok(());
        }
        let wf = snapshot_work_file(&root, &self.images, &self.jobs);
        let res = save_work_file(&root, &wf);
        if res.is_ok() {
            self.work_dirty = false;
        }
        res
    }

    fn spawn_work_saver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |view, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let pending = view
                .update(cx, |this, _| {
                    if !this.work_dirty || this.work_dirty_at.elapsed() < Duration::from_millis(900) {
                        return None;
                    }
                    let root = this.root_folder.clone()?;
                    this.work_dirty = false;
                    Some((root.clone(), snapshot_work_file(&root, &this.images, &this.jobs)))
                })
                .ok()
                .flatten();
            if let Some((root, wf)) = pending {
                let res = cx.background_executor().spawn(async move { save_work_file(&root, &wf) }).await;
                if let Err(e) = res {
                    let _ = view.update(cx, |this, cx| {
                        this.work_dirty = true;
                        this.status_text = format!("工作区自动保存失败：{e}");
                        cx.notify();
                    });
                }
            }
        });
        self.spawned_tasks.push(task);
    }

    fn region_count(&self) -> usize {
        self.cur_job().map(|j| j.regions.len()).unwrap_or(0)
    }

    fn selected_value(sel: &Entity<SelectState<Vec<SharedString>>>, cx: &App) -> String {
        sel.read(cx).selected_value().map(|v| v.to_string()).unwrap_or_default()
    }

    fn input_value(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn textarea_value(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    fn pipeline_settings(&self, cx: &App) -> PipelineSettings {
        let context = Self::textarea_value(&self.context_edit, cx);
        let glossary_text = Self::textarea_value(&self.glossary_edit, cx);
        let glossary = parse_glossary(&glossary_text);
        let temp_text = Self::input_value(&self.temperature_input, cx);
        let temperature: f64 = temp_text.trim().parse().unwrap_or(0.3);
        let fmt_label = Self::selected_value(&self.output_format_select, cx);
        let output_format = output_format_key(&fmt_label).to_string();
        let quality_raw = Self::input_value(&self.output_quality_input, cx);
        let quality = parse_output_quality(&quality_raw).unwrap_or(DEFAULT_OUTPUT_QUALITY);
        PipelineSettings {
            ocr_model: self.selected_ocr_model(cx),
            tx_model: self.selected_translator(cx),
            profile: self.selected_profile(cx),
            context,
            glossary,
            temperature,
            output_format,
            quality,
        }
    }

    fn request_image_size(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.jobs.get(path).and_then(|j| j.image_size).is_some() {
            return;
        }
        if self.size_probe_inflight.contains(path) {
            return;
        }
        self.size_probe_inflight.insert(path.to_path_buf());
        let path = path.to_path_buf();
        let p = path.clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            let sz = cx.background_executor().spawn(async move { load_image_size(&p) }).await;
            let _ = view.update(cx, |this, cx| {
                this.size_probe_inflight.remove(&path);
                if let Some(sz) = sz {
                    this.job_mut_for(&path).image_size = Some(sz);
                    cx.notify();
                }
            });
        });
        self.spawned_tasks.push(task);
    }

    fn ensure_size_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.cur_entry() {
            self.request_image_size(&e.path, window, cx);
        }
    }

    fn set_root_folder(&mut self, folder: PathBuf) {
        let images = scan_folder_recursive(&folder, self.settings.recursive_scan);
        let work = load_work_file(&folder);
        self.set_root_folder_with_images(folder, images, work);
    }

    fn set_root_folder_with_images(&mut self, folder: PathBuf, images: Vec<ImageEntry>, work: Option<WorkFile>) {
        self.entries_cache = None;
        self.sidebar_cache = None;
        if self.root_folder.as_ref().map(|r| r != &folder).unwrap_or(false) {
            let _ = self.flush_work_save_sync();
        }
        let new_paths: std::collections::HashSet<PathBuf> = images.iter().map(|e| e.path.clone()).collect();
        self.jobs.retain(|p, job| {
            if new_paths.contains(p) {
                true
            } else {
                Self::drop_job_previews(job);
                false
            }
        });
        self.batch_checked.clear();
        self.batch_anchor = None;
        self.pending_batch.clear();
        self.images = images;
        self.root_folder = Some(folder.clone());
        self.selected = if self.images.is_empty() { None } else { Some(0) };
        self.view_mode = ViewMode::Original;
        self.selected_block = None;
        self.selected_unit = None;
        self.selected_region = None;
        self.ocr_edit_pending = Some(String::new());
        self.tgt_edit_pending = Some(String::new());
        self.drag = None;
        self.drag_current = None;
        self.wiper = false;
        self.fit_mode = true;
        self.pan = (0.0, 0.0);
        self.status_text = format!("已打开 {}，共 {} 张图片", folder.display(), self.images.len());
        if self.images.is_empty() {
            self.status_text.push_str("（未找到图片文件）");
        }
        let stats = restore_jobs(&mut self.jobs, &self.images, work.as_ref());
        if stats.restored > 0 || stats.skipped_changed > 0 {
            self.status_text.push_str(&format!("；已恢复 {} 张工作区", stats.restored));
            if stats.skipped_changed > 0 {
                self.status_text.push_str(&format!("（{} 张因原图变化未恢复）", stats.skipped_changed));
            }
        }
    }

    fn select_image(&mut self, idx: usize) {
        if idx >= self.images.len() {
            return;
        }
        self.selected = Some(idx);
        self.view_mode = ViewMode::Original;
        self.selected_block = None;
        self.selected_unit = None;
        self.selected_region = None;
        self.ocr_edit_pending = Some(String::new());
        self.tgt_edit_pending = Some(String::new());
        self.drag = None;
        self.drag_current = None;
        self.wiper = false;
        self.fit_mode = true;
        self.pan = (0.0, 0.0);
        let path = self.images[idx].path.clone();
        let (blk, unit) = {
            let job = self.jobs.entry(path.clone()).or_default();
            (
                job.blocks.first().map(|b| (b.id.clone(), b.text.clone())),
                job.units.first().map(|u| (u.id.clone(), u.tgt.clone())),
            )
        };
        self.selected = Some(idx);
        if let Some((id, text)) = blk {
            self.selected_block = Some(id);
            self.ocr_edit_pending = Some(text);
        }
        if let Some((id, tgt)) = unit {
            self.selected_unit = Some(id);
            self.tgt_edit_pending = Some(tgt);
        }
        self.status_text = format!("已选择 {}", self.images[idx].rel.display());
        if self.jobs.len() > MAX_JOBS {
            let drop_n = self.jobs.len() - 96;
            let victims: Vec<PathBuf> =
                self.jobs.iter().filter(|(_, j)| !j.has_work()).map(|(p, _)| p.clone()).take(drop_n).collect();
            for p in victims {
                if let Some(mut job) = self.jobs.remove(&p) {
                    Self::drop_job_previews(&mut job);
                }
            }
        }
    }

    fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择漫画图片文件夹".into()),
        });
        let recursive = self.settings.recursive_scan;
        let task = cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    let p_disp = p.display().to_string();
                    let _ = view.update(cx, |this, cx| {
                        this.status_text = format!("正在读取目录 {p_disp} ...");
                        cx.notify();
                    });
                    let p2 = p.clone();
                    let (images, work) = cx
                        .background_executor()
                        .spawn(async move { (scan_folder_recursive(&p2, recursive), load_work_file(&p2)) })
                        .await;
                    let _ = view.update_in(cx, |this, window, cx| {
                        this.set_root_folder_with_images(p, images, work);
                        this.ensure_size_requested(window, cx);
                        this.spawn_thumbnail_pump(window, cx);
                        cx.notify();
                    });
                }
            }
        });
        self.spawned_tasks.push(task);
    }

    fn refresh_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root_folder.clone() else {
            self.status_text = "请先打开文件夹".to_string();
            cx.notify();
            return;
        };
        let recursive = self.settings.recursive_scan;
        let task = cx.spawn_in(window, async move |view, cx| {
            let images = cx.background_executor().spawn(async move { scan_folder_recursive(&root, recursive) }).await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.apply_folder_refresh(images, window, cx);
            });
        });
        self.spawned_tasks.push(task);
    }

    fn apply_folder_refresh(&mut self, images: Vec<ImageEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let prev_path = self.selected.and_then(|i| self.images.get(i)).map(|e| e.path.clone());
        let new_paths: std::collections::HashSet<PathBuf> = images.iter().map(|e| e.path.clone()).collect();
        self.jobs.retain(|p, job| {
            if new_paths.contains(p) {
                true
            } else {
                Self::drop_job_previews(job);
                false
            }
        });
        self.entries_cache = None;
        self.sidebar_cache = None;
        self.batch_checked.clear();
        self.batch_anchor = None;
        self.images = images;
        self.selected = match prev_path {
            Some(p) => self.images.iter().position(|e| e.path == p),
            None => None,
        }
        .or(if self.images.is_empty() { None } else { Some(0) });
        self.status_text = format!("已刷新，共 {} 张图片", self.images.len());
        self.ensure_size_requested(window, cx);
        self.spawn_thumbnail_pump(window, cx);
        cx.notify();
    }

    fn sync_panels(&mut self) {
        self.sidebar_motion.set_target(if self.sidebar_open { 1.0 } else { 0.0 });
        self.detail_motion.set_target(if self.detail_open { 1.0 } else { 0.0 });
    }

    fn kick_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            self.sidebar_motion.snap();
            self.detail_motion.snap();
            return;
        }
        self.motion_gen = self.motion_gen.wrapping_add(1);
        let generation = self.motion_gen;
        self.last_motion_tick = Instant::now();
        let task = cx.spawn_in(window, async move |view, cx| {
            for _ in 0..45 {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let keep_going = view
                    .update_in(cx, |this, _window, cx| {
                        if this.motion_gen != generation {
                            return false;
                        }
                        let now = Instant::now();
                        let dt = (now - this.last_motion_tick).as_secs_f32().clamp(0.001, 0.05);
                        this.last_motion_tick = now;
                        this.sidebar_motion.advance(dt);
                        this.detail_motion.advance(dt);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });
        task.detach();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        self.sync_panels();
        self.kick_pending = true;
        cx.notify();
    }

    fn toggle_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_open = !self.detail_open;
        self.sync_panels();
        self.kick_pending = true;
        cx.notify();
    }

    fn step_image(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cur) = self.selected else { return };
        let n = self.images.len();
        if n == 0 {
            return;
        }
        let next = (cur as isize + delta).clamp(0, n as isize - 1) as usize;
        if next != cur {
            self.select_image(next);
            self.ensure_size_requested(window, cx);
            self.image_scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        }
    }

    fn global_shortcuts_enabled(&self, window: &Window, cx: &App) -> bool {
        match window.focused(cx) {
            None => true,
            Some(h) => h == self.focus_handle,
        }
    }

    fn focus_for(&self, id: &'static str, cx: &App) -> FocusHandle {
        if let Some(h) = self.btn_focus.borrow().get(id) {
            return h.clone();
        }
        let h = cx.focus_handle();
        self.btn_focus.borrow_mut().insert(id, h.clone());
        h
    }

    fn modal_focus_order(&self, cx: &App) -> Vec<FocusHandle> {
        if self.confirm.is_some() {
            return vec![self.focus_for("confirm-no", cx), self.focus_for("confirm-yes", cx)];
        }
        if self.settings_open {
            return vec![
                self.server_url_input.focus_handle(cx),
                self.focus_for("settings-test", cx),
                self.theme_select.focus_handle(cx),
                self.focus_for("settings-recursive", cx),
                self.focus_for("settings-force-save", cx),
                self.output_format_select.focus_handle(cx),
                self.output_quality_input.focus_handle(cx),
                self.translator_select.focus_handle(cx),
                self.profile_select.focus_handle(cx),
                self.temperature_input.focus_handle(cx),
                self.context_edit.focus_handle(cx),
                self.glossary_edit.focus_handle(cx),
                self.ocr_select.focus_handle(cx),
                self.unload_select.focus_handle(cx),
                self.focus_for("settings-unload-selected", cx),
                self.focus_for("settings-unload-all", cx),
                self.focus_for("settings-refresh", cx),
                self.focus_for("settings-cancel", cx),
                self.focus_for("settings-save", cx),
                self.focus_for("settings-close-x", cx),
            ];
        }
        if self.tasks_open {
            return vec![self.focus_for("tasks-stop-queue", cx), self.focus_for("tasks-close", cx)];
        }
        Vec::new()
    }

    fn focus_step_modal(&mut self, dir: i32, window: &mut Window, cx: &mut Context<Self>) {
        let order = self.modal_focus_order(cx);
        if order.is_empty() {
            return;
        }
        let current = window.focused(cx);
        let idx = order.iter().position(|h| Some(h) == current.as_ref());
        let next = match idx {
            Some(i) => ((i as i32 + dir).rem_euclid(order.len() as i32)) as usize,
            None => 0,
        };
        window.focus(&order[next], cx);
        cx.notify();
    }

    fn enter_modal(&mut self, window: &mut Window, cx: &mut App) {
        self.modal_return_focus = window.focused(cx);
        let order = self.modal_focus_order(cx);
        if let Some(h) = order.first() {
            window.focus(h, cx);
        }
    }

    fn leave_modal(&mut self, window: &mut Window, cx: &mut App) {
        let target = self.modal_return_focus.take().unwrap_or_else(|| self.focus_handle.clone());
        window.focus(&target, cx);
    }

    fn open_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tasks_open = true;
        self.enter_modal(window, cx);
        cx.notify();
    }

    fn open_confirm(&mut self, kind: ConfirmKind, body: String, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm = Some(kind);
        self.confirm_batch_body = body;
        self.enter_modal(window, cx);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.kick_pending = true;
            if self.confirm.is_some() {
                self.confirm = None;
                self.pending_batch.clear();
                self.leave_modal(window, cx);
            } else if self.settings_open {
                self.settings_open = false;
                self.leave_modal(window, cx);
            } else if self.tasks_open {
                self.tasks_open = false;
                self.leave_modal(window, cx);
            } else if !self.global_shortcuts_enabled(window, cx) {
                window.focus(&self.focus_handle, cx);
                cx.notify();
                return;
            } else {
                self.drag = None;
                self.drag_current = None;
            }
            cx.notify();
            return;
        }
        let m = &event.keystroke.modifiers;
        if key == "tab" {
            if self.confirm.is_some() || self.settings_open || self.tasks_open {
                self.focus_step_modal(if m.shift { -1 } else { 1 }, window, cx);
            } else if m.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.confirm.is_some() || self.settings_open || self.tasks_open {
            return;
        }
        if !self.global_shortcuts_enabled(window, cx) {
            return;
        }
        if m.control || m.alt || m.platform {
            return;
        }
        if matches!(key, "left" | "pageup" | "right" | "pagedown" | "space" | "delete" | "0" | "=" | "+" | "-") {
            self.kick_pending = true;
        }
        match key {
            "left" | "pageup" => self.step_image(-1, window, cx),
            "right" | "pagedown" | "space" => self.step_image(1, window, cx),
            "delete" => {
                if let Some(id) = self.selected_region.clone() {
                    self.remove_region(&id, cx);
                }
            }
            "0" => self.reset_fit(cx),
            "=" | "+" => self.zoom_step(1.2, window, cx),
            "-" => self.zoom_step(1.0 / 1.2, window, cx),
            _ => {}
        }
    }

    fn translated_view_path(&self, entry: &ImageEntry, job: Option<&JobState>) -> Option<PathBuf> {
        if let Some(p) = job.and_then(|j| j.translated_preview.clone()) {
            return Some(p);
        }
        if entry.has_translation && entry.translated_path.exists() {
            return Some(entry.translated_path.clone());
        }
        None
    }

    fn erased_view_path(&self, job: Option<&JobState>) -> Option<PathBuf> {
        job.and_then(|j| j.erased_preview.clone())
    }

    fn has_final_for_current(&self) -> bool {
        let Some(entry) = self.cur_entry() else { return false };
        let job = self.cur_job();
        self.translated_view_path(&entry, job).is_some()
    }
}

impl Render for TrMangaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.kick_pending {
            self.kick_pending = false;
            self.kick_motion(window, cx);
        }
        self.maybe_toast(window, cx);
        if self.ocr_model_items_dirty {
            self.ocr_model_items_dirty = false;
            let items = self.ocr_model_items.clone();
            let desired = SharedString::from(self.ocr_model_desired.clone());
            let sel = self.ocr_select.clone();
            sel.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                if !desired.is_empty() {
                    s.set_selected_value(&desired, window, cx);
                }
            });
        }
        if self.translator_items_dirty {
            self.translator_items_dirty = false;
            let items = self.translator_items.clone();
            let desired = SharedString::from(self.translator_desired.clone());
            let sel = self.translator_select.clone();
            sel.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                if !desired.is_empty() {
                    s.set_selected_value(&desired, window, cx);
                }
            });
        }
        if self.profile_items_dirty {
            self.profile_items_dirty = false;
            let items = self.profile_items.clone();
            let desired = SharedString::from(self.profile_desired.clone());
            let sel = self.profile_select.clone();
            sel.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                if !desired.is_empty() {
                    s.set_selected_value(&desired, window, cx);
                }
            });
        }
        if self.unload_items_dirty {
            self.unload_items_dirty = false;
            let items = self.unload_model_items.clone();
            let sel = self.unload_select.clone();
            sel.update(cx, |s, cx| {
                s.set_items(items, window, cx);
            });
        }
        if self.theme_items_dirty {
            self.theme_items_dirty = false;
            let items: Vec<SharedString> = THEME_LABELS.iter().map(|s| ss(s)).collect();
            let desired = SharedString::from(self.theme_desired.clone());
            let sel = self.theme_select.clone();
            sel.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                if !desired.is_empty() {
                    s.set_selected_value(&desired, window, cx);
                }
            });
        }
        if let Some(text) = self.ocr_edit_pending.take() {
            let input = self.ocr_edit.clone();
            input.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        if let Some(text) = self.tgt_edit_pending.take() {
            let input = self.tgt_edit.clone();
            input.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        if self.settings_inputs_dirty {
            self.settings_inputs_dirty = false;
            let server_url = self.settings.server_url.clone();
            let context = self.settings.context.clone();
            let glossary = self.settings.glossary.clone();
            let temp = self.settings.temperature.clone();
            let fmt = ss(output_format_label(&self.settings.output_format));
            let quality = self.settings.output_quality.clone();
            self.server_url_input.clone().update(cx, |s, cx| s.set_value(server_url, window, cx));
            self.context_edit.clone().update(cx, |s, cx| s.set_value(context, window, cx));
            self.glossary_edit.clone().update(cx, |s, cx| s.set_value(glossary, window, cx));
            self.temperature_input.clone().update(cx, |s, cx| s.set_value(temp, window, cx));
            self.output_format_select.clone().update(cx, |s, cx| s.set_selected_value(&fmt, window, cx));
            self.output_quality_input.clone().update(cx, |s, cx| s.set_value(quality, window, cx));
        }

        let theme_bg = cx.theme().background;
        let theme_fg = cx.theme().foreground;

        let root = v_flex()
            .size_full()
            .bg(theme_bg)
            .text_color(theme_fg)
            .text_size(text::TITLE)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| this.on_key_down(e, window, cx)))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                this.drag_update(window, e.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| {
                    this.finish_drag(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| {
                    this.finish_drag(cx);
                }),
            )
            .child(self.render_topbar(window, cx))
            .child({
                let mut row = h_flex().flex_1().min_h_0().w_full();
                let sidebar_w = px(SIDEBAR_W * self.sidebar_motion.value().clamp(0.0, 1.0));
                row = row.child(
                    div().w(sidebar_w).h_full().flex_shrink_0().overflow_hidden().child(self.render_sidebar(cx)),
                );
                row.child(self.render_main(window, cx))
            })
            .child(self.render_statusbar(window, cx));

        let root = if self.reduce_motion {
            root.into_any_element()
        } else {
            root.with_spring("app-enter", SpringAnimation::new(motion::SOFT).to(true).from(false), |el, phase| {
                el.opacity((0.88 + 0.12 * phase.0).clamp(0.0, 1.0))
            })
            .into_any_element()
        };

        let mut base: AnyElement = root;

        if let Some((message, _)) = &self.toast {
            if !self.settings_open && !self.tasks_open && self.confirm.is_none() {
                let generation = self.toast_gen;
                let message = message.clone();
                let toast = div()
                    .px_3()
                    .py_2()
                    .rounded_full()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_color(cx.theme().popover_foreground)
                    .text_size(text::BODY)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(cx.theme().primary))
                    .child(message);
                let toast = if self.reduce_motion {
                    toast.into_any_element()
                } else {
                    toast
                        .with_spring(
                            format!("toast-{generation}"),
                            SpringAnimation::new(motion::POP).to(true).from(false),
                            |el, phase| {
                                let p = phase.0;
                                el.opacity(p.clamp(0.0, 1.0)).mt(px(12.0 * (1.0 - p)))
                            },
                        )
                        .into_any_element()
                };
                base = div()
                    .size_full()
                    .child(base)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(STATUSBAR_H + 56.))
                            .flex()
                            .justify_center()
                            .child(toast),
                    )
                    .into_any_element();
            }
        }

        if self.settings_open {
            let modal = self.render_settings_modal(window, cx);
            base = div().size_full().child(base).child(modal).into_any_element();
        }

        if self.tasks_open {
            let modal = self.render_tasks_modal(cx);
            base = div().size_full().child(base).child(modal).into_any_element();
        }

        if let Some(kind) = self.confirm {
            let (title, body) = match kind {
                ConfirmKind::UnloadAll => (
                    "卸载全部模型确认".to_string(),
                    "将卸载服务端全部模型，下次推理时自动重新加载。继续？".to_string(),
                ),
                ConfirmKind::BatchTranslate => ("翻译确认".to_string(), self.confirm_batch_body.clone()),
                ConfirmKind::DirectTranslate => ("翻译确认".to_string(), self.confirm_batch_body.clone()),
                ConfirmKind::ClearRegions => ("清空选区确认".to_string(), self.confirm_batch_body.clone()),
                ConfirmKind::CloseApp => ("关闭确认".to_string(), self.confirm_batch_body.clone()),
                ConfirmKind::SwitchMode(target) => (
                    "切换模式确认".to_string(),
                    format!(
                        "切换为「{}模式」将清空当前图片的工作内容：\n• 手画选区、OCR 结果与修订、译文与修订、抹字底图/成图预览都会清空\n• translates 文件夹里已生成的成图不会删除（下次渲染会覆盖）\n• 其它图片的工作内容不受影响\n\n确定继续？",
                        mode_label(target)
                    ),
                ),
            };
            let modal_border = cx.theme().border;
            let modal_bg = cx.theme().background;
            let modal_fg = cx.theme().foreground;
            base =
                div()
                    .size_full()
                    .child(base)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(modal_backdrop("confirm-backdrop", self.reduce_motion))
                            .child(modal_pop(
                                "confirm-modal-pop",
                                v_flex()
                                    .w(px(500.))
                                    .max_w(relative(0.92))
                                    .border_1()
                                    .border_color(modal_border)
                                    .bg(modal_bg)
                                    .text_color(modal_fg)
                                    .rounded_lg()
                                    .overflow_hidden()
                                    .shadow(cx.theme().shadow_modal.clone())
                                    .child(div().w_full().px_4().py_3().border_b_1().border_color(modal_border).child(
                                        Label::new(title).text_size(text::TITLE).font_weight(FontWeight::SEMIBOLD),
                                    ))
                                    .child(div().w_full().px_4().py_4().text_size(text::BODY).child(body))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .border_t_1()
                                            .border_color(modal_border)
                                            .justify_end()
                                            .px_3()
                                            .py_2()
                                            .gap_2()
                                            .child(
                                                Button::new("confirm-no")
                                                    .focus(self.focus_for("confirm-no", cx))
                                                    .label("取消")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.confirm = None;
                                                        this.pending_batch.clear();
                                                        this.leave_modal(window, cx);
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new("confirm-yes")
                                                    .focus(self.focus_for("confirm-yes", cx))
                                                    .primary()
                                                    .label("确认")
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        let k = this.confirm.take();
                                                        match k {
                                                            Some(ConfirmKind::UnloadAll) => {
                                                                this.unload_models(window, cx, Some("all".to_string()));
                                                            }
                                                            Some(ConfirmKind::BatchTranslate) => {
                                                                let paths = std::mem::take(&mut this.pending_batch);
                                                                let entries: Vec<ImageEntry> = this
                                                                    .images
                                                                    .iter()
                                                                    .filter(|e| paths.contains(&e.path))
                                                                    .cloned()
                                                                    .collect();
                                                                this.start_batch_translate(window, cx, entries);
                                                            }
                                                            Some(ConfirmKind::DirectTranslate) => {
                                                                let paths = std::mem::take(&mut this.pending_batch);
                                                                if let Some(p) = paths.into_iter().next() {
                                                                    this.enqueue_direct_translate(window, cx, p);
                                                                }
                                                            }
                                                            Some(ConfirmKind::ClearRegions) => {
                                                                this.clear_regions(cx);
                                                            }
                                                            Some(ConfirmKind::SwitchMode(target)) => {
                                                                this.apply_switch_mode(target, cx);
                                                            }
                                                            Some(ConfirmKind::CloseApp) => {
                                                                this.close_confirmed = true;
                                                                for job in this.jobs.values_mut() {
                                                                    Self::drop_job_previews(job);
                                                                }
                                                                window.remove_window();
                                                            }
                                                            None => {}
                                                        }
                                                        if !matches!(k, Some(ConfirmKind::CloseApp)) {
                                                            this.leave_modal(window, cx);
                                                        }
                                                        cx.notify();
                                                    })),
                                            ),
                                    ),
                                self.reduce_motion,
                            )),
                    )
                    .into_any_element();
        }
        div()
            .size_full()
            .font_family(".SystemUIFont")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _w, _cx| {
                    this.kick_pending = true;
                }),
            )
            .child(base)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{batch_stopped, classify_apply, merge_translate_result, ApplyMode, TaskSnap};
    use std::path::Path;
    use tr_manga_client::api::BBox;
    use tr_manga_client::state::{JobState, NormRect, OcrMode, PipelineBlock, PipelineUnit, Region};

    #[test]
    fn batch_stopped_only_when_incomplete() {
        assert!(!batch_stopped(2, 2, true, true));
        assert!(batch_stopped(1, 3, true, false));
        assert!(batch_stopped(1, 3, false, true));
        assert!(!batch_stopped(3, 3, false, false));
    }

    #[test]
    fn classify_apply_full_merge_discard() {
        let mut job = JobState::new();
        job.mode = OcrMode::Selection;
        job.regions.push(Region { id: "r0".into(), rect: NormRect::new(0.1, 0.1, 0.2, 0.2) });
        job.blocks.push(PipelineBlock {
            id: "r0".into(),
            region_id: Some("r0".into()),
            bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
            text: "src".into(),
            status: "ok".into(),
            model: None,
        });
        job.units.push(PipelineUnit {
            id: "r0".into(),
            src: "src".into(),
            tgt: "旧".into(),
            status: "ok".into(),
            typeset_bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
        });
        let snap = TaskSnap::of(&job, Path::new("a.png"), job.mode);
        assert_eq!(classify_apply(&job, &snap), ApplyMode::Full);
        job.rev += 1;
        job.units[0].tgt = "手改".into();
        job.units[0].status = "edited".into();
        assert_eq!(classify_apply(&job, &snap), ApplyMode::Merge);
        job.regions.push(Region { id: "r1".into(), rect: NormRect::new(0.5, 0.5, 0.1, 0.1) });
        assert_eq!(classify_apply(&job, &snap), ApplyMode::Discard);
    }

    #[test]
    fn merge_preserves_user_edits_and_boxes() {
        let mut job = JobState::new();
        job.blocks.push(PipelineBlock {
            id: "r0".into(),
            region_id: None,
            bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
            text: "src0".into(),
            status: "ok".into(),
            model: None,
        });
        job.blocks.push(PipelineBlock {
            id: "r1".into(),
            region_id: None,
            bbox: BBox { x: 40.0, y: 40.0, w: 20.0, h: 20.0, angle: None },
            text: "src1".into(),
            status: "ok".into(),
            model: None,
        });
        job.units.push(PipelineUnit {
            id: "r0".into(),
            src: "src0".into(),
            tgt: "旧".into(),
            status: "ok".into(),
            typeset_bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
        });
        let snap = TaskSnap::of(&job, Path::new("a.png"), job.mode);

        job.rev += 1;
        job.units[0].tgt = "手改".into();
        job.units[0].status = "edited".into();
        job.units[0].typeset_bbox = BBox { x: 30.0, y: 30.0, w: 20.0, h: 20.0, angle: None };

        let blocks = vec![
            PipelineBlock {
                id: "r0".into(),
                region_id: None,
                bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
                text: "src0".into(),
                status: "ok".into(),
                model: None,
            },
            PipelineBlock {
                id: "r1".into(),
                region_id: None,
                bbox: BBox { x: 40.0, y: 40.0, w: 20.0, h: 20.0, angle: None },
                text: "src1".into(),
                status: "ok".into(),
                model: None,
            },
        ];
        let units = vec![
            PipelineUnit {
                id: "r0".into(),
                src: "src0".into(),
                tgt: "机器新译".into(),
                status: "ok".into(),
                typeset_bbox: BBox { x: 10.0, y: 10.0, w: 20.0, h: 20.0, angle: None },
            },
            PipelineUnit {
                id: "r1".into(),
                src: "src1".into(),
                tgt: "机器新译1".into(),
                status: "ok".into(),
                typeset_bbox: BBox { x: 40.0, y: 40.0, w: 20.0, h: 20.0, angle: None },
            },
        ];
        let mask_url = Some("/v1/files/m1".to_string());
        let changed = merge_translate_result(&mut job, &snap, &blocks, &units, &mask_url, "fid");
        assert!(changed);

        let u0 = job.units.iter().find(|u| u.id == "r0").unwrap();
        assert_eq!(u0.tgt, "手改");
        assert_eq!(u0.typeset_bbox.x, 30.0);
        assert_eq!(u0.typeset_bbox.y, 30.0);
        let u1 = job.units.iter().find(|u| u.id == "r1").unwrap();
        assert_eq!(u1.tgt, "机器新译1");
        assert_eq!(job.mask_url.as_deref(), Some("/v1/files/m1"));
        assert_eq!(job.file_id.as_deref(), Some("fid"));
    }

    #[test]
    fn merge_inserts_ocr_blocks_when_job_started_empty() {
        let mut job = JobState::new();
        let snap = TaskSnap::of(&job, Path::new("a.png"), OcrMode::Page);
        job.rev += 1;
        assert_eq!(classify_apply(&job, &snap), ApplyMode::Merge);

        let blocks = vec![PipelineBlock {
            id: "b0".into(),
            region_id: None,
            bbox: BBox { x: 10.0, y: 20.0, w: 30.0, h: 40.0, angle: None },
            text: "原文".into(),
            status: "ok".into(),
            model: None,
        }];
        let units = vec![PipelineUnit {
            id: "b0".into(),
            src: "原文".into(),
            tgt: "译文".into(),
            status: "ok".into(),
            typeset_bbox: BBox { x: 10.0, y: 20.0, w: 30.0, h: 40.0, angle: None },
        }];
        assert!(merge_translate_result(&mut job, &snap, &blocks, &units, &None, "fid"));
        assert_eq!(job.blocks.len(), 1);
        assert_eq!(job.units.len(), 1);
        assert_eq!(job.units[0].tgt, "译文");
    }
}
