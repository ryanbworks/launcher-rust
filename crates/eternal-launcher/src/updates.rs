//! A new version of the launcher: finding out, telling the player and exchanging this one.

use crate::app::{App, Offer};
use eframe::egui::ViewportCommand;
use eternal_core::task::Task;
use eternal_core::update::{self, Release};
use std::sync::Arc;

#[derive(Default)]
pub enum Update {
    /// Not asked, or the server did not answer.
    #[default]
    Unknown,
    Looking,
    /// This is the latest one.
    Latest,
    Found(Release),
    Installing(Arc<Task>),
}

impl Update {
    pub fn installing(&self) -> Option<&Arc<Task>> {
        if let Self::Installing(task) = self { Some(task) } else { None }
    }
}

/// Asks the server. When the player asked, there is always an answer on the screen.
pub fn look(app: &mut App, asked: bool) {
    if matches!(app.update, Update::Looking | Update::Installing(_)) {
        return;
    }
    app.update = Update::Looking;
    app.ask(update::check, move |app, answer| match answer {
        Ok(Some(release)) => {
            app.offer(format!("Chegou a versão {} do launcher.", release.version), Offer::Update);
            app.update = Update::Found(release);
        }
        Ok(None) => {
            app.update = Update::Latest;
            if asked {
                app.say("Você já está na versão mais nova.", false);
            }
        }
        Err(error) => {
            app.update = Update::Unknown;
            eternal_core::log::warn!(target: "atualizacao", "{error:#}");
            if asked {
                app.say(format!("{error:#}"), true);
            }
        }
    });
}

/// Downloads the version that was found and closes the launcher, which comes back updated.
pub fn install(app: &mut App) {
    if app.play.is_some() {
        return app.say("Feche o jogo antes de atualizar o launcher.", true);
    }
    let Update::Found(release) = &app.update else { return };
    let (release, task) = (release.clone(), Arc::new(Task::default()));
    app.notice = None;
    app.update = Update::Installing(task.clone());
    let found = release.clone();
    app.ask(
        move || update::install(&release, &task),
        |app, answer| match answer {
            Ok(()) => app.ctx.send_viewport_cmd(ViewportCommand::Close),
            Err(error) => {
                app.update = Update::Found(found);
                app.say(format!("{error:#}"), true);
            }
        },
    );
}
