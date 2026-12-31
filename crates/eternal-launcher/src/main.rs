// Without this, Windows opens a console behind the launcher.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod art;
mod figure;
mod motion;
mod pictures;
mod play;
mod preview;
mod screens;
#[cfg(test)]
mod tests;
mod theme;
mod updates;
mod widgets;

use eframe::egui::{IconData, ViewportBuilder};
use eternal_core::paths::Paths;
use eternal_core::state::Settings;
use eternal_core::{download, journal, log, previous, update};
use std::ffi::OsString;
use std::path::PathBuf;

fn main() -> eframe::Result {
    // `--render-preview <folder> [small] [film]` draws every screen with sample data, for design
    // reviews; `film` keeps the frames of every change.
    let given: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut arguments = given.iter().cloned();
    let preview = arguments.next().filter(|first| first == "--render-preview").and_then(|_| arguments.next()).map(PathBuf::from);
    let options: Vec<_> = arguments.collect();
    let asked = |option: &str| preview.is_some() && options.iter().any(|given| given == option);
    let (small, film) = (asked("small"), asked("film"));

    // This process may only be here to exchange the launcher, or it is already open.
    let session = match &preview {
        Some(_) => None,
        None => Some(update::begin(&given).unwrap_or_else(|code| std::process::exit(code))),
    };
    if preview.is_none() {
        let paths = Paths::system();
        let settings = Settings::load(&paths);
        download::set_workers(settings.downloads);
        // Without a log the launcher still works.
        if journal::start(&paths, settings.log_detail, settings.log_sessions as usize).is_ok() {
            log::info!(target: "launcher", "{}", journal::introduce(&paths));
            let changed: Vec<_> = settings.values().into_iter().map(|(key, value)| format!("{key}: {value}")).collect();
            log::debug!(target: "config", "Configurações\n{}", changed.join("\n"));
        }
        previous::arrange(&paths);
    }

    // Then the previous launcher comes back by itself, and a message would only delay it.
    let quiet = session.as_ref().is_none_or(|session| session.arriving());
    let icon = image::load_from_memory(include_bytes!("../assets/logo.png")).map(|image| image.to_rgba8()).ok();
    let mut viewport = ViewportBuilder::default()
        .with_title("Eternal Launcher")
        .with_app_id("eternal-launcher")
        .with_inner_size(if small { [1040.0, 640.0] } else { [1280.0, 800.0] })
        .with_min_inner_size(app::SMALLEST)
        .with_clamp_size_to_monitor_size(true)
        .with_decorations(false);
    if let Some(icon) = icon {
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(IconData { rgba: icon.into_raw(), width, height });
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let ended = eframe::run_native(
        "Eternal Launcher",
        options,
        Box::new(move |context| {
            if let Some(gl) = &context.gl {
                use eframe::glow::{self, HasContext};
                // SAFETY: the window has just made this context current.
                let about = unsafe { [glow::RENDERER, glow::VERSION].map(|which| gl.get_parameter_string(which)) };
                log::info!(target: "tela", "Placa de vídeo: {}, OpenGL {}", about[0], about[1]);
            }
            Ok(match preview {
                Some(folder) => Box::new(preview::Preview::new(&context.egui_ctx, folder, film)),
                None => Box::new(app::App::new(&context.egui_ctx, Paths::system(), session)),
            })
        }),
    );
    if let Err(error) = &ended {
        log::error!(target: "tela", "A janela não abriu: {error}");
        if !quiet {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Eternal Launcher")
                .set_description("A janela não abriu. Atualize o driver da placa de vídeo e tente de novo.")
                .show();
        }
    }
    ended
}
