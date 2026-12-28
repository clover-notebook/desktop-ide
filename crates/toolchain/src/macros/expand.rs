//! Replaces macros one after the other, so that people can follow it. The compiler does
//! it at once and only shows the end. `mod.rs` compares both ends.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ops::Range;

use super::tokens::{self, Kind, Token};

/// A macro can make a text that grows forever, also without calling itself.
const MOST_STEPS: usize = 300;
const MOST_TOKENS: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Macro {
    /// As someone would write it, such as "MAX(a, b)".
    pub head: String,
    /// Nothing for one without brackets.
    parameters: Option<Vec<String>>,
    /// The name of the last parameter if it takes everything that is left.
    rest: Option<String>,
    body: Vec<Token>,
}

pub type Macros = HashMap<String, Macro>;

/// What one replacement did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Such as "MAX(a, b)".
    pub head: String,
    pub body: String,
    /// Everything after it.
    pub text: String,
    /// What came in, in `text`.
    pub changed: Range<usize>,
}

/// A piece of the text on the way.
#[derive(Clone)]
struct Piece {
    token: Token,
    /// It came up inside of the macro with its own name, so it stays forever.
    is_kept: bool,
}

/// A macro whose result is being looked at, and where that ends. Until then, its own
/// name isn't replaced.
#[derive(Clone)]
struct Active {
    name: String,
    end: usize,
}

/// Reads what the compiler lists with `-dM`.
pub fn read_list(text: &str) -> Macros {
    text.lines().filter_map(read_definition).collect()
}

fn read_definition(line: &str) -> Option<(String, Macro)> {
    let line = line.strip_prefix("#define ")?;
    let all = tokens::read(line);
    let name = all.first().filter(|it| it.kind == Kind::Name)?.text.clone();
    // Only a bracket without a space before it belongs to the name.
    let has_brackets = all.get(1).is_some_and(|it| it.text == "(" && !it.has_space);
    if !has_brackets {
        let body = all[1..].to_vec();
        let known = Macro {
            head: name.clone(),
            parameters: None,
            rest: None,
            body,
        };
        return Some((name, known));
    }
    let end = tokens::closing(&all, 1)?;
    let inside = &all[2..end];
    let mut parameters: Vec<String> = Vec::new();
    let mut rest = None;
    for token in inside {
        match token.text.as_str() {
            "," => {}
            "..." => {
                // "args..." is a form of GCC, and "..." alone has its own name.
                let is_named = token.range.start > 0
                    && line[..token.range.start]
                        .ends_with(|it: char| it.is_alphanumeric() || it == '_');
                if !is_named {
                    parameters.push("__VA_ARGS__".into());
                }
                rest = parameters.last().cloned();
            }
            name => parameters.push(name.into()),
        }
    }
    let known = Macro {
        head: line[..all[end].range.end]
            .replace(',', ", ")
            .replace(",  ", ", "),
        parameters: Some(parameters),
        rest,
        body: all[end + 1..].to_vec(),
    };
    Some((name, known))
}

impl Macro {
    /// Whether brackets have to follow its name.
    pub fn is_call(&self) -> bool {
        self.parameters.is_some()
    }

    /// Whether a parameter is used as a value, so that macros in it are replaced first.
    /// Beside "#" and "##", it is taken as it is written.
    fn needs_value(&self, parameter: &str) -> bool {
        (0..self.body.len()).any(|at| self.is_value(at) && self.body[at].text == parameter)
    }

    fn is_value(&self, at: usize) -> bool {
        let is = |at: Option<usize>, sign: &str| {
            at.and_then(|at| self.body.get(at))
                .is_some_and(|it| it.text == sign)
        };
        let before = at.checked_sub(1);
        // ", ## __VA_ARGS__" only looks as if it joined something.
        let is_optional = self.rest.as_ref() == Some(&self.body[at].text)
            && is(at.checked_sub(2), ",")
            && is(before, "##");
        !is(before, "#") && (!is(before, "##") || is_optional) && !is(Some(at + 1), "##")
    }
}

fn fresh(token: Token) -> Piece {
    Piece {
        token,
        is_kept: false,
    }
}

/// All steps up to the end. The second answer is false if there were too many.
pub fn steps(text: &str, macros: &Macros) -> (Vec<Step>, bool) {
    let pieces = tokens::read(text).into_iter().map(fresh).collect();
    let mut walk = Walk {
        macros,
        steps: Vec::new(),
    };
    let is_all = walk.replace_all(pieces, None, &BTreeSet::new()).is_some();
    (walk.steps, is_all)
}

/// The words of a text without what separates them, to compare two.
pub fn same_words(one: &str, other: &str) -> bool {
    let words = |text| tokens::read(text).into_iter().map(|it| it.text);
    words(one).eq(words(other))
}

/// What is around the piece of text that is being worked on.
struct Around<'a> {
    before: &'a [Piece],
    after: &'a [Piece],
    outer: Option<&'a Around<'a>>,
}

struct Walk<'a> {
    macros: &'a Macros,
    steps: Vec<Step>,
}

impl Walk<'_> {
    /// Goes through it once from the start to the end, as the compiler does. What a macro
    /// leaves is looked at again, together with what follows it.
    fn replace_all(
        &mut self,
        mut pieces: Vec<Piece>,
        around: Option<&Around>,
        outside: &BTreeSet<String>,
    ) -> Option<Vec<Piece>> {
        let mut active: Vec<Active> = Vec::new();
        let mut at = 0;
        while at < pieces.len() {
            active.retain(|it| it.end > at);
            let name = pieces[at].token.text.clone();
            let known = self.macros.get(&name);
            let Some(known) = known.filter(|_| pieces[at].token.kind == Kind::Name) else {
                at += 1;
                continue;
            };
            if outside.contains(&name) || active.iter().any(|it| it.name == name) {
                pieces[at].is_kept = true;
            }
            if pieces[at].is_kept {
                at += 1;
                continue;
            }
            let mut end = at + 1;
            let (mut written, mut values) = (Vec::new(), Vec::new());
            if let Some(parameters) = &known.parameters {
                let given = arguments(&pieces, at).filter(|(given, _)| known.takes(given));
                let Some((arguments, close)) = given else {
                    at += 1;
                    continue;
                };
                // Those that end before the last bracket are over.
                active.retain(|it| it.end > close);
                let names = active.iter().map(|it| it.name.clone());
                let names: BTreeSet<_> = names.chain(outside.iter().cloned()).collect();
                let arguments = known.sorted(arguments);
                // How far the replacements before moved the next argument.
                let mut moved = 0isize;
                for (parameter, argument) in parameters.iter().zip(arguments) {
                    let place = argument.start.checked_add_signed(moved)?
                        ..argument.end.checked_add_signed(moved)?;
                    let own = pieces[place.clone()].to_vec();
                    written.push(own.clone());
                    if !known.needs_value(parameter) {
                        values.push(own);
                        continue;
                    }
                    let inner = Around {
                        before: &pieces[..place.start],
                        after: &pieces[place.end..],
                        outer: around,
                    };
                    let length = own.len();
                    let value = self.replace_all(own, Some(&inner), &names)?;
                    moved += value.len().cast_signed() - length.cast_signed();
                    pieces.splice(place, value.iter().cloned());
                    values.push(value);
                }
                end = (close + 1).checked_add_signed(moved)?;
                for it in &mut active {
                    it.end = it.end.checked_add_signed(moved)?;
                }
            }
            let filling = Filling {
                known,
                written: &written,
                values: &values,
            };
            let mut new = filling.fill(0..known.body.len());
            if let Some(first) = new.first_mut() {
                first.token.has_space = pieces[at].token.has_space;
            }
            let changed = at..at + new.len();
            for it in &mut active {
                it.end = it.end + changed.len() - (end - at);
            }
            active.push(Active {
                name,
                end: changed.end,
            });
            pieces.splice(at..end, new);
            self.note(known, &pieces, changed, around)?;
        }
        Some(pieces)
    }

    fn note(
        &mut self,
        known: &Macro,
        pieces: &[Piece],
        changed: Range<usize>,
        around: Option<&Around>,
    ) -> Option<()> {
        let mut parts = VecDeque::from([pieces]);
        let mut start = changed.start;
        let mut around = around;
        while let Some(it) = around {
            parts.push_front(it.before);
            parts.push_back(it.after);
            start += it.before.len();
            around = it.outer;
        }
        if self.steps.len() == MOST_STEPS
            || parts.iter().map(|it| it.len()).sum::<usize>() > MOST_TOKENS
        {
            return None;
        }
        let (text, places) = write(parts.into_iter().flatten());
        let end = start + changed.len();
        let changed = match changed.is_empty() {
            true => {
                let at = places.get(start).map_or(text.len(), |it| it.start);
                at..at
            }
            false => places[start].start..places[end - 1].end,
        };
        self.steps.push(Step {
            head: known.head.clone(),
            body: words(&known.body),
            text,
            changed,
        });
        Some(())
    }
}

/// What is between the commas after a name, and where the last bracket is.
fn arguments(pieces: &[Piece], name: usize) -> Option<(Vec<Range<usize>>, usize)> {
    if pieces.get(name + 1)?.token.text != "(" {
        return None;
    }
    let (mut depth, mut start) = (0usize, name + 2);
    let mut all = Vec::new();
    for (at, piece) in pieces.iter().enumerate().skip(name + 1) {
        match piece.token.text.as_str() {
            "(" => depth += 1,
            ")" if depth == 1 => {
                all.push(start..at);
                return Some((all, at));
            }
            ")" => depth -= 1,
            "," if depth == 1 => {
                all.push(start..at);
                start = at + 1;
            }
            _ => {}
        }
    }
    None
}

impl Macro {
    /// Whether these are as many as it wants. One that is empty can be none.
    fn takes(&self, given: &[Range<usize>]) -> bool {
        let count = self.parameters.as_ref().map_or(0, Vec::len);
        match self.rest {
            Some(_) => given.len() + 1 >= count,
            None => given.len() == count || count == 0 && given[0].is_empty(),
        }
    }

    /// One argument for each parameter. The last one can take all that are left.
    fn sorted(&self, mut given: Vec<Range<usize>>) -> Vec<Range<usize>> {
        let count = self.parameters.as_ref().map_or(0, Vec::len);
        let end = given.last().map_or(0, |last| last.end);
        if self.rest.is_some() && given.len() > count {
            given[count - 1].end = end;
        }
        given.resize(count, end..end);
        given
    }
}

struct Filling<'a> {
    known: &'a Macro,
    /// The arguments as they were written.
    written: &'a [Vec<Piece>],
    /// And after all macros in them were replaced.
    values: &'a [Vec<Piece>],
}

impl<'a> Filling<'a> {
    fn given(&self, name: &str, all: &'a [Vec<Piece>]) -> Option<&'a [Piece]> {
        let mut parameters = self.known.parameters.iter().flatten();
        Some(&all[parameters.position(|it| it == name)?])
    }

    fn fill(&self, part: Range<usize>) -> Vec<Piece> {
        let body = &self.known.body;
        let mut new: Vec<Piece> = Vec::new();
        // Whether the next piece is joined to the last one. An empty argument leaves
        // nothing to join.
        let (mut is_joined, mut left_nothing) = (false, false);
        let mut at = part.start;
        while at < part.end {
            let token = &body[at];
            let here = at;
            at += 1;
            if token.text == "##" {
                let next = body.get(at).map(|next| next.text.as_str());
                let is_optional = next.is_some()
                    && self.known.rest.as_deref() == next
                    && new.last().is_some_and(|last| last.token.text == ",");
                if !is_optional {
                    is_joined = !left_nothing;
                } else if next
                    .and_then(|name| self.given(name, self.written))
                    .is_none_or(<[_]>::is_empty)
                {
                    // A form of GCC: the comma goes when nothing follows.
                    new.pop();
                }
                continue;
            }
            let quoted = body
                .get(at)
                .filter(|_| token.text == "#" && self.known.is_call())
                .and_then(|next| self.given(&next.text, self.written));
            let from = match self.known.is_value(here) {
                true => self.values,
                false => self.written,
            };
            let mut part = if let Some(argument) = quoted {
                at += 1;
                vec![fresh(Token {
                    kind: Kind::Quoted,
                    text: in_quotes(argument),
                    ..token.clone()
                })]
            } else if token.text == "__VA_OPT__"
                && let Some(end) = tokens::closing(body, at)
            {
                let inside = at + 1..end;
                at = end + 1;
                let rest = self.known.rest.as_deref();
                match rest.and_then(|rest| self.given(rest, self.written)) {
                    Some([_, ..]) => self.fill(inside),
                    _ => Vec::new(),
                }
            } else if let Some(argument) = self.given(&token.text, from) {
                argument.to_vec()
            } else {
                vec![fresh(token.clone())]
            };
            if let Some(first) = part.first_mut() {
                first.token.has_space = token.has_space;
            }
            left_nothing = part.is_empty();
            if std::mem::take(&mut is_joined)
                && !part.is_empty()
                && let Some(last) = new.last_mut()
            {
                let first = part.remove(0);
                last.token.text += &first.token.text;
                last.is_kept = false;
            }
            new.append(&mut part);
        }
        new
    }
}

fn in_quotes(argument: &[Piece]) -> String {
    let mut text = String::from("\"");
    for (at, piece) in argument.iter().enumerate() {
        if at > 0 && piece.token.has_space {
            text.push(' ');
        }
        for letter in piece.token.text.chars() {
            if piece.token.kind == Kind::Quoted && matches!(letter, '"' | '\\') {
                text.push('\\');
            }
            text.push(letter);
        }
    }
    text + "\""
}

fn write<'a>(pieces: impl Iterator<Item = &'a Piece>) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut places = Vec::new();
    for piece in pieces {
        let is_glued = || {
            // "- -1" is something else than "--1".
            let last = text.chars().next_back()?;
            let first = piece.token.text.chars().next()?;
            let is_word = |it: char| it.is_alphanumeric() || it == '_';
            Some(is_word(last) && is_word(first) || last == first && "+-&|<>=:".contains(first))
        };
        if !text.is_empty() && (piece.token.has_space || is_glued() == Some(true)) {
            text.push(' ');
        }
        let start = text.len();
        text += &piece.token.text;
        places.push(start..text.len());
    }
    (text, places)
}

fn words(tokens: &[Token]) -> String {
    let mut text = String::new();
    for token in tokens {
        if token.has_space && !text.is_empty() {
            text.push(' ');
        }
        text += &token.text;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn follow(macros: &str, text: &str) -> Vec<String> {
        let (steps, is_all) = steps(text, &read_list(macros));
        assert!(is_all);
        steps.into_iter().map(|step| step.text).collect()
    }

    #[test]
    fn goes_from_the_inside_to_the_outside() {
        let macros = "#define BIT(n) (1u << (n))\n#define MAX(a,b) ((a) > (b) ? (a) : (b))\n#define SIZE 3\n";
        assert_eq!(
            follow(macros, "MAX(BIT(SIZE), x)"),
            [
                "MAX(BIT(3), x)",
                "MAX((1u << (3)), x)",
                "(((1u << (3))) > (x) ? ((1u << (3))) : (x))"
            ]
        );
        let (steps, _) = steps("MAX(1, 2) + SIZE", &read_list(macros));
        assert_eq!(steps[0].head, "MAX(a, b)");
        assert_eq!(steps[0].body, "((a) > (b) ? (a) : (b))");
        assert_eq!(&steps[1].text[steps[1].changed.clone()], "3");
    }

    #[test]
    fn puts_in_quotes_and_joins() {
        let macros = "#define TEXT(x) #x\n#define SHOW(x) TEXT(x)\n#define NAME(a,b) a ## _ ## b\n#define N 4\n";
        assert_eq!(follow(macros, "TEXT(N + \"a\\n\")"), [r#""N + \"a\\n\"""#]);
        assert_eq!(follow(macros, "SHOW(N)"), ["SHOW(4)", "TEXT(4)", "\"4\""]);
        assert_eq!(follow(macros, "NAME(list, N)"), ["list_N"]);
        assert_eq!(follow(macros, "NAME(, N)"), ["_N"]);
    }

    #[test]
    fn takes_any_number_of_arguments() {
        let macros = "#define LOG(form,...) printf(form, ## __VA_ARGS__)\n#define SAY(...) puts(__VA_ARGS__)\n#define ALL(first,rest...) first __VA_OPT__(+) (rest)\n#define OPT(a,...) f(a __VA_OPT__(,) __VA_ARGS__)\n";
        assert_eq!(follow(macros, "LOG(\"a\")"), ["printf(\"a\")"]);
        assert_eq!(follow(macros, "LOG(\"a\", 1, 2)"), ["printf(\"a\", 1, 2)"]);
        assert_eq!(follow(macros, "SAY()"), ["puts()"]);
        assert_eq!(follow(macros, "OPT(1)"), ["f(1)"]);
        assert_eq!(follow(macros, "OPT(1, 2)"), ["f(1 , 2)"]);
    }

    #[test]
    fn never_goes_in_circles() {
        let macros = "#define a b + a\n#define b a\n#define f(x) f(x) + 1\n";
        assert_eq!(follow(macros, "a"), ["b + a", "a + a"]);
        assert_eq!(
            follow(macros, "f(f(2))"),
            ["f(f(2) + 1)", "f(f(2) + 1) + 1"]
        );
        // A name without brackets is no call.
        assert!(follow(macros, "f + (1)").is_empty());
    }
}
