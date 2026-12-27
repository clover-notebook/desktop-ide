//! Gives the program for Windows its icon and the version that its properties show.

use std::fmt::Write as _;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = std::path::absolute("../../packaging/windows/clover.ico").unwrap();
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.split('-').next().unwrap().replace('.', ",") + ",0";
    // A resource file reads \ as the start of a special letter.
    let icon = icon.to_str().unwrap().replace('\\', "/");
    let mut script = format!(
        "1 ICON \"{icon}\"\n1 VERSIONINFO\nFILEVERSION {numbers}\nPRODUCTVERSION {numbers}\n\
         BEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n"
    );
    for (name, value) in [
        ("FileDescription", "Clover Notebook"),
        ("ProductName", "Clover Notebook"),
        ("CompanyName", "Clover Notebook"),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "clover-notebook.exe"),
        ("FileVersion", version),
        ("ProductVersion", version),
    ] {
        writeln!(script, "VALUE \"{name}\", \"{value}\\0\"").unwrap();
    }
    script +=
        "END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n";
    let file = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("clover.rc");
    std::fs::write(&file, script).unwrap();
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
