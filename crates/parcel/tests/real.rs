//! Builds a small program with a library of its own and reads the ZIP file again.

use std::fs;
use std::path::Path;
use std::process::Command;

use clover_parcel::{Notice, Parcel, find, needs};
use clover_toolchain::compiler::find_all;
use clover_toolchain::language::Language;
use clover_workspace::zip;

fn compile(folder: &Path, arguments: &[&str]) {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let all = find_all(Path::new(&included), Path::new(""));
    let compiler = all.iter().find(|it| !it.boxed).expect("a compiler");
    let mut command = compiler.command(Language::C);
    let output = command
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
}

#[test]
fn a_program_runs_where_it_was_unpacked() {
    let folder = tempfile::Builder::new().prefix("été ").tempdir().unwrap();
    let root = folder.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let code = r#"
        #include <stdio.h>
        int number(void);
        int main(void) {
            char text[20] = "";
            FILE *file = fopen("data/word.txt", "r");
            if (!file || !fgets(text, sizeof text, file)) return 1;
            printf("%s %d\n", text, number());
        }"#;
    write("main.c", code);
    write("lib/number.c", "int number(void) { return 42; }\n");
    write("data/word.txt", "The answer is");
    write("notes.txt", "Only for me");
    write("LICENSE", "Do what you want");
    let library = match () {
        () if cfg!(windows) => "number.dll",
        () if cfg!(target_os = "macos") => "libnumber.dylib",
        () => "libnumber.so",
    };
    fs::create_dir(root.join("made")).unwrap();
    let mut arguments = vec!["-shared", "-fPIC", "lib/number.c", "-o"];
    let made = format!("made/{library}");
    arguments.push(&made);
    if cfg!(target_os = "macos") {
        arguments.push("-Wl,-install_name,@rpath/libnumber.dylib");
    } else if cfg!(not(windows)) {
        arguments.push("-Wl,-soname,libnumber.so");
    }
    compile(root, &arguments);
    let mut arguments = vec!["main.c", made.as_str(), "-o", "program.exe"];
    if cfg!(target_os = "macos") {
        arguments.push("-Wl,-rpath,@executable_path");
    } else if cfg!(not(windows)) {
        arguments.push("-Wl,-rpath,$ORIGIN");
    }
    compile(root, &arguments);

    let program = root.join("program.exe");
    let needs = needs(&program, &[root.join("made")]);
    assert_eq!(needs.missing, Vec::<String>::new());
    assert_eq!(needs.libraries, [root.join("made").join(library)]);
    let contents = find(root, &[code.to_owned()]).unwrap();
    let used = contents.iter().filter(|it| it.is_used);
    let parcel = Parcel {
        name: "My answer".into(),
        program,
        libraries: needs.libraries,
        place: root.to_owned(),
        contents: used.map(|it| it.name.clone()).collect(),
        notices: vec![Notice {
            library: "number".into(),
            file: root.join("LICENSE"),
        }],
    };
    let target = root.join("answer.zip");
    let written = parcel.write(&target).unwrap();
    assert_eq!(written.files, 4);

    let archive = fs::read(&target).unwrap();
    let entries = zip::entries(&archive).unwrap();
    let names: Vec<_> = entries.iter().map(|it| it.name.clone()).collect();
    let expected = [
        "My answer/My answer.exe".to_owned(),
        format!("My answer/{library}"),
        "My answer/data/word.txt".to_owned(),
        "My answer/licenses/number LICENSE.txt".to_owned(),
    ];
    assert_eq!(names, expected);

    let elsewhere = tempfile::tempdir().unwrap();
    for entry in &entries {
        let path = elsewhere.path().join(&entry.name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, zip::contents(&archive, entry).unwrap()).unwrap();
        #[cfg(unix)]
        if entry.runs {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let place = elsewhere.path().join("My answer");
    // So that nothing is found where it was built.
    fs::remove_dir_all(root.join("made")).unwrap();
    let output = Command::new(place.join("My answer.exe"))
        .current_dir(&place)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert_eq!(said.trim_end(), "The answer is 42");
}
