//! Marks words in comments and texts that no chosen dictionary knows, and offers others.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use clover_comments::spelling::{Language, Speller};
use clover_language::lsp_types::CodeAction;
use clover_project::todos::Comments;
use clover_words::t;
use gpui_kit::base::input::{CorrectSpelling, LearnSpelling, SpellChecker};
use gpui_kit::component::input::{
    CodeActionProvider, EditorState, InputEvent, TextDecoration, TextDecorationCollection,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::*;
use serde_json::json;

use crate::look::{Look, c, look};
use crate::preferences::{Preferences, change, settings};

const WAIT: Duration = Duration::from_millis(300);
/// Reading a longer text again after each key would be felt.
const LARGEST: usize = 1_000_000;

/// Where a file has words.
#[derive(Clone, Copy, PartialEq)]
pub enum Words {
    Comments(Comments),
    Markdown,
}

/// The dictionaries, once for all editors.
#[derive(Default)]
pub struct Spelling {
    speller: Option<Arc<Speller>>,
    /// The languages and words that are in use now.
    chosen: clover_settings::settings::Spelling,
    accepted: Arc<HashSet<String>>,
    making: Option<Task<()>>,
}

struct Shared(Entity<Spelling>);

impl Global for Shared {}

pub fn start(cx: &mut App) {
    let spelling = cx.new(|cx| {
        cx.observe_global::<Preferences>(|this: &mut Spelling, cx| this.choose(cx))
            .detach();
        Spelling::default()
    });
    spelling.update(cx, |this, cx| this.choose(cx));
    cx.set_global(Shared(spelling));
}

impl Spelling {
    /// Uses what the settings say. Without checking, no dictionary is in memory.
    fn choose(&mut self, cx: &mut Context<Self>) {
        let wanted = settings(cx).spelling.clone();
        if wanted == self.chosen {
            return;
        }
        let words = wanted.words.iter().map(|word| word.to_lowercase());
        self.accepted = Arc::new(words.collect());
        let needs_others =
            wanted.check != self.chosen.check || wanted.languages != self.chosen.languages;
        self.chosen = wanted;
        if !needs_others {
            return cx.notify();
        }
        self.speller = None;
        self.making = None;
        cx.notify();
        if !self.chosen.check {
            return;
        }
        let languages: Vec<_> = self
            .chosen
            .languages
            .iter()
            .filter_map(|id| Language::find(id))
            .collect();
        if languages.is_empty() {
            return;
        }
        let made = cx
            .background_executor()
            .spawn(async move { Arc::new(Speller::new(&languages)) });
        self.making = Some(cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |this, cx| {
                this.speller = Some(made);
                cx.notify();
            });
        }));
    }

    fn finder(&self, words: Words) -> Option<Finder> {
        Some(Finder {
            speller: self.speller.clone()?,
            accepted: self.accepted.clone(),
            words,
        })
    }
}

/// Finds mistakes, also away from the window.
struct Finder {
    speller: Arc<Speller>,
    accepted: Arc<HashSet<String>>,
    words: Words,
}

impl Finder {
    fn find(&self, text: &str) -> Vec<Range<usize>> {
        if text.len() > LARGEST {
            return Vec::new();
        }
        let (speller, accepted) = (&self.speller, &self.accepted);
        match self.words {
            Words::Comments(kind) => speller.in_comments(text, &kind.ranges(text), accepted),
            Words::Markdown => speller.in_markdown(text, accepted),
        }
    }
}

/// Adds one of the person's own words.
fn accept(word: &str, cx: &mut App) {
    let word = word.to_lowercase();
    change(cx, |settings| {
        let words = &mut settings.spelling.words;
        if !words.contains(&word) {
            words.push(word);
            words.sort();
        }
    });
}

/// What the menu of a right click asks.
struct Checker {
    spelling: Entity<Spelling>,
    words: Words,
}

impl SpellChecker for Checker {
    fn misspelled_words(&self, text: &str, cx: &App) -> Vec<Range<usize>> {
        let finder = self.spelling.read(cx).finder(self.words);
        finder.map(|finder| finder.find(text)).unwrap_or_default()
    }

    fn guesses(&self, word: &str, cx: &App) -> Vec<SharedString> {
        let speller = self.spelling.read(cx).speller.as_ref();
        let all = speller.map(|speller| speller.suggest(word));
        all.into_iter().flatten().map(Into::into).collect()
    }

    fn learn(&self, word: &str, cx: &mut App) {
        accept(word, cx);
    }
}

/// The marks of one editor. The toolkit only draws its own in texts without colors.
struct Marks {
    editor: WeakEntity<EditorState>,
    words: Words,
    drawn: TextDecorationCollection,
    found: Vec<Range<usize>>,
    /// The end of a word without a mark, because someone may still write it.
    writing: Option<usize>,
    looking: Option<Task<()>>,
}

impl Marks {
    fn look_again(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.writing = None;
        let spelling = cx.global::<Shared>().0.clone();
        let (Some(finder), Some(editor)) =
            (spelling.read(cx).finder(self.words), self.editor.upgrade())
        else {
            self.looking = None;
            self.found.clear();
            return self.draw(cx);
        };
        let is_typing = !wait.is_zero();
        let editor = editor.downgrade();
        // Another change or another choice of languages drops this one.
        self.looking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let text = editor.read_with(cx, |editor, _| editor.text().clone());
            let Ok(text) = text else {
                return;
            };
            let work = cx
                .background_executor()
                .spawn(async move { finder.find(&text.to_string()) });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let cursor = editor.read_with(cx, |editor, _| editor.cursor()).ok();
                let is_new = found.iter().any(|range| Some(range.end) == cursor);
                this.writing = cursor.filter(|_| is_typing && is_new);
                this.found = found;
                this.draw(cx);
            });
        }));
    }

    fn draw(&self, cx: &mut App) {
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                color: Some(c(look(cx).func)),
                thickness: px(1.),
                wavy: true,
            }),
            ..Default::default()
        };
        let all = self.found.iter().cloned();
        let all = all
            .filter(|range| Some(range.end) != self.writing)
            .map(|range| TextDecoration::new(range, style))
            .collect();
        self.drawn.set(all, cx);
    }
}

/// Checks an editor while it is there.
pub fn follow(editor: &Entity<EditorState>, words: Words, cx: &mut App) {
    let spelling = cx.global::<Shared>().0.clone();
    let drawn = editor.update(cx, |editor, cx| {
        let checker = Checker {
            spelling: spelling.clone(),
            words,
        };
        editor.set_spell_checker(Some(Rc::new(checker)), cx);
        let providers = &mut editor.lsp_mut().code_action_providers;
        providers.insert(0, Rc::new(Corrections { words }));
        editor.create_decorations_collection(Vec::new(), cx)
    });
    let marks = cx.new(|cx| {
        cx.observe(&spelling, |this: &mut Marks, _, cx| {
            this.look_again(Duration::ZERO, cx);
        })
        .detach();
        cx.observe_global::<Look>(|this, cx| this.draw(cx)).detach();
        Marks {
            editor: editor.downgrade(),
            words,
            drawn,
            found: Vec::new(),
            writing: None,
            looking: None,
        }
    });
    marks.update(cx, |marks, cx| marks.look_again(Duration::ZERO, cx));
    // These also keep the marks as long as the editor.
    let same = marks.clone();
    cx.observe(editor, move |editor, cx| {
        let cursor = editor.read(cx).cursor();
        same.update(cx, |marks, cx| {
            // A change is about to be read anyway.
            if marks.writing.is_some_and(|end| end != cursor) {
                marks.writing = None;
                marks.draw(cx);
            }
        });
    })
    .detach();
    cx.subscribe(editor, move |_, event, cx| {
        if matches!(event, InputEvent::Change) {
            marks.update(cx, |marks, cx| marks.look_again(WAIT, cx));
        }
    })
    .detach();
}

/// Puts other words for the one under the pointer in a menu, if it isn't right.
pub fn menu(
    menu: NativeMenu,
    editor: &Entity<EditorState>,
    cx: &App,
) -> Result<NativeMenu, NativeMenu> {
    let editor = editor.read(cx);
    let mistake = editor.context_menu_misspelling(cx);
    let Some(mistake) = mistake.filter(|_| editor.is_editable()) else {
        return Err(menu);
    };
    let others = mistake.guesses.iter().fold(menu, |menu, guess| {
        let replacement = guess.clone();
        menu.menu(guess.clone(), Box::new(CorrectSpelling { replacement }))
    });
    let keep = t!("Add “{word}” to your words", word = mistake.word);
    Ok(others.menu(keep, Box::new(LearnSpelling)).separator())
}

/// Other words, in the same menu as the corrections of clangd.
struct Corrections {
    words: Words,
}

pub const ID: &str = "spelling";

impl CodeActionProvider for Corrections {
    fn id(&self) -> SharedString {
        ID.into()
    }

    fn code_actions(
        &self,
        editor: Entity<EditorState>,
        chosen: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<CodeAction>>> {
        let spelling = cx.global::<Shared>().0.read(cx);
        // A locked file stays as it is.
        let finder = spelling.finder(self.words);
        let Some(finder) = finder.filter(|_| editor.read(cx).is_editable()) else {
            return Task::ready(Ok(Vec::new()));
        };
        let text = editor.read(cx).text().to_string();
        let found = finder.find(&text).into_iter();
        let mut here = found.filter(|it| it.start <= chosen.start && chosen.end <= it.end);
        let Some(range) = here.next() else {
            return Task::ready(Ok(Vec::new()));
        };
        // Finding others takes longer than finding mistakes.
        cx.background_executor().spawn(async move {
            let word = text[range.clone()].to_owned();
            let others = finder.speller.suggest(&word);
            let others = others.into_iter().map(|other| CodeAction {
                title: other.clone(),
                data: Some(json!({ "from": range.start, "word": word, "to": other })),
                ..Default::default()
            });
            let keep = CodeAction {
                title: t!("Add “{word}” to your words", word),
                data: Some(json!({ "accept": word })),
                ..Default::default()
            };
            let mut all: Vec<_> = others.chain([keep]).collect();
            crate::code::make_room(&mut all);
            Ok(all)
        })
    }

    fn perform_code_action(
        &self,
        editor: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<()>> {
        let data = action.data.unwrap_or_default();
        if let Some(word) = data["accept"].as_str() {
            accept(word, cx);
            return Task::ready(Ok(()));
        }
        let place = data["from"].as_u64().map(|from| from as usize);
        let Some(((from, word), to)) = place.zip(data["word"].as_str()).zip(data["to"].as_str())
        else {
            return Task::ready(Ok(()));
        };
        let (range, word, to) = (from..from + word.len(), word.to_owned(), to.to_owned());
        // The editor is busy with this very call.
        window.defer(cx, move |window, cx| {
            editor.update(cx, |editor, cx| {
                // The text may have changed while the menu was open.
                let is_same =
                    range.end <= editor.text().len() && editor.text().slice(range.clone()) == *word;
                if is_same {
                    editor.set_selected_range(range, cx);
                    editor.replace(to, window, cx);
                }
            });
        });
        Task::ready(Ok(()))
    }
}
