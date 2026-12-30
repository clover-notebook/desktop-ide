//! Writes new tests, into a file that has some or into a new one.

use clover_words::t;
use std::path::Path;

use crate::find::{self, Found, in_file, together};
use crate::words::{Word, read};
use crate::{Framework, Kind, Test};

#[derive(Clone, Copy, Debug)]
pub struct Wish<'a> {
    pub framework: Framework,
    /// In the words of a person, such as "keeps an empty list".
    pub name: &'a str,
    /// Only GoogleTest has one.
    pub suite: &'a str,
    /// One step to the right.
    pub indent: &'a str,
}

/// What a new file needs besides the test.
#[derive(Clone, Copy, Debug)]
pub struct Fresh<'a> {
    pub is_cpp: bool,
    /// The lines at the start of another test file of the project. Without them, it gets
    /// the usual ones.
    pub start: Option<&'a str>,
    /// How the file reaches what it tests.
    pub tested: Option<&'a str>,
    /// Another file of the same program has it.
    pub has_main: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    /// The empty line inside of the test, counted from 1.
    pub line: u32,
}

/// The words of a name, from what C allows in one.
fn parts(name: &str) -> Vec<String> {
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

fn joined(name: &str) -> String {
    let words = parts(name).into_iter().map(|word| {
        let (first, rest) = word.split_at(1);
        first.to_ascii_uppercase() + rest
    });
    words.collect()
}

/// How the test is called in the code.
pub fn name_in_code(framework: Framework, name: &str) -> String {
    let words = parts(name);
    let snake = words.join("_").to_ascii_lowercase();
    match framework {
        Framework::GoogleTest => joined(name),
        Framework::Unity if words.first().is_some_and(|it| it == "test") => snake,
        Framework::Unity => format!("test_{snake}"),
        // A single word could be the name of the function that is tested, which a test of
        // Boost would then hide.
        Framework::Boost if words.len() == 1 => format!("test_{snake}"),
        Framework::Boost if snake.starts_with(|it: char| it.is_ascii_digit()) => {
            format!("test_{snake}")
        }
        Framework::Boost => snake,
        Framework::Catch2
        | Framework::Doctest
        | Framework::CTest
        | Framework::Meson
        | Framework::Inputs
        | Framework::Plain => name.trim().to_owned(),
    }
}

/// Such as `WordCount` for `word_count.cpp`.
pub fn suite_of(stem: &str) -> String {
    joined(stem)
}

/// The suite of the last test, which a new one most likely belongs to.
pub fn last_suite(tests: &[Test]) -> Option<&str> {
    let mut tests = tests.iter().rev();
    let test = tests.find(|test| test.kind == Kind::Single)?;
    test.suite.as_deref()
}

/// Why there can't be a test like this among those of its file.
pub fn problem(wish: &Wish, others: &[Test]) -> Option<String> {
    if wish.framework == Framework::Plain {
        return None;
    }
    if wish.name.trim().is_empty() {
        return Some(t("Write what the test checks.").into());
    }
    let has_words = matches!(wish.framework, Framework::Catch2 | Framework::Doctest);
    if !has_words && parts(wish.name).is_empty() {
        return Some(t("Use some letters from A to Z in the name.").into());
    }
    if wish.framework == Framework::GoogleTest {
        let is_word = |suite: &str| {
            let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
            !suite.starts_with(|first: char| first.is_ascii_digit()) && suite.chars().all(is_part)
        };
        if wish.suite.is_empty() || !is_word(wish.suite) {
            return Some(t("Write a group such as WordCount, with letters, digits and _.").into());
        }
        let mut others = others.iter();
        let has_values =
            others.any(|it| it.suite.as_deref() == Some(wish.suite) && it.kind != Kind::Single);
        if has_values {
            let suite = wish.suite;
            return Some(t!(
                "The tests of {suite} run with several values or types. Choose another group.",
                suite
            ));
        }
    }
    let name = name_in_code(wish.framework, wish.name);
    let is_same = |test: &Test| match wish.framework {
        Framework::GoogleTest => test.name == name && test.suite.as_deref() == Some(wish.suite),
        Framework::Boost => test.name.rsplit('/').next() == Some(name.as_str()),
        _ => test.name == name,
    };
    others
        .iter()
        .any(is_same)
        .then(|| t("This file already has a test with this name.").into())
}

/// The first line of the test, up to its bracket.
fn opening(wish: &Wish, has_fixture: bool) -> String {
    let name = name_in_code(wish.framework, wish.name);
    let text = || name.replace('\\', "\\\\").replace('"', "\\\"");
    match wish.framework {
        Framework::GoogleTest => {
            let order = if has_fixture { "TEST_F" } else { "TEST" };
            format!("{order}({}, {name})", wish.suite)
        }
        Framework::Catch2 | Framework::Doctest => format!("TEST_CASE(\"{}\")", text()),
        Framework::Boost => format!("BOOST_AUTO_TEST_CASE({name})"),
        Framework::Unity => format!("static void {name}(void)"),
        Framework::Plain | Framework::Inputs | Framework::CTest | Framework::Meson => String::new(),
    }
}

/// Where a call of this macro with this first value is, if there is one.
fn call_of(words: &[(Word, u32)], order: &str, value: Option<&str>) -> Option<u32> {
    let mut calls = words.windows(3).filter(|words| {
        let is_value = |word: &Word| match (value, word) {
            (None, _) => true,
            (Some(value), Word::Name(name)) => name == value,
            _ => false,
        };
        words[0].0 == Word::Name(order.into())
            && words[1].0 == Word::Sign('(')
            && is_value(&words[2].0)
    });
    calls.next_back().map(|words| words[0].1)
}

/// The line where the block ends that opens at `line` or after it.
fn end_of_block(words: &[(Word, u32)], line: u32) -> Option<u32> {
    let mut depth = 0_usize;
    for (word, at) in words.iter().filter(|(_, at)| *at >= line) {
        match word {
            Word::Sign('{') => depth += 1,
            Word::Sign('}') if depth <= 1 => return (depth == 1).then_some(*at),
            Word::Sign('}') => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether another block starts in these lines and goes on below them.
fn opens_more(words: &[(Word, u32)], from: u32, to: u32) -> bool {
    let words = words.iter().filter(|(_, line)| (from..=to).contains(line));
    let depth: i32 = words
        .map(|(word, _)| match word {
            Word::Sign('{') => 1,
            Word::Sign('}') => -1,
            _ => 0,
        })
        .sum();
    depth > 0
}

/// The first line of the function `main`.
fn line_of_main(words: &[(Word, u32)]) -> Option<u32> {
    let mut depth = 0_usize;
    for (at, (word, line)) in words.iter().enumerate() {
        match word {
            Word::Sign('{') => depth += 1,
            Word::Sign('}') => depth = depth.saturating_sub(1),
            Word::Name(name) if name == "main" && depth == 0 => {
                // What it gives back can be in a line of its own.
                let before = at.checked_sub(1).map(|at| &words[at]);
                let starts = before.filter(|(word, _)| *word == Word::Name("int".into()));
                return Some(starts.map_or(*line, |(_, line)| *line));
            }
            _ => {}
        }
    }
    None
}

/// Goes up over comments that belong to what is at `line`.
fn above_comments(lines: &[&str], line: usize) -> usize {
    let mut at = line;
    while at > 0 {
        let text = lines[at - 1].trim();
        if !(text.starts_with("//") || text.starts_with("/*") || text.ends_with("*/")) {
            break;
        }
        at -= 1;
    }
    at
}

/// Puts the test after the last one. The answer is nothing if the file isn't written in a
/// way that leaves a clear place.
pub fn add(path: &Path, source: &str, wish: &Wish) -> Option<Written> {
    let before = found(path, source).unwrap_or_else(|| Found {
        framework: wish.framework,
        tests: Vec::new(),
    });
    let words = read(source);
    let mut lines: Vec<&str> = source.lines().collect();
    let main = line_of_main(&words).map(|line| line as usize - 1);
    let last = before.tests.iter().map(|test| test.line).max();
    let after = last.and_then(|line| end_of_block(&words, line));
    if let Some((from, to)) = last.zip(after)
        && opens_more(&words, from, to)
    {
        return None;
    }
    // Lines before the new test.
    let at = match (after, main) {
        (Some(line), _) => line as usize,
        // What `main` of Unity runs can be in other files.
        (None, None) if last.is_some() => return None,
        (None, _) if last.is_some() && wish.framework != Framework::Unity => return None,
        (None, Some(main)) => above_comments(&lines, main),
        (None, None) => {
            while lines.last().is_some_and(|line| line.trim().is_empty()) {
                lines.pop();
            }
            lines.len()
        }
    };
    let has_fixture = call_of(&words, "TEST_F", Some(wish.suite)).is_some();
    let mut test: Vec<String> = Vec::new();
    if at > 0 && !lines[at - 1].trim().is_empty() {
        test.push(String::new());
    }
    test.push(format!("{} {{", opening(wish, has_fixture)));
    let inside = at + test.len();
    test.push(wish.indent.to_owned());
    test.push("}".into());
    if lines.get(at).is_some_and(|line| !line.trim().is_empty()) {
        test.push(String::new());
    }
    let mut new: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    if wish.framework == Framework::Unity && main.is_some() {
        let call = call_of(&words, "RUN_TEST", None);
        let start = || call_of(&words, "UNITY_BEGIN", None);
        let line = call.or_else(start)? as usize;
        let text = lines[line - 1];
        let space = &text[..text.len() - text.trim_start().len()];
        let name = name_in_code(wish.framework, wish.name);
        new.insert(line, format!("{space}RUN_TEST({name});"));
        if line < at {
            return None;
        }
    }
    new.splice(at..at, test);
    let written = Written {
        text: new.join("\n") + "\n",
        line: inside as u32 + 1,
    };
    // An unusual file could have the new test inside of another one.
    let tests = found(path, &written.text)?.tests;
    let is_there = tests.iter().any(|test| test.line == written.line - 1);
    (is_there && tests.len() == before.tests.len() + 1).then_some(written)
}

fn found(path: &Path, source: &str) -> Option<Found> {
    let read = in_file(path, source)?;
    together(vec![(path, read)]).pop().map(|(_, found)| found)
}

/// The lines with which this file reaches its framework, for other files.
pub fn start_of(source: &str) -> Option<String> {
    let is_wanted = |line: &&str| {
        let Some(order) = line.trim().strip_prefix('#').map(str::trim) else {
            return false;
        };
        // The rest of them gives the program its `main`, which only one file can do.
        order.starts_with("define BOOST_TEST_DYN_LINK") || find::reaches_framework(order)
    };
    let lines: Vec<&str> = source.lines().filter(is_wanted).map(str::trim).collect();
    let has_header = lines.iter().any(|line| line.contains("include"));
    has_header.then(|| lines.join("\n"))
}

/// A new file with one test.
pub fn file(wish: &Wish, fresh: &Fresh) -> Written {
    let usual = match wish.framework {
        Framework::GoogleTest => "#include <gtest/gtest.h>",
        Framework::Catch2 => "#include <catch2/catch_all.hpp>",
        Framework::Doctest => "#include <doctest/doctest.h>",
        Framework::Boost => "#include <boost/test/included/unit_test.hpp>",
        Framework::Unity => "#include <unity.h>",
        Framework::Plain | Framework::Inputs | Framework::CTest | Framework::Meson => {
            "#include \"check.h\""
        }
    };
    let start = fresh.start.unwrap_or(usual);
    let mut text = String::new();
    // These have a `main` of their own, which has to be asked for before the header.
    let asks = match wish.framework {
        Framework::Doctest => "#define DOCTEST_CONFIG_IMPLEMENT_WITH_MAIN\n",
        Framework::Catch2 if start.contains("catch.hpp") => "#define CATCH_CONFIG_MAIN\n",
        Framework::Boost => "#define BOOST_TEST_MODULE Tests\n",
        _ => "",
    };
    if !fresh.has_main {
        text += asks;
    }
    text += start;
    text.push('\n');
    if let Some(tested) = fresh.tested {
        text += &format!("\n#include \"{tested}\"\n");
    }
    text.push('\n');
    let indent = wish.indent;
    let nothing = if fresh.is_cpp { "" } else { "void" };
    let line;
    if matches!(
        wish.framework,
        Framework::Plain | Framework::Inputs | Framework::CTest | Framework::Meson
    ) {
        text += &format!("int main({nothing}) {{\n");
        line = text.lines().count() + 1;
        text += &format!("{indent}\n{indent}return end_of_checks();\n}}\n");
    } else {
        if wish.framework == Framework::Unity {
            text += "// These run before and after every test.\n";
            text += "void setUp(void) {}\nvoid tearDown(void) {}\n\n";
        }
        text += &format!("{} {{\n", opening(wish, false));
        line = text.lines().count() + 1;
        text += &format!("{indent}\n}}\n");
        let arguments = "int argc, char** argv";
        let main = match wish.framework {
            Framework::GoogleTest => format!(
                "int main({arguments}) {{\n{indent}testing::InitGoogleTest(&argc, argv);\n{indent}return RUN_ALL_TESTS();\n}}\n"
            ),
            Framework::Catch2 if asks.is_empty() => format!(
                "int main({arguments}) {{\n{indent}return Catch::Session().run(argc, argv);\n}}\n"
            ),
            Framework::Unity => {
                let name = name_in_code(wish.framework, wish.name);
                format!(
                    "int main({nothing}) {{\n{indent}UNITY_BEGIN();\n{indent}RUN_TEST({name});\n{indent}return UNITY_END();\n}}\n"
                )
            }
            _ => String::new(),
        };
        if !fresh.has_main && !main.is_empty() {
            text += &format!("\n{main}");
        }
    }
    Written {
        text,
        line: line as u32,
    }
}

/// Whether the app would find the tests of a new file.
pub fn is_found(path: &Path, written: &Written) -> bool {
    found(path, &written.text).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(framework: Framework, name: &'static str) -> Wish<'static> {
        Wish {
            framework,
            name,
            suite: "List",
            indent: "    ",
        }
    }

    fn added(framework: Framework, name: &'static str, source: &str) -> Option<String> {
        let path = Path::new("tests/list.cpp");
        let written = add(path, source, &wish(framework, name))?;
        let line = written.text.lines().nth(written.line as usize - 1);
        assert_eq!(line, Some("    "));
        Some(written.text)
    }

    const FRESH: Fresh<'static> = Fresh {
        is_cpp: true,
        start: None,
        tested: Some("../src/list.hpp"),
        has_main: false,
    };

    #[test]
    fn makes_names_that_the_framework_can_have() {
        let name = "keeps an empty list";
        for (framework, expected) in [
            (Framework::GoogleTest, "KeepsAnEmptyList"),
            (Framework::Unity, "test_keeps_an_empty_list"),
            (Framework::Boost, "keeps_an_empty_list"),
            (Framework::Catch2, name),
        ] {
            assert_eq!(name_in_code(framework, name), expected);
        }
        assert_eq!(name_in_code(Framework::Boost, "add"), "test_add");
        assert_eq!(name_in_code(Framework::Unity, "test add"), "test_add");
        assert_eq!(suite_of("word_count"), "WordCount");
    }

    #[test]
    fn adds_after_the_last_test() {
        let source = "#include <gtest/gtest.h>\n\nnamespace shop {\nTEST(List, Grows) {\n    if (a) { b(\"}\"); }\n}\n} // namespace shop\n\nint main() { return RUN_ALL_TESTS(); }\n";
        let text = added(Framework::GoogleTest, "ends", source).unwrap();
        assert!(
            text.contains("}\n\nTEST(List, Ends) {\n    \n}\n\n} // namespace shop"),
            "{text}"
        );
        // Tests with a fixture can't be beside others without it.
        let source = source.replace("TEST(", "TEST_F(");
        let text = added(Framework::GoogleTest, "ends", &source).unwrap();
        assert!(text.contains("TEST_F(List, Ends)"), "{text}");
    }

    #[test]
    fn adds_inside_of_the_suite_of_boost() {
        let source = "#define BOOST_TEST_MODULE a\n#include <boost/test/included/unit_test.hpp>\nBOOST_AUTO_TEST_SUITE(list)\nBOOST_AUTO_TEST_CASE(grows) { BOOST_TEST(true); }\nBOOST_AUTO_TEST_SUITE_END()\n";
        let text = added(Framework::Boost, "it ends", source).unwrap();
        assert!(
            text.contains(
                "}\n\nBOOST_AUTO_TEST_CASE(it_ends) {\n    \n}\n\nBOOST_AUTO_TEST_SUITE_END()"
            ),
            "{text}"
        );
    }

    #[test]
    fn makes_unity_run_the_new_test() {
        let source = "#include <unity.h>\nvoid setUp(void) {}\nvoid tearDown(void) {}\n\n// All of them.\nint main(void) {\n\tUNITY_BEGIN();\n\treturn UNITY_END();\n}\n";
        let first = added(Framework::Unity, "grows", source).unwrap();
        assert!(
            first.contains("static void test_grows(void) {\n    \n}\n\n// All of them.\nint main"),
            "{first}"
        );
        let second = added(Framework::Unity, "ends", &first).unwrap();
        assert!(
            second.contains("\tRUN_TEST(test_grows);\n\tRUN_TEST(test_ends);\n\treturn"),
            "{second}"
        );
        assert!(second.find("test_grows(void)") < second.find("test_ends(void)"));
        // Another file runs these.
        let alone = "#include <unity.h>\nvoid test_a(void) {}\n";
        let text = added(Framework::Unity, "b", alone).unwrap();
        assert!(!text.contains("RUN_TEST"), "{text}");
    }

    #[test]
    fn adds_to_a_file_without_tests() {
        let source = "#include <doctest/doctest.h>\n\n\n";
        let text = added(Framework::Doctest, "say \"hi\"", source).unwrap();
        assert_eq!(
            text,
            "#include <doctest/doctest.h>\n\nTEST_CASE(\"say \\\"hi\\\"\") {\n    \n}\n"
        );
    }

    #[test]
    fn leaves_an_unclear_file_alone() {
        let source =
            "#include <doctest/doctest.h>\nTEST_CASE(\"a\") {} TEST_CASE(\"b\") {\n  c();\n}\n";
        assert_eq!(added(Framework::Doctest, "d", source), None);
        let open = "#include <gtest/gtest.h>\nTEST(List, Grows) {\n  c(\n";
        assert_eq!(added(Framework::GoogleTest, "ends", open), None);
    }

    #[test]
    fn says_why_a_test_does_not_work() {
        let test = |suite: Option<&str>, name: &str, kind| Test {
            suite: suite.map(Into::into),
            name: name.into(),
            kind,
            line: 1,
        };
        let others = [
            test(Some("List"), "Grows", Kind::Single),
            test(Some("Sizes"), "Fit", Kind::Values),
            test(None, "shop/list_grows", Kind::Single),
        ];
        let google = |name, suite| {
            let wish = Wish {
                suite,
                ..wish(Framework::GoogleTest, name)
            };
            problem(&wish, &others).is_some()
        };
        assert!(google("", "List"));
        assert!(google("été ☘", "") && google("☘", "List"));
        assert!(google("grows", "List") && !google("grows", "Other"));
        assert!(google("grows", "Sizes") && google("a", "2D"));
        assert!(problem(&wish(Framework::Boost, "list grows"), &others).is_some());
        assert!(problem(&wish(Framework::Catch2, "☘"), &others).is_none());
        assert_eq!(last_suite(&others[..2]), Some("List"));
    }

    #[test]
    fn a_new_file_is_found() {
        for framework in [
            Framework::GoogleTest,
            Framework::Catch2,
            Framework::Doctest,
            Framework::Boost,
            Framework::Unity,
            Framework::Plain,
        ] {
            let written = file(&wish(framework, "it grows"), &FRESH);
            assert!(is_found(Path::new("tests/list.cpp"), &written));
            let line = written.text.lines().nth(written.line as usize - 1);
            assert_eq!(line, Some("    "), "{}", written.text);
            assert!(written.text.contains("#include \"../src/list.hpp\""));
        }
        let plain = file(&wish(Framework::Plain, ""), &FRESH);
        assert!(!is_found(Path::new("src/list.cpp"), &plain));
    }

    #[test]
    fn a_file_beside_others_takes_their_header() {
        let other = "#define CATCH_CONFIG_MAIN\n#include <vector>\n#include <catch2/catch.hpp>\n#include \"list.hpp\"\n";
        let start = start_of(other).unwrap();
        assert_eq!(start, "#include <catch2/catch.hpp>");
        let fresh = Fresh {
            start: Some(&start),
            has_main: true,
            ..FRESH
        };
        let wish = wish(Framework::Catch2, "a");
        let text = file(&wish, &fresh).text;
        assert!(text.starts_with(&start) && !text.contains("main"), "{text}");
        let alone = Fresh {
            has_main: false,
            ..fresh
        };
        assert!(
            file(&wish, &alone)
                .text
                .starts_with("#define CATCH_CONFIG_MAIN\n")
        );
        assert_eq!(start_of("#include <vector>\n"), None);
    }
}
