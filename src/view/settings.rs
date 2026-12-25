//! Settings modal and server capability synchronization.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ThemePref {
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub(super) fn label(self) -> &'static str {
        match self {
            ThemePref::System => "自动",
            ThemePref::Light => "浅色",
            ThemePref::Dark => "深色",
        }
    }
    pub(super) fn icon(self) -> &'static str {
        match self {
            ThemePref::System => "icons/globe.svg",
            ThemePref::Light => "icons/sun.svg",
            ThemePref::Dark => "icons/moon.svg",
        }
    }
    pub(super) fn key(self) -> &'static str {
        match self {
            ThemePref::System => "system",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }
    pub(super) fn from_key(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "light" => ThemePref::Light,
            "dark" => ThemePref::Dark,
            _ => ThemePref::System,
        }
    }
    pub(super) fn from_label(s: &str) -> Self {
        match s.trim() {
            "浅色" => ThemePref::Light,
            "深色" => ThemePref::Dark,
            _ => ThemePref::System,
        }
    }
    pub(super) fn next(self) -> Self {
        match self {
            ThemePref::System => ThemePref::Light,
            ThemePref::Light => ThemePref::Dark,
            ThemePref::Dark => ThemePref::System,
        }
    }
}

pub(super) const THEME_LABELS: [&str; 3] = ["自动", "浅色", "深色"];

pub(super) const OUTPUT_FORMAT_LABELS: [&str; 4] = ["原图格式", "PNG", "JPEG", "WEBP"];

pub(super) fn output_format_key(label: &str) -> &'static str {
    match label.trim() {
        "原图格式" => "original",
        "PNG" => "png",
        "JPEG" => "jpeg",
        "WEBP" => "webp",
        _ => tr_manga_client::api::DEFAULT_OUTPUT_FORMAT,
    }
}

pub(super) fn output_format_label(key: &str) -> &'static str {
    match tr_manga_client::api::normalize_output_format(key) {
        Ok("png") => "PNG",
        Ok("jpeg") => "JPEG",
        Ok("webp") => "WEBP",
        _ => "原图格式",
    }
}

pub(super) fn apply_theme_effective(pref: ThemePref, window: Option<&mut Window>, cx: &mut App) {
    let mode = match pref {
        ThemePref::Light => ThemeMode::Light,
        ThemePref::Dark => ThemeMode::Dark,
        ThemePref::System => {
            let ap = window.as_ref().map(|w| w.appearance()).unwrap_or_else(|| cx.window_appearance());
            match ap {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
                _ => ThemeMode::Light,
            }
        }
    };
    Theme::change(mode, window, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(8.);
        theme.radius_lg = px(8.);
        theme.window_radius = px(8.);
        theme.shadow = false;
    });
}

impl TrMangaView {
    pub(super) fn selected_ocr_model(&self, cx: &App) -> String {
        let v = Self::selected_value(&self.ocr_select, cx);
        if !v.is_empty() {
            v
        } else if !self.settings.ocr_model.is_empty() {
            self.settings.ocr_model.clone()
        } else {
            self.ocr_model_items.first().map(|s| s.to_string()).unwrap_or_default()
        }
    }
    pub(super) fn selected_translator(&self, cx: &App) -> String {
        let v = Self::selected_value(&self.translator_select, cx);
        if !v.is_empty() {
            v
        } else if !self.settings.translator.is_empty() {
            self.settings.translator.clone()
        } else {
            self.capabilities
                .as_ref()
                .and_then(|c| c.default_translator.clone().or_else(|| c.translators.first().cloned()))
                .unwrap_or_default()
        }
    }
    pub(super) fn selected_profile(&self, cx: &App) -> String {
        let v = Self::selected_value(&self.profile_select, cx);
        if !v.is_empty() {
            v
        } else if !self.settings.profile.is_empty() {
            self.settings.profile.clone()
        } else {
            self.capabilities.as_ref().and_then(|c| c.profiles.first().cloned()).unwrap_or_default()
        }
    }
    pub(super) fn refresh_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            let h_api = api.clone();
            let health = cx.background_executor().spawn(async move { h_api.healthz() }).await;
            let c_api = api.clone();
            let caps = cx.background_executor().spawn(async move { c_api.capabilities() }).await;
            let _ = view.update(cx, |this, cx| {
                match &health {
                    Ok(h) => {
                        this.server_connected = h.status.as_deref() == Some("ok");
                        this.server_detail =
                            format!("{} 已连接 · uptime {}s", this.api.base(), h.uptime_s.unwrap_or(0));
                        this.health = Some(h.clone());
                        this.sync_unload_items();
                    }
                    Err(e) => {
                        this.server_connected = false;
                        this.server_detail = format!("{} 未连接：{e}", this.api.base());
                        this.health = None;
                    }
                }
                if let Ok(cap) = &caps {
                    this.apply_capabilities(cap.clone());
                } else {
                    this.capabilities = None;
                }
                cx.notify();
            });
        });
        self.spawned_tasks.push(task);
    }
    pub(super) fn apply_capabilities(&mut self, cap: Capabilities) {
        if !cap.ocr_models.is_empty() {
            self.ocr_model_items = cap.ocr_models.iter().map(|s| ss(s)).collect();
            if !cap.ocr_models.iter().any(|m| m == &self.ocr_model_desired) {
                self.ocr_model_desired = cap.ocr_models[0].clone();
            }
            self.ocr_model_items_dirty = true;
        }
        let tx_models: Vec<String> = if !cap.translators.is_empty() {
            cap.translators.clone()
        } else if let Some(t) = &cap.translator {
            vec![t.clone()]
        } else {
            Vec::new()
        };
        if !tx_models.is_empty() {
            self.translator_items = tx_models.iter().map(|s| ss(s)).collect();
            if !tx_models.iter().any(|m| m == &self.translator_desired) {
                let fallback = cap
                    .default_translator
                    .clone()
                    .filter(|d| tx_models.contains(d))
                    .unwrap_or_else(|| tx_models[0].clone());
                self.translator_desired = fallback;
            }
            self.translator_items_dirty = true;
        }
        if !cap.profiles.is_empty() {
            self.profile_items = cap.profiles.iter().map(|s| ss(s)).collect();
            if !cap.profiles.iter().any(|m| m == &self.profile_desired) {
                self.profile_desired = cap.profiles[0].clone();
            }
            self.profile_items_dirty = true;
        }
        self.capabilities = Some(cap);
        self.sync_unload_items();
    }
    pub(super) fn sync_unload_items(&mut self) {
        let mut names: Vec<String> = Vec::new();
        for map in [
            self.health.as_ref().and_then(|h| h.models.as_ref()),
            self.capabilities.as_ref().and_then(|c| c.models.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            for k in map.keys() {
                if !names.contains(k) {
                    names.push(k.clone());
                }
            }
        }
        names.sort();
        let mut items = vec![ss("all")];
        items.extend(names.iter().map(|s| ss(s)));
        if items != self.unload_model_items {
            self.unload_model_items = items;
            self.unload_items_dirty = true;
        }
    }
    pub(super) fn reset_selects_to_settings(&mut self) {
        let ocr_saved = self.settings.ocr_model.clone();
        self.ocr_model_desired =
            if !ocr_saved.is_empty() && self.ocr_model_items.iter().any(|s| s.as_ref() == ocr_saved) {
                ocr_saved
            } else if self.ocr_model_items.iter().any(|s| s.as_ref() == self.ocr_model_desired) {
                self.ocr_model_desired.clone()
            } else {
                self.ocr_model_items.first().map(|s| s.to_string()).unwrap_or_default()
            };
        let tr_saved = self.settings.translator.clone();
        self.translator_desired =
            if !tr_saved.is_empty() && self.translator_items.iter().any(|s| s.as_ref() == tr_saved) {
                tr_saved
            } else if self.translator_items.iter().any(|s| s.as_ref() == self.translator_desired) {
                self.translator_desired.clone()
            } else {
                self.translator_items.first().map(|s| s.to_string()).unwrap_or_default()
            };
        let pr_saved = self.settings.profile.clone();
        self.profile_desired = if !pr_saved.is_empty() && self.profile_items.iter().any(|s| s.as_ref() == pr_saved) {
            pr_saved
        } else if self.profile_items.iter().any(|s| s.as_ref() == self.profile_desired) {
            self.profile_desired.clone()
        } else {
            self.profile_items.first().map(|s| s.to_string()).unwrap_or_default()
        };
        self.theme_desired = ThemePref::from_key(&self.settings.theme).label().to_string();
        self.ocr_model_items_dirty = true;
        self.translator_items_dirty = true;
        self.profile_items_dirty = true;
        self.theme_items_dirty = true;
    }
    pub(super) fn apply_theme_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_pref_cell.set(self.theme_pref);
        apply_theme_effective(self.theme_pref, Some(window), cx);
        cx.notify();
    }
    pub(super) fn set_theme_pref(&mut self, pref: ThemePref, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_pref = pref;
        self.settings.theme = pref.key().to_string();
        self.theme_desired = pref.label().to_string();
        self.theme_items_dirty = true;
        if let Err(e) = save_settings(&self.settings) {
            self.status_text = format!("主题已切换，但保存设置失败：{e}");
        } else {
            self.status_text = format!("外观：{}", pref.label());
        }
        self.apply_theme_choice(window, cx);
    }
    pub(super) fn cycle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.theme_pref.next();
        self.set_theme_pref(next, window, cx);
    }
    pub(super) fn toggle_recursive_scan(&mut self, cx: &mut Context<Self>) {
        self.settings.recursive_scan = !self.settings.recursive_scan;
        if let Err(e) = save_settings(&self.settings) {
            self.status_text = format!("递归扫描已切换，但保存设置失败：{e}");
        } else {
            self.status_text =
                format!("递归扫描：{}（打开或刷新目录后生效）", if self.settings.recursive_scan { "开" } else { "关" });
        }
        cx.notify();
    }
    pub(super) fn toggle_force_save_layout(&mut self, cx: &mut Context<Self>) {
        self.settings.force_save_layout = !self.settings.force_save_layout;
        if let Err(e) = save_settings(&self.settings) {
            self.status_text = format!("强制保存已切换，但保存设置失败：{e}");
        } else {
            self.status_text =
                format!("排版失败也保存成图：{}", if self.settings.force_save_layout { "开" } else { "关" });
        }
        cx.notify();
    }
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_msg = None;
        self.settings_inputs_dirty = true;
        self.reset_selects_to_settings();
        self.enter_modal(window, cx);
        cx.notify();
    }
    pub(super) fn close_settings_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.settings_msg = None;
        self.settings_testing = false;
        self.settings_inputs_dirty = true;
        self.reset_selects_to_settings();
        self.leave_modal(window, cx);
        cx.notify();
    }
    pub(super) fn test_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_testing {
            return;
        }
        let url = match normalize_server_url(&Self::input_value(&self.server_url_input, cx)) {
            Ok(u) => u,
            Err(e) => {
                self.settings_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.settings_testing = true;
        self.settings_msg = Some(format!("正在测试 {} ...", url));
        cx.notify();
        let api = ApiClient::new(&url);
        let task = cx.spawn_in(window, async move |view, cx| {
            let res = cx.background_executor().spawn(async move { api.healthz() }).await;
            let msg = match res {
                Ok(h) => {
                    let st = h.status.clone().unwrap_or_default();
                    if st == "ok" {
                        format!("连接成功：status=ok, uptime {}s", h.uptime_s.unwrap_or(0))
                    } else {
                        format!("连接失败：status={st}")
                    }
                }
                Err(e) => format!("连接失败：{e}"),
            };
            let _ = view.update(cx, |this, cx| {
                this.settings_testing = false;
                this.settings_msg = Some(msg);
                cx.notify();
            });
        });
        self.spawned_tasks.push(task);
    }
    pub(super) fn save_settings_from_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.settings.clone();
        let raw = Self::input_value(&self.server_url_input, cx);
        let url = if raw.trim().is_empty() {
            DEFAULT_BASE.to_string()
        } else {
            match normalize_server_url(&raw) {
                Ok(u) => u,
                Err(e) => {
                    self.settings_msg = Some(e);
                    cx.notify();
                    return;
                }
            }
        };
        s.server_url = url;
        let ocr = Self::selected_value(&self.ocr_select, cx);
        s.ocr_model = if ocr.is_empty() { self.ocr_model_desired.clone() } else { ocr };
        let tr = Self::selected_value(&self.translator_select, cx);
        s.translator = if tr.is_empty() { self.translator_desired.clone() } else { tr };
        let pr = Self::selected_value(&self.profile_select, cx);
        s.profile = if pr.is_empty() { self.profile_desired.clone() } else { pr };
        s.context = Self::textarea_value(&self.context_edit, cx);
        s.glossary = Self::textarea_value(&self.glossary_edit, cx);
        let theme_sel = Self::selected_value(&self.theme_select, cx);
        s.theme = if theme_sel.is_empty() {
            self.settings.theme.clone()
        } else {
            ThemePref::from_label(&theme_sel).key().to_string()
        };
        let temp_raw = Self::input_value(&self.temperature_input, cx);
        let temp_trim = temp_raw.trim();
        if temp_trim.is_empty() {
            s.temperature = "0.3".to_string();
        } else {
            match temp_trim.parse::<f64>() {
                Ok(t) if (0.0..=2.0).contains(&t) && t.is_finite() => {
                    s.temperature = format!("{}", t);
                }
                _ => {
                    self.settings_msg = Some("温度需为 0 到 2 之间的数字".to_string());
                    cx.notify();
                    return;
                }
            }
        }
        let fmt_sel = Self::selected_value(&self.output_format_select, cx);
        s.output_format = output_format_key(&fmt_sel).to_string();
        let quality_raw = Self::input_value(&self.output_quality_input, cx);
        match tr_manga_client::api::parse_output_quality(&quality_raw) {
            Ok(q) => s.output_quality = q.to_string(),
            Err(e) => {
                self.settings_msg = Some(e);
                cx.notify();
                return;
            }
        }
        self.settings = s.clone();
        let new_pref = ThemePref::from_key(&s.theme);
        let theme_changed = new_pref != self.theme_pref;
        self.theme_pref = new_pref;
        self.theme_desired = new_pref.label().to_string();
        self.theme_items_dirty = true;
        self.theme_pref_cell.set(new_pref);
        let save_res = save_settings(&s);
        self.api = ApiClient::new(&s.server_url);
        self.settings_open = false;
        self.settings_testing = false;
        self.settings_msg = None;
        self.leave_modal(window, cx);
        if theme_changed {
            apply_theme_effective(new_pref, Some(window), cx);
        }
        self.refresh_server(window, cx);
        self.status_text = match save_res {
            Ok(()) => format!("设置已保存（服务端 {}）", s.server_url),
            Err(e) => format!("设置已应用，但写入配置文件失败：{e}"),
        };
        cx.notify();
    }
    pub(super) fn unload_models(&mut self, window: &mut Window, cx: &mut Context<Self>, model: Option<String>) {
        let api = self.api.clone();
        let label = model.clone().unwrap_or_else(|| "all".into());
        self.busy = Some("卸载模型".into());
        self.status_text = format!("正在卸载模型 {label} ...");
        cx.notify();
        let task = cx.spawn_in(window, async move |view, cx| {
            let a = api.clone();
            let res = cx
                .background_executor()
                .spawn(async move { a.unload_model(model.as_deref()).map_err(|e| e.to_string()) })
                .await;
            match res {
                Ok(r) => {
                    let text = format!(
                        "卸载完成（{}）：已卸载 [{}]，原本未加载 [{}]{}",
                        r.model,
                        r.unloaded.join(", "),
                        r.already_unloaded.join(", "),
                        if r.busy.is_empty() {
                            String::new()
                        } else {
                            format!("，忙碌未卸载 [{}]", r.busy.join(", "))
                        }
                    );
                    let models = r.models.clone();
                    let _ = view.update(cx, |this, cx| {
                        if let Some(m) = models {
                            let h = this.health.get_or_insert_with(Default::default);
                            h.models = Some(m);
                            this.sync_unload_items();
                        }
                        cx.notify();
                    });
                    async_set(&view, cx, text, None);
                }
                Err(e) => async_set(&view, cx, format!("卸载模型失败：{e}"), None),
            }
        });
        self.spawned_tasks.push(task);
    }
}

impl TrMangaView {
    pub(super) fn render_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let border_c = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let modal_bg = cx.theme().background;
        let modal_fg = cx.theme().foreground;
        let connected_text = if self.server_connected { "已连接" } else { "未连接" };
        let testing = self.settings_testing;
        let msg = self.settings_msg.clone().unwrap_or_default();
        let busy = self.busy.is_some();
        let primary = cx.theme().primary;
        let section = move |title: String| {
            h_flex().items_center().gap_2().pt_1().child(div().w(px(2.)).h(px(12.)).rounded_full().bg(primary)).child(
                div().text_size(text::SECONDARY).font_weight(FontWeight::SEMIBOLD).text_color(modal_fg).child(title),
            )
        };

        let mut model_rows = v_flex().w_full();
        let models = self
            .health
            .as_ref()
            .and_then(|h| h.models.clone())
            .or_else(|| self.capabilities.as_ref().and_then(|c| c.models.clone()));
        match &models {
            Some(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                for k in keys {
                    let m = &map[k];
                    let running = m.running.unwrap_or(false);
                    let line = format!(
                        "{}  状态={}  backend={} device={} residency={} vram={}MiB{}",
                        k,
                        if running { "运行中" } else { "未加载" },
                        m.backend.clone().unwrap_or_default(),
                        m.device.clone().unwrap_or_default(),
                        m.residency.clone().unwrap_or_default(),
                        m.vram_mib.unwrap_or(0),
                        m.url.clone().map(|u| format!(" url={u}")).unwrap_or_default()
                    );
                    let name = k.clone();
                    model_rows = model_rows.child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .border_b_1()
                            .border_color(border_c)
                            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if running {
                                cx.theme().success
                            } else {
                                border_c
                            }))
                            .child(div().flex_1().min_w_0().text_size(text::BODY).child(truncate_str(&line, 100)))
                            .child(
                                Button::new(format!("unload-{name}"))
                                    .label("卸载")
                                    .icon(m_icon("icons/power.svg"))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.unload_models(window, cx, Some(name.clone()));
                                    })),
                            ),
                    );
                }
            }
            None => {
                model_rows = model_rows.child(
                    div().p_2().text_size(text::BODY).text_color(muted).child("暂无模型状态，请先测试连接 / 刷新状态"),
                );
            }
        }
        if let Some(cap) = &self.capabilities {
            let cap_line = format!(
                "ocr_models=[{}] translators=[{}] profiles=[{}] detector_ready={:?} inpaint_ready={:?} paddleocr-vl-manga_ready={:?} file_ttl_seconds={:?}",
                cap.ocr_models.join(", "),
                cap.translators.join(", "),
                cap.profiles.join(", "),
                cap.detector_ready,
                cap.inpaint_ready,
                cap.paddleocr_vl_manga_ready,
                cap.file_ttl_seconds,
            );
            model_rows = model_rows
                .child(div().p_2().text_size(text::SECONDARY).text_color(muted).child(truncate_str(&cap_line, 200)));
        }

        let body = v_flex()
            .id("settings-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .gap_3()
            .child(section("服务端".to_string()))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(86.)).text_size(text::BODY).child("服务端地址"))
                    .child(div().flex_1().child(Input::new(&self.server_url_input)))
                    .child(
                        Button::new("settings-test")
                            .focus(self.focus_for("settings-test", cx))
                            .label(if testing { "测试中..." } else { "测试连接" })
                            .icon(m_icon("icons/globe.svg"))
                            .disabled(testing)
                            .on_click(cx.listener(|this, _, window, cx| this.test_connection(window, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div().text_size(text::SECONDARY).text_color(muted).child(format!("顶栏显示：{connected_text}")),
                    )
                    .child(div().text_size(text::SECONDARY).text_color(muted).child(msg)),
            )
            .child(section("外观".to_string()))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(86.)).text_size(text::BODY).child("主题"))
                    .child(div().w(px(200.)).child(Select::new(&self.theme_select).placeholder("主题")))
                    .child(
                        div()
                            .text_size(text::SECONDARY)
                            .text_color(muted)
                            .child("标题栏按钮可在 自动/浅色/深色 间循环；自动=跟随系统"),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(86.)).text_size(text::BODY).child("目录扫描"))
                    .child(
                        Button::new("settings-recursive")
                            .focus(self.focus_for("settings-recursive", cx))
                            .small()
                            .selected(self.settings.recursive_scan)
                            .label("递归扫描子目录")
                            .on_click(cx.listener(|this, _, _w, cx| this.toggle_recursive_scan(cx))),
                    )
                    .child(
                        div()
                            .text_size(text::SECONDARY)
                            .text_color(muted)
                            .child("开启后打开或刷新目录会包含子文件夹（跳过 translates 与隐藏目录）"),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(86.)).text_size(text::BODY).child("成图保存"))
                    .child(
                        Button::new("settings-force-save")
                            .focus(self.focus_for("settings-force-save", cx))
                            .small()
                            .selected(self.settings.force_save_layout)
                            .label("排版失败也强制保存")
                            .on_click(cx.listener(|this, _, _w, cx| this.toggle_force_save_layout(cx))),
                    )
                    .child(
                        div()
                            .text_size(text::SECONDARY)
                            .text_color(muted)
                            .child("开启后单张合成即使有排版失败条目也保存成图；批量任务始终强制保存"),
                    ),
            )
            .child(div().w_full().h(px(1.)).bg(border_c))
            .child(section("成图输出".to_string()))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(86.)).text_size(text::BODY).child("默认返回格式"))
                            .child(
                                div().w(px(160.)).child(Select::new(&self.output_format_select).placeholder("返回格式")),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(text::BODY).child("质量"))
                            .child(div().w(px(70.)).child(Input::new(&self.output_quality_input))),
                    ),
            )
            .child(
                div().text_size(text::SECONDARY).text_color(muted).child(
                    "默认原图格式（按输入图真实格式输出，GIF/BMP/TIFF 回退 PNG）；质量 1–95 默认 95，仅对有损输出生效，PNG 无损输出不可调节质量",
                ),
            )
            .child(div().w_full().h(px(1.)).bg(border_c))
            .child(section("翻译".to_string()))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(86.)).text_size(text::BODY).child("翻译模型"))
                            .child(
                                div().w(px(200.)).child(Select::new(&self.translator_select).placeholder("翻译模型")),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(text::BODY).child("档位"))
                            .child(div().w(px(200.)).child(Select::new(&self.profile_select).placeholder("档位"))),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(text::BODY).child("温度"))
                            .child(div().w(px(90.)).child(Input::new(&self.temperature_input))),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(div().text_size(text::BODY).child("上下文"))
                    .child(Textarea::new(&self.context_edit).w_full().h(px(64.))),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(div().text_size(text::BODY).child("术语表（每行一条：原文=译文）"))
                    .child(Textarea::new(&self.glossary_edit).w_full().h(px(104.))),
            )
            .child(div().w_full().h(px(1.)).bg(border_c))
            .child(section("OCR".to_string()))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(86.)).text_size(text::BODY).child("OCR 模型"))
                    .child(div().w(px(240.)).child(Select::new(&self.ocr_select).placeholder("OCR 模型"))),
            )
            .child(div().w_full().h(px(1.)).bg(border_c))
            .child(section(format!("服务端模型（{} 个）", models.as_ref().map(|m| m.len()).unwrap_or(0))))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(220.)).child(Select::new(&self.unload_select).placeholder("选择要卸载的模型")))
                    .child(
                        Button::new("settings-unload-selected")
                            .focus(self.focus_for("settings-unload-selected", cx))
                            .danger()
                            .outline()
                            .label("卸载所选")
                            .icon(m_icon("icons/power.svg"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let m = Self::selected_value(&this.unload_select, cx);
                                let mm = if m.is_empty() { "all".to_string() } else { m };
                                this.unload_models(window, cx, Some(mm));
                            })),
                    )
                    .child(
                        Button::new("settings-unload-all")
                            .focus(self.focus_for("settings-unload-all", cx))
                            .danger()
                            .outline()
                            .label("卸载全部")
                            .icon(m_icon("icons/power.svg"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_confirm(ConfirmKind::UnloadAll, this.confirm_batch_body.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("settings-refresh")
                            .focus(self.focus_for("settings-refresh", cx))
                            .label("刷新状态")
                            .icon(m_icon("icons/refresh.svg"))
                            .on_click(cx.listener(|this, _, window, cx| this.refresh_server(window, cx))),
                    ),
            )
            .child(model_rows);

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
                Button::new("settings-cancel")
                    .focus(self.focus_for("settings-cancel", cx))
                    .label("取消")
                    .on_click(cx.listener(|this, _, window, cx| this.close_settings_cancel(window, cx))),
            )
            .child(
                Button::new("settings-save")
                    .focus(self.focus_for("settings-save", cx))
                    .label("保存并应用")
                    .icon(m_icon("icons/save.svg"))
                    .on_click(cx.listener(|this, _, window, cx| this.save_settings_from_modal(window, cx))),
            );

        let _ = window;

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(modal_backdrop("settings-backdrop", self.reduce_motion))
            .child({
                let card = v_flex()
                    .w(px(760.))
                    .h(px(760.))
                    .max_w(relative(0.92))
                    .max_h(relative(0.9))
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
                                div().flex_1().text_size(text::TITLE).font_weight(FontWeight::SEMIBOLD).child("设置"),
                            )
                            .child(
                                Button::new("settings-close-x")
                                    .focus(self.focus_for("settings-close-x", cx))
                                    .small()
                                    .icon(m_icon("icons/x.svg"))
                                    .tooltip("关闭")
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.close_settings_cancel(window, cx)),
                                    ),
                            ),
                    )
                    .child(body)
                    .child(footer);
                modal_pop("settings-modal-pop", card, self.reduce_motion)
            })
            .into_any_element()
    }
}
