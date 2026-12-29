//! What helps someone to choose a standard and how strict the compiler is, with
//! the same words and examples as the web IDE.

use crate::language::Language;
use crate::options::{CStandard, CppStandard, Options, Strictness};
use clover_words::{msg, t};

pub struct Choice {
    /// The standard without the extensions of GCC, such as `c17`.
    pub id: &'static str,
    pub label: &'static str,
    /// The year it was published.
    pub year: Option<u16>,
    pub detail: &'static str,
    /// Whether it is the one that new people start with.
    pub is_recommended: bool,
}

const C: [(CStandard, u16, &str); 5] = [
    (
        CStandard::C90,
        1990,
        msg("The classic, for very old compilers."),
    ),
    (
        CStandard::C99,
        1999,
        msg("Declare variables where you need them."),
    ),
    (
        CStandard::C11,
        2011,
        msg("Adds static assertions and generic macros."),
    ),
    (
        CStandard::C17,
        2018,
        msg("C11 with corrections. Works almost everywhere."),
    ),
    (
        CStandard::C23,
        2024,
        msg("The latest, with nullptr, constexpr and binary numbers."),
    ),
];
const CPP: [(CppStandard, u16, &str); 4] = [
    (
        CppStandard::Cpp11,
        2011,
        msg("Where the modern language starts, with auto and lambdas."),
    ),
    (
        CppStandard::Cpp17,
        2017,
        msg("Adds optional values and structured bindings."),
    ),
    (
        CppStandard::Cpp20,
        2020,
        msg("Adds concepts, ranges and coroutines."),
    ),
    (
        CppStandard::Cpp23,
        2024,
        msg("The latest, with std::print."),
    ),
];

pub fn is_gnu(id: &str) -> bool {
    id.starts_with("gnu")
}

/// The same standard with or without the extensions of GCC.
pub fn with_gnu(id: &str, on: bool) -> String {
    let rest = id.strip_prefix("gnu").or(id.strip_prefix('c'));
    format!("{}{}", if on { "gnu" } else { "c" }, rest.unwrap_or(id))
}

/// The standards that most people choose between, and the current one even if
/// few people use it. The settings have them all.
pub fn choices(language: Language, current: &str) -> Vec<Choice> {
    // The defaults decide, so that both always give the same advice.
    let recommended = Options::default().standard(language);
    let choice = |id, label, year, detail| Choice {
        id,
        label,
        year: Some(year),
        detail: t(detail),
        is_recommended: id == recommended,
    };
    let mut choices: Vec<Choice> = match language {
        Language::C => C
            .iter()
            .map(|&(standard, year, detail)| choice(standard.id(), standard.label(), year, detail))
            .collect(),
        Language::Cpp => CPP
            .iter()
            .map(|&(standard, year, detail)| choice(standard.id(), standard.label(), year, detail))
            .collect(),
    };
    let current = with_gnu(current, false);
    if !choices.iter().any(|choice| choice.id == current) {
        let all_c = CStandard::ALL.iter().map(|one| (one.id(), one.label()));
        let all_cpp = CppStandard::ALL.iter().map(|one| (one.id(), one.label()));
        let found = all_c.chain(all_cpp).find(|(id, _)| *id == current);
        choices.extend(found.map(|(id, label)| Choice {
            id,
            label,
            year: None,
            detail: t("The one you use now."),
            is_recommended: false,
        }));
    }
    choices
}

impl Options {
    pub fn standard(&self, language: Language) -> &'static str {
        match language {
            Language::C => self.c_standard.id(),
            Language::Cpp => self.cpp_standard.id(),
        }
    }

    /// Changes nothing if there is no such standard.
    pub fn set_standard(&mut self, language: Language, id: &str) {
        match language {
            Language::C => {
                let found = CStandard::ALL.iter().find(|one| one.id() == id);
                self.c_standard = found.copied().unwrap_or(self.c_standard);
            }
            Language::Cpp => {
                let found = CppStandard::ALL.iter().find(|one| one.id() == id);
                self.cpp_standard = found.copied().unwrap_or(self.cpp_standard);
            }
        }
    }
}

/// What Clang says about a line, and the first level at which it does.
pub struct Finding {
    pub line: usize,
    pub from: Strictness,
    pub message: &'static str,
}

/// A small program with one mistake for each level.
pub struct Sample {
    pub code: &'static str,
    findings: [Finding; 4],
}

impl Sample {
    pub fn of(language: Language) -> &'static Self {
        match language {
            Language::C => &C_SAMPLE,
            Language::Cpp => &CPP_SAMPLE,
        }
    }

    /// What the compiler reports at this level, which includes the ones below.
    pub fn findings(&self, strictness: Strictness) -> impl Iterator<Item = &Finding> {
        let found = self.findings.iter();
        found.filter(move |finding| finding.from as u8 <= strictness as u8)
    }
}

const fn finding(line: usize, from: Strictness, message: &'static str) -> Finding {
    Finding {
        line,
        from,
        message,
    }
}

const UNUSED: Finding = finding(4, Strictness::Balanced, "unused variable 'bonus'");
const SIGNS: Finding = finding(
    9,
    Strictness::Strict,
    "comparison of integers of different signs: 'unsigned int' and 'int'",
);
const LOSES_A_VALUE: Finding = finding(
    7,
    Strictness::Expert,
    "implicit conversion turns floating-point number into integer: 'double' to 'int'",
);

static C_SAMPLE: Sample = Sample {
    code: r#"#include <stdio.h>

int main(void) {
    int lives = 3, bonus;
    unsigned level = 5;
    double score = 99.5;
    int points = score;

    if (level > lives) printf("Too hard?\n");
    printf("%s points\n", points);
    return 0;
}"#,
    findings: [
        finding(
            10,
            Strictness::Relaxed,
            "format specifies type 'char *' but the argument has type 'int'",
        ),
        UNUSED,
        SIGNS,
        LOSES_A_VALUE,
    ],
};

static CPP_SAMPLE: Sample = Sample {
    code: r#"#include <iostream>

int main() {
    int lives = 3, bonus;
    unsigned level = 5;
    double score = 99.5;
    int points = score;

    if (level > lives) std::cout << "Too hard?\n";
    std::cout << "Points: " + points;
}"#,
    findings: [
        finding(
            10,
            Strictness::Relaxed,
            "adding 'int' to a string does not append to the string",
        ),
        UNUSED,
        SIGNS,
        LOSES_A_VALUE,
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_can_be_added_and_taken_away() {
        assert_eq!(with_gnu("c17", true), "gnu17");
        assert_eq!(with_gnu("gnu++23", false), "c++23");
        assert_eq!(with_gnu("gnu90", true), "gnu90");
        let mut options = Options::default();
        for language in [Language::C, Language::Cpp] {
            for choice in choices(language, options.standard(language)) {
                for id in [choice.id.to_owned(), with_gnu(choice.id, true)] {
                    options.set_standard(language, &id);
                    assert_eq!(options.standard(language), id);
                    assert_eq!(is_gnu(&id), id != choice.id);
                }
            }
        }
    }

    #[test]
    fn one_standard_is_recommended_whichever_is_chosen() {
        let recommended = |language, current| {
            let choices = choices(language, current).into_iter();
            let ids = choices.filter(|choice| choice.is_recommended);
            ids.map(|choice| choice.id).collect::<Vec<_>>()
        };
        assert_eq!(recommended(Language::C, "gnu23"), ["c17"]);
        assert_eq!(recommended(Language::C, "c17"), ["c17"]);
        assert_eq!(recommended(Language::Cpp, "gnu++14"), ["c++23"]);
    }

    #[test]
    fn a_rare_standard_is_offered_to_those_who_have_it() {
        let has = |language, current, id| {
            let choices = choices(language, current);
            choices.iter().filter(|choice| choice.id == id).count()
        };
        assert_eq!(has(Language::Cpp, "c++23", "c++14"), 0);
        assert_eq!(has(Language::Cpp, "gnu++14", "c++14"), 1);
        assert_eq!(has(Language::C, "gnu17", "c17"), 1);
    }
}
