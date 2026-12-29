//! Finds tests in the code, without building anything.

use clover_words::t;
use std::collections::HashMap;
use std::path::Path;

use crate::words::{Word, read};
use crate::{Framework, Kind, Test};

/// What a source file has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub framework: Framework,
    pub tests: Vec<Test>,
}

/// What one file alone says. Catch2 and doctest look the same if the file doesn't
/// include one of them itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    framework: Option<Framework>,
    tests: Vec<Test>,
    has_main: bool,
}

/// Whether a program has its `main` from this file.
pub fn has_main(code: &str) -> bool {
    read_code(code).has_main
}

/// Reads one file, or says that it can't have tests.
pub fn in_file(path: &Path, code: &str) -> Option<Read> {
    can_have_tests(path, code).then(|| read_code(code))
}

/// The tests of a project, file by file. Files without tests are left out.
pub fn together<P: AsRef<Path>>(files: Vec<(P, Read)>) -> Vec<(P, Found)> {
    let mut known = files.iter().filter_map(|(_, read)| read.framework);
    let usual = known
        .find(|it| matches!(it, Framework::Catch2 | Framework::Doctest))
        .unwrap_or(Framework::Catch2);
    let found = files.into_iter().filter_map(|(path, read)| {
        if !read.tests.is_empty() {
            let framework = read.framework.unwrap_or(usual);
            let tests = read.tests;
            return Some((path, Found { framework, tests }));
        }
        let is_plain = read.has_main && read.framework.is_none() && is_named_test(path.as_ref());
        is_plain.then(|| {
            let test = Test {
                suite: None,
                name: t("The whole program").into(),
                kind: Kind::Single,
                line: 1,
            };
            let framework = Framework::Plain;
            (
                path,
                Found {
                    framework,
                    tests: vec![test],
                },
            )
        })
    });
    found.collect()
}

/// Quick, because every file of a project is asked.
fn can_have_tests(path: &Path, code: &str) -> bool {
    ["TEST", "unity.h", "SCENARIO"]
        .iter()
        .any(|word| code.contains(word))
        || (is_named_test(path) && code.contains("main"))
}

/// Such as `tests/words.c` or `words_test.c`.
fn is_named_test(path: &Path) -> bool {
    let is_test = |word: &str| matches!(word, "test" | "tests" | "Test" | "Tests");
    let folder = path.parent().and_then(Path::file_name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    folder.is_some_and(|name| is_test(&name.to_string_lossy()))
        || stem.split(['_', '-', '.']).any(is_test)
}

fn framework_of(header: &str) -> Option<Framework> {
    let name = header.rsplit('/').next().unwrap_or(header);
    if header.starts_with("boost/") {
        header
            .starts_with("boost/test/")
            .then_some(Framework::Boost)
    } else if name.starts_with("gtest") || name.starts_with("gmock") {
        Some(Framework::GoogleTest)
    } else if header.starts_with("catch2/") || name.starts_with("catch") {
        Some(Framework::Catch2)
    } else if name.starts_with("doctest") {
        Some(Framework::Doctest)
    } else if name == "unity.h" {
        Some(Framework::Unity)
    } else {
        None
    }
}

/// Whether this is an `#include` of a framework, without its `#`.
pub(crate) fn reaches_framework(order: &str) -> bool {
    included(order).and_then(framework_of).is_some()
}

/// The header of an `#include`.
fn included(order: &str) -> Option<&str> {
    let rest = order.trim().strip_prefix("include")?.trim();
    let rest = rest.strip_prefix(['<', '"'])?;
    rest.split(['>', '"']).next()
}

fn read_code(code: &str) -> Read {
    let words = read(code);
    let mut found = Read::default();
    let mut depth = 0_usize;
    // Where the functions are that Unity runs by their names.
    let mut functions = HashMap::new();
    let mut called = Vec::new();
    // Those of Boost that are open here, from the outermost.
    let mut suites = Vec::new();
    for (at, (word, line)) in words.iter().enumerate() {
        let name = match word {
            Word::Order(order) => {
                if let Some(header) = included(order) {
                    found.framework = found.framework.or(framework_of(header));
                }
                let makes_main = |name: &str| order.contains(name);
                found.has_main |= makes_main("CATCH_CONFIG_MAIN")
                    || makes_main("DOCTEST_CONFIG_IMPLEMENT_WITH_MAIN")
                    || makes_main("BOOST_TEST_MODULE")
                    || makes_main("BOOST_TEST_MAIN");
                continue;
            }
            Word::Sign('{') => {
                depth += 1;
                continue;
            }
            Word::Sign('}') => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Word::Name(name) => name.as_str(),
            _ => continue,
        };
        if words.get(at + 1).map(|(word, _)| word) != Some(&Word::Sign('(')) {
            continue;
        }
        let (values, end) = values_of(&words, at + 1);
        let is_function = words.get(end).map(|(word, _)| word) == Some(&Word::Sign('{'));
        if name == "main" && depth == 0 {
            found.has_main |= is_function;
            continue;
        }
        let before = at.checked_sub(1).map(|at| &words[at].0);
        if is_function && before == Some(&Word::Name("void".into())) {
            functions.insert(name.to_owned(), *line);
        }
        if name == "RUN_TEST" {
            if let Some([Word::Name(test)]) = values.first().map(Vec::as_slice) {
                called.push((test.clone(), *line));
            }
            continue;
        }
        if let Some(name) = name.strip_prefix("BOOST_") {
            match (name, name_in(&values, 0)) {
                ("AUTO_TEST_SUITE" | "FIXTURE_TEST_SUITE", Some(suite)) => suites.push(suite),
                ("AUTO_TEST_SUITE_END", _) => {
                    suites.pop();
                }
                _ => {
                    let Some((name, kind)) = boost_test_of(name, &values) else {
                        continue;
                    };
                    found.framework.get_or_insert(Framework::Boost);
                    let path = suites.iter().chain([&name]);
                    found.tests.push(Test {
                        suite: None,
                        name: path.cloned().collect::<Vec<_>>().join("/"),
                        kind,
                        line: *line,
                    });
                }
            }
            continue;
        }
        if let Some((suite, name, kind)) = test_of(name, &values, found.framework) {
            // Only GoogleTest has names of this form, and it can be in a header.
            if suite.is_some() {
                found.framework.get_or_insert(Framework::GoogleTest);
            }
            found.tests.push(Test {
                suite,
                name,
                kind,
                line: *line,
            });
        }
    }
    if found.framework == Some(Framework::Unity) {
        if called.is_empty() {
            // Another file, often a generated one, runs them.
            let tests = functions
                .iter()
                .filter(|(name, _)| name.starts_with("test"));
            called = tests.map(|(name, line)| (name.clone(), *line)).collect();
            called.sort_by_key(|(_, line)| *line);
        }
        let tests = called.into_iter().map(|(name, line)| Test {
            line: functions.get(&name).copied().unwrap_or(line),
            suite: None,
            name,
            kind: Kind::Single,
        });
        found.tests = tests.collect();
    }
    found
}

/// What is between brackets, divided at the commas, and the place after them.
fn values_of(words: &[(Word, u32)], open: usize) -> (Vec<Vec<&Word>>, usize) {
    let mut values = vec![Vec::new()];
    let mut depth = 0_usize;
    for (at, (word, _)) in words.iter().enumerate().skip(open) {
        match word {
            Word::Sign('(' | '[' | '{') => depth += 1,
            Word::Sign(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return (values, at + 1);
                }
            }
            Word::Sign(',') if depth == 1 => {
                values.push(Vec::new());
                continue;
            }
            _ => {}
        }
        if at > open
            && let Some(value) = values.last_mut()
        {
            value.push(word);
        }
    }
    (values, words.len())
}

fn name_in(values: &[Vec<&Word>], at: usize) -> Option<String> {
    match values.get(at)?.as_slice() {
        [Word::Name(name)] => Some(name.clone()),
        _ => None,
    }
}

/// The name and kind of a test of Boost, without the start that all of its macros have.
fn boost_test_of(macro_name: &str, values: &[Vec<&Word>]) -> Option<(String, Kind)> {
    let (at, kind) = match macro_name {
        "AUTO_TEST_CASE" | "FIXTURE_TEST_CASE" => (0, Kind::Single),
        "AUTO_TEST_CASE_TEMPLATE" | "FIXTURE_TEST_CASE_TEMPLATE" => (0, Kind::Types),
        "DATA_TEST_CASE" => (0, Kind::Values),
        "DATA_TEST_CASE_F" => (1, Kind::Values),
        _ => return None,
    };
    Some((name_in(values, at)?, kind))
}

/// The suite, name and kind of a test that a macro with these values makes.
fn test_of(
    macro_name: &str,
    values: &[Vec<&Word>],
    framework: Option<Framework>,
) -> Option<(Option<String>, String, Kind)> {
    let name = |at: usize| name_in(values, at);
    // What follows it, such as `* doctest::skip()`, isn't a part of its name.
    let text = |at: usize| match values.get(at)?.first()? {
        Word::Text(text) => Some(text.clone()),
        _ => None,
    };
    let kind = match macro_name {
        "TEST" | "TEST_F" | "GTEST_TEST" => Kind::Single,
        "TEST_P" => Kind::Values,
        "TYPED_TEST" | "TYPED_TEST_P" => Kind::Types,
        _ => {
            let (at, kind) = match macro_name {
                "TEST_CASE" | "SCENARIO" => (0, Kind::Single),
                "TEST_CASE_METHOD" | "TEST_CASE_FIXTURE" | "SCENARIO_METHOD" => (1, Kind::Single),
                "TEMPLATE_TEST_CASE" | "TEMPLATE_LIST_TEST_CASE" | "TEST_CASE_TEMPLATE" => {
                    (0, Kind::Types)
                }
                _ => return None,
            };
            if framework == Some(Framework::Unity) {
                return None;
            }
            let name = text(at)?;
            // This is how both report it.
            let start = match macro_name.starts_with("SCENARIO") {
                true => "Scenario: ",
                false => "",
            };
            return Some((None, format!("{start}{name}"), kind));
        }
    };
    if framework.is_some_and(|it| it != Framework::GoogleTest) || values.len() != 2 {
        return None;
    }
    Some((Some(name(0)?), name(1)?, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(code: &str) -> Vec<(String, u32)> {
        let read = read_code(code);
        let tests = read.tests.iter();
        tests.map(|test| (test.full_name(), test.line)).collect()
    }

    fn named(names: &[(&str, u32)]) -> Vec<(String, u32)> {
        let names = names.iter();
        names
            .map(|(name, line)| ((*name).to_owned(), *line))
            .collect()
    }

    #[test]
    fn finds_tests_of_googletest() {
        let code = r#"#include <gtest/gtest.h>
#define TEST_BOTH(a) TEST(a, One)
// TEST(In, Comment)
/* TEST(In,
   Comment) */
const char *text = "TEST(In, Text)";
namespace shop {
TEST(List,
     Grows) { EXPECT_EQ(f(1, 2), 3); }
TEST_F(Basket, IsEmpty) {}
TEST_P(Prices, Fit) {}
TYPED_TEST(Boxes, Open) {}
}
int main(int argc, char **argv) { return RUN_ALL_TESTS(); }
"#;
        let read = read_code(code);
        assert_eq!(
            names(code),
            named(&[
                ("List.Grows", 8),
                ("Basket.IsEmpty", 10),
                ("Prices.Fit", 11),
                ("Boxes.Open", 12)
            ])
        );
        assert_eq!(read.framework, Some(Framework::GoogleTest));
        assert!(read.has_main);
        let of = |at: usize, name: &str| read.tests[at].is_called(name);
        assert!(of(0, "List.Grows") && !of(0, "List.GrowsMore"));
        assert!(of(2, "All/Prices.Fit/0") && of(2, "Prices.Fit/3") && !of(2, "Prices.Fit"));
        assert!(of(3, "Boxes/0.Open") && of(3, "My/Boxes/1.Open") && !of(3, "Boxes/0.Close"));
    }

    #[test]
    fn finds_tests_with_texts_as_names() {
        let code = r#"#include "doctest.h"
TEST_SUITE("numbers") {
TEST_CASE("one, \"two\" "
          "and three" * doctest::skip()) {}
TEST_CASE_FIXTURE(Base, "with a base") {}
TEST_CASE_TEMPLATE("sizes", T, int, char) {}
}
SCENARIO("it rains") {}
TEST_CASE(R"(raw "name")") {}
"#;
        assert_eq!(
            names(code),
            named(&[
                ("one, \"two\" and three", 3),
                ("with a base", 5),
                ("sizes", 6),
                ("Scenario: it rains", 8),
                ("raw \"name\"", 9)
            ])
        );
        let read = read_code(code);
        assert!(read.tests[2].is_called("sizes<int>") && !read.tests[2].is_called("sizes"));
        assert!(read.tests[3].is_called("  Scenario: it rains"));
        let filter = Framework::Doctest.filter(&[&read.tests[0], &read.tests[2]]);
        assert_eq!(filter.unwrap(), r#"-tc=one\, "two" and three,sizes<*"#);
        let filter = Framework::Catch2.filter(&[&read.tests[0]]);
        assert_eq!(filter.unwrap(), r#""one\, \"two\" and three""#);
    }

    #[test]
    fn finds_tests_of_boost() {
        let code = r#"#define BOOST_TEST_MODULE lists
#include <boost/test/included/unit_test.hpp>
BOOST_AUTO_TEST_CASE(grows, *utf::timeout(2)) {}
BOOST_AUTO_TEST_SUITE(list, *utf::label("a"))
BOOST_FIXTURE_TEST_SUITE(deep, Base)
BOOST_FIXTURE_TEST_CASE(fits, Base) {}
BOOST_AUTO_TEST_SUITE_END()
BOOST_AUTO_TEST_CASE_TEMPLATE(holds, T, kinds) {}
BOOST_AUTO_TEST_SUITE_END()
BOOST_DATA_TEST_CASE(values, data::make({1, 2}), x) {}
BOOST_DATA_TEST_CASE_F(Base, more, data::make({1, 2}), x) {}
"#;
        let expected = [
            ("grows", 3),
            ("list/deep/fits", 6),
            ("list/holds", 8),
            ("values", 10),
            ("more", 11),
        ];
        assert_eq!(names(code), named(&expected));
        let read = read_code(code);
        assert_eq!(read.framework, Some(Framework::Boost));
        assert!(read.has_main);
        let of = |at: usize, name: &str| read.tests[at].is_called(name);
        assert!(of(2, "list/holds<int>") && !of(2, "list/holds"));
        assert!(of(3, "values/_12") && !of(3, "values"));
        let all: Vec<_> = read.tests.iter().skip(1).collect();
        assert_eq!(
            Framework::Boost.filter(&all).unwrap(),
            "--run_test=list/deep/fits:list/holds<*:values:more"
        );
    }

    #[test]
    fn finds_tests_of_unity_and_programs() {
        let code = "#include \"unity.h\"\nvoid setUp(void) {}\nstatic void test_one(void) {\n}\nvoid test_two(void) {}\n";
        assert_eq!(names(code), named(&[("test_one", 3), ("test_two", 5)]));
        let code = format!("{code}int main(void) {{ RUN_TEST(test_two); RUN_TEST(other); }}");
        assert_eq!(names(&code), named(&[("test_two", 5), ("other", 6)]));

        let main = "int main(void) { return check(); }";
        let files = [
            ("p/tests/words.c", main),
            ("p/src/main.c", main),
            ("p/src/list_test.c", main),
            ("p/tests/check.c", "int check(void) { return 0; }"),
            ("p/tests/more.cpp", "TEST_CASE(\"x\") {}"),
            (
                "p/tests/start.cpp",
                "#define DOCTEST_CONFIG_IMPLEMENT_WITH_MAIN\n#include <doctest/doctest.h>\nTEST_CASE(\"y\") {}",
            ),
        ];
        let files = files.into_iter();
        let read = files.filter_map(|(path, code)| {
            let path = Path::new(path);
            Some((path, in_file(path, code)?))
        });
        let found = together(read.collect());
        let found: Vec<_> = found
            .iter()
            .map(|(path, found)| (path.to_str().unwrap(), found.framework))
            .collect();
        assert_eq!(
            found,
            [
                ("p/tests/words.c", Framework::Plain),
                ("p/src/list_test.c", Framework::Plain),
                ("p/tests/more.cpp", Framework::Doctest),
                ("p/tests/start.cpp", Framework::Doctest),
            ]
        );
    }

    #[test]
    fn survives_unfinished_code() {
        let code = "#include <gtest/gtest.h>\nTEST(A, B) { \"x\\\n TEST(\n } } ) TEST(C, D\nTEST_CASE(R\"(";
        for end in 0..code.len() {
            read_code(&code[..end]);
        }
        read_code(")]}");
    }
}
