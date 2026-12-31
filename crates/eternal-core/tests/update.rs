//! Real exchanges of a program by a newer one, in folders of their own:
//! `cargo test -p eternal-core --features update-test --test update`
//!
//! This same program is the launcher of the tests. Its version is written after the end of the
//! file, and some versions misbehave on purpose.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if std::env::var_os("ETERNAL_UPDATE_SERVER").is_some() { windows::launcher() } else { windows::scenarios() }
}

#[cfg(windows)]
mod windows {
    use base64::Engine;
    use base64::prelude::BASE64_STANDARD;
    use eternal_core::hash::sha256;
    use eternal_core::task::Task;
    use eternal_core::update;
    use rsa::pkcs8::{EncodePublicKey, LineEnding};
    use rsa::rand_core::OsRng;
    use rsa::{Pss, RsaPrivateKey};
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// Ends before showing anything.
    const BROKEN: &str = "4.0.8";
    /// Opens and never gets to show its window.
    const STUCK: &str = "4.0.9";
    /// Only keeps its file in use, like a message nobody closed.
    const FORGOTTEN: &str = "--esquecido";

    fn note(text: &str) {
        let file = std::env::current_exe().unwrap().with_file_name("notas.txt");
        let mut notes = std::fs::File::options().create(true).append(true).open(file).unwrap();
        writeln!(notes, "{text}").unwrap();
    }

    pub fn launcher() {
        let arguments: Vec<_> = std::env::args_os().skip(1).collect();
        if arguments.first().is_some_and(|first| first == FORGOTTEN) {
            return std::thread::sleep(Duration::from_secs(120));
        }
        let mut session = update::begin(&arguments).unwrap_or_else(|code| std::process::exit(code));
        let version = update::current();
        note(&format!("abriu {version}"));
        match version.as_str() {
            BROKEN => std::process::exit(3),
            STUCK => std::thread::sleep(Duration::from_secs(120)),
            _ => {}
        }
        if let Some(warning) = &session.warning {
            note(&format!("aviso: {warning}"));
        }
        session.window_ready();
        if arguments.is_empty() {
            match update::check() {
                Ok(Some(release)) => match update::install(&release, &Task::default()) {
                    Ok(()) => return note("fechou para a troca"),
                    Err(error) => note(&format!("não instalou: {error:#}")),
                },
                Ok(None) => note("nada novo"),
                Err(error) => note(&format!("não consultou: {error:#}")),
            }
        }
        // Time to clean up after an exchange.
        std::thread::sleep(Duration::from_secs(2));
        if !arguments.is_empty() {
            note("fechou");
        }
    }

    struct Place {
        folder: PathBuf,
        key: PathBuf,
        server: String,
    }

    impl Place {
        /// A folder with a launcher in version 4.0.0 and a server with these answers.
        fn new(name: &str, private: &RsaPrivateKey, answers: Vec<(String, Vec<u8>)>) -> Self {
            let folder = std::env::temp_dir().join(format!("eternal-troca-{}", std::process::id())).join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("Meu Launcher.exe"), program("4.0.0")).unwrap();
            let key = folder.join("chave.pem");
            std::fs::write(&key, private.to_public_key().to_public_key_pem(LineEnding::LF).unwrap()).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let server = format!("http://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                    let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_owned();
                    while lines.next().is_some_and(|line| !line.is_empty()) {}
                    let body = answers.iter().find(|(known, _)| *known == path).map(|(_, body)| body.as_slice());
                    let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                    let body = body.unwrap_or_default();
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(body);
                }
            });
            Self { folder, key, server }
        }

        fn launcher(&self) -> PathBuf {
            self.folder.join("Meu Launcher.exe")
        }

        fn command(&self) -> Command {
            let mut launcher = Command::new(self.launcher());
            launcher.env("ETERNAL_UPDATE_SERVER", &self.server).env("ETERNAL_UPDATE_KEY", &self.key);
            launcher
        }

        fn open(&self) {
            assert!(self.command().status().unwrap().success());
        }

        fn notes(&self) -> Vec<String> {
            let notes = std::fs::read_to_string(self.folder.join("notas.txt")).unwrap_or_default();
            notes.lines().map(str::to_owned).collect()
        }

        /// Waits for the launchers that open one another.
        fn wait(&self, last: &str) -> Vec<String> {
            let started = Instant::now();
            while !self.notes().iter().any(|note| note == last) {
                assert!(started.elapsed() < Duration::from_secs(60), "{:?}: {:?}", self.folder, self.notes());
                std::thread::sleep(Duration::from_millis(100));
            }
            self.notes()
        }

        fn version(&self) -> String {
            let bytes = std::fs::read(self.launcher()).unwrap();
            String::from_utf8_lossy(&bytes[bytes.len() - 6..]).trim().to_owned()
        }

        fn leftovers(&self) -> bool {
            self.folder.join("Meu Launcher.exe.update").exists()
        }
    }

    fn program(version: &str) -> Vec<u8> {
        let mut bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        bytes.extend(format!("\nversion={version}\n").bytes());
        bytes
    }

    fn announce(private: &RsaPrivateKey, version: &str, program: &[u8]) -> (String, Vec<u8>) {
        let path = format!("/launcher/releases/{version}/EternalLauncher.exe");
        let (size, sha256) = (program.len(), sha256(program));
        let payload = serde_json::json!({
            "version": version, "codename": "Teste", "architecture": "x64", "path": path, "size": size, "sha256": sha256,
        })
        .to_string();
        let signature = private.sign_with_rng(&mut OsRng, Pss::new_with_salt::<Sha256>(32), &Sha256::digest(&payload)).unwrap();
        let (payload, signature) = (BASE64_STANDARD.encode(payload), BASE64_STANDARD.encode(signature));
        let envelope = serde_json::json!({"schemaVersion": 1, "payload": payload, "signature": signature});
        ("/launcher/latest.json".to_owned(), envelope.to_string().into_bytes())
    }

    fn release(private: &RsaPrivateKey, version: &str) -> Vec<(String, Vec<u8>)> {
        let new = program(version);
        vec![announce(private, version, &new), (format!("/launcher/releases/{version}/EternalLauncher.exe"), new)]
    }

    pub fn scenarios() {
        let private = &RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
        type Scenario = fn(&RsaPrivateKey);
        let all: [(&str, Scenario); 8] = [
            ("o novo entra no lugar", |private| {
                let place = Place::new("novo", private, release(private, "4.0.1"));
                place.open();
                assert_eq!(place.wait("fechou"), ["abriu 4.0.0", "fechou para a troca", "abriu 4.0.1", "fechou"]);
                assert_eq!(place.version(), "4.0.1");
                assert!(!place.leftovers(), "sobrou a pasta da troca");
                place.open();
                assert_eq!(place.notes().last().unwrap(), "nada novo");
            }),
            ("um novo que não abre sai, e o anterior volta", |private| {
                let place = Place::new("quebrado", private, release(private, BROKEN));
                place.open();
                let notes = place.wait("fechou");
                assert_eq!(
                    notes,
                    [
                        "abriu 4.0.0",
                        "fechou para a troca",
                        "abriu 4.0.8",
                        "abriu 4.0.0",
                        "aviso: A atualização falhou. A versão anterior voltou.",
                        "fechou"
                    ]
                );
                assert_eq!(place.version(), "4.0.0");
            }),
            ("um novo que trava também", |private| {
                let place = Place::new("travado", private, release(private, STUCK));
                place.open();
                assert!(place.wait("fechou").contains(&"aviso: A atualização falhou. A versão anterior voltou.".to_owned()));
                assert_eq!(place.version(), "4.0.0");
            }),
            ("um arquivo trocado no caminho não entra", |private| {
                let mut answers = release(private, "4.0.1");
                *answers[1].1.last_mut().unwrap() ^= 1;
                let place = Place::new("trocado", private, answers);
                place.open();
                assert!(place.notes()[1].contains("chegou diferente do original"), "{:?}", place.notes());
                assert_eq!(place.version(), "4.0.0");
                assert!(!place.leftovers());
            }),
            ("outra assinatura ou uma versão mais velha não entram", |private| {
                let stranger = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
                let place = Place::new("estranho", private, release(&stranger, "4.0.1"));
                place.open();
                assert!(place.notes()[1].contains("assinatura"), "{:?}", place.notes());
                for version in ["4.0.0", "3.9.9"] {
                    let place = Place::new(version, private, release(private, version));
                    place.open();
                    assert_eq!(place.notes(), ["abriu 4.0.0", "nada novo"]);
                }
            }),
            ("uma troca interrompida termina na próxima abertura", |private| {
                let place = Place::new("interrompida", private, release(private, "4.0.1"));
                let exchange = place.folder.join("Meu Launcher.exe.update");
                std::fs::create_dir(&exchange).unwrap();
                std::fs::rename(place.launcher(), exchange.join("previous.exe")).unwrap();
                std::fs::write(place.launcher(), program("4.0.1")).unwrap();
                std::fs::write(exchange.join("manifest.json"), &release(private, "4.0.1")[0].1).unwrap();
                let old = sha256(&program("4.0.0"));
                let record = format!(r#"{{"phase":"applied","nonce":"{}","originalHash":"{old}"}}"#, "0".repeat(32));
                std::fs::write(exchange.join("transaction.json"), record).unwrap();
                place.open();
                place.open();
                assert_eq!(place.notes(), ["abriu 4.0.1", "nada novo", "abriu 4.0.1", "nada novo"]);
                assert!(!place.leftovers());
            }),
            ("quem abre o launcher durante a troca não a desfaz", |private| {
                let place = Place::new("apressado", private, release(private, "4.0.1"));
                place.open();
                let mut clicks = Vec::new();
                while !place.notes().contains(&"abriu 4.0.1".to_owned()) {
                    assert!(clicks.len() < 200, "{:?}", place.notes());
                    // For a moment there is no program in that place.
                    clicks.extend(place.command().spawn().ok());
                    std::thread::sleep(Duration::from_millis(100));
                }
                assert_eq!(place.wait("fechou"), ["abriu 4.0.0", "fechou para a troca", "abriu 4.0.1", "fechou"]);
                assert_eq!(place.version(), "4.0.1");
                for mut click in clicks {
                    click.wait().unwrap();
                }
            }),
            ("um aviso esquecido na tela não trava as próximas", |private| {
                let place = Place::new("esquecido", private, release(private, "4.0.1"));
                let mut forgotten = place.command().arg(FORGOTTEN).spawn().unwrap();
                place.open();
                place.wait("fechou");
                assert!(place.leftovers(), "o arquivo anterior ainda está em uso");
                place.open();
                forgotten.kill().unwrap();
                forgotten.wait().unwrap();
                place.open();
                assert_eq!(place.notes()[4..], ["abriu 4.0.1", "nada novo", "abriu 4.0.1", "nada novo"]);
                assert!(!place.leftovers(), "sobrou a pasta da troca");
            }),
        ];
        // The one that hangs takes half a minute, so they run side by side.
        let failed = std::thread::scope(|scope| {
            let running: Vec<_> = all.iter().map(|(name, scenario)| (name, scope.spawn(move || scenario(private)))).collect();
            running
                .into_iter()
                .filter_map(|(name, thread)| {
                    let ok = thread.join().is_ok();
                    println!("{name} ... {}", if ok { "ok" } else { "FALHOU" });
                    (!ok).then_some(name)
                })
                .count()
        });
        let _ = std::fs::remove_dir_all(Path::new(&std::env::temp_dir()).join(format!("eternal-troca-{}", std::process::id())));
        assert_eq!(failed, 0);
    }
}
