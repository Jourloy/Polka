#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod files;
mod input;
mod marks;
mod player;
mod polka;
mod preview;
mod shell;
mod sizes;
mod theme;
mod view;

use gpui::{
    App, AssetSource, Bounds, Focusable, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions, prelude::*, px, size,
};
use std::{borrow::Cow, path::PathBuf};

/// Icons and fonts are built into the program, so it stays a single file.
struct Assets;

macro_rules! icons {
    ($($name:literal)*) => {
        &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/", $name, ".svg")),
        )),*]
    };
}

#[rustfmt::skip]
const ICONS: &[(&str, &[u8])] = icons![
    "analytics" "app" "archive" "automation" "camera" "clock" "close" "cloud" "code" "desktop"
    "document" "downloads" "drive" "email" "family" "file" "folder" "image" "layers" "left"
    "library" "list" "live" "map" "maximize" "minimize" "music" "pause" "payment" "pin" "play"
    "plus" "profile" "project" "reactions" "refresh" "right" "search" "security" "settings"
    "support" "timer" "trash" "up" "video-clip" "word-game"
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

fn main() {
    let start = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|path| path.exists());
    let start = start.map(|path| files::tidy(&path));
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            cx.text_system()
                .add_fonts(vec![
                    Cow::Borrowed(include_bytes!("../assets/fonts/Geist-400.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/fonts/Geist-600.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/fonts/Lora-700.ttf")),
                ])
                .expect("built-in fonts");
            input::bind_keys(cx);
            polka::bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(840.)),
                    cx,
                ))),
                window_min_size: Some(size(px(980.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Polka".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| polka::Polka::new(start, window, cx));
                view.focus_handle(cx).focus(window, cx);
                view
            })
            .detach();
            cx.activate(true);
        });
}
