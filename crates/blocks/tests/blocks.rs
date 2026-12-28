//! Changes blocks of real code and looks at the text that comes out.

use std::collections::HashSet;

use clover_blocks::{Change, Home, Kind, Part, Program, Role, Sort, Tool, What, tools};

const C: &str = r#"#include <stdio.h>
#define LIMIT 10

struct point {
    int x;
    double y[3];
};

/* Adds. */
static int add(int a, const int *b) {
    return a + *b * 2; // the sum
}

int main(void) {
    int total = 0, unused;
    int items[2][3] = {{1, 2, 3}, {4, 5, 6}};
    for (int i = 0; i < LIMIT; i++) {
        if (i % 2 == 0)
            total += i;
        else if (i > 5) {
            printf("%d\n", total);
        } else
            break;
        items[0][1] = i;
    }
    switch (total) {
    case 1:
        puts("one");
        break;
    default:
        break;
    }
    while (total-- > 0) { total--; }
    do { add(total, &total); } while (0);
    return 0;
}
"#;

fn read(text: &str) -> Program {
    let program = Program::read(text, false, Role::File).unwrap();
    assert_eq!(program.mistakes, 0, "{text}");
    program
}

fn find(program: &Program, kind: Kind, words: &str) -> usize {
    let mut blocks = program.blocks.iter();
    let found = blocks
        .position(|block| block.kind == kind && program.words(&block.range).starts_with(words));
    found.unwrap_or_else(|| panic!("no {kind:?} with {words}"))
}

fn part(program: &Program, block: usize, label: &str) -> usize {
    let mut parts = program.blocks[block].parts.iter();
    let found = parts.position(|part| match part {
        Part::Field(field) => field.label == label,
        Part::Input { label: it, .. } => *it == label,
        Part::List(_) => false,
    });
    found.unwrap_or_else(|| panic!("no {label}"))
}

fn body(program: &Program, block: usize) -> usize {
    let mut lists = program.lists_of(block);
    lists
        .find(|&list| program.lists[list].role.has_lines())
        .unwrap()
}

/// The lines that are new and the ones that are gone.
fn difference(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let only = |these: &str, those: &str| {
        let mut those: Vec<&str> = those.lines().collect();
        let mut left = Vec::new();
        for line in these.lines() {
            match those.iter().position(|it| *it == line) {
                Some(place) => drop(those.remove(place)),
                None => left.push(line.to_owned()),
            }
        }
        left
    };
    (only(after, before), only(before, after))
}

#[test]
fn finds_the_parts_of_each_statement() {
    let program = read(C);
    let kinds: Vec<_> = program.lists[0]
        .items
        .iter()
        .map(|&it| program.blocks[it].kind)
        .collect();
    use Kind::*;
    assert_eq!(
        kinds,
        [Include, Define, Record, Comment, Function, Function]
    );
    let add = find(&program, Function, "static");
    assert_eq!(program.field(add, "Returns"), Some("static int"));
    assert_eq!(program.name(add), Some("add"));
    let array = find(&program, Array, "int items");
    let sizes: Vec<_> = program
        .fields(array)
        .map(|it| program.words(&it.range))
        .collect();
    assert_eq!(sizes, ["int", "items", "2", "3"]);
    let main = find(&program, Function, "int main");
    let steps = &program.lists[body(&program, main)].items;
    let kinds: Vec<_> = steps.iter().map(|&it| program.blocks[it].kind).collect();
    assert_eq!(kinds, [Code, Array, For, Switch, While, Do, Return]);
    let count = find(&program, For, "for");
    assert_eq!(program.name(count), Some("i"));
}

#[test]
fn finds_the_parts_of_cpp() {
    let text = "#include <iostream>\nnamespace geo {\ntemplate <class T>\nclass Box : public Base {\npublic:\n    Box(int a) : a_(a) {}\n    int size() const { return a_; }\nprivate:\n    int a_ = 0;\n};\n}\nint main() {\n    std::vector<int> all{1, 2};\n    for (const auto& one : all) std::cout << one << \"\\n\";\n    std::cin >> all[0];\n    if (int n = 3; n > 2) {}\n}\n";
    let program = Program::read(text, true, Role::File).unwrap();
    assert_eq!(program.mistakes, 0);
    let class = find(&program, Kind::Record, "template");
    let kinds: Vec<_> = program.lists[body(&program, class)]
        .items
        .iter()
        .map(|&it| program.blocks[it].kind)
        .collect();
    use Kind::*;
    assert_eq!(kinds, [Code, Function, Function, Code, Variable]);
    let size = find(&program, Function, "int size");
    assert_eq!(program.field(size, "Also"), Some("const"));
    let each = find(&program, Each, "for");
    assert_eq!(program.field(each, "Type"), Some("const auto&"));
    let print = find(&program, Print, "std::cout");
    let values = program.lists_of(print).next().unwrap();
    assert_eq!(program.lists[values].items.len(), 2);
    let test = find(&program, If, "if (int n");
    assert_eq!(program.field(test, "Condition"), Some("int n = 3; n > 2"));
}

#[test]
fn changes_values_without_changing_what_is_around() {
    let program = read(C);
    let sum = find(&program, Kind::Operation, "a + *b");
    let Part::Input { value: right, .. } = program.blocks[sum].parts[2] else {
        panic!()
    };
    // Only the first factor.
    let Part::Input { value: factor, .. } = program.blocks[right].parts[0] else {
        panic!()
    };
    let new = program.set_value(factor, "a - 1").unwrap();
    assert!(new.text.contains("return a + (a - 1) * 2; // the sum"));
    let sign = part(&program, right, "Operator");
    let new = program.set_field(right, sign, "-").unwrap();
    assert!(
        new.text.contains("return a + (*b - 2); // the sum"),
        "{}",
        new.text
    );
    for wrong in ["", "1; x = 2", "(", "a) + (b"] {
        assert!(program.set_value(factor, wrong).is_err(), "{wrong}");
    }
    let print = find(&program, Kind::Text, "\"%d");
    let new = program.set_field(print, 0, "say \"%d\"\\n").unwrap();
    assert!(new.text.contains(r#"printf("say \"%d\"\n", total);"#));
}

#[test]
fn changes_fields_only_where_they_fit() {
    let program = read(C);
    let array = find(&program, Kind::Array, "double y");
    let size = part(&program, array, "Size");
    assert!(
        program
            .set_field(array, size, "4")
            .unwrap()
            .text
            .contains("double y[4];")
    );
    assert!(program.set_field(array, size, "4]; int z[2").is_err());
    let kind = part(&program, array, "Type");
    assert!(program.set_field(array, kind, "").is_err());
    let new = program.set_field(array, kind, "unsigned long").unwrap();
    assert!(new.text.contains("    unsigned long y[3];"));
    let header = find(&program, Kind::Include, "#include");
    let new = program.set_field(header, 0, "math.h").unwrap();
    assert!(new.text.starts_with("#include <math.h>\n"));
}

#[test]
fn adds_blocks_where_they_belong() {
    let program = read(C);
    let main = find(&program, Kind::Function, "int main");
    let count = find(&program, Kind::For, "for");
    let steps = body(&program, count);
    let new = program.add(Tool::PrintValue, steps, 1, "    ").unwrap();
    let (more, less) = difference(C, &new.text);
    assert_eq!(more, ["        printf(\"%d\\n\", i);"]);
    assert!(less.is_empty());
    assert!(new.text[new.place..].starts_with("printf("));
    let new = program
        .add(Tool::IfElse, body(&program, main), 0, "    ")
        .unwrap();
    assert_eq!(
        difference(C, &new.text).0,
        ["    if (1 < 2) {", "    } else {", "    }"]
    );
    // A single line gets lines of its own.
    let single = find(&program, Kind::While, "while (total--");
    let new = program
        .add(Tool::Break, body(&program, single), 1, "    ")
        .unwrap();
    assert!(
        new.text
            .contains("    while (total-- > 0) { total--;\n        break;\n    }\n"),
        "{}",
        new.text
    );
}

#[test]
fn gives_a_single_statement_brackets() {
    let program =
        read("void f(int a) {\n    if (a) // why\n        a++;\n    else\n        a--;\n}\n");
    let test = find(&program, Kind::If, "if");
    let lists: Vec<_> = program.lists_of(test).collect();
    let new = program.add(Tool::Break, lists[1], 1, "    ").unwrap();
    assert!(
        new.text
            .contains("    else {\n        a--;\n        break;\n    }\n"),
        "{}",
        new.text
    );
    let new = program.add(Tool::Change, lists[0], 0, "    ").unwrap();
    assert!(
        new.text
            .contains("if (a) // why\n    {\n        a++;\n        a++;\n    }\n    else"),
        "{}",
        new.text
    );
    let gone = find(&program, Kind::Change, "a--");
    let new = program.remove(gone).unwrap();
    assert!(new.text.contains("    else {\n    }\n}\n"), "{}", new.text);
}

#[test]
fn makes_a_whole_program_from_nothing() {
    for is_cpp in [false, true] {
        let read = |text: &str| Program::read(text, is_cpp, Role::File).unwrap();
        let add = |change: &Change, tool: Tool, kind: Kind, words: &str| {
            let program = read(&change.text);
            let block = find(&program, kind, words);
            let Home::List(list, at) = program.blocks[block].home else {
                panic!()
            };
            program.add(tool, list, at + 1, "    ").unwrap()
        };
        let mut now = read("").add(Tool::Main, 0, 0, "    ").unwrap();
        let program = read(&now.text);
        let main = find(&program, Kind::Function, "int main");
        now = program
            .add(Tool::Variable, body(&program, main), 0, "    ")
            .unwrap();
        let program = read(&now.text);
        let zero = find(&program, Kind::Number, "0");
        now = program.set_value(zero, "6 * 7").unwrap();
        now = add(&now, Tool::PrintValue, Kind::Variable, "int value");
        let (header, main, print) = match is_cpp {
            true => ("iostream", "", "std::cout << value << \"\\n\";"),
            false => ("stdio.h", "void", "printf(\"%d\\n\", value);"),
        };
        assert_eq!(
            now.text,
            format!(
                "#include <{header}>\n\nint main({main}) {{\n    int value = 6 * 7;\n    {print}\n    return 0;\n}}\n"
            )
        );
        assert!(now.text[now.place..].starts_with(print));
    }
}

#[test]
fn moves_blocks_with_their_indentation() {
    let program = read(C);
    let count = find(&program, Kind::For, "for");
    let choice = find(&program, Kind::Switch, "switch");
    let new = program
        .move_to(choice, body(&program, count), 0, "    ")
        .unwrap();
    assert!(
        new.text.contains(
            "i++) {\n        switch (total) {\n        case 1:\n            puts(\"one\");"
        ),
        "{}",
        new.text
    );
    assert!(!program.can_move(count, body(&program, count), 0));
    let first = read(&new.text);
    let choice = find(&first, Kind::Switch, "switch");
    let (list, at) = first.neighbor(choice, false).unwrap();
    let back = first.move_to(choice, list, at, "    ").unwrap();
    assert!(
        back.text
            .contains("    switch (total) {\n    case 1:\n        puts")
    );
}

#[test]
fn takes_values_away_with_their_comma() {
    let program = read("int f(void) { return max(1, 2, 3); }\n");
    let call = find(&program, Kind::Result, "max");
    let values = program.lists_of(call).next().unwrap();
    let items = program.lists[values].items.clone();
    let texts = items.iter().map(|&item| program.remove(item).unwrap().text);
    let texts: Vec<_> = texts.collect();
    let left = ["max(2, 3)", "max(1, 3)", "max(1, 2)"];
    for (text, left) in texts.iter().zip(left) {
        assert!(text.contains(left), "{text}");
    }
    let new = program.add_value(values, 3, "4").unwrap();
    assert!(new.text.contains("max(1, 2, 3, 4)"));
}

#[test]
fn knows_the_names_of_a_place() {
    let program = read(C);
    let print = find(&program, Kind::Print, "printf");
    let value = program.lists[program.lists_of(print).next().unwrap()].items[1];
    let names = program.names_at(value);
    let names: Vec<_> = names.iter().map(|it| (&*it.name, it.sort)).collect();
    assert_eq!(
        names,
        [
            ("i", Sort::Variable),
            ("items", Sort::Array),
            ("main", Sort::Function),
            ("add", Sort::Function),
            ("LIMIT", Sort::Constant),
        ]
    );
}

#[test]
fn every_tool_makes_code_that_blocks_understand() {
    for is_cpp in [false, true] {
        let text = "int help(int a) {\n    return a;\n}\n\nint main(void) {\n    int value = 1;\n    int items[2] = {1, 2};\n    while (value) {\n        switch (value) {\n        case 2:\n            break;\n        }\n    }\n    return 0;\n}\n";
        let program = Program::read(text, is_cpp, Role::File).unwrap();
        for list in 0..program.lists.len() {
            let role = program.lists[list].role;
            if !role.has_lines() {
                continue;
            }
            for tool in
                tools(role, is_cpp).filter(|tool| tool.group() != clover_blocks::Group::Values)
            {
                for at in 0..=program.lists[list].items.len() {
                    let new = program.add(tool, list, at, "    ");
                    let new = new.unwrap_or_else(|why| panic!("{tool:?} at {at}: {why}"));
                    let now = Program::read(&new.text, is_cpp, Role::File).unwrap();
                    let found = now.at(new.place).unwrap();
                    assert_eq!(
                        now.blocks[found].range.start, new.place,
                        "{tool:?}\n{}",
                        new.text
                    );
                    assert!(
                        difference(text, &new.text).1.is_empty(),
                        "{tool:?}\n{}",
                        new.text
                    );
                    let back = now.remove(found).unwrap();
                    if !matches!(tool, Tool::PrintText | Tool::PrintValue | Tool::Read) {
                        let lines = |text: &str| {
                            text.lines()
                                .filter(|it| !it.is_empty())
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(lines(&back.text), lines(text), "{tool:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn puts_the_lines_in_order() {
    let program = read(C);
    let count = find(&program, Kind::For, "for");
    let closed = HashSet::new();
    let rows = program.rows(&closed);
    let inside: Vec<_> = rows
        .iter()
        .filter(|row| row.around.contains(&count))
        .map(|row| match row.what {
            What::Block(it) => format!("{:?}", program.blocks[it].kind),
            What::ElseIf(_) => "else if".to_owned(),
            What::Else(_) => "else".to_owned(),
            What::End(_) => "end".to_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        inside,
        [
            "If", "Assign", "else if", "Print", "else", "Break", "end", "Assign"
        ]
    );
    let closed: HashSet<_> = [program.blocks[count].range.start].into();
    let rows = program.rows(&closed);
    assert!(rows.iter().all(|row| !row.around.contains(&count)));
    let Home::List(list, at) = program.blocks[count].home else {
        panic!()
    };
    assert_eq!(
        program.after(What::Block(count), &closed),
        Some((list, at + 1))
    );
    assert_eq!(program.after(What::Start, &closed), Some((0, 0)));
}

/// Tries every change on every file of a folder:
/// `CLOVER_CODE=folder cargo test -p clover-blocks --release -- --ignored`
#[test]
fn knows_names_that_nothing_uses() {
    let text =
        "int all;\nint add(int part) {\n    int sum = part;\n    int rest;\n    return sum;\n}\n";
    let program = read(text);
    let is_unused = |name: &str| {
        let mut blocks = 0..program.blocks.len();
        let block = blocks.find(|&block| program.name(block) == Some(name));
        program.is_unused(block.unwrap())
    };
    assert!(is_unused("rest"));
    assert!(!is_unused("sum"));
    // Another file could use these.
    assert!(!is_unused("all"));
    assert!(!is_unused("add"));
}

#[test]
#[ignore = "needs a folder with code"]
fn changes_real_code() {
    let folder = std::env::var("CLOVER_CODE").unwrap();
    let mut waiting = vec![std::path::PathBuf::from(folder)];
    let (mut files, mut done, mut refused) = (0, 0, 0);
    while let Some(path) = waiting.pop() {
        if path.is_dir() {
            waiting.extend(
                std::fs::read_dir(path)
                    .unwrap()
                    .map(|it| it.unwrap().path()),
            );
            continue;
        }
        let kind = path
            .extension()
            .and_then(|it| it.to_str())
            .unwrap_or_default();
        let is_cpp = matches!(kind, "cpp" | "hpp" | "cc");
        if !is_cpp && !matches!(kind, "c" | "h") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if text.len() > 20_000 {
            continue;
        }
        files += 1;
        let program = Program::read(&text, is_cpp, Role::File).unwrap();
        for list in &program.lists {
            for (at, &item) in list.items.iter().enumerate() {
                let range = &program.blocks[item].range;
                assert!(range.start >= list.range.start && range.end <= list.range.end + 1);
                if at > 0 {
                    assert!(program.blocks[list.items[at - 1]].range.end <= range.start);
                }
            }
        }
        for block in 0..program.blocks.len() {
            if program.statement(block) != block {
                let words = program.words(&program.blocks[block].range).to_owned();
                if program.blocks[block].kind.is_value() {
                    let same = program.set_value(block, &words);
                    assert_eq!(same.map(|it| it.text), Ok(text.clone()), "{path:?} {words}");
                }
                continue;
            }
            for down in [true, false] {
                let Some((list, at)) = program.neighbor(block, down) else {
                    continue;
                };
                if !program.can_move(block, list, at) {
                    continue;
                }
                match program.move_to(block, list, at, "    ") {
                    Ok(new) => {
                        let signs = |text: &str| {
                            let mut signs: Vec<_> = text
                                .chars()
                                .filter(|it| !it.is_whitespace() && !"{}".contains(*it))
                                .collect();
                            signs.sort_unstable();
                            signs
                        };
                        assert_eq!(signs(&new.text), signs(&text), "{path:?}");
                        done += 1;
                    }
                    Err(_) => refused += 1,
                }
            }
            for change in [program.duplicate(block, "    "), program.remove(block)] {
                match change {
                    Ok(_) => done += 1,
                    Err(_) => refused += 1,
                }
            }
        }
    }
    println!("{files} files, {done} changes, {refused} refused");
}
