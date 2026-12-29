//! Builds tests with the real frameworks, finds them in the code and runs them. It needs
//! the network:
//!
//!     cargo test -p clover-tests --test real -- --ignored --nocapture
//!
//! `CLOVER_SHELF` keeps what was downloaded.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use clover_libraries::{Problem, Shelf, Watch};
use clover_run::ending::Ending;
use clover_tests::find::{Found, in_file, together};
use clover_tests::read::Event;
use clover_tests::run::{Launch, Running, Told};
use clover_tests::write::{self, Fresh, Wish};
use clover_tests::{Framework, Report, State, Test};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;

const GOOGLETEST: &str = r#"#include <gtest/gtest.h>
#include <stdexcept>
TEST(List, Grows) { EXPECT_EQ(1 + 1, 2); printf("no end"); }
TEST(List, Ends) {
    EXPECT_EQ(1 + 1, 3) << "a note";
    throw std::runtime_error("broken");
}
TEST(List, Waits) { GTEST_SKIP() << "not today"; }
class Sizes : public testing::TestWithParam<int> {};
TEST_P(Sizes, Fit) { EXPECT_LT(GetParam(), 2); }
INSTANTIATE_TEST_SUITE_P(Some, Sizes, testing::Values(1, 2));
template <class T> class Kinds : public testing::Test {};
using Both = testing::Types<int, char>;
TYPED_TEST_SUITE(Kinds, Both);
TYPED_TEST(Kinds, Hold) { EXPECT_EQ(TypeParam(1), 1); }
TEST(Last, Breaks) { abort(); }
"#;

const CATCH2: &str = r#"#include <catch2/catch_test_macros.hpp>
#include <stdexcept>
TEST_CASE("lists, \"grow\" [really]", "[list]") { CHECK(1 + 1 == 2); printf("a < b & c\n"); }
TEST_CASE("lists end") {
    int size = 2;
    INFO("a note");
    CHECK(size == 3);
    SECTION("inside") { throw std::runtime_error("broken <b>"); }
}
TEST_CASE("lists wait") { SKIP("not today"); }
TEMPLATE_TEST_CASE("kinds", "", int, char) { CHECK(TestType(1) == 1); }
SCENARIO("someone adds") { GIVEN("a list") { REQUIRE(true); } }
TEST_CASE("last") { abort(); }
"#;

const DOCTEST: &str = r#"#define DOCTEST_CONFIG_IMPLEMENT_WITH_MAIN
#include <doctest/doctest.h>
#include <stdexcept>
#include <cstdio>
#include <cstdlib>
TEST_CASE("lists, grow") { CHECK(1 + 1 == 2); printf("a < b & c\n"); }
TEST_CASE("lists end") {
    int size = 2;
    INFO("a note");
    CHECK(size == 3);
    SUBCASE("inside") { throw std::runtime_error("broken <b>"); }
}
TEST_CASE("lists wait" * doctest::skip()) {}
TEST_CASE_TEMPLATE("kinds", T, int, char) { CHECK(T(1) == 1); }
SCENARIO("someone adds") { GIVEN("a list") { REQUIRE(true); } }
TEST_CASE("last") { abort(); }
"#;

const UNITY: &str = r#"#include <unity.h>
void setUp(void) {}
void tearDown(void) {}
static void list_grows(void) { TEST_ASSERT_EQUAL_INT(2, 1 + 1); }
static void list_ends(void) {
    TEST_ASSERT_EQUAL_INT_MESSAGE(3, 1 + 1, "a note");
}
static void list_waits(void) { TEST_IGNORE_MESSAGE("not today"); }
int main(void) {
    UNITY_BEGIN();
    RUN_TEST(list_grows);
    RUN_TEST(list_ends);
    RUN_TEST(list_waits);
    return UNITY_END();
}
"#;

/// Boost is too large to download for this. On Linux it comes from `libboost-test-dev`.
#[cfg(target_os = "linux")]
const BOOST: &str = r#"#define BOOST_TEST_MODULE all of them
#include <boost/test/included/unit_test.hpp>
#include <boost/test/data/test_case.hpp>
#include <boost/mpl/list.hpp>
#include <iostream>
#include <stdexcept>
BOOST_AUTO_TEST_SUITE(list)
BOOST_AUTO_TEST_CASE(grows) { BOOST_TEST(1 + 1 == 2); std::cout << "no end"; }
BOOST_AUTO_TEST_CASE(ends) {
    int size = 2;
    BOOST_TEST_INFO("a note");
    BOOST_TEST(size == 3);
    throw std::runtime_error("broken");
}
BOOST_AUTO_TEST_SUITE_END()
typedef boost::mpl::list<int, char> kinds;
BOOST_AUTO_TEST_CASE_TEMPLATE(hold, T, kinds) { BOOST_TEST(T(1) == 1); }
BOOST_DATA_TEST_CASE(fit, boost::unit_test::data::make({1, 2}), x) { BOOST_TEST(x < 3); }
BOOST_AUTO_TEST_CASE(last) { abort(); }
"#;

struct Made {
    _folder: tempfile::TempDir,
    main: PathBuf,
    program: PathBuf,
    found: Found,
}

/// Nothing where the framework can't work, such as in the safe box.
fn make(name: &str, library: &str, code: &str, compiler: &Compiler, shelf: &Shelf) -> Option<Made> {
    let wanted = if library.is_empty() {
        vec![]
    } else {
        vec![library]
    };
    let ready = match shelf.prepare(&wanted, compiler, &Watch::default()) {
        Err(Problem::Boxed) => return None,
        ready => ready.unwrap(),
    };
    let folder = tempfile::Builder::new()
        .prefix("été (1) ")
        .tempdir()
        .unwrap();
    let main = folder.path().join(name);
    std::fs::write(&main, code).unwrap();
    let outcome = build(&Request {
        compiler,
        options: &Options {
            ready,
            ..Options::default()
        },
        main: &main,
        files: std::slice::from_ref(&main),
        folder: folder.path(),
        output: &folder.path().join("built"),
        stop: &AtomicBool::new(false),
    });
    let Ok(Outcome::Built { program, .. }) = outcome else {
        panic!("{outcome:#?}");
    };
    let read = in_file(&main, code).unwrap();
    let (_, found) = together(vec![(&main, read)]).pop().unwrap();
    Some(Made {
        _folder: folder,
        main,
        program,
        found,
    })
}

fn run(made: &Made, compiler: &Compiler, chosen: Option<&[&Test]>) -> (Vec<Report>, Ending) {
    let framework = made.found.framework;
    let (program, mut arguments) = compiler.launch(&made.program, &BTreeMap::new());
    arguments.extend(framework.arguments(chosen).into_iter().map(Into::into));
    let launch = Launch {
        program,
        arguments,
        folder: made.main.parent().unwrap().to_owned(),
        environment: Vec::new(),
        search: compiler.library_folders(),
    };
    let (sender, told) = mpsc::channel();
    let _running = Running::start(framework, launch, move |it| {
        let _ = sender.send(it);
    })
    .unwrap();
    let mut reports = Vec::new();
    loop {
        match told.recv_timeout(Duration::from_secs(60)).unwrap() {
            Told::Test(Event::Ended(report)) => reports.push(report),
            Told::Test(Event::Started(_)) => {}
            Told::Ended(ending, _) => return (reports, ending),
        }
    }
}

fn check(made: &Made, compiler: &Compiler, passes: &[&str], fails: &str, waits: &str) {
    let test = |name: &str| {
        let mut tests = made.found.tests.iter();
        let found = tests.find(|test| test.full_name() == name);
        found.unwrap_or_else(|| panic!("{name}: {:#?}", made.found))
    };
    let (reports, ending) = run(made, compiler, None);
    println!("{reports:#?}");
    let of = |test: &Test| -> Vec<&Report> {
        let reports = reports.iter();
        reports
            .filter(|report| test.is_called(&report.name))
            .collect()
    };
    for name in passes {
        let reports = of(test(name));
        assert!(!reports.is_empty(), "{name}");
        assert!(reports.iter().all(|it| it.state == State::Passed), "{name}");
    }
    let [failed] = of(test(fails))[..] else {
        panic!("{fails}")
    };
    assert_eq!(failed.state, State::Failed);
    let first = &failed.failures[0];
    let written = std::fs::read_to_string(&made.main).unwrap();
    let line = written.lines().nth(first.line as usize - 1).unwrap();
    assert!(line.contains("3"), "{line}");
    assert!(
        first
            .file
            .ends_with(made.main.file_name().unwrap().to_str().unwrap())
    );
    assert!(first.message.contains("a note"), "{}", first.message);
    assert!(first.message.contains('2'), "{}", first.message);
    let framework = made.found.framework;
    if framework != Framework::Unity {
        assert_eq!(failed.failures.len(), 2);
        assert!(failed.failures[1].message.contains("broken"));
        assert!(!ending.is_success());
        let last = reports.last().unwrap();
        assert_eq!(last.state, State::Failed, "{last:?}");
        assert!(!last.failures.is_empty());
    }
    if !waits.is_empty() {
        let [skipped] = of(test(waits))[..] else {
            panic!("{waits}")
        };
        assert_eq!(skipped.state, State::Skipped);
        assert!(skipped.failures[0].message.contains("not today"));
    }
    if framework.can_choose() {
        // Each alone, by the name in the code.
        for name in passes {
            let test = test(name);
            let (reports, ending) = run(made, compiler, Some(&[test]));
            assert!(ending.is_success(), "{name}: {reports:?}");
            assert!(!reports.is_empty(), "{name}");
            assert!(
                reports.iter().all(|it| test.is_called(&it.name)),
                "{reports:?}"
            );
        }
        let all: Vec<_> = passes.iter().map(|name| test(name)).collect();
        let (reports, _) = run(made, compiler, Some(&all));
        assert!(reports.len() >= passes.len(), "{reports:?}");
    }
}

#[test]
#[ignore = "needs the network"]
fn understands_the_real_frameworks() {
    let temporary = tempfile::tempdir().unwrap();
    let kept = std::env::var_os("CLOVER_SHELF").map(PathBuf::from);
    let shelf = Shelf::new(kept.unwrap_or(temporary.path().to_owned()));
    let toolchain = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = find_all(Path::new(&toolchain), Path::new(""));
    assert!(!compilers.is_empty(), "this computer has no compiler");
    for compiler in &compilers {
        println!("== {}", compiler.name());
        let made = make("list_test.cpp", "googletest", GOOGLETEST, compiler, &shelf).unwrap();
        let passes = ["List.Grows", "Kinds.Hold"];
        check(&made, compiler, &passes, "List.Ends", "List.Waits");
        let made = make("list_test.cpp", "catch2", CATCH2, compiler, &shelf).unwrap();
        let passes = [
            "lists, \"grow\" [really]",
            "kinds",
            "Scenario: someone adds",
        ];
        check(&made, compiler, &passes, "lists end", "lists wait");
        let made = make("list_test.cpp", "doctest", DOCTEST, compiler, &shelf).unwrap();
        let passes = ["lists, grow", "kinds", "Scenario: someone adds"];
        check(&made, compiler, &passes, "lists end", "");
        let made = make("list_test.c", "unity", UNITY, compiler, &shelf).unwrap();
        check(&made, compiler, &["list_grows"], "list_ends", "list_waits");
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs libboost-test-dev"]
fn understands_the_real_boost() {
    let temporary = tempfile::tempdir().unwrap();
    let shelf = Shelf::new(temporary.path().to_owned());
    for compiler in &find_all(Path::new(""), Path::new("")) {
        println!("== {}", compiler.name());
        let made = make("list_test.cpp", "", BOOST, compiler, &shelf).unwrap();
        check(
            &made,
            compiler,
            &["list/grows", "hold", "fit"],
            "list/ends",
            "",
        );
    }
}

/// A new file with a test, and then one more in it.
#[test]
#[ignore = "needs the network"]
fn writes_tests_that_run() {
    let temporary = tempfile::tempdir().unwrap();
    let kept = std::env::var_os("CLOVER_SHELF").map(PathBuf::from);
    let shelf = Shelf::new(kept.unwrap_or(temporary.path().to_owned()));
    let toolchain = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let compilers = find_all(Path::new(&toolchain), Path::new(""));
    assert!(!compilers.is_empty(), "this computer has no compiler");
    let frameworks = [
        (Framework::GoogleTest, "googletest", "a_test.cpp"),
        (Framework::Catch2, "catch2", "a_test.cpp"),
        (Framework::Doctest, "doctest", "a_test.cpp"),
        (Framework::Unity, "unity", "a_test.c"),
        (Framework::Unity, "unity", "a_test.cpp"),
        #[cfg(target_os = "linux")]
        (Framework::Boost, "", "a_test.cpp"),
    ];
    for compiler in &compilers {
        println!("== {}", compiler.name());
        for (framework, library, name) in frameworks {
            let wish = |name| Wish {
                framework,
                name,
                suite: "List",
                indent: "    ",
            };
            let fresh = Fresh {
                is_cpp: name.ends_with("cpp"),
                start: None,
                tested: None,
                has_main: false,
            };
            let mut code = write::file(&wish("grows, \"a\\b\""), &fresh).text;
            for count in 1..=2 {
                if count == 2 {
                    let more = write::add(Path::new(name), &code, &wish("ends"));
                    code = more.expect("a clear place").text;
                }
                let Some(made) = make(name, library, &code, compiler, &shelf) else {
                    continue;
                };
                let (reports, ending) = run(&made, compiler, None);
                assert!(ending.is_success(), "{code}\n{reports:?}");
                assert_eq!(reports.len(), count, "{code}\n{reports:?}");
                let tests = made.found.tests.iter();
                for (test, report) in tests.zip(&reports) {
                    assert!(test.is_called(&report.name), "{test:?} {report:?}");
                }
            }
        }
    }
}
