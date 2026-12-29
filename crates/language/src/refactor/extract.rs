//! A new function from selected lines, or from one value.

use clover_words::t;
use std::ops::Range;

use super::tree::{Mention, Tree, Use};
use super::{Edit, Place, Refusal, because, indent_at, parameters, start_of, types, unit};

/// A variable of the old function that the new one needs.
struct Needed<'a> {
    name: &'a str,
    declaration: usize,
    /// As Clang writes its type.
    line: &'a str,
    /// Where the selected lines name it.
    mentions: Vec<usize>,
    how: How,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Copy,
    /// It comes back as the result.
    Returned,
    /// The new function changes the variable of the old one.
    Shared,
}

/// What the new function gives back.
enum Outcome<'a> {
    Nothing,
    /// The selected value itself.
    Value,
    /// It ends the old function too.
    Ends,
    /// A variable that is declared in the selected lines and used below them.
    New {
        name: &'a str,
        kind: &'a str,
    },
    Changed(&'a str),
}

pub fn function(place: &Place, tree: &Tree, name: &str) -> Result<Vec<Edit>, Refusal> {
    let text = place.text;
    let selected = trimmed(text, &place.selection);
    if selected.is_empty() {
        return because(t(
            "Select the lines or the value that become a function first.",
        ));
    }
    let (parts, range, is_whole) = match statements(tree, &selected) {
        Some((parts, range)) => (parts, range, true),
        None => {
            let Some(value) = value(tree, &selected) else {
                return because(t("Select whole lines, or one whole value."));
            };
            (vec![value], selected.clone(), false)
        }
    };
    let is_value = !is_whole && is_used_value(tree, parts[0]);
    let inside = parts[0]..tree.inside(parts[parts.len() - 1]).end;
    refuse_what_cannot_move(tree, &inside)?;
    let member = member(tree, &inside)?;

    let ends = inside.clone().any(|part| tree.kind(part) == "Return");
    if ends {
        let last = parts[parts.len() - 1];
        let is_last = tree.kind(last) == "Return" || is_end_of_function(tree, last);
        if !is_last {
            return because(t(
                "There is a “return” in the middle of these lines, so the new function can't do the same. Select up to the last “return”.",
            ));
        }
    }

    let all = tree.mentions(0..tree.len());
    let is_in_loop = tree
        .around(parts[0])
        .skip(1)
        .any(|part| is_loop(tree, part));
    let is_later = |mention: &Mention| {
        !inside.contains(&mention.part) && (mention.part >= inside.end || is_in_loop)
    };
    let mut result = match (is_value, ends) {
        (true, _) => Outcome::Value,
        (_, true) => Outcome::Ends,
        _ => Outcome::Nothing,
    };

    // Variables that move with the lines although others still use them.
    let mut left: Vec<usize> = Vec::new();
    for mention in &all {
        let moves = inside.contains(&mention.declaration);
        if moves && !inside.contains(&mention.part) && !left.contains(&mention.declaration) {
            left.push(mention.declaration);
        }
    }
    match left[..] {
        [] => {}
        [one] => {
            let kind = tree.type_of(one).unwrap_or_default();
            if types::is_array(kind) || kind.ends_with('&') || tree.kind(one) == "Binding" {
                return because(t!(
                    "“{detail}” is declared in these lines and used below them. Declare it above them first.",
                    detail = tree.detail(one)
                ));
            }
            check_type(tree, kind)?;
            let name = tree.detail(one);
            result = Outcome::New { name, kind };
        }
        _ => {
            let names: Vec<_> = left.iter().map(|&one| tree.detail(one)).collect();
            return because(t!(
                "These lines declare more than one variable that is used below them: {names}. Declare them above first.",
                names = names.join(", ")
            ));
        }
    }

    let mut needed = needed(tree, &all, &inside, &is_later)?;
    if matches!(result, Outcome::Nothing) {
        choose_result(place, tree, &mut needed, &mut result, &is_later, &all);
    }
    write(
        place,
        tree,
        name,
        &Extracted {
            parts,
            range,
            needed,
            result,
            member,
        },
    )
}

struct Extracted<'a> {
    parts: Vec<usize>,
    range: Range<usize>,
    needed: Vec<Needed<'a>>,
    result: Outcome<'a>,
    member: Option<Member>,
}

/// How a function belongs to its class.
struct Member {
    /// It uses an object, not only the class.
    has_object: bool,
    is_const: bool,
}

/// What the new function has to be if the old one belongs to a class.
fn member(tree: &Tree, inside: &Range<usize>) -> Result<Option<Member>, Refusal> {
    let is_member = matches!(
        tree.kind(0),
        "CXXMethod" | "CXXConstructor" | "CXXDestructor" | "CXXConversion"
    );
    if !is_member {
        return Ok(None);
    }
    let start = tree.range(0).map_or(0, |range| range.start);
    let body = tree.body().and_then(|body| tree.range(body));
    let head = body.map_or("", |body| &tree.text[start..body.start]);
    // Outside of the class, it needs a declaration in there too.
    let is_apart = head
        .split_once(&format!("::{}", tree.detail(0)))
        .is_some_and(|(_, rest)| rest.trim_start().starts_with('('));
    if is_apart {
        return Err(Refusal::InClass);
    }
    let kind = types::first(after_name(tree.arcana(0))).unwrap_or_default();
    Ok(Some(Member {
        has_object: inside.clone().any(|part| tree.kind(part) == "CXXThis"),
        is_const: kind.contains(") const"),
    }))
}

fn trimmed(text: &str, range: &Range<usize>) -> Range<usize> {
    let selected = &text[range.clone()];
    let start = range.start + selected.len() - selected.trim_start().len();
    let end = range.end - (selected.len() - selected.trim_end().len());
    start..end.max(start)
}

/// The statements that are selected as a whole, with their comments and the last `;`.
fn statements(tree: &Tree, selected: &Range<usize>) -> Option<(Vec<usize>, Range<usize>)> {
    let holds = |part: &usize| {
        let range = tree.range(*part);
        let is_around =
            |range: Range<usize>| range.start < selected.start && selected.end < range.end;
        tree.kind(*part) == "Compound" && range.is_some_and(is_around)
    };
    // The last one is the innermost.
    let block = (0..tree.len()).rfind(holds)?;
    let touches = |part: &usize| {
        tree.range(*part)
            .is_some_and(|range| range.start < selected.end && selected.start < range.end)
    };
    let parts: Vec<usize> = tree[block]
        .children
        .iter()
        .copied()
        .filter(touches)
        .collect();
    let first = tree.range(*parts.first()?)?;
    let last = tree.range(*parts.last()?)?;
    let between = tree
        .text
        .get(selected.start..first.start.max(selected.start))?;
    let end = after_statement(tree.text, last.end);
    let is_whole = selected.start <= first.start
        && only_comments(between)
        && (selected.end >= end || selected.end == last.end)
        && only_comments(tree.text.get(end..selected.end.max(end))?);
    // A value without its `;` stays a value.
    let is_value = parts.len() == 1
        && selected.end == last.end
        && end > last.end
        && tree.is_expression(parts[0])
        && tree.type_of(parts[0]) != Some("void");
    (is_whole && !is_value).then(|| (parts, selected.start..selected.end.max(end)))
}

/// The end of a statement, with the `;` that Clang leaves out for values.
fn after_statement(text: &str, end: usize) -> usize {
    if text[..end].ends_with([';', '}']) {
        return end;
    }
    let rest = text[end..].trim_start();
    match rest.starts_with(';') {
        true => text.len() - rest.len() + 1,
        false => end,
    }
}

fn only_comments(mut text: &str) -> bool {
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return true;
        }
        let rest = if text.starts_with("//") {
            text.split_once('\n').map_or("", |(_, rest)| rest)
        } else if let Some(rest) = text.strip_prefix("/*") {
            rest.split_once("*/").map_or("", |(_, rest)| rest)
        } else {
            return false;
        };
        text = rest;
    }
}

/// The value that is selected exactly, without what the compiler adds to it.
pub fn value(tree: &Tree, selected: &Range<usize>) -> Option<usize> {
    let is_it = |part: &usize| {
        tree.is_expression(*part)
            && tree.kind(*part) != "ImplicitCast"
            && tree.range(*part).as_ref() == Some(selected)
    };
    (0..tree.len()).find(is_it)
}

/// A value whose result something uses, unlike a call in a line of its own.
fn is_used_value(tree: &Tree, part: usize) -> bool {
    tree.is_expression(part)
        && (tree.text[tree.range(part).map_or(0, |range| range.end)..].starts_with(';')
            || tree[part]
                .parent
                .is_some_and(|parent| tree.kind(parent) != "Compound"))
        && tree.type_of(part) != Some("void")
}

/// The type of a value where it is used: an array is an address there.
pub fn type_there<'a>(tree: &Tree<'a>, part: usize) -> Result<&'a str, Refusal> {
    let above = tree[part].parent;
    let kind = match above.filter(|&above| tree.is_cast(above, &["ArrayToPointerDecay"])) {
        Some(_) if tree.kind(part) == "StringLiteral" => Some("const char *"),
        Some(above) => tree.type_of(above),
        None => tree.type_of(part),
    };
    let kind = types::without_const(kind.unwrap_or_default());
    if types::is_array(kind) {
        return because(t("An array can't be a value of its own in C and C++."));
    }
    check_type(tree, kind)?;
    Ok(kind)
}

/// Whether something changes this value itself or takes its address.
pub fn is_changed(tree: &Tree, part: usize) -> bool {
    let Some(above) = tree[part].parent else {
        return false;
    };
    let is_first = tree[above].children.first() == Some(&part);
    match tree.kind(above) {
        "UnaryOperator" => matches!(tree.detail(above), "&" | "++" | "--"),
        "CompoundAssignOperator" => is_first,
        "BinaryOperator" => is_first && tree.detail(above) == "=",
        _ => tree.is_cast(above, &["FunctionToPointerDecay"]),
    }
}

fn check_type(tree: &Tree, kind: &str) -> Result<(), Refusal> {
    let is_part = |letter: char| !(letter.is_alphanumeric() || letter == '_');
    let own = tree.own_types();
    if let Some(own) = kind.split(is_part).find(|word| own.contains(word)) {
        return because(t!(
            "The type “{own}” is only known inside of this function. Move it above the function first.",
            own
        ));
    }
    if types::can_be_written(kind) {
        return Ok(());
    }
    because(t(
        "The type of something here has no name that another function could use.",
    ))
}

fn is_loop(tree: &Tree, part: usize) -> bool {
    matches!(tree.kind(part), "For" | "While" | "Do" | "CXXForRange")
}

/// Whether nothing of the function comes after this.
fn is_end_of_function(tree: &Tree, last: usize) -> bool {
    let is_void = tree.arcana(0).contains("'void (");
    let is_last = |part: usize| {
        tree[part].parent.is_none_or(|above| {
            Some(above) == tree.body() && tree[above].children.last() == Some(&part)
        })
    };
    is_void && is_last(last)
}

fn refuse_what_cannot_move(tree: &Tree, inside: &Range<usize>) -> Result<(), Refusal> {
    if tree
        .around(inside.start)
        .any(|part| tree.kind(part) == "Lambda")
    {
        return because(t("Code inside of a lambda can't become a function yet."));
    }
    for part in inside.clone() {
        let kind = tree.kind(part);
        let ends_before = |stops: &dyn Fn(usize) -> bool| {
            tree.around(part)
                .skip(1)
                .take_while(|around| inside.contains(around))
                .any(stops)
        };
        let is_loop = |around| is_loop(tree, around);
        match kind {
            "Break" if !ends_before(&|around| is_loop(around) || tree.kind(around) == "Switch") => {
                return because(t("There is a “break” for a loop that isn't selected."));
            }
            "Continue" if !ends_before(&is_loop) => {
                return because(t("There is a “continue” for a loop that isn't selected."));
            }
            "Case" | "Default" if !ends_before(&|around| tree.kind(around) == "Switch") => {
                return because(t(
                    "Select the whole “switch”, or only what is below one “case”.",
                ));
            }
            "Goto" | "Label" | "IndirectGoto" => {
                return because(t("Lines with “goto” can't become a function."));
            }
            kind if kind.starts_with("Co")
                && kind.len() > 7
                && !kind.starts_with("Com")
                && !kind.starts_with("Con") =>
            {
                return because(t("Lines with a coroutine can't become a function."));
            }
            _ => {}
        }
    }
    Ok(())
}

fn needed<'a>(
    tree: &Tree<'a>,
    all: &[Mention],
    inside: &Range<usize>,
    is_later: &dyn Fn(&Mention) -> bool,
) -> Result<Vec<Needed<'a>>, Refusal> {
    let mut needed: Vec<Needed> = Vec::new();
    let from_outside = all
        .iter()
        .filter(|mention| inside.contains(&mention.part) && !inside.contains(&mention.declaration));
    for mention in from_outside {
        let found = needed
            .iter_mut()
            .find(|needed| needed.declaration == mention.declaration);
        if let Some(needed) = found {
            needed.mentions.push(mention.part);
            continue;
        }
        let declaration = mention.declaration;
        if tree.kind(declaration) == "Binding" {
            return because(t!(
                "“{detail}” is a part of something else, which can't be given to a function yet.",
                detail = tree.detail(declaration)
            ));
        }
        needed.push(Needed {
            name: tree.detail(declaration),
            declaration,
            line: after_name(tree.arcana(declaration)),
            mentions: vec![mention.part],
            how: How::Copy,
        });
    }
    // In the order in which people declared them.
    needed.sort_by_key(|needed| needed.declaration);
    for needed in &mut needed {
        let kind = types::first(needed.line).unwrap_or_default();
        check_type(tree, kind)?;
        let is_measured = needed.mentions.iter().any(|&part| {
            let around = tree.around(part).skip(1);
            let mut around = around.skip_while(|&part| tree.kind(part) == "Paren");
            around
                .next()
                .is_some_and(|part| tree.kind(part) == "UnaryExprOrTypeTrait")
        });
        if types::is_array(kind) && is_measured {
            return because(t!(
                "“sizeof {name}” would be the size of an address in another function. Put it in a variable above first.",
                name = needed.name
            ));
        }
        let mut writes = needed
            .mentions
            .iter()
            .filter(|&&part| tree.use_of(part) == Use::Write)
            .peekable();
        if writes.peek().is_none() {
            continue;
        }
        let is_plain = writes.all(|&part| is_plain_change(tree, part));
        let is_used = all
            .iter()
            .any(|mention| mention.declaration == needed.declaration && is_later(mention));
        let lives_on = tree.arcana(needed.declaration).contains("' static");
        if is_used || lives_on || !is_plain {
            needed.how = How::Shared;
        }
    }
    Ok(needed)
}

/// `x = …`, `x += …` or `x++`, which nothing else can see.
fn is_plain_change(tree: &Tree, part: usize) -> bool {
    tree[part].parent.is_some_and(|above| {
        let is_first = tree[above].children.first() == Some(&part);
        match tree.kind(above) {
            "UnaryOperator" => tree.detail(above) != "&",
            "CompoundAssignOperator" => is_first,
            "BinaryOperator" => is_first && tree.detail(above) == "=",
            _ => false,
        }
    })
}

/// Where only one variable changes, its new value is the nicest result.
fn choose_result<'a>(
    place: &Place,
    tree: &Tree<'a>,
    needed: &mut [Needed<'a>],
    result: &mut Outcome<'a>,
    is_later: &dyn Fn(&Mention) -> bool,
    all: &[Mention],
) {
    let mut shared = needed.iter_mut().filter(|it| it.how == How::Shared);
    let (Some(one), None) = (shared.next(), shared.next()) else {
        return;
    };
    let writes = one
        .mentions
        .iter()
        .filter(|&&part| tree.use_of(part) == Use::Write);
    let is_plain = writes.clone().all(|&part| is_plain_change(tree, part));
    let kind = types::first(one.line).unwrap_or_default();
    let is_reference = kind.ends_with('&');
    let arcana = tree.arcana(one.declaration);
    // Without a value yet, it can't be given to a function.
    let has_value = tree.kind(one.declaration) == "ParmVar"
        || arcana.ends_with("init")
        || all.iter().any(|mention| {
            mention.declaration == one.declaration
                && mention.part < one.mentions[0]
                && tree.use_of(mention.part) == Use::Write
        });
    let is_used = all
        .iter()
        .any(|it| it.declaration == one.declaration && is_later(it));
    let is_cheap = !place.is_cpp || types::is_small(one.line);
    if is_plain && has_value && is_used && is_cheap && !is_reference && !arcana.contains("' static")
    {
        one.how = How::Returned;
        *result = Outcome::Changed(one.name);
    }
}

/// The part of a declaration behind its name, where the type is.
fn after_name(line: &str) -> &str {
    line.find('\'').map_or("", |at| &line[at..])
}

fn write(place: &Place, tree: &Tree, name: &str, lines: &Extracted) -> Result<Vec<Edit>, Refusal> {
    let text = place.text;
    let is_cpp = place.is_cpp;
    let mut declared = Vec::new();
    let mut given = Vec::new();
    let mut changes: Vec<Edit> = Vec::new();
    for needed in &lines.needed {
        let kind = types::first(needed.line).unwrap_or_default();
        let name = needed.name;
        let (kind, value) = match needed.how {
            _ if types::is_array(kind) => (types::without_first_size(kind), name.to_owned()),
            How::Shared if is_cpp && kind.ends_with('&') => (kind.to_owned(), name.to_owned()),
            How::Shared if is_cpp => (format!("{kind} &"), name.to_owned()),
            How::Shared => {
                for &part in &needed.mentions {
                    changes.push(through_pointer(tree, part, name)?);
                }
                (types::pointer_to(kind), format!("&{name}"))
            }
            How::Copy if is_cpp && !kind.ends_with('&') && !is_small(tree, needed) => {
                let constant = if kind.starts_with("const ") {
                    ""
                } else {
                    "const "
                };
                (format!("{constant}{kind} &"), name.to_owned())
            }
            How::Copy | How::Returned => (types::without_const(kind).to_owned(), name.to_owned()),
        };
        declared.push(types::declare(&kind, name));
        given.push(value);
    }
    let call = format!("{name}({})", given.join(", "));
    let outer = tree
        .range(0)
        .map_or("", |range| indent_at(text, range.start));
    let base = format!("{outer}{}", unit(text, tree));
    let is_void = tree.arcana(0).contains("'void (");
    let old = changed(text, &lines.range, changes);
    let body = move_lines(&old, indent_at(text, lines.range.start), &base);
    let here = indent_at(text, lines.range.start);
    let (kind, body, new) = match &lines.result {
        Outcome::Value => {
            let kind = type_there(tree, lines.parts[0])?;
            if is_changed(tree, lines.parts[0]) {
                return because(t("This is a place that changes, not only a value."));
            }
            (kind.to_owned(), format!("{base}return {old};"), call)
        }
        Outcome::Ends if is_void => {
            let last = lines.parts[lines.parts.len() - 1];
            let again = match is_end_of_function(tree, last) {
                true => String::new(),
                false => format!("\n{here}return;"),
            };
            ("void".to_owned(), body, format!("{call};{again}"))
        }
        Outcome::Ends => {
            let line = types::first(after_name(tree.arcana(0))).unwrap_or_default();
            let Some(kind) = result_of(line) else {
                return because(t(
                    "The result of this function has a type that is too unusual.",
                ));
            };
            (kind.to_owned(), body, format!("return {call};"))
        }
        Outcome::New { name, kind } => {
            let declaration = lines.parts.iter().map(|&part| tree.written(part));
            let is_auto = declaration
                .into_iter()
                .any(|line| line.contains(&format!("auto {name}")));
            let new = match is_auto {
                true => format!("auto {name} = {call};"),
                false => format!("{} = {call};", types::declare(kind, name)),
            };
            let kind = types::without_const(kind).to_owned();
            (kind, format!("{body}\n{base}return {name};"), new)
        }
        Outcome::Changed(name) => {
            let mut needed = lines.needed.iter();
            let line = needed.find(|needed| needed.name == *name).map(|it| it.line);
            let kind = line.and_then(types::first).unwrap_or_default();
            let kind = types::without_const(kind).to_owned();
            let new = format!("{name} = {call};");
            (kind, format!("{body}\n{base}return {name};"), new)
        }
        Outcome::Nothing => ("void".to_owned(), body, format!("{call};")),
    };
    let head = types::declare(&kind, &format!("{name}({})", parameters(place, &declared)));
    let head = match &lines.member {
        Some(member) if !member.has_object => format!("static {head}"),
        Some(member) if member.is_const => format!("{head} const"),
        Some(_) => head,
        None => format!("{}{head}", start_of(place)),
    };
    Ok(vec![
        super::whole_function(place, tree, &head, &body),
        (lines.range.clone(), new),
    ])
}

fn is_small(tree: &Tree, needed: &Needed) -> bool {
    let types = tree.inside(needed.declaration).skip(1);
    let is_enum = types
        .take_while(|&part| tree[part].node.role == "type" || tree[part].node.role == "specifier")
        .any(|part| tree.kind(part) == "Enum");
    is_enum || types::is_small(needed.line)
}

/// The result in the type of a function, such as `int` in `int (char *)`.
pub fn result_of(line: &str) -> Option<&str> {
    let kind = line.split_once(" (").map(|(kind, _)| kind);
    // A pointer has no space before the parentheses.
    let kind = kind.or_else(|| line.split_once('(').map(|(kind, _)| kind))?;
    (!line.contains("(*") || line.find("(*") > line.find('(')).then_some(kind.trim_end())
}

/// A variable of the old function in the new one, which only has its address.
fn through_pointer(tree: &Tree, part: usize, name: &str) -> Result<Edit, Refusal> {
    let range = tree.range(part).unwrap_or_default();
    if tree.written(part) != name {
        return because(t!(
            "A macro changes “{name}” in these lines, so they can't become a function.",
            name
        ));
    }
    let text = tree.text;
    let above = tree[part].parent;
    let kind = above.map_or("", |above| tree.kind(above));
    let above_range = above
        .and_then(|above| tree.range(above))
        .unwrap_or(range.clone());
    if kind == "UnaryOperator" && above.is_some_and(|above| tree.detail(above) == "&") {
        return Ok((above_range, name.to_owned()));
    }
    if kind == "Member" {
        let rest = &text[range.end..above_range.end];
        if rest.trim_start().starts_with('.') {
            let dot = range.end + rest.len() - rest.trim_start().len();
            return Ok((range.start..dot + 1, format!("{name}->")));
        }
    }
    let is_operand = |part: Option<usize>| {
        part.is_some_and(|part| {
            matches!(
                tree.kind(part),
                "BinaryOperator" | "CompoundAssignOperator" | "Return" | "Var"
            )
        })
    };
    let is_read = above.filter(|&above| tree.is_cast(above, &["LValueToRValue"]));
    let is_clear = is_operand(above) || is_operand(is_read.and_then(|above| tree[above].parent));
    // `a / *b` without its space would start a comment.
    let new = match is_clear && !text[..range.start].ends_with('/') {
        true => format!("*{name}"),
        false => format!("(*{name})"),
    };
    Ok((range, new))
}

fn changed(text: &str, range: &Range<usize>, mut changes: Vec<Edit>) -> String {
    changes.sort_by_key(|(range, _)| range.start);
    let mut new = String::new();
    let mut done = range.start;
    for (place, words) in changes {
        new += &text[done..place.start];
        new += &words;
        done = place.end;
    }
    new + &text[done..range.end]
}

/// The first line has lost its spaces already.
fn move_lines(lines: &str, from: &str, to: &str) -> String {
    let mut moved = String::new();
    for (number, line) in lines.split('\n').enumerate() {
        if number > 0 {
            moved.push('\n');
        }
        let line = if number > 0 {
            line.strip_prefix(from).unwrap_or(line)
        } else {
            line
        };
        // Lines for the preprocessor and empty ones stay at the edge.
        if !line.trim().is_empty() && !line.starts_with('#') {
            moved += to;
        }
        moved += line;
    }
    moved
}
