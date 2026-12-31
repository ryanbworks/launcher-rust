//! The exchange of the executable, which Windows does not allow while it runs.
//!
//! A `<program>.update` folder next to the launcher keeps the announcement, the download, a
//! copy of the launcher that is running and a record of how far it went. That copy, the
//! helper, waits for the launcher to close, puts the new one in its place and opens it. A new
//! launcher that does not show its window in 30 seconds is taken out, and the previous one
//! comes back. The names, the arguments and the record are the ones versions 1.0 to 3.x use.

use super::{Release, current, trust, verify};
use crate::download::{Download, download_all};
use crate::hash::{Checksum, hex, sha256_file};
use crate::platform::{quiet_command, write_atomic};
use crate::task::Task;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, ReplaceFileW};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, ReleaseMutex, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

const APPLY: &str = "--apply-launcher-update";
const COMPLETE: &str = "--launcher-update-complete";
const ROLLBACK: &str = "--launcher-update-rollback";
const PATIENCE: u32 = 30_000;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

struct Handle(HANDLE);

impl Handle {
    fn new(handle: HANDLE) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }
    fn event(name: &str) -> Option<Self> {
        // SAFETY: the name ends in zero and outlives the call.
        Self::new(unsafe { CreateEventW(std::ptr::null(), 1, 0, wide(name).as_ptr()) })
    }
    /// Sets an event that another process created.
    fn signal(name: &str) -> bool {
        // SAFETY: as above, and the handle is only used when it is valid.
        Self::new(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) }).is_some_and(|event| unsafe { SetEvent(event.0) != 0 })
    }
    fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: the handle is open for as long as `self` lives.
        unsafe { WaitForSingleObject(self.0, milliseconds) == WAIT_OBJECT_0 }
    }
    /// Whether the event came before the process ended or the time ran out.
    fn before(&self, child: &Child, milliseconds: u32) -> bool {
        let both = [self.0, child.as_raw_handle()];
        // SAFETY: both handles are open during the call.
        unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, milliseconds) == WAIT_OBJECT_0 }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and nobody else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

/// Only one process at a time has a mutex of a certain name.
struct Mutex(Handle);

impl Mutex {
    fn take(name: &str, milliseconds: u32) -> Option<Self> {
        // SAFETY: the name ends in zero and outlives the call; the handle was just created.
        unsafe {
            let handle = Handle::new(CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr()))?;
            let answer = WaitForSingleObject(handle.0, milliseconds);
            (answer == WAIT_OBJECT_0 || answer == WAIT_ABANDONED).then_some(Self(handle))
        }
    }
}

impl Drop for Mutex {
    fn drop(&mut self) {
        // SAFETY: only who has the mutex creates this value, in this same thread.
        unsafe { ReleaseMutex(self.0.0) };
    }
}

/// A name for each place where there is a launcher; the content of the file changes.
fn mutex_name(program: &Path, update: bool) -> String {
    let path = program.as_os_str().encode_wide().map(|unit| u8::try_from(unit).map_or(unit, |byte| byte.to_ascii_lowercase().into()));
    let hash = path.fold(14_695_981_039_346_656_037u64, |hash, unit| (hash ^ u64::from(unit)).wrapping_mul(1_099_511_628_211));
    format!("Local\\EternalLauncher.{}.{hash}", if update { "Update" } else { "App" })
}

/// How far an exchange went, written before each step.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Journal {
    phase: Phase,
    nonce: String,
    original_hash: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Prepared,
    Applying,
    Applied,
    Confirmed,
    RolledBack,
}

impl Journal {
    fn event(&self, name: &str) -> String {
        format!("Local\\EternalLauncher.{name}.{}", self.nonce)
    }
}

/// The folder of an exchange and the program it is about.
#[derive(Clone)]
struct Exchange {
    program: PathBuf,
    folder: PathBuf,
}

/// Not a link that leads somewhere else.
fn plain(path: &Path, folder: bool) -> bool {
    let attributes = std::fs::symlink_metadata(path).map(|meta| meta.file_attributes());
    attributes.is_ok_and(|bits| bits & FILE_ATTRIBUTE_REPARSE_POINT == 0 && (bits & FILE_ATTRIBUTE_DIRECTORY != 0) == folder)
}

fn same_file(one: &Path, other: &Path) -> bool {
    matches!((one.canonicalize(), other.canonicalize()), (Ok(one), Ok(other)) if one == other)
}

fn hash(file: &Path) -> String {
    if plain(file, false) { sha256_file(file).unwrap_or_default() } else { String::new() }
}

/// The program that was announced, whole, and for this processor.
fn genuine(file: &Path, release: &Release) -> bool {
    let right = plain(file, false) && file.metadata().is_ok_and(|meta| meta.len() == release.size) && hash(file) == release.sha256;
    right && std::fs::read(file).is_ok_and(|bytes| is_program(&bytes))
}

/// A 64-bit Windows program, and not a library.
fn is_program(bytes: &[u8]) -> bool {
    let number =
        |at: usize, length: usize| Some(bytes.get(at..at + length)?.iter().rev().fold(0usize, |all, byte| all << 8 | usize::from(*byte)));
    let header = number(0x3C, 4).filter(|_| bytes.starts_with(b"MZ"));
    let Some(header) = header.filter(|at| bytes.get(*at..*at + 4) == Some(b"PE\0\0")) else { return false };
    let (machine, traits) = (number(header + 4, 2), number(header + 22, 2));
    machine == Some(0x8664) && traits.is_some_and(|traits| traits & 0x0002 != 0 && traits & 0x2000 == 0)
}

impl Exchange {
    fn of(program: PathBuf) -> Self {
        let mut name = program.file_name().unwrap_or_default().to_owned();
        name.push(".update");
        Self { folder: program.with_file_name(name), program }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn journal(&self) -> Option<Journal> {
        if !plain(&self.folder, true) {
            return None;
        }
        let journal: Journal = serde_json::from_slice(&std::fs::read(self.file("transaction.json")).ok()?).ok()?;
        let is_hex = |text: &str, length| text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        (is_hex(&journal.nonce, 32) && is_hex(&journal.original_hash, 64)).then_some(journal)
    }

    fn record(&self, journal: &mut Journal, phase: Phase) -> Result<()> {
        journal.phase = phase;
        write_atomic(&self.file("transaction.json"), &serde_json::to_vec(journal)?)
    }

    fn release(&self) -> Option<Release> {
        verify(&std::fs::read(self.file("manifest.json")).ok()?, &trust::key()).ok()
    }

    /// Whether the program in place is the one this exchange was bringing, now running.
    fn arrived(&self) -> bool {
        self.release().is_some_and(|release| release.version == current() && genuine(&self.program, &release))
    }

    /// Deletes only what an exchange creates. The record goes last, once nothing else is left:
    /// a program that is still open, even if only to show a message, cannot be deleted.
    fn clean(&self) {
        if !plain(&self.folder, true) {
            return;
        }
        for name in [
            "next.exe",
            "next.exe.part",
            "failed.exe",
            "previous.exe",
            "manifest.json",
            "manifest.json.tmp",
            "transaction.json.tmp",
            "helper.exe",
        ] {
            let _ = std::fs::remove_file(self.file(name));
        }
        if !["helper.exe", "previous.exe"].iter().any(|name| self.file(name).exists()) {
            let _ = std::fs::remove_file(self.file("transaction.json"));
        }
        let _ = std::fs::remove_dir(&self.folder);
    }

    fn open(&self, argument: &str, nonce: &str) -> std::io::Result<Child> {
        quiet_command(&self.program).args([argument, nonce]).current_dir(self.program.parent().unwrap_or(&self.program)).spawn()
    }

    /// Puts the previous launcher back in its place.
    fn restore(&self, journal: &mut Journal) -> Result<()> {
        if hash(&self.program) != journal.original_hash {
            let previous = self.file("previous.exe");
            if hash(&previous) != journal.original_hash {
                bail!("a cópia anterior não está inteira");
            }
            let mut attempts = 0;
            while let Err(error) = match self.program.exists() {
                true => replace(&self.program, &previous, &self.file("failed.exe")),
                false => std::fs::rename(&previous, &self.program),
            } {
                attempts += 1;
                if attempts == 40 {
                    return Err(error.into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        self.record(journal, Phase::RolledBack)
    }

    fn reopen_previous(&self, journal: &mut Journal) {
        let reopened = self.restore(journal).and_then(|()| Ok(self.open(ROLLBACK, &journal.nonce)?));
        if reopened.is_err() {
            let previous = self.file("previous.exe");
            tell(&format!(
                "Não foi possível concluir a atualização. Sua cópia anterior está em:\n{}\n\nFeche o launcher e coloque essa cópia no lugar dele.",
                previous.display()
            ));
        }
    }
}

fn replace(file: &Path, new: &Path, backup: &Path) -> std::io::Result<()> {
    let (file, new, backup) = (wide(file), wide(new), wide(backup));
    // SAFETY: the names end in zero and outlive the call; the last two are reserved.
    match unsafe { ReplaceFileW(file.as_ptr(), new.as_ptr(), backup.as_ptr(), 0, std::ptr::null(), std::ptr::null()) } {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// For when there is no window of ours to say it in.
fn tell(text: &str) {
    if cfg!(feature = "update-test") {
        // Nobody is there to close it.
        return std::thread::sleep(Duration::from_secs(4));
    }
    let (text, title) = (wide(text), wide("Eternal Launcher"));
    // SAFETY: both texts end in zero and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}

/// What this process has to do with updates, for as long as it runs.
pub struct Session {
    /// Something that happened to an update and the player should know.
    pub warning: Option<String>,
    exchange: Exchange,
    /// This launcher was just put in place, and the helper waits to know that it works.
    arriving: Option<Journal>,
    /// An exchange stopped halfway. The copy it kept stays until this launcher proves to work.
    halfway: bool,
    _open: Mutex,
}

/// Runs before anything else. The error is the code this process ends with, when it was not
/// opened to be the launcher.
pub fn begin(arguments: &[OsString]) -> Result<Session, i32> {
    let program = std::env::current_exe().map_err(|_| 1)?;
    let given: Vec<_> = arguments.iter().map(|argument| argument.to_string_lossy()).collect();
    if given.first().is_some_and(|first| first == APPLY) {
        let [_, parent, _, nonce] = &given[..] else { return Err(2) };
        return Err(apply(&program, parent.parse().map_err(|_| 2)?, PathBuf::from(&arguments[2]), nonce));
    }
    // A launcher that was just put in place has a helper waiting for it. Someone who clicked on
    // the icon meanwhile may be in the way for a moment.
    let patience = if given.first().is_some_and(|first| first == COMPLETE || first == ROLLBACK) { PATIENCE * 2 / 3 } else { 0 };
    let Some(open) = Mutex::take(&mutex_name(&program, false), patience) else {
        tell("O launcher já está aberto, ou terminando uma atualização.");
        return Err(0);
    };
    let exchange = Exchange::of(program);
    let mut session = Session { warning: None, exchange, arriving: None, halfway: false, _open: open };
    let journal = session.exchange.journal();
    if let ([argument, nonce], Some(journal)) = (&given[..], &journal)
        && *nonce == journal.nonce
    {
        if argument == COMPLETE {
            // The helper brings the previous one back when this process ends.
            if journal.phase != Phase::Applied || !session.exchange.arrived() {
                return Err(1);
            }
            session.arriving = Some(journal.clone());
            return Ok(session);
        }
        if argument == ROLLBACK {
            session.warning = Some("A atualização falhou. A versão anterior voltou.".to_owned());
            return Ok(session);
        }
    }
    let Some(_updating) = Mutex::take(&mutex_name(&session.exchange.program, true), 0) else {
        // The new launcher needs this place while the message is on the screen.
        drop(session);
        tell("Uma atualização do launcher está em andamento.");
        return Err(1);
    };
    match journal {
        None if session.exchange.file("previous.exe").exists() => session.halfway = true,
        None => session.exchange.clean(),
        Some(Journal { phase: Phase::Applying | Phase::Applied, .. }) if session.exchange.arrived() => session.arriving = journal,
        Some(Journal { phase: Phase::Applying | Phase::Applied, original_hash, .. })
            if hash(&session.exchange.program) != original_hash =>
        {
            session.warning = Some("Uma atualização ficou pela metade. Você pode continuar nesta versão.".to_owned());
            session.halfway = true;
        }
        Some(Journal { phase, .. }) => {
            if !matches!(phase, Phase::Confirmed | Phase::RolledBack) {
                session.warning = Some("Uma atualização foi interrompida. Você pode continuar nesta versão.".to_owned());
            }
            session.exchange.clean();
        }
    }
    Ok(session)
}

impl Session {
    /// If a helper waits for the window of this launcher, ready to bring the previous one back.
    pub fn arriving(&self) -> bool {
        self.arriving.is_some()
    }

    /// The window is on the screen, so this version works on this computer.
    pub fn window_ready(&mut self) {
        if std::mem::take(&mut self.halfway) {
            self.exchange.clean();
        }
        let Some(mut journal) = self.arriving.take() else { return };
        let exchange = self.exchange.clone();
        let waiting = Handle::signal(&journal.event("Ready"));
        log::info!(target: "atualizacao", "Atualizado para a versão {}", current());
        std::thread::spawn(move || {
            // Without a helper, what it would write is up to this launcher.
            if !waiting && let Err(error) = exchange.record(&mut journal, Phase::Confirmed) {
                return log::warn!(target: "atualizacao", "O registro da atualização não foi gravado: {error:#}");
            }
            // The helper finishes the record and leaves, but cannot delete its own file. If it
            // takes too long, the next start does this.
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(250));
                match exchange.journal() {
                    Some(Journal { phase: Phase::Confirmed, .. }) => exchange.clean(),
                    Some(_) => {}
                    None => break,
                }
            }
        });
    }
}

/// Downloads a version and leaves the helper waiting for this launcher to close, which is up
/// to the caller. Until then nothing changed.
pub fn install(release: &Release, task: &Task) -> Result<()> {
    let exchange = Exchange::of(std::env::current_exe()?);
    // Only one launcher runs from each place, so nobody else prepares an exchange here.
    if exchange.journal().is_none_or(|journal| matches!(journal.phase, Phase::Confirmed | Phase::RolledBack)) {
        exchange.clean();
    }
    if exchange.folder.exists() {
        bail!("Uma atualização anterior não terminou. Feche o launcher e abra de novo.");
    }
    let prepared = prepare(&exchange, release, task);
    if prepared.is_err() {
        exchange.clean();
    }
    prepared
}

fn prepare(exchange: &Exchange, release: &Release, task: &Task) -> Result<()> {
    const NO_ROOM: &str =
        "O launcher não pode gravar na pasta onde ele está. Baixe a versão nova em github.com/ryanbworks/launcher-rust/releases.";
    task.stage(format!("Baixando o Eternal Launcher {}", release.version));
    std::fs::create_dir(&exchange.folder).context(NO_ROOM)?;
    write_atomic(&exchange.file("manifest.json"), &release.envelope).context(NO_ROOM)?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|_| anyhow::anyhow!("O sistema não gerou um número aleatório."))?;
    let mut journal = Journal { phase: Phase::Prepared, nonce: hex(&nonce), original_hash: hash(&exchange.program) };
    exchange.record(&mut journal, Phase::Prepared).context(NO_ROOM)?;
    let next = exchange.file("next.exe");
    let mut download = Download::new(format!("{}{}", trust::server(), release.path), next.clone());
    (download.checksum, download.size) = (Some(Checksum::Sha256(release.sha256.clone())), Some(release.size));
    download_all(vec![download], &[], true, task)?;
    if !genuine(&next, release) {
        bail!("O arquivo da atualização não passou na verificação.");
    }
    std::fs::File::options().write(true).open(&next)?.sync_all()?;
    task.stage("Trocando o launcher");
    let helper = exchange.file("helper.exe");
    std::fs::copy(&exchange.program, &helper).context(NO_ROOM)?;
    let handoff = Handle::event(&journal.event("Handoff")).context("O Windows não criou o aviso da troca.")?;
    let mut child = quiet_command(&helper)
        .args([OsStr::new(APPLY), std::process::id().to_string().as_ref(), exchange.program.as_ref(), journal.nonce.as_ref()])
        .current_dir(&exchange.folder)
        .spawn()
        .context("O Windows não abriu o programa que faz a troca.")?;
    if task.is_cancelled() || !handoff.before(&child, 10_000) {
        let _ = child.kill();
        let _ = child.wait();
        task.check()?;
        bail!("Não foi possível preparar a troca do launcher.");
    }
    log::info!(target: "atualizacao", "Versão {} pronta; o launcher vai fechar para a troca", release.version);
    Ok(())
}

/// The path of a process that is still running.
fn program_of(process: &Handle) -> Option<PathBuf> {
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    // SAFETY: the length given is the one of the buffer, and the call writes how much it used.
    let answered = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) };
    (answered != 0).then(|| PathBuf::from(String::from_utf16_lossy(&path[..length as usize])))
}

/// The helper: exchanges the launcher once it closes. Returns the code of the process.
fn apply(helper: &Path, parent: u32, program: PathBuf, nonce: &str) -> i32 {
    let exchange = Exchange::of(program);
    let ours = exchange.program.is_absolute() && plain(&exchange.folder, true) && same_file(helper, &exchange.file("helper.exe"));
    if !ours {
        return 2;
    }
    let Some(_updating) = Mutex::take(&mutex_name(&exchange.program, true), 5_000) else { return 2 };
    let Some(mut journal) = exchange.journal().filter(|journal| journal.phase == Phase::Prepared && journal.nonce == nonce) else {
        return 2;
    };
    // SAFETY: the call has no pointers; a process that ended gives no handle.
    let parent = Handle::new(unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, parent) });
    let Some(parent) = parent.filter(|parent| program_of(parent).is_some_and(|path| same_file(&path, &exchange.program))) else { return 2 };
    if hash(&exchange.program) != journal.original_hash || hash(helper) != journal.original_hash {
        return 2;
    }
    let Some(release) = exchange.release().filter(|release| release.is_news() && genuine(&exchange.file("next.exe"), release)) else {
        return 2;
    };
    let Some(ready) = Handle::event(&journal.event("Ready")) else { return 2 };
    if !Handle::signal(&journal.event("Handoff")) || !parent.wait(PATIENCE) {
        return 2;
    }
    let exchanged = || -> Result<Child> {
        let next = exchange.file("next.exe");
        if !genuine(&next, &release) {
            bail!("o arquivo mudou");
        }
        let mut journal = journal.clone();
        exchange.record(&mut journal, Phase::Applying)?;
        replace(&exchange.program, &next, &exchange.file("previous.exe"))?;
        exchange.record(&mut journal, Phase::Applied)?;
        Ok(exchange.open(COMPLETE, nonce)?)
    };
    let Ok(mut child) = exchanged() else {
        exchange.reopen_previous(&mut journal);
        return 1;
    };
    if !ready.before(&child, PATIENCE) {
        // Only this process, opened here, may be ended.
        let _ = child.kill();
        let _ = child.wait();
        exchange.reopen_previous(&mut journal);
        return 1;
    }
    if exchange.record(&mut journal, Phase::Confirmed).is_err() {
        return 1;
    }
    exchange.clean();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_is_the_one_previous_versions_write() {
        let journal: Journal = serde_json::from_str(r#"{"phase":"rolledback","nonce":"n","originalHash":"h"}"#).unwrap();
        assert_eq!(journal.phase, Phase::RolledBack);
        assert_eq!(serde_json::to_string(&journal).unwrap(), r#"{"phase":"rolledback","nonce":"n","originalHash":"h"}"#);
        assert_eq!(journal.event("Ready"), "Local\\EternalLauncher.Ready.n");
    }

    #[test]
    fn cleaning_leaves_what_is_not_ours() {
        let folder = std::env::temp_dir().join(format!("eternal-update-{}", std::process::id()));
        let exchange = Exchange::of(folder.join("Launcher.exe"));
        assert!(exchange.folder.ends_with("Launcher.exe.update"));
        std::fs::create_dir_all(&exchange.folder).unwrap();
        for name in ["next.exe", "helper.exe", "transaction.json", "minhas notas.txt"] {
            std::fs::write(exchange.file(name), "x").unwrap();
        }
        exchange.clean();
        let left: Vec<_> = std::fs::read_dir(&exchange.folder).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["minhas notas.txt"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_a_64_bit_program_is_a_program() {
        assert!(is_program(&std::fs::read(std::env::current_exe().unwrap()).unwrap()));
        let library = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/kernel32.dll");
        assert!(!is_program(&std::fs::read(library).unwrap()));
        for bad in [&b""[..], b"MZ", b"<html>"] {
            assert!(!is_program(bad));
        }
    }
}
