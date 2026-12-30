//! Finds functions that nothing uses anymore. It goes by names alone, so one that is
//! listed has a name that nothing else in the project says. What isn't certain is left out.

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

use crate::declarations::declared;
use crate::names::last_name;
use crate::read::place;
use crate::{Place, Source};

/// Nested deeper than this, a text isn't written by hand.
const DEEPEST: usize = 1_500;

/// The system or a tool calls these.
const STARTED: &[&str] = &[
    "main",
    "wmain",
    "WinMain",
    "wWinMain",
    "DllMain",
    "LLVMFuzzerTestOneInput",
    // Unity, the framework for tests.
    "setUp",
    "tearDown",
    "suiteSetUp",
    "suiteTearDown",
];

/// The compiler or the C++ library calls these, such as those for a loop over all elements.
const CALLED_SILENTLY: &[&str] = &[
    "begin",
    "end",
    "cbegin",
    "cend",
    "swap",
    "what",
    "get",
    "format",
    "parse",
    "allocate",
    "deallocate",
    "construct",
    "destroy",
    "max_size",
    "select_on_container_copy_construction",
    "get_return_object",
    "get_return_object_on_allocation_failure",
    "initial_suspend",
    "final_suspend",
    "return_void",
    "return_value",
    "yield_value",
    "unhandled_exception",
    "await_ready",
    "await_suspend",
    "await_resume",
    "await_transform",
    "lock",
    "unlock",
    "try_lock",
    "hash_value",
    "to_json",
    "from_json",
];

/// Words that say that a function is for programs elsewhere, such as `MYLIB_API`.
const FOR_OTHERS: &[&str] = &["API", "EXPORT", "KEEPALIVE", "PUBLIC", "INTERRUPT", "ISR"];

/// A function that nothing uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unused {
    pub name: String,
    /// Its name where its code is.
    pub place: Place,
    /// Another function that uses it, which nothing uses either.
    pub used_by: Option<String>,
}

struct Function {
    name: String,
    place: Place,
    /// Whatever it is called, something can use it.
    is_needed: bool,
    is_static: bool,
    /// The names in its code.
    says: HashSet<String>,
}

#[derive(Default)]
struct Found {
    functions: Vec<Function>,
    /// The names outside of functions.
    says: HashSet<String>,
    /// How names begin and end that macros put together with `##`.
    pieces: HashSet<String>,
}

/// Takes a moment for a large project.
pub fn unused(sources: &[Source]) -> Vec<Unused> {
    let mut found = Found::default();
    let mut parser = Parser::new();
    for (index, source) in sources.iter().enumerate() {
        let language = match source.is_cpp {
            true => tree_sitter_cpp::LANGUAGE.into(),
            false => tree_sitter_c::LANGUAGE.into(),
        };
        parser
            .set_language(&language)
            .expect("made for this version of Tree-sitter");
        if let Some(tree) = parser.parse(&*source.text, None) {
            found.walk(tree.root_node(), index, &source.text);
        }
    }
    let has_start = sources.iter().any(|source| source.cell.is_some())
        || found
            .functions
            .iter()
            .any(|it| STARTED[..5].contains(&it.name.as_str()));
    found.sort_out(has_start)
}

impl Found {
    fn walk(&mut self, root: Node, source: usize, text: &str) {
        let mut open = vec![(root, None::<usize>, 0)];
        while let Some((node, mut inside, depth)) = open.pop() {
            match node.kind() {
                "comment" => continue,
                "function_definition" => {
                    if let Some(function) = read(node, source, text) {
                        self.functions.push(function);
                        inside = Some(self.functions.len() - 1);
                    }
                }
                // What is in a macro is only used if the macro is, but nobody knows where.
                "preproc_arg" => {
                    let code = &text[node.byte_range()];
                    words(code).for_each(|word| self.say(None, word));
                    self.note_pieces(code);
                    continue;
                }
                // `dlsym` and tables of commands find functions by such a name.
                "string_content" => {
                    words(&text[node.byte_range()]).for_each(|word| self.say(inside, word));
                }
                "identifier"
                | "field_identifier"
                | "type_identifier"
                | "namespace_identifier"
                | "statement_identifier"
                    if !is_name_of_function(node) =>
                {
                    self.say(inside, &text[node.byte_range()]);
                }
                _ => {}
            }
            // Text that can't be read as code, or not by us.
            if node.is_error() || depth > DEEPEST {
                words(&text[node.byte_range()]).for_each(|word| self.say(None, word));
                if depth > DEEPEST {
                    continue;
                }
            }
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                open.push((child, inside, depth + 1));
            }
        }
    }

    fn say(&mut self, inside: Option<usize>, word: &str) {
        let says = match inside {
            Some(function) => &mut self.functions[function].says,
            None => &mut self.says,
        };
        if !says.contains(word) {
            says.insert(word.to_owned());
        }
    }

    fn note_pieces(&mut self, code: &str) {
        let parts: Vec<_> = code.split("##").collect();
        for pair in parts.windows(2) {
            let before = pair[0].trim_end().rsplit(|it: char| !is_letter(it)).next();
            let after = pair[1].trim_start().split(|it: char| !is_letter(it)).next();
            // Shorter ones are most likely parameters of the macro.
            let pieces = before.into_iter().chain(after).filter(|it| it.len() > 2);
            self.pieces.extend(pieces.map(str::to_owned));
        }
    }

    fn sort_out(self, has_start: bool) -> Vec<Unused> {
        let mut named: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, function) in self.functions.iter().enumerate() {
            named.entry(&function.name).or_default().push(index);
        }
        let mut is_used = vec![false; self.functions.len()];
        let mut waiting = Vec::new();
        let is_pasted = |name: &str| {
            let mut pieces = self.pieces.iter();
            pieces.any(|piece| name.starts_with(piece.as_str()) || name.ends_with(piece.as_str()))
        };
        for (index, function) in self.functions.iter().enumerate() {
            // Without a program, everything that isn't static is for programs elsewhere.
            if function.is_needed
                || self.says.contains(&function.name)
                || !(has_start || function.is_static)
                || is_pasted(&function.name)
            {
                is_used[index] = true;
                waiting.push(index);
            }
        }
        while let Some(index) = waiting.pop() {
            for word in &self.functions[index].says {
                for &used in named.get(word.as_str()).into_iter().flatten() {
                    if !std::mem::replace(&mut is_used[used], true) {
                        waiting.push(used);
                    }
                }
            }
        }
        let mut unused = Vec::new();
        // The first one that uses a name, and another one, because one can use itself.
        let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
        for (function, _) in self.functions.iter().zip(is_used).filter(|(_, used)| !used) {
            for word in function
                .says
                .iter()
                .filter(|it| named.contains_key(it.as_str()))
            {
                let users = users.entry(word).or_default();
                if users.len() < 2 && !users.contains(&function.name.as_str()) {
                    users.push(&function.name);
                }
            }
            unused.push(function);
        }
        let mut found: Vec<Unused> = unused
            .into_iter()
            .map(|function| {
                let users = users.get(function.name.as_str()).into_iter().flatten();
                let mut others = users.filter(|user| **user != function.name);
                Unused {
                    name: function.name.clone(),
                    place: function.place,
                    used_by: others.next().map(|user| (*user).to_owned()),
                }
            })
            .collect();
        found.sort_by_key(|it| (it.place.source, it.place.start));
        found
    }
}

fn read(node: Node, source: usize, text: &str) -> Option<Function> {
    let written = declared(node.child_by_field_name("declarator")?)?;
    written.parameters?;
    let whole = *written.names.first()?;
    let name = last_name(whole);
    let words_of = |node: Node| text[node.byte_range()].to_owned();
    let own = words_of(name);
    let body = node.child_by_field_name("body");
    let head = &text[node.start_byte()..body.map_or(node.end_byte(), |body| body.start_byte())];
    let is_plain = matches!(name.kind(), "identifier" | "field_identifier");
    let class = class_around(node, text).or_else(|| {
        let scope = whole.child_by_field_name("scope")?;
        Some(words_of(scope))
    });
    let is_constructor = class.is_some_and(|class| {
        let class = class.split('<').next().unwrap_or("");
        class == own
    });
    let mut cursor = node.walk();
    let is_static = node
        .children(&mut cursor)
        .any(|it| it.kind() == "storage_class_specifier" && &text[it.byte_range()] == "static");
    let is_needed = !is_plain
        || is_constructor
        || body.is_none()
        || STARTED.contains(&own.as_str())
        || CALLED_SILENTLY.contains(&own.as_str())
        || own.starts_with("test")
        // A macro that makes a function, such as `TEST(list, grows)`.
        || !own.contains(|it: char| it.is_lowercase())
        || head.contains("__attribute__")
        || head.contains("[[")
        || head.contains("__declspec")
        || has_word_before(node, text)
        || words(head).any(|word| {
            ["virtual", "override", "final", "__interrupt"].contains(&word)
                || !word.contains(|it: char| it.is_lowercase())
                    && word.split('_').any(|part| FOR_OTHERS.contains(&part))
        })
        || is_for_c(node, text);
    Some(Function {
        name: own,
        place: place(name, source),
        is_needed,
        is_static: is_static || is_in_nameless(node),
        says: HashSet::new(),
    })
}

/// A word that Tree-sitter couldn't make sense of, such as `EMSCRIPTEN_KEEPALIVE`.
fn has_word_before(node: Node, text: &str) -> bool {
    let line = text[..node.start_byte()].trim_end_matches([' ', '\t']);
    let before = node.prev_sibling();
    before.is_some_and(|it| it.is_error() || it.kind() == "attribute_declaration")
        || line.chars().next_back().is_some_and(is_letter)
}

/// The class whose braces are around a function.
fn class_around(node: Node, text: &str) -> Option<String> {
    let mut list = node.parent()?;
    while matches!(
        list.kind(),
        "template_declaration" | "preproc_if" | "preproc_ifdef" | "preproc_else"
    ) {
        list = list.parent()?;
    }
    let class = (list.kind() == "field_declaration_list").then(|| list.parent())??;
    let name = class.child_by_field_name("name")?;
    Some(text[last_name(name).byte_range()].to_owned())
}

/// Something in another language can use what is in `extern "C"`.
fn is_for_c(node: Node, text: &str) -> bool {
    let mut around = node.parent();
    while let Some(it) = around {
        if it.kind() == "linkage_specification" {
            let language = it.child_by_field_name("value");
            return language.is_some_and(|it| text[it.byte_range()].contains("\"C\""));
        }
        around = it.parent();
    }
    false
}

/// `namespace { … }` keeps what is in it for the file, as `static` does.
fn is_in_nameless(node: Node) -> bool {
    let mut around = node.parent();
    while let Some(it) = around {
        if it.kind() == "namespace_definition" && it.child_by_field_name("name").is_none() {
            return true;
        }
        around = it.parent();
    }
    false
}

/// Whether this is only where a function gets its name, which isn't a use of it.
fn is_name_of_function(name: Node) -> bool {
    let mut node = name;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "qualified_identifier" => {
                if parent.child_by_field_name("name") != Some(node) {
                    return false;
                }
            }
            "function_declarator" => {
                if parent.child_by_field_name("declarator") != Some(node) {
                    return false;
                }
                return is_declaration(parent);
            }
            "parenthesized_declarator" => {}
            _ => return false,
        }
        node = parent;
    }
    false
}

/// `Ship ship(first)` looks like a function too, but then the names inside count.
fn is_declaration(declarator: Node) -> bool {
    let mut node = declarator;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "declaration" | "field_declaration" | "function_definition" | "friend_declaration" => {
                return true;
            }
            "pointer_declarator"
            | "reference_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator"
            | "function_declarator" => node = parent,
            _ => return false,
        }
    }
    false
}

fn is_letter(it: char) -> bool {
    it.is_alphanumeric() || it == '_'
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|it: char| !is_letter(it))
        .filter(|word| word.starts_with(|it: char| !it.is_numeric()))
}
