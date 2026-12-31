//! What earlier versions of the launcher left in the data folder.
//!
//! Up to 3.2.1 everything was loose at the top of it, and 3.x had a 1.8.9 of its own. Big
//! folders are only renamed, which fails while a game is open from there; until a later start
//! manages it, [`Paths`] keeps answering with the old place.

use crate::boost::Boost;
use crate::instance::Instance;
use crate::paths::Paths;
use crate::performance::{KEPT_MEMORY, Profile};
use crate::{account, platform, state};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

/// The 1.8.9 already went to the shelf once. If the player removes it, it does not come back.
const CLASSIC: &str = "previousClassic";
/// The last version of the launcher in C++ that opened here. This one does not write it.
const VERSION: &str = "lastSeenVersion";

/// Puts everything where this version looks for it. Runs before anything reads the folder.
pub fn arrange(paths: &Paths) {
    let old = |name: &str| paths.data.join(name);
    for (from, to) in [
        (old("minecraft"), paths.data.join("games").join("eternal")),
        (old("minecraft-1.8.9"), paths.data.join("games").join("vanilla-1.8.9")),
        (old("runtime"), paths.java().join("17")),
        (old("runtime-8"), paths.java().join("8")),
        (old("account.dat"), account::session_file(paths)),
    ] {
        if from.exists() && !to.exists() {
            match relocate(&from, &to) {
                Ok(()) => log::info!(target: "launcher", "{} mudou para {}", from.display(), to.display()),
                Err(error) => log::warn!(target: "launcher", "{} continua no lugar antigo: {error:#}", from.display()),
            }
        }
    }
    type Convert = fn(&str) -> Option<Value>;
    let files: [(&str, &str, Convert); 4] = [
        ("last-version.txt", VERSION, first_line),
        ("nickname.txt", "nickname", nickname),
        ("performance-profile.txt", "performanceProfile", first_line),
        ("gallery-shared.txt", "galleryShared", shared),
    ];
    for (file, key, convert) in files {
        if let Err(error) = remember(paths, &old(file), key, convert) {
            log::warn!(target: "launcher", "{file} continua como estava: {error:#}");
        }
    }
    if let Err(error) = keep_memory(paths) {
        log::warn!(target: "launcher", "A memória escolhida antes não foi aproveitada: {error:#}");
    }
    if let Err(error) = shelve_classic(paths) {
        log::warn!(target: "launcher", "A 1.8.9 antiga não entrou na estante: {error:#}");
    }
}

/// If the launcher in C++ was used with this folder. It only knew Eternal Realms and the 1.8.9.
pub fn was_here(paths: &Paths) -> bool {
    state::read(paths, VERSION).is_some()
}

fn relocate(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::rename(from, to)?)
}

/// Turns one of the old text files into a key of `state.json`. A key that is already there is
/// newer than the file, which goes away once what it says is safe.
fn remember(paths: &Paths, file: &Path, key: &str, convert: fn(&str) -> Option<Value>) -> Result<()> {
    if !file.is_file() {
        return Ok(());
    }
    if state::read(paths, key).is_none()
        && let Some(value) = convert(&String::from_utf8_lossy(&std::fs::read(file)?))
    {
        state::write(paths, key, value)?;
    }
    Ok(std::fs::remove_file(file)?)
}

fn first_line(text: &str) -> Option<Value> {
    text.lines().next().map(str::trim).filter(|line| !line.is_empty()).map(Value::from)
}

fn nickname(text: &str) -> Option<Value> {
    first_line(text).filter(|name| name.as_str().is_some_and(account::valid_nickname))
}

/// `id<TAB>token<TAB>file` lines: the photos the player can still take out of the gallery.
fn shared(text: &str) -> Option<Value> {
    let entries = text.lines().filter_map(|line| {
        let mut parts = line.splitn(3, '\t');
        Some(json!({"id": parts.next()?, "token": parts.next()?, "source": parts.next()?}))
    });
    Some(entries.collect())
}

/// Choosing a profile in 3.x also set the memory. Any other number was typed by the player.
fn keep_memory(paths: &Paths) -> Result<()> {
    const DEFAULT: u64 = 4096;
    if !was_here(paths) || state::read(paths, KEPT_MEMORY).is_some() {
        return Ok(());
    }
    let settings = std::fs::read(paths.data.join("settings.json")).unwrap_or_default();
    let settings: Value = serde_json::from_slice(&settings).unwrap_or_default();
    let usual = Profile::load(paths).map_or(DEFAULT, |profile| profile.memory(platform::physical_memory_mb()).1.into());
    let chosen = settings["maximumMemoryMegabytes"].as_u64().filter(|chosen| *chosen != usual);
    state::write(paths, KEPT_MEMORY, chosen.into())
}

/// The 1.8.9 of 3.x enters the shelf from the folder where it always was, so its worlds do not
/// move and an earlier version would still find them.
fn shelve_classic(paths: &Paths) -> Result<()> {
    let game = paths.classic_game();
    let used = ["eternal-vanilla-ready", "options.txt", "saves"].iter().any(|name| game.join(name).exists());
    if !used || state::read(paths, CLASSIC).is_some() {
        return Ok(());
    }
    if !Instance::list(paths).iter().any(|instance| instance.classic) {
        let boost = game.join("eternal-optifine").is_file().then(|| Boost::optifine("OptiFine_1.8.9_HD_U_M5.jar"));
        let mut instance = Instance::create(paths, "Minecraft 1.8.9", "1.8.9", None, boost, "ilhas")?;
        instance.classic = true;
        instance.last_played = instance.worlds(paths).first().map(|world| world.played);
        instance.save(paths)?;
    }
    state::write(paths, CLASSIC, true.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;
    use crate::performance::kept_memory;
    use crate::state::scratch;

    fn put(file: &Path, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn the_folder_of_an_old_version_is_put_in_order() {
        let paths = scratch("previous-folder");
        put(&paths.data.join("minecraft/saves/Base/level.dat"), "x");
        put(&paths.data.join("runtime/bin/java.exe"), "x");
        put(&paths.data.join("account.dat"), "sessão");
        put(&paths.data.join("nickname.txt"), "Steve_1\r\n");
        put(&paths.data.join("performance-profile.txt"), "leve\n");
        put(&paths.data.join("last-version.txt"), "3.1.0\n");
        assert!(!was_here(&paths));
        put(&paths.data.join("gallery-shared.txt"), "a1\tsegredo\t2026-11-01.png\nquebrada\n");
        put(&paths.data.join("playtime.json"), "{}");
        arrange(&paths);
        arrange(&paths);
        assert!(paths.realms_game().join("saves/Base/level.dat").is_file());
        assert!(paths.data.join("games/eternal").is_dir() && !paths.data.join("minecraft").exists());
        assert!(paths.java().join("17/bin/java.exe").is_file());
        assert_eq!(std::fs::read_to_string(account::session_file(&paths)).unwrap(), "sessão");
        assert_eq!(accounts::load(&paths).1.unwrap().name(), "Steve_1");
        assert_eq!(Profile::load(&paths), Some(Profile::Light));
        assert!(was_here(&paths));
        assert_eq!(state::read(&paths, "galleryShared").unwrap(), json!([{"id": "a1", "token": "segredo", "source": "2026-11-01.png"}]));
        assert!(!paths.data.join("nickname.txt").exists());
        assert!(paths.data.join("playtime.json").exists(), "o que não é usado fica");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn what_is_newer_wins_over_a_leftover() {
        let paths = scratch("previous-newer");
        put(&paths.data.join("minecraft/options.txt"), "velho");
        put(&paths.data.join("games/eternal/options.txt"), "novo");
        put(&paths.data.join("nickname.txt"), "Antigo");
        state::write(&paths, "nickname", "Novo_1".into()).unwrap();
        arrange(&paths);
        assert_eq!(std::fs::read_to_string(paths.realms_game().join("options.txt")).unwrap(), "novo");
        assert!(paths.data.join("minecraft/options.txt").exists());
        assert_eq!(state::read(&paths, "nickname").unwrap(), "Novo_1");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn the_memory_typed_in_an_old_version_stays_until_a_profile_is_picked() {
        let paths = scratch("previous-memory");
        put(&paths.data.join("settings.json"), r#"{"maximumMemoryMegabytes": 7168}"#);
        arrange(&paths);
        assert_eq!(kept_memory(&paths), None, "sem o launcher antigo, não há o que aproveitar");
        state::write(&paths, "lastSeenVersion", "3.2.6".into()).unwrap();
        state::write(&paths, "performanceProfile", "leve".into()).unwrap();
        arrange(&paths);
        assert_eq!(kept_memory(&paths), Some(7168));
        Profile::Light.save(&paths).unwrap();
        arrange(&paths);
        assert_eq!(kept_memory(&paths), None);
        std::fs::remove_dir_all(&paths.data).unwrap();

        // What came with the profile keeps following the profile.
        put(&paths.data.join("settings.json"), r#"{"maximumMemoryMegabytes": 3072}"#);
        put(&paths.data.join("state.json"), r#"{"lastSeenVersion": "3.2.6", "performanceProfile": "leve"}"#);
        arrange(&paths);
        assert_eq!(kept_memory(&paths), None);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn the_old_classic_enters_the_shelf_once_with_its_worlds() {
        let paths = scratch("previous-classic");
        arrange(&paths);
        assert!(Instance::list(&paths).is_empty());
        let game = paths.data.join("games/vanilla-1.8.9");
        put(&game.join("saves/Skywars/level.dat"), "x");
        put(&game.join("eternal-optifine"), "x");
        arrange(&paths);
        arrange(&paths);
        let list = Instance::list(&paths);
        let [classic] = &list[..] else { panic!("{list:?}") };
        assert_eq!((classic.version.as_str(), classic.description().as_str()), ("1.8.9", "OptiFine"));
        assert_eq!(classic.game_dir(&paths), game);
        assert_eq!(classic.worlds(&paths)[0].folder, "Skywars");

        let kept = classic.discard(&paths).unwrap();
        assert!(kept.join("minecraft/saves/Skywars/level.dat").is_file() && !game.exists());
        put(&game.join("options.txt"), "x");
        arrange(&paths);
        assert!(Instance::list(&paths).is_empty(), "removida uma vez, não volta");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
