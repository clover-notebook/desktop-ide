//! Answers the questions of an editor with a CMake file, like clangd does for C.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use clover_cmake::assist::{self, Project, Spot, Suggestion, What};
use clover_cmake::help::Help;
use clover_language::clangd;
use clover_language::lsp_types::{self, *};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::component::input::{
    CompletionProvider, DefinitionProvider, HoverProvider, Rope, RopeExt,
};
use gpui_kit::{App, Task, WeakEntity, Window};

use super::Code;
use crate::document::Document;
use crate::preferences::settings;

/// More CMake files than these aren't read for each question.
const MOST_READ: usize = 300;

/// What the CMake of this computer says about itself. While there is none, the next
/// question looks for it again: the app may have downloaded it meanwhile.
fn help() -> Arc<Help> {
    static KNOWN: Mutex<Option<Arc<Help>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(help) = &*known {
        return help.clone();
    }
    match crate::builder::find_tools() {
        Some(tools) => known.insert(Arc::new(Help::read(&tools))).clone(),
        None => Arc::default(),
    }
}

/// Answers for one editor.
pub struct BuildHelper {
    pub code: WeakEntity<Code>,
    pub document: WeakEntity<Document>,
}

/// A question, with everything that an answer away from the window needs.
pub struct Question {
    folder: Option<PathBuf>,
    path: PathBuf,
    files: Arc<Vec<PathBuf>>,
    source: String,
    offset: usize,
}

impl Question {
    pub fn new(code: &Code, path: PathBuf, text: &Rope, offset: usize) -> Self {
        Self {
            folder: code.setup.as_ref().and_then(|setup| setup.folder.clone()),
            path,
            files: code.files.clone(),
            source: text.to_string(),
            offset,
        }
    }

    fn project(&self) -> Project {
        let beside = || self.path.parent().map(PathBuf::from).unwrap_or_default();
        let is_other = |path: &&PathBuf| clover_cmake::is_script(path) && **path != self.path;
        let others = self.files.iter().filter(is_other).take(MOST_READ);
        let read =
            |path: &PathBuf| Some((path.clone(), text::decode(&fs::read(path).ok()?)?.source));
        Project {
            root: self.folder.clone().unwrap_or_else(beside),
            path: self.path.clone(),
            files: self.files.to_vec(),
            others: others.filter_map(read).collect(),
        }
    }

    pub fn definition(&self) -> Option<LocationLink> {
        let Spot {
            path,
            line,
            column,
            length,
        } = assist::definition(&self.project(), &self.source, self.offset)?;
        let start = lsp_types::Position::new(line, column);
        let range = lsp_types::Range::new(start, lsp_types::Position::new(line, column + length));
        Some(LocationLink {
            origin_selection_range: None,
            target_uri: clangd::uri(&path)?,
            target_range: range,
            target_selection_range: range,
        })
    }
}

impl BuildHelper {
    fn question(&self, text: &Rope, offset: usize, cx: &App) -> Option<Question> {
        let path = self.document.upgrade()?.read(cx).path.clone();
        Some(Question::new(
            self.code.upgrade()?.read(cx),
            path,
            text,
            offset,
        ))
    }
}

fn markdown(value: String) -> MarkupContent {
    MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    }
}

fn item(suggestion: Suggestion, range: lsp_types::Range) -> CompletionItem {
    let (kind, detail) = match suggestion.what {
        What::Command => (CompletionItemKind::FUNCTION, "command"),
        What::Function => (CompletionItemKind::FUNCTION, t("of this project")),
        What::Variable => (CompletionItemKind::VARIABLE, "variable"),
        What::Property => (CompletionItemKind::PROPERTY, "property"),
        What::Module => (CompletionItemKind::MODULE, "module"),
        What::Keyword => (CompletionItemKind::KEYWORD, ""),
        What::Target => (CompletionItemKind::CLASS, "target"),
        What::File => (CompletionItemKind::FILE, "file"),
        What::Folder => (CompletionItemKind::FOLDER, "folder"),
    };
    let new_text = suggestion.text.unwrap_or_else(|| suggestion.name.clone());
    let explained = Some(suggestion.explanation).filter(|text| !text.is_empty());
    CompletionItem {
        label: suggestion.name,
        kind: Some(kind),
        detail: Some(detail.to_owned()).filter(|detail| !detail.is_empty()),
        documentation: explained.map(|text| Documentation::MarkupContent(markdown(text))),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
        ..CompletionItem::default()
    }
}

impl CompletionProvider for BuildHelper {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        asked: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let Some(question) = self.question(text, offset, cx) else {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        };
        let by_hand = asked.trigger_kind == CompletionTriggerKind::INVOKED;
        let text = text.clone();
        cx.background_executor().spawn(async move {
            let (source, offset) = (&question.source, question.offset);
            let found = assist::suggest(&help(), &question.project(), source, offset);
            let (start, found) = found.unwrap_or_default();
            // A number is no start of a name. And after a whole name, Enter should
            // start a new line instead of choosing the same name.
            let typed = &source[start.min(offset)..offset];
            let is_whole = found.first().is_some_and(|first| first.name == typed);
            if !by_hand && (is_whole || typed.starts_with(char::is_numeric)) {
                return Ok(CompletionResponse::Array(Vec::new()));
            }
            let range = lsp_types::Range::new(
                text.offset_to_position(start),
                text.offset_to_position(offset),
            );
            let items = found
                .into_iter()
                .map(|suggestion| item(suggestion, range))
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        let mut typed = new_text.chars();
        // Text that was pasted isn't a question.
        settings(cx).editor.completion
            && matches!((typed.next(), typed.next()), (Some(char), None)
                if char.is_alphanumeric() || "_{/.".contains(char))
    }
}

impl HoverProvider for BuildHelper {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let question = self.question(text, offset, cx);
        let Some(question) = question.filter(|_| super::may_explain(cx)) else {
            return Task::ready(Ok(None));
        };
        cx.background_executor().spawn(async move {
            let source = &question.source;
            let words = assist::explain(&help(), &question.project(), source, question.offset);
            Ok(words.map(|words| Hover {
                contents: HoverContents::Markup(markdown(words)),
                range: None,
            }))
        })
    }
}

impl DefinitionProvider for BuildHelper {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let Some(question) = self.question(text, offset, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        cx.background_executor()
            .spawn(async move { Ok(question.definition().into_iter().collect()) })
    }
}
