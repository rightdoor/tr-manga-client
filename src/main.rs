//! tr-manga-client entry point: embedded assets, window setup and gpui application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;
mod view;

use gpui::*;
use gpui_platform::application;
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::path::PathBuf;
use tr_manga_client::state::load_settings;
use ui::Theme;
use view::{DevOptions, TrMangaView};

#[derive(RustEmbed)]
#[folder = "./assets"]
#[include = "icons/*.svg"]
struct AppFiles;

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Ok(AppFiles::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(AppFiles::iter().filter_map(|p| p.starts_with(path).then(|| p.into())).collect())
    }
}

fn parse_dev_options() -> DevOptions {
    let mut initial_folder: Option<PathBuf> = None;
    let mut auto_translate_model: Option<String> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--open" | "--folder" => {
                if i + 1 < args.len() {
                    initial_folder = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                }
            }
            "--auto-translate" => {
                if i + 1 < args.len() {
                    auto_translate_model = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            other if other.starts_with("--open=") => {
                initial_folder = Some(PathBuf::from(&other["--open=".len()..]));
            }
            _ => {}
        }
        i += 1;
    }
    if initial_folder.is_none() {
        if let Ok(p) = std::env::var("TRMANGA_OPEN_FOLDER") {
            if !p.trim().is_empty() {
                initial_folder = Some(PathBuf::from(p));
            }
        }
    }
    if auto_translate_model.is_none() {
        if let Ok(m) = std::env::var("TRMANGA_AUTO_TRANSLATE") {
            if !m.trim().is_empty() {
                auto_translate_model = Some(m);
            }
        }
    }
    DevOptions { initial_folder, auto_translate_model }
}

fn main() {
    let dev = parse_dev_options();
    application().with_assets(AppAssets).run(move |cx| {
        eprintln!("TrManga UI font: .SystemUIFont (system default)");
        cx.set_global(Theme::new());

        cx.bind_keys([
            KeyBinding::new("backspace", ui::Backspace, Some("TrInput")),
            KeyBinding::new("delete", ui::Delete, Some("TrInput")),
            KeyBinding::new("left", ui::Left, Some("TrInput")),
            KeyBinding::new("right", ui::Right, Some("TrInput")),
            KeyBinding::new("home", ui::Home, Some("TrInput")),
            KeyBinding::new("end", ui::End, Some("TrInput")),
            KeyBinding::new("up", ui::Up, Some("TrInput")),
            KeyBinding::new("down", ui::Down, Some("TrInput")),
            KeyBinding::new("enter", ui::Enter, Some("TrInput")),
            KeyBinding::new("ctrl-a", ui::SelectAll, Some("TrInput")),
            KeyBinding::new("ctrl-c", ui::Copy, Some("TrInput")),
            KeyBinding::new("ctrl-x", ui::Cut, Some("TrInput")),
            KeyBinding::new("ctrl-v", ui::Paste, Some("TrInput")),
            KeyBinding::new("pageup", ui::IgnoreKey, Some("TrInput")),
            KeyBinding::new("pagedown", ui::IgnoreKey, Some("TrInput")),
            KeyBinding::new("ctrl-z", ui::Undo, Some("TrInput")),
            KeyBinding::new("ctrl-y", ui::Redo, Some("TrInput")),
            KeyBinding::new("ctrl-shift-z", ui::Redo, Some("TrInput")),
            KeyBinding::new("shift-left", ui::SelectLeft, Some("TrInput")),
            KeyBinding::new("shift-right", ui::SelectRight, Some("TrInput")),
            KeyBinding::new("shift-home", ui::SelectHome, Some("TrInput")),
            KeyBinding::new("shift-end", ui::SelectEnd, Some("TrInput")),
        ]);

        let settings = load_settings().0;
        let (wx, wy, ww, wh) = match settings.window {
            Some(r) => (r.x, r.y, r.w.max(960.), r.h.max(640.)),
            None => (170., 50., 1580., 930.),
        };
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("TrManga".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_decorations: Some(WindowDecorations::Client),
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(wx), px(wy)),
                size: size(px(ww), px(wh)),
            })),
            window_min_size: Some(size(px(960.), px(640.))),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| cx.new(|cx| TrMangaView::new(window, cx, dev))).detach_and_log_err(cx);
        cx.activate(true);
    });
}
