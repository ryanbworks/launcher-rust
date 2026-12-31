/// The name of this version, next to its number.
const CODENAME: &str = "Chama";

fn main() {
    println!("cargo:rustc-env=ETERNAL_CODENAME={CODENAME}");
    println!("cargo:rerun-if-changed=assets/eternal.ico");
    println!("cargo:rerun-if-changed=assets/eternal.manifest");
    // `cfg` in a build script is about the machine that compiles; the icon depends on the target.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/eternal.ico")
            .set("ProductName", "Eternal Launcher")
            .set("ProductVersion", &format!("{}-{CODENAME}", env!("CARGO_PKG_VERSION")))
            .set("OriginalFilename", "EternalLauncher.exe")
            .set("FileDescription", "Eternal Launcher")
            .set("CompanyName", "ryanbworks")
            .set("LegalCopyright", "Copyright (c) 2026 Ryan. MIT.")
            .set("Comments", env!("CARGO_PKG_REPOSITORY"))
            .set_manifest_file("assets/eternal.manifest")
            .compile()
            .expect("o ícone do executável não compilou");
    }
}
