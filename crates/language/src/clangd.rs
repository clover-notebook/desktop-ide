//! clangd, which reads C and C++ like Clang does: where it is, how it starts, and the
//! names of files in its language.

use std::path::{Path, PathBuf};
use std::{env, io};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::process;
use lsp_types::{
    ClientCapabilities, CodeActionClientCapabilities, CodeActionKind, CodeActionKindLiteralSupport,
    CodeActionLiteralSupport, CompletionClientCapabilities, CompletionItemCapability,
    DocumentSymbolClientCapabilities, GeneralClientCapabilities, HoverClientCapabilities,
    InitializeParams, MarkupKind, ParameterInformationSettings, PositionEncodingKind,
    PublishDiagnosticsClientCapabilities, RenameClientCapabilities,
    SignatureHelpClientCapabilities, SignatureInformationSettings, TextDocumentClientCapabilities,
    Uri, WindowClientCapabilities, WorkspaceClientCapabilities, WorkspaceEditClientCapabilities,
    WorkspaceFolder,
};

use crate::server::{Event, Server};

/// Where Linux systems put clangd when they allow several versions of it.
const NEWEST: u32 = 40;
const OLDEST: u32 = 14;

/// The one that belongs to the compiler, or else any on this computer.
pub fn find(compiler: &Compiler) -> Option<PathBuf> {
    let file = format!("clangd{}", env::consts::EXE_SUFFIX);
    let beside = |program: &Path| Some(program.parent()?.join(&file));
    let real = compiler.c.canonicalize().ok();
    let mut places: Vec<PathBuf> = [Some(compiler.c.as_path()), real.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(beside)
        .collect();
    let path = env::var_os("PATH").unwrap_or_default();
    places.extend(env::split_paths(&path).map(|folder| folder.join(&file)));
    if cfg!(target_os = "macos") {
        // `/usr/bin/clang` on a Mac only passes on to the real one.
        for folder in [
            "/Library/Developer/CommandLineTools/usr/bin",
            "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin",
        ] {
            places.push(Path::new(folder).join(&file));
        }
    } else if cfg!(target_os = "linux") {
        places.push(Path::new("/usr/bin").join(&file));
        places.extend(
            (OLDEST..=NEWEST)
                .rev()
                .map(|version| format!("/usr/bin/clangd-{version}").into()),
        );
    }
    places.into_iter().find(|place| place.is_file())
}

/// The one that came with the app, for compilers that have none.
pub fn in_folder(folder: &Path) -> Option<PathBuf> {
    let program = folder.join(format!("clangd{}", env::consts::EXE_SUFFIX));
    program.is_file().then_some(program)
}

/// Starts it for the files of a folder. `place` has the list that `database` wrote.
/// Files named `.clangd` can add options, so they only count in folders that are
/// `trusted`. `advice` adds that of Clang-Tidy.
pub fn start(
    clangd: &Path,
    compiler: &Compiler,
    folder: &Path,
    place: &Path,
    trusted: bool,
    advice: bool,
    on_event: impl Fn(Event) + Send + 'static,
) -> io::Result<Server> {
    let mut command = process::command(clangd);
    command.envs(compiler.environment());
    command.current_dir(folder).args([
        "--background-index",
        "--background-index-priority=low",
        "--header-insertion=iwyu",
        "--header-insertion-decorators=false",
        "--completion-style=detailed",
        "--function-arg-placeholders=false",
        "--limit-results=200",
        // A rename that leaves out some files would break the project.
        "--rename-file-limit=0",
        "--limit-references=0",
        "--pch-storage=memory",
        "--log=error",
    ]);
    command.arg(joined("--compile-commands-dir=", place));
    command.arg(format!("--enable-config={trusted}"));
    command.arg(format!("--clang-tidy={advice}"));
    // On a Mac it starts `xcrun`, which it takes from the first folder that has one.
    if let Some(folder) = compiler.stand_ins() {
        let before = env::var_os("PATH").unwrap_or_default();
        let folders = std::iter::once(folder).chain(env::split_paths(&before));
        if let Ok(path) = env::join_paths(folders) {
            command.env("PATH", path);
        }
    }
    // It may ask only this compiler where its headers are.
    let mut drivers = joined("--query-driver=", &compiler.c);
    drivers.push(",");
    drivers.push(&compiler.cpp);
    command.arg(drivers);
    // More would make a laptop hot while a large project is read the first time.
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    command.arg(format!("-j={}", (threads / 2).clamp(1, 8)));
    let mut hello = serde_json::to_value(hello(folder))?;
    // Then it also tells which lines an `#if` leaves out.
    hello["capabilities"]["textDocument"]["inactiveRegionsCapabilities"] =
        serde_json::json!({ "inactiveRegions": true });
    Server::start(command, hello, on_event)
}

fn joined(option: &str, path: &Path) -> std::ffi::OsString {
    let mut argument = std::ffi::OsString::from(option);
    argument.push(path);
    argument
}

pub fn uri(path: &Path) -> Option<Uri> {
    url::Url::from_file_path(path).ok()?.as_str().parse().ok()
}

pub fn path(uri: &Uri) -> Option<PathBuf> {
    url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
}

/// What the app understands.
fn hello(folder: &Path) -> InitializeParams {
    let markup = vec![MarkupKind::Markdown, MarkupKind::PlainText];
    let actions = [CodeActionKind::QUICKFIX, CodeActionKind::REFACTOR];
    let text_document = TextDocumentClientCapabilities {
        completion: Some(CompletionClientCapabilities {
            completion_item: Some(CompletionItemCapability {
                documentation_format: Some(markup.clone()),
                ..Default::default()
            }),
            ..Default::default()
        }),
        hover: Some(HoverClientCapabilities {
            content_format: Some(markup),
            ..Default::default()
        }),
        signature_help: Some(SignatureHelpClientCapabilities {
            signature_information: Some(SignatureInformationSettings {
                documentation_format: Some(vec![MarkupKind::PlainText]),
                parameter_information: Some(ParameterInformationSettings {
                    label_offset_support: Some(true),
                }),
                active_parameter_support: Some(true),
            }),
            ..Default::default()
        }),
        code_action: Some(CodeActionClientCapabilities {
            code_action_literal_support: Some(CodeActionLiteralSupport {
                code_action_kind: CodeActionKindLiteralSupport {
                    value_set: actions.map(|kind| kind.as_str().to_owned()).into(),
                },
            }),
            ..Default::default()
        }),
        document_symbol: Some(DocumentSymbolClientCapabilities {
            hierarchical_document_symbol_support: Some(true),
            ..Default::default()
        }),
        publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
            related_information: Some(true),
            version_support: Some(true),
            ..Default::default()
        }),
        rename: Some(RenameClientCapabilities {
            prepare_support: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    InitializeParams {
        process_id: Some(std::process::id()),
        workspace_folders: uri(folder).map(|uri| {
            vec![WorkspaceFolder {
                uri,
                name: name.to_string_lossy().into_owned(),
            }]
        }),
        capabilities: ClientCapabilities {
            text_document: Some(text_document),
            workspace: Some(WorkspaceClientCapabilities {
                workspace_edit: Some(WorkspaceEditClientCapabilities {
                    document_changes: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            window: Some(WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            general: Some(GeneralClientCapabilities {
                // The editor counts letters, not bytes.
                position_encodings: Some(vec![PositionEncodingKind::UTF32]),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}
