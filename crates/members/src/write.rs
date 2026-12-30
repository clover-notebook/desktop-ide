//! Puts the functions together and into the text.

use std::ops::Range;

use crate::{Choice, Field, IncludeAt, Type, Wish, Written};

pub fn write(it: &Type, wish: &Wish) -> Option<Written> {
    let mut includes: Vec<&'static str> = Vec::new();
    let mut parts: Vec<(Choice, Vec<String>)> = Vec::new();
    let mut choices = wish.choices.to_vec();
    choices.sort_unstable();
    choices.dedup();
    for choice in choices.into_iter().filter(|choice| it.can(*choice)) {
        let mut numbers = wish.fields.to_vec();
        numbers.sort_unstable();
        numbers.dedup();
        let fields = numbers
            .into_iter()
            .filter(|field| it.allows(choice, *field));
        let fields: Vec<&Field> = fields.map(|field| &it.fields[field]).collect();
        if fields.is_empty() && choice != Choice::Empty {
            continue;
        }
        let is_there = choice == Choice::Constructor && it.constructors.contains(&fields.len());
        if let Some(cases) = &it.cases {
            let functions = it.write_case(cases, choice, &fields, wish, &mut includes);
            parts.push((choice, functions));
        } else if it.is_cpp && !is_there {
            let functions = it.write_cpp(choice, &fields, wish, &mut includes);
            if !functions.is_empty() {
                parts.push((choice, functions));
            }
        } else if !it.is_cpp {
            parts.push((
                choice,
                vec![it.write_c(choice, &fields, wish, &mut includes)],
            ));
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut code = String::new();
    for (index, (_, functions)) in parts.iter().enumerate() {
        if index > 0 {
            code.push_str("\n\n");
        }
        // Short ones of a kind stay together.
        let is_short = functions.iter().all(|function| !function.contains('\n'));
        code += &functions.join(if is_short { "\n" } else { "\n\n" });
    }
    let code = code.replace('\t', wish.indent);
    let mut edits = vec![member_edit(it, &code, wish.indent)];
    edits.extend(include_edit(it, &includes));
    // From the end, so that the places before stay right.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    Some(Written { edits, code })
}

fn member_edit(it: &Type, code: &str, unit: &str) -> (Range<usize>, String) {
    let place = &it.place;
    let indent = match (&place.indent, it.is_cpp) {
        (Some(indent), _) => indent.clone(),
        (None, true) => format!("{}{unit}", place.outer),
        (None, false) => String::new(),
    };
    let mut new = String::from("\n");
    if place.is_after {
        new.push('\n');
    }
    if place.needs_public {
        new += &format!("{}public:\n", place.outer);
    }
    let lines = code.lines().map(|line| match line.is_empty() {
        true => String::new(),
        false => format!("{indent}{line}"),
    });
    new += &lines.collect::<Vec<_>>().join("\n");
    if place.is_before_brace {
        new += &format!("\n{}", place.outer);
    }
    if place.is_followed {
        new.push('\n');
    }
    (place.at..place.at + place.gap, new)
}

fn include_edit(it: &Type, wanted: &[&'static str]) -> Option<(Range<usize>, String)> {
    let mut wanted: Vec<_> = wanted.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    wanted.retain(|header| {
        let is_there = |name: &str| it.includes.contains(name);
        !is_there(header)
            // This one brings it for certain.
            && !(*header == "ostream" && is_there("iostream"))
            // C has it as `<stdio.h>`, and C++ also as `<cstdio>`.
            && !header
                .strip_suffix(".h")
                .is_some_and(|name| is_there(&format!("c{name}")))
    });
    if wanted.is_empty() {
        return None;
    }
    let lines = wanted.iter().map(|header| format!("#include <{header}>"));
    let lines = lines.collect::<Vec<_>>().join("\n");
    Some(match it.include_at {
        IncludeAt::After(at) => (at..at, format!("\n{lines}")),
        IncludeAt::Before(at) => (at..at, format!("{lines}\n\n")),
    })
}
