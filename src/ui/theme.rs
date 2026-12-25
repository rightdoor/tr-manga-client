//! Theme tokens and palette switching for the manga workbench.
use gpui::*;

pub mod radius {
    use gpui::*;
    pub const SM: Pixels = px(4.);
    pub const MD: Pixels = px(6.);
    pub const LG: Pixels = px(8.);
    pub const XL: Pixels = px(12.);
}

#[allow(dead_code)]
pub mod space {
    use gpui::*;
    pub const XS: Pixels = px(4.);
    pub const SM: Pixels = px(8.);
    pub const MD: Pixels = px(12.);
    pub const LG: Pixels = px(16.);
    pub const XL: Pixels = px(24.);
}

pub mod text {
    use gpui::*;
    pub const META: Pixels = px(10.);
    pub const SECONDARY: Pixels = px(11.);
    pub const BODY: Pixels = px(12.);
    pub const STRONG: Pixels = px(13.);
    pub const TITLE: Pixels = px(14.);
    pub const MODAL: Pixels = px(16.);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark)
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Colors {
    pub background: Hsla,
    pub foreground: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub sidebar: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_foreground: Hsla,
    pub title_bar: Hsla,
    pub title_bar_border: Hsla,
    pub tab_bar: Hsla,
    pub popover: Hsla,
    pub popover_foreground: Hsla,
    pub list_hover: Hsla,
    pub list_active: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_active: Hsla,
    pub primary_foreground: Hsla,
    pub button_primary: Hsla,
    pub button_primary_hover: Hsla,
    pub button_primary_active: Hsla,
    pub button_primary_foreground: Hsla,
    pub ring: Hsla,
    pub danger: Hsla,
    pub danger_foreground: Hsla,
    pub success: Hsla,
    pub secondary_hover: Hsla,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub overlay: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Colors {
    fn light() -> Self {
        Self {
            background: c(0xfcfafb),
            foreground: c(0x201a1c),
            border: c(0xede4e7),
            muted: c(0xf6eff1),
            muted_foreground: c(0x8a7b80),
            accent: c(0xfbe7ee),
            accent_foreground: c(0xa94a67),
            sidebar: c(0xfbf7f8),
            sidebar_border: c(0xede4e7),
            sidebar_foreground: c(0x201a1c),
            title_bar: c(0xfcfafb),
            title_bar_border: c(0xede4e7),
            tab_bar: c(0xf6eff1),
            popover: c(0xfffbfc),
            popover_foreground: c(0x201a1c),
            list_hover: c(0xf4ebee),
            list_active: c(0xfbe7ee),
            primary: c(0xe36d8e),
            primary_hover: c(0xee7f9e),
            primary_active: c(0xc95a7a),
            primary_foreground: c(0xffffff),
            button_primary: c(0xe36d8e),
            button_primary_hover: c(0xee7f9e),
            button_primary_active: c(0xc95a7a),
            button_primary_foreground: c(0xffffff),
            ring: c(0xe36d8e),
            danger: c(0xc24b4b),
            danger_foreground: c(0xffffff),
            success: c(0x4c8a5e),
            secondary_hover: c(0xf0e6e9),
            canvas: c(0xf3edef),
            surface: c(0xfffbfc),
            overlay: rgba(0x201a1c66).into(),
        }
    }

    fn dark() -> Self {
        Self {
            background: c(0x171314),
            foreground: c(0xefe6e9),
            border: c(0x2c2427),
            muted: c(0x1f191b),
            muted_foreground: c(0xa6959b),
            accent: c(0x3a232c),
            accent_foreground: c(0xf2a9c0),
            sidebar: c(0x141112),
            sidebar_border: c(0x2c2427),
            sidebar_foreground: c(0xefe6e9),
            title_bar: c(0x141112),
            title_bar_border: c(0x2c2427),
            tab_bar: c(0x1b1618),
            popover: c(0x221a1d),
            popover_foreground: c(0xefe6e9),
            list_hover: c(0x251d20),
            list_active: c(0x3a222b),
            primary: c(0xec7c9b),
            primary_hover: c(0xf48fac),
            primary_active: c(0xd06484),
            primary_foreground: c(0x2a0f17),
            button_primary: c(0xec7c9b),
            button_primary_hover: c(0xf48fac),
            button_primary_active: c(0xd06484),
            button_primary_foreground: c(0x2a0f17),
            ring: c(0xec7c9b),
            danger: c(0xe06a6a),
            danger_foreground: c(0x1a0a0a),
            success: c(0x77b98a),
            secondary_hover: c(0x2a2225),
            canvas: c(0x0f0d0e),
            surface: c(0x1e181a),
            overlay: rgba(0x00000099).into(),
        }
    }
}

impl Default for Colors {
    fn default() -> Self {
        Self::light()
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub mode: ThemeMode,
    pub radius: Pixels,
    pub radius_lg: Pixels,
    pub window_radius: Pixels,
    pub shadow: bool,
    pub colors: Colors,
    pub shadow_overlay: Vec<BoxShadow>,
    pub shadow_modal: Vec<BoxShadow>,
}

fn box_shadow(hex: u32, y: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: rgba(hex).into(),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }
}

fn overlay_shadows(mode: ThemeMode) -> Vec<BoxShadow> {
    match mode {
        ThemeMode::Light => vec![box_shadow(0x201a1c1a, 8., 24.)],
        ThemeMode::Dark => vec![box_shadow(0x00000080, 12., 32.)],
    }
}

fn modal_shadows(mode: ThemeMode) -> Vec<BoxShadow> {
    let mut v = overlay_shadows(mode);
    v.push(box_shadow(0x0000002e, 24., 64.));
    v
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Light,
            radius: px(8.),
            radius_lg: px(8.),
            window_radius: px(8.),
            shadow: false,
            colors: Colors::light(),
            shadow_overlay: overlay_shadows(ThemeMode::Light),
            shadow_modal: modal_shadows(ThemeMode::Light),
        }
    }
}

impl std::ops::Deref for Theme {
    type Target = Colors;

    fn deref(&self) -> &Self::Target {
        &self.colors
    }
}

impl Global for Theme {}

impl Theme {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn change(mode: ThemeMode, _window: Option<&mut Window>, cx: &mut App) {
        let mut theme = cx.global::<Theme>().clone();
        theme.mode = mode;
        theme.apply_palette();
        cx.set_global(theme);
        cx.refresh_windows();
    }

    pub fn update(cx: &mut App, update: impl FnOnce(&mut Theme)) {
        let mut theme = cx.global::<Theme>().clone();
        update(&mut theme);
        cx.set_global(theme);
        cx.refresh_windows();
    }

    pub fn apply_palette(&mut self) {
        self.colors = if self.mode.is_dark() { Colors::dark() } else { Colors::light() };
        self.shadow_overlay = overlay_shadows(self.mode);
        self.shadow_modal = modal_shadows(self.mode);
    }
}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}
