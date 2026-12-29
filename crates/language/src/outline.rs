//! The names in a file and in a project: functions, types and what is inside of them.

use clover_words::t;
use lsp_types::request::Request;
use lsp_types::{
    DocumentSymbol, DocumentSymbolResponse, Position, Range, SymbolInformation, SymbolKind,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Namespace,
    Type,
    Enum,
    /// One of the names in an `enum`.
    Value,
    Function,
    Field,
    Variable,
    Macro,
    /// In a text, not in code.
    Heading,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub name: String,
    /// The code gives it none, so the one here is only for people.
    pub is_unnamed: bool,
    /// Such as its type, or an empty text.
    pub detail: String,
    pub kind: Kind,
    /// How many others it is inside of.
    pub depth: usize,
    /// Where the name itself is.
    pub place: Range,
    pub range: Range,
}

/// Those of one file, each before what is inside of it.
pub fn names(answer: Option<DocumentSymbolResponse>) -> Vec<Name> {
    let mut names = Vec::new();
    if let Some(DocumentSymbolResponse::Nested(symbols)) = answer {
        add(symbols, 0, false, &mut names);
    }
    names
}

fn add(symbols: Vec<DocumentSymbol>, depth: usize, in_enum: bool, names: &mut Vec<Name>) {
    let mut symbols = symbols.into_iter().peekable();
    while let Some(mut symbol) = symbols.next() {
        // `typedef struct { … } Pair;` is one thing for people, with the name at its end.
        // So is `typedef struct Pair { … } Pair;`.
        let is_alias = |other: &DocumentSymbol| {
            other.detail.as_deref() == Some("type alias")
                && inside(other.range, symbol.range.start)
                && (is_unnamed(&symbol.name) || other.name == symbol.name)
        };
        if symbol.kind != SymbolKind::NAMESPACE
            && let Some(alias) = symbols.next_if(is_alias)
            && is_unnamed(&symbol.name)
        {
            symbol.name = alias.name;
            symbol.selection_range = alias.selection_range;
        }
        let kind = match in_enum {
            true => Kind::Value,
            false => kind_of(symbol.kind),
        };
        let is_unnamed = is_unnamed(&symbol.name);
        let name = match symbol.name.strip_prefix("(anonymous ") {
            Some(rest) => t!("unnamed {kind}", kind = rest.trim_end_matches(')')),
            None => symbol.name,
        };
        names.push(Name {
            name,
            is_unnamed,
            detail: match kind {
                // It only repeats the name around it.
                Kind::Value => String::new(),
                _ => symbol.detail.unwrap_or_default(),
            },
            kind,
            depth,
            place: symbol.selection_range,
            range: symbol.range,
        });
        let children = symbol.children.unwrap_or_default();
        add(children, depth + 1, kind == Kind::Enum, names);
    }
}

fn is_unnamed(name: &str) -> bool {
    name.starts_with("(anonymous ")
}

fn inside(range: Range, place: Position) -> bool {
    range.start <= place && place <= range.end
}

pub fn kind_of(kind: SymbolKind) -> Kind {
    match kind {
        SymbolKind::NAMESPACE => Kind::Namespace,
        SymbolKind::ENUM => Kind::Enum,
        SymbolKind::ENUM_MEMBER => Kind::Value,
        SymbolKind::FUNCTION
        | SymbolKind::METHOD
        | SymbolKind::CONSTRUCTOR
        | SymbolKind::OPERATOR => Kind::Function,
        SymbolKind::FIELD | SymbolKind::PROPERTY => Kind::Field,
        SymbolKind::VARIABLE | SymbolKind::CONSTANT => Kind::Variable,
        // What clangd says about macros.
        SymbolKind::STRING => Kind::Macro,
        _ => Kind::Type,
    }
}

/// Looks for names in the whole project. clangd takes a limit, which isn't in the
/// protocol. Without one, names of the system leave no room for those of the project.
pub enum FindNames {}

#[derive(Debug, Serialize, Deserialize)]
pub struct Wanted {
    pub query: String,
    /// 0 is no limit.
    pub limit: usize,
}

impl Request for FindNames {
    type Params = Wanted;
    type Result = Option<Vec<SymbolInformation>>;
    const METHOD: &'static str = "workspace/symbol";
}

/// Adds the macros of a text to its names, because clangd leaves them out.
pub fn add_macros(names: &mut Vec<Name>, text: &str) {
    let mut in_comment = false;
    let mut guard = None;
    for (line, words) in text.lines().enumerate() {
        let directive = words.trim_start().strip_prefix('#').map(str::trim_start);
        let Some(directive) = directive.filter(|_| !in_comment) else {
            let (begin, end) = (words.rfind("/*"), words.rfind("*/"));
            in_comment = begin > end || (in_comment && end.is_none());
            continue;
        };
        if let Some(name) = directive.strip_prefix("ifndef ") {
            guard = Some(name.trim());
        }
        let Some(rest) = directive.strip_prefix("define").map(str::trim_start) else {
            continue;
        };
        let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
        let end = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
        let (name, rest) = rest.split_at(end);
        // The one that keeps a header from being read twice says nothing.
        if name.is_empty() || (rest.trim().is_empty() && guard == Some(name)) {
            continue;
        }
        let detail = match rest.strip_prefix('(').and_then(|rest| rest.split_once(')')) {
            Some((parameters, _)) => format!("({parameters})"),
            None => rest.trim_end_matches('\\').trim().to_owned(),
        };
        let start = words.len() - words.trim_start().len();
        let start = start + words[start..].find(name).unwrap_or(0);
        let column = words[..start].chars().count() as u32;
        let line = line as u32;
        let place = Range::new(
            Position::new(line, column),
            Position::new(line, column + name.chars().count() as u32),
        );
        let next = names.iter().position(|name| name.place.start.line > line);
        let next = next.unwrap_or(names.len());
        let is_around = |name: &&Name| name.range.start.line < line && line < name.range.end.line;
        let around = names[..next].iter().rev().find(is_around);
        let added = Name {
            name: name.to_owned(),
            is_unnamed: false,
            detail,
            kind: Kind::Macro,
            depth: around.map_or(0, |around| around.depth + 1),
            place,
            range: place,
        };
        names.insert(next, added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_macros_where_they_are() {
        let text = "#ifndef A_H\n#define A_H\n/*\n#define OLD 1\n*/\n#define SIZE 40\n# define LARGER(a, b) \\\n    ((a) > (b))\nstruct Boat {\n#define SAILS 2\n    int sails;\n};\n#endif\n";
        let at = |first, last| Range::new(Position::new(first, 0), Position::new(last, 0));
        let mut names = vec![Name {
            name: "Boat".to_owned(),
            is_unnamed: false,
            detail: "struct".to_owned(),
            kind: Kind::Type,
            depth: 0,
            place: at(8, 8),
            range: at(8, 11),
        }];
        add_macros(&mut names, text);
        let found: Vec<_> = names
            .iter()
            .map(|it| {
                (
                    it.name.as_str(),
                    it.detail.as_str(),
                    it.depth,
                    it.place.start,
                )
            })
            .collect();
        let expected = [
            ("SIZE", "40", 0, Position::new(5, 8)),
            ("LARGER", "(a, b)", 0, Position::new(6, 9)),
            ("Boat", "struct", 0, Position::new(8, 0)),
            ("SAILS", "2", 1, Position::new(9, 8)),
        ];
        assert_eq!(found, expected);
    }
}
