//! Writes the functions that nearly every class or structure needs, such as a constructor,
//! getters and comparisons, from its fields, and the names of an enumeration. It reads the text with Tree-sitter, so nothing
//! has to compile yet.

mod c;
mod cpp;
mod enums;
mod kind;
mod place;
mod read;
mod write;

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use clover_words::{msg, t};

use enums::Cases;
pub use kind::Kind;
pub use read::read;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Choice {
    /// A constructor without parameters.
    Empty,
    /// From the values of the fields. In C, a function that returns one.
    Constructor,
    Getters,
    Setters,
    Equality,
    Order,
    /// The name of a value of an enumeration.
    Name,
    /// The value with a name.
    FromName,
    /// A list of all values.
    Values,
    Print,
}

impl Choice {
    pub const ALL: [Self; 10] = [
        Self::Constructor,
        Self::Empty,
        Self::Getters,
        Self::Setters,
        Self::Equality,
        Self::Order,
        Self::Name,
        Self::FromName,
        Self::Values,
        Self::Print,
    ];

    pub fn label(self, is_cpp: bool) -> &'static str {
        t(match self {
            Self::Constructor if is_cpp => msg("Constructor"),
            Self::Constructor => msg("Make one"),
            Self::Empty => msg("Constructor without values"),
            Self::Getters => msg("Getters"),
            Self::Setters => msg("Setters"),
            Self::Equality if is_cpp => msg("Compare with =="),
            Self::Equality => msg("Compare two"),
            Self::Order => msg("Sort with <"),
            Self::Name => msg("Name of a value"),
            Self::FromName => msg("Value from its name"),
            Self::Values => msg("List of all values"),
            Self::Print => msg("Print"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// As it is written, without the name, such as `const char *`.
    pub type_name: String,
    pub kind: Kind,
    /// How many elements it has in each direction, for an array.
    pub sizes: Vec<String>,
    pub is_const: bool,
    pub is_reference: bool,
}

impl Field {
    /// Without what only says that it is a field: `m_name`, `name_` and `_name`.
    fn plain_name(&self) -> &str {
        let name = self.name.strip_prefix("m_").unwrap_or(&self.name);
        let plain = name.trim_matches('_');
        let is_name = plain.starts_with(|first: char| first.is_alphabetic());
        if is_name { plain } else { &self.name }
    }

    fn is_array(&self) -> bool {
        !self.sizes.is_empty()
    }
}

/// A class or structure as the text has it.
#[derive(Clone, Debug)]
pub struct Type {
    /// What the code calls it: `Point`, or `struct point`.
    pub name: String,
    pub is_cpp: bool,
    /// Inside of a function, where some things aren't allowed.
    pub is_local: bool,
    /// For an enumeration, its names with their numbers.
    pub fields: Vec<Field>,
    cases: Option<Cases>,
    /// The names of its functions, such as `operator==`. In C, those of the whole text.
    functions: HashSet<String>,
    /// Constructors, by the number of their parameters.
    constructors: BTreeSet<usize>,
    /// Types of the text that streams can show.
    printable: HashSet<String>,
    place: Place,
    includes: HashSet<String>,
    include_at: IncludeAt,
    /// Names such as `getName` instead of `get_name`.
    is_camel: bool,
    /// `const T& value` instead of `const T &value`.
    joins_left: bool,
}

/// Where new code goes.
#[derive(Clone, Debug)]
struct Place {
    at: usize,
    /// How many spaces behind it go away.
    gap: usize,
    /// Something else follows, so an empty line comes between there too.
    is_followed: bool,
    /// The indentation of the type itself.
    outer: String,
    /// That of the new lines. Nothing if no line shows it.
    indent: Option<String>,
    /// `public:` has to come first.
    needs_public: bool,
    /// The closing brace is in the same line and needs one of its own.
    is_before_brace: bool,
    /// Something is above, so an empty line comes between.
    is_after: bool,
}

#[derive(Clone, Copy, Debug)]
enum IncludeAt {
    /// After the last one, at the end of its line.
    After(usize),
    /// There is none yet, so it comes before this.
    Before(usize),
}

pub struct Wish<'a> {
    pub choices: &'a [Choice],
    /// The numbers of fields.
    pub fields: &'a [usize],
    /// At least C++20, where the compiler can write comparisons.
    pub is_modern: bool,
    /// Before C99.
    pub is_old: bool,
    pub is_header: bool,
    /// One step of indentation.
    pub indent: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    /// What replaces which part of the text, from its end to its start.
    pub edits: Vec<(Range<usize>, String)>,
    /// Only the new functions, without indentation.
    pub code: String,
}

impl Written {
    pub fn apply(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (range, new) in &self.edits {
            text.replace_range(range.clone(), new);
        }
        text
    }

    /// Where the first new function is after the change.
    pub fn start(&self) -> usize {
        let Some((range, new)) = self.edits.first() else {
            return 0;
        };
        let above = self.edits[1..].iter();
        let moved: isize = above
            .map(|(range, new)| new.len().cast_signed() - range.len().cast_signed())
            .sum();
        let blank = new.len() - new.trim_start().len();
        range.start.saturating_add_signed(moved) + blank
    }
}

impl Type {
    /// Whether this makes sense here and isn't there yet.
    pub fn can(&self, choice: Choice) -> bool {
        if let Some(cases) = &self.cases {
            return self.can_case(cases, choice);
        }
        if !self.is_cpp {
            let has = |what: &str| self.functions.contains(&self.c_function(what));
            return match choice {
                Choice::Constructor => !has("make"),
                Choice::Equality => !has("equal"),
                Choice::Print => !has("print"),
                _ => false,
            } && self.allows_any(choice);
        }
        let is_missing = match choice {
            Choice::Empty => !self.constructors.contains(&0) && !self.is_const_somewhere(),
            Choice::Constructor => true,
            Choice::Equality => !self.functions.contains("operator=="),
            Choice::Order => ["operator<", "operator<=>"]
                .iter()
                .all(|name| !self.functions.contains(*name)),
            // Such a function has to be a friend, which classes inside of functions can't have.
            Choice::Print => !self.is_local && !self.functions.contains("operator<<"),
            Choice::Getters | Choice::Setters => true,
            Choice::Name | Choice::FromName | Choice::Values => false,
        };
        is_missing && (choice == Choice::Empty || self.allows_any(choice))
    }

    pub fn is_enum(&self) -> bool {
        self.cases.is_some()
    }

    fn is_const_somewhere(&self) -> bool {
        self.fields.iter().any(|it| it.is_const || it.is_reference)
    }

    fn allows_any(&self, choice: Choice) -> bool {
        (0..self.fields.len()).any(|field| self.allows(choice, field))
    }

    /// Whether a field can take part.
    pub fn allows(&self, choice: Choice, number: usize) -> bool {
        let Some(field) = self.fields.get(number) else {
            return false;
        };
        if let Some(cases) = &self.cases {
            return Self::allows_case(cases, choice, number);
        }
        match (choice, self.is_cpp) {
            (Choice::Empty | Choice::Name | Choice::FromName | Choice::Values, _) => false,
            (Choice::Constructor, _) => !field.is_array(),
            (Choice::Getters, _) => {
                !field.is_array() && !self.functions.contains(&self.getter(field))
            }
            (Choice::Setters, _) => {
                !field.is_array()
                    && !field.is_const
                    && !field.is_reference
                    && !self.functions.contains(&self.setter(field))
            }
            (Choice::Equality, true) | (Choice::Order, _) => true,
            (Choice::Equality, false) => self.compare_c(field).is_some(),
            (Choice::Print, true) => self.shown(field).is_some(),
            (Choice::Print, false) => self.print_c(field).is_some(),
        }
    }

    fn getter(&self, field: &Field) -> String {
        let plain = field.plain_name();
        // `name_` leaves its name to the function.
        match plain == field.name {
            true => self.joined("get", plain),
            false => plain.to_owned(),
        }
    }

    fn setter(&self, field: &Field) -> String {
        self.joined("set", field.plain_name())
    }

    fn joined(&self, verb: &str, name: &str) -> String {
        if !self.is_camel {
            return format!("{verb}_{name}");
        }
        let mut letters = name.chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        format!("{verb}{}{}", first.unwrap_or_default(), letters.as_str())
    }

    /// `type *name` or `type* name`, as the text has it.
    fn with(&self, type_name: &str, sign: &str, name: &str) -> String {
        match self.joins_left {
            true => format!("{type_name}{sign} {name}"),
            false => format!("{type_name} {sign}{name}"),
        }
    }

    /// A declaration with a type that can end with its own sign, such as `char *`.
    fn declared(&self, type_name: &str, name: &str) -> String {
        let base = type_name.trim_end_matches(['*', '&', ' ']);
        let sign: String = type_name[base.len()..].split_whitespace().collect();
        match sign.is_empty() {
            true => format!("{type_name} {name}"),
            false => self.with(base, &sign, name),
        }
    }

    /// Returns `None` if nothing is left to write.
    pub fn write(&self, wish: &Wish) -> Option<Written> {
        write::write(self, wish)
    }
}
