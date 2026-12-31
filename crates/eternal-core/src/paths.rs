//! Where everything lives inside the data folder:
//!
//! ```text
//! settings.json, state.json   preferences and what the launcher remembers
//! account/                    saved sessions
//! instances/<id>/             one folder per installation: instance.json and minecraft/
//! games/eternal/              the group's modpack, in the same place as previous versions
//! games/vanilla-1.8.9/        the 1.8.9 of versions 3.x, when there was one
//! shared/                     versions, libraries, assets and natives used by every installation
//! java/<component>/           Java runtimes
//! cache/                      safe to delete
//! logs/                       what happened in the last sessions
//! skins/                      the player's gallery of skins
//! lixeira/                    installations the player removed, until they empty it
//! ```

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    /// Where the player told an earlier version to keep Eternal Realms.
    realms: Option<PathBuf>,
}

impl Paths {
    pub fn at(data: impl Into<PathBuf>) -> Self {
        let data = data.into();
        let settings = std::fs::read(data.join("settings.json")).ok();
        let settings: Option<serde_json::Value> = settings.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let chosen = settings.and_then(|settings| Some(PathBuf::from(settings.get("gameDirectory")?.as_str()?)));
        // Inside the data folder it is one of the usual places, which may have changed name.
        let alike = |path: &Path| {
            PathBuf::from(if cfg!(windows) { path.to_string_lossy().to_lowercase().into() } else { path.as_os_str().to_owned() })
        };
        let realms = chosen.filter(|folder| folder.is_absolute() && !alike(folder).starts_with(alike(&data)));
        Self { data, realms }
    }

    /// The folder chosen for Eternal Realms, when the disk it is on is not connected. Using
    /// another one instead would hide the worlds that are there.
    pub fn realms_out_of_reach(&self) -> Option<&Path> {
        self.realms.as_deref().filter(|folder| folder.ancestors().last().is_some_and(|root| !root.exists()))
    }

    /// `ETERNAL_DATA_DIR` when set, else a `dados` folder of ours next to the program (portable use),
    /// else the system's place:
    /// `%APPDATA%\.eternal-launcher` on Windows and `~/.local/share/eternal-launcher` on Linux.
    pub fn system() -> Self {
        if let Some(custom) = std::env::var_os("ETERNAL_DATA_DIR").filter(|value| !value.is_empty()) {
            return Self::at(custom);
        }
        if let Some(portable) = std::env::current_exe().ok().and_then(|program| portable(&program)) {
            return Self::at(portable);
        }
        let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let data = if cfg!(windows) {
            folder("APPDATA").unwrap_or_default().join(".eternal-launcher")
        } else {
            folder("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| folder("HOME").unwrap_or_default().join(".local/share"))
                .join("eternal-launcher")
        };
        Self::at(data)
    }

    pub fn instances(&self) -> PathBuf {
        self.data.join("instances")
    }
    pub fn realms_game(&self) -> PathBuf {
        self.realms.clone().unwrap_or_else(|| self.settled("games/eternal", "minecraft"))
    }
    /// The 1.8.9 that versions 3.x had on their own.
    pub fn classic_game(&self) -> PathBuf {
        self.settled("games/vanilla-1.8.9", "minecraft-1.8.9")
    }
    /// The place of a folder, unless it is still where versions up to 3.2.1 had it.
    fn settled(&self, place: &str, old: &str) -> PathBuf {
        let (place, old) = (self.data.join(place), self.data.join(old));
        if !place.exists() && old.is_dir() { old } else { place }
    }
    pub fn account(&self) -> PathBuf {
        self.data.join("account")
    }
    pub fn cache(&self) -> PathBuf {
        self.data.join("cache")
    }
    pub fn downloads(&self) -> PathBuf {
        self.cache().join("downloads")
    }
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    pub fn skins(&self) -> PathBuf {
        self.data.join("skins")
    }
    /// Installations taken off the shelf, worlds included.
    pub fn trash(&self) -> PathBuf {
        self.data.join("lixeira")
    }
    pub fn java(&self) -> PathBuf {
        self.data.join("java")
    }
    pub fn shared(&self) -> PathBuf {
        self.data.join("shared")
    }
    pub fn versions(&self) -> PathBuf {
        self.shared().join("versions")
    }
    pub fn libraries(&self) -> PathBuf {
        self.shared().join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.shared().join("assets")
    }
    pub fn natives(&self, version: &str) -> PathBuf {
        self.shared().join("natives").join(version)
    }
    pub fn version_json(&self, version: &str) -> PathBuf {
        self.versions().join(version).join(format!("{version}.json"))
    }
    pub fn version_jar(&self, version: &str) -> PathBuf {
        self.versions().join(version).join(format!("{version}.jar"))
    }

    /// Game folders that may already hold the same Mojang files: earlier versions of this
    /// launcher and the official one. Files are copied from them, never changed.
    pub fn reusable(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.realms_game(), self.classic_game()];
        let official = if cfg!(windows) { std::env::var_os("APPDATA") } else { std::env::var_os("HOME") };
        if let Some(official) = official {
            roots.push(Path::new(&official).join(".minecraft"));
        }
        roots.retain(|root| root.is_dir());
        roots
    }
}

/// Only an empty folder or one this launcher already used: `dados` is a common name.
fn portable(program: &Path) -> Option<PathBuf> {
    let folder = program.parent()?.join("dados");
    let empty = std::fs::read_dir(&folder).ok()?.next().is_none();
    (empty || ["settings.json", "state.json"].iter().any(|file| folder.join(file).is_file())).then_some(folder)
}

/// Joins a relative path that came from the network, refusing anything that would leave
/// `root`. Windows drive letters and streams are refused on every system.
pub fn join_safe(root: &Path, relative: &str) -> anyhow::Result<PathBuf> {
    let mut path = root.to_path_buf();
    let mut parts = 0;
    for part in relative.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." || part.contains([':', '\0']) {
            anyhow::bail!("Caminho inseguro recusado: {relative}");
        }
        path.push(part);
        parts += 1;
    }
    if parts == 0 {
        anyhow::bail!("Caminho vazio recusado.");
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_folder_next_to_the_program_wins() {
        let folder = std::env::temp_dir().join(format!("eternal-portable-{}", std::process::id()));
        let program = folder.join("Eternal Launcher.exe");
        assert_eq!(portable(&program), None);
        std::fs::create_dir_all(folder.join("dados")).unwrap();
        assert_eq!(portable(&program), Some(folder.join("dados")));
        std::fs::write(folder.join("dados/planilha.xlsx"), "x").unwrap();
        assert_eq!(portable(&program), None, "a pasta é de outra coisa");
        std::fs::write(folder.join("dados/state.json"), "{}").unwrap();
        assert_eq!(portable(&program), Some(folder.join("dados")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_folder_chosen_in_an_earlier_version_is_still_used() {
        let data = std::env::temp_dir().join(format!("eternal-chosen-{}", std::process::id()));
        let chosen = data.with_extension("fora");
        std::fs::create_dir_all(&chosen).unwrap();
        let realms = |folder: &Path| {
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("settings.json"), serde_json::json!({ "gameDirectory": folder }).to_string()).unwrap();
            Paths::at(&data).realms_game()
        };
        assert_eq!(realms(&chosen), chosen);
        // One that was deleted is made again in the same place.
        assert_eq!(realms(&chosen.join("sumiu")), chosen.join("sumiu"));
        assert_eq!(Paths::at(&data).realms_out_of_reach(), None);
        let usual = data.join("games/eternal");
        for other in [data.join("minecraft").as_path(), Path::new("relativa"), Path::new("")] {
            assert_eq!(realms(other), usual, "{}", other.display());
        }
        #[cfg(windows)]
        {
            assert_eq!(realms(Path::new(&data.join("MINECRAFT").to_string_lossy().to_uppercase())), usual);
            let away = (b'D'..=b'Z').map(|letter| PathBuf::from(format!("{}:\\", letter as char))).find(|root| !root.exists()).unwrap();
            assert_eq!(realms(&away.join("Eternal")), away.join("Eternal"));
            assert_eq!(Paths::at(&data).realms_out_of_reach(), Some(away.join("Eternal").as_path()));
        }
        std::fs::remove_dir_all(data).unwrap();
        std::fs::remove_dir_all(chosen).unwrap();
    }

    #[test]
    fn network_paths_stay_inside() {
        let root = Path::new("base");
        assert_eq!(join_safe(root, "mods/a.jar").unwrap(), root.join("mods").join("a.jar"));
        for bad in ["../a", "a/../../b", "/etc/passwd", "C:/x", "C:\\x", "\\\\srv\\x", "", "a//b", "mods/a.jar:x"] {
            assert!(join_safe(root, bad).is_err(), "{bad}");
        }
    }
}
