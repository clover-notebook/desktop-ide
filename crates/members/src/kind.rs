//! What can be done with a value of a type, as far as the text tells.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Char,
    /// `signed char` and `uint8_t`, which streams show as letters.
    Byte {
        is_signed: bool,
    },
    /// What `printf` needs for it, and another type for that if its size differs.
    Integer {
        sign: &'static str,
        cast: Option<&'static str>,
    },
    Decimal {
        sign: &'static str,
    },
    Enum {
        /// Which doesn't become a number by itself.
        is_class: bool,
    },
    /// `char *` in C, and the types for text in C++.
    Text {
        is_pointer: bool,
    },
    Pointer,
    /// A structure of this text, by its name in C.
    Known(String),
    Unknown,
}

impl Kind {
    /// Whether copying it costs nothing.
    pub fn is_small(&self) -> bool {
        !matches!(
            self,
            Self::Text { is_pointer: false } | Self::Known(_) | Self::Unknown
        )
    }
}

/// What a text says about the names of its types.
#[derive(Debug, Default)]
pub struct Names {
    /// What `typedef` and `using` stand for.
    pub others: HashMap<String, String>,
    pub enums: HashMap<String, bool>,
    pub structures: HashMap<String, String>,
}

/// More steps than this are a circle.
const MOST: usize = 16;

pub fn of(type_name: &str, names: &Names, is_cpp: bool) -> Kind {
    let mut current = type_name.to_owned();
    for _ in 0..MOST {
        if current.trim_end().ends_with('*') {
            let inner = plain(current.trim_end().trim_end_matches('*'));
            let is_text = inner == "char" && current.matches('*').count() == 1;
            return match is_text {
                true => Kind::Text { is_pointer: true },
                false => Kind::Pointer,
            };
        }
        let name = plain(current.trim_end_matches(['&', ' ']));
        if let Some(kind) = built_in(&name, is_cpp) {
            return kind;
        }
        let short = name
            .strip_prefix("struct ")
            .or_else(|| name.strip_prefix("enum "))
            .unwrap_or(&name);
        if let Some(is_class) = names.enums.get(short) {
            return Kind::Enum {
                is_class: *is_class,
            };
        }
        if let Some(structure) = names.structures.get(short) {
            return Kind::Known(structure.clone());
        }
        match names.others.get(short) {
            Some(other) => current.clone_from(other),
            None => return Kind::Unknown,
        }
    }
    Kind::Unknown
}

/// Without `const` and the like, and with one space between its words.
fn plain(name: &str) -> String {
    let words = name.split_whitespace();
    let words = words.filter(|word| {
        !matches!(
            *word,
            "const" | "volatile" | "register" | "mutable" | "constexpr" | "_Atomic"
        )
    });
    words.collect::<Vec<_>>().join(" ")
}

fn built_in(name: &str, is_cpp: bool) -> Option<Kind> {
    let integer = |sign| Kind::Integer { sign, cast: None };
    let wide = |sign, cast| Kind::Integer {
        sign,
        cast: Some(cast),
    };
    let name = name.strip_prefix("std::").unwrap_or(name);
    if is_cpp && matches!(name, "string" | "string_view") {
        return Some(Kind::Text { is_pointer: false });
    }
    let kind = match name {
        "bool" | "_Bool" => Kind::Bool,
        "char" => Kind::Char,
        "signed char" | "int8_t" => Kind::Byte { is_signed: true },
        "unsigned char" | "uint8_t" => Kind::Byte { is_signed: false },
        "size_t" => integer("zu"),
        "ptrdiff_t" => integer("td"),
        "intptr_t" | "int64_t" | "intmax_t" | "int_least64_t" | "int_fast64_t" | "time_t" => {
            wide("lld", "long long")
        }
        "uintptr_t" | "uint64_t" | "uintmax_t" | "uint_least64_t" | "uint_fast64_t" => {
            wide("llu", "unsigned long long")
        }
        "int16_t" => integer("d"),
        "uint16_t" => integer("u"),
        "int32_t" | "int_fast16_t" | "int_fast32_t" | "int_least32_t" => wide("ld", "long"),
        "uint32_t" | "uint_fast16_t" | "uint_fast32_t" | "uint_least32_t" => {
            wide("lu", "unsigned long")
        }
        "float" | "double" => Kind::Decimal { sign: "g" },
        "long double" | "double long" => Kind::Decimal { sign: "Lg" },
        _ => return whole(name),
    };
    Some(kind)
}

/// `unsigned long int` and all other ways to write one.
fn whole(name: &str) -> Option<Kind> {
    let (mut longs, mut is_unsigned) = (0, false);
    if name.is_empty() {
        return None;
    }
    for word in name.split(' ') {
        match word {
            "long" => longs += 1,
            "unsigned" => is_unsigned = true,
            "int" | "signed" | "short" => {}
            _ => return None,
        }
    }
    let sign = match (longs, is_unsigned) {
        (0, false) => "d",
        (0, true) => "u",
        (1, false) => "ld",
        (1, true) => "lu",
        (_, false) => "lld",
        (_, true) => "llu",
    };
    Some(Kind::Integer { sign, cast: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_types_of_the_language() {
        let names = Names::default();
        let sign = |name: &str| match of(name, &names, false) {
            Kind::Integer { sign, .. } => sign,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(sign("unsigned long int"), "lu");
        assert_eq!(sign("const  short"), "d");
        assert_eq!(sign("long unsigned long"), "llu");
        assert_eq!(sign("size_t"), "zu");
        assert_eq!(
            of("const char *", &names, false),
            Kind::Text { is_pointer: true }
        );
        assert_eq!(of("char **", &names, false), Kind::Pointer);
        assert_eq!(
            of("std::string", &names, true),
            Kind::Text { is_pointer: false }
        );
        assert_eq!(of("string", &names, false), Kind::Unknown);
        assert_eq!(of("FILE", &names, false), Kind::Unknown);
    }

    #[test]
    fn follows_the_names_of_the_text() {
        let mut names = Names::default();
        let pairs = [("id", "int"), ("key", "id"), ("a", "b"), ("b", "a")];
        for (name, other) in pairs {
            names.others.insert(name.into(), other.into());
        }
        names.enums.insert("color".into(), false);
        assert!(matches!(of("key", &names, false), Kind::Integer { .. }));
        assert_eq!(of("a", &names, false), Kind::Unknown);
        assert_eq!(
            of("enum color", &names, false),
            Kind::Enum { is_class: false }
        );
    }
}
