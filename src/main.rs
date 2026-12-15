#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod formats;
mod input;
mod model;
mod office;
mod plan;
mod rules;

use gpui::prelude::*;
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;
use std::path::PathBuf;

fn main() {
    let initial_files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    application().run(|cx: &mut App| {
        input::bind_text_input_keys(cx);

        let bounds = Bounds::centered(None, size(px(1240.), px(780.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1040.), px(680.))),
            titlebar: Some(TitlebarOptions {
                title: Some("净文".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            is_resizable: true,
            ..Default::default()
        };

        cx.open_window(options, move |_window, cx| {
            cx.new(|cx| app::JingwenApp::new_with_files(initial_files, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
