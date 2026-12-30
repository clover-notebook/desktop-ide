//! Names of functions as people write them.

/// `std::vector<int, std::allocator<int> >::push_back(int&&)` is much to read for
/// `std::vector::push_back`.
pub fn short(name: &str) -> String {
    let name = name.split(" [clone").next().unwrap_or(name);
    // Marks for the linker, which nobody writes.
    let name = &name
        .replace("[abi:cxx11]", "")
        .replace("std::__cxx11::", "std::");
    let mut kept = String::new();
    let mut depth = 0_usize;
    let mut rest = name.as_str();
    while let Some(char) = rest.chars().next() {
        if depth == 0
            && let Some(sign) = operator(rest, &kept)
        {
            kept.push_str(sign);
            rest = &rest[sign.len()..];
            continue;
        }
        match char {
            '(' | '<' => depth += 1,
            ')' | '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => kept.push(char),
            _ => {}
        }
        rest = &rest[char.len_utf8()..];
    }
    let kept = kept.trim().trim_end_matches(" const").trim();
    // A copy of a template has its result before its name.
    let start = match kept.find("operator") {
        Some(at) => kept[..at].rfind(' '),
        None => kept.rfind(' '),
    };
    let kept = &kept[start.map_or(0, |at| at + 1)..];
    let kept = kept.replace("{lambda#", "{lambda ").replace("::::", "::");
    let kept = kept.trim_start_matches("::");
    match kept.is_empty() {
        true => name.clone(),
        false => kept.to_owned(),
    }
}

/// Longer ones first.
const SIGNS: &[&str] = &[
    "<=>", "<<=", ">>=", "->*", "()", "[]", "->", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||",
    "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<", ">", "=", "+", "-", "*", "/",
    "%", "&", "|", "^", "~", "!", ",", "\"\"",
];

/// From the form that compilers use for names in C++.
pub fn readable(name: &str) -> String {
    if name.starts_with('?') {
        return of_visual_studio(name).unwrap_or_else(|| name.to_owned());
    }
    let demangled = |name: &str| addr2line::demangle_auto(name.into(), None).into_owned();
    let whole = demangled(name);
    if !whole.starts_with("_Z") {
        return whole;
    }
    // A condition for a template comes last, and isn't known there yet.
    let ends = name
        .rmatch_indices('Q')
        .map(|(at, _)| demangled(&name[..at]));
    let mut ends = ends.filter(|name| !name.starts_with("_Z"));
    ends.next().unwrap_or(whole)
}

/// The compilers for Visual Studio have another form. What it says gets the look of the usual
/// one: `twice(shop::Till const&)`.
fn of_visual_studio(name: &str) -> Option<String> {
    use msvc_demangler::DemangleFlags as Flags;
    let flags = Flags::NO_FUNCTION_RETURNS
        | Flags::NO_ACCESS_SPECIFIERS
        | Flags::NO_MEMBER_TYPE
        | Flags::NO_MS_KEYWORDS
        | Flags::NO_CLASS_TYPE
        | Flags::SPACE_AFTER_COMMA
        | Flags::HUG_TYPE;
    let name = msvc_demangler::demangle(name, flags).ok()?;
    Some(name.trim().replace("(void)", "()"))
}

/// The name of an operator, whose signs aren't those of a list.
fn operator<'a>(rest: &'a str, before: &str) -> Option<&'a str> {
    let after = rest.strip_prefix("operator")?;
    let is_word = |char: char| char.is_alphanumeric() || char == '_';
    if before.ends_with(is_word) || after.starts_with(is_word) {
        return None;
    }
    let length = if after.starts_with(' ') {
        // `operator new[]` or `operator bool`.
        after.find(['(', '<']).unwrap_or(after.len())
    } else {
        SIGNS.iter().find(|sign| after.starts_with(**sign))?.len()
    };
    Some(&rest[.."operator".len() + length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_only_the_compiler_needs() {
        for (long, expected) in [
            ("main", "main"),
            (
                "std::vector<int, std::allocator<int> >::push_back(int&&)",
                "std::vector::push_back",
            ),
            (
                "std::map<int, int>::operator[](int const&)",
                "std::map::operator[]",
            ),
            (
                "std::basic_ostream<char>& std::operator<< <char>(std::basic_ostream<char>&, char)",
                "std::operator<<",
            ),
            ("std::operator+<char>(char const*)", "std::operator+"),
            ("bool operator< <int>(A const&, A const&)", "operator<"),
            ("Less::operator()(int, int) const", "Less::operator()"),
            ("operator new(unsigned long)", "operator new"),
            ("int larger<int>(int, int)", "larger"),
            ("(anonymous namespace)::count(int)", "count"),
            ("game::(anonymous namespace)::count(int)", "game::count"),
            (
                "main::{lambda(int, int)#2}::operator()(int, int) const",
                "main::{lambda 2}::operator()",
            ),
            ("sum(int) [clone .isra.0]", "sum"),
            ("Circle::area() const", "Circle::area"),
        ] {
            assert_eq!(short(long), expected);
        }
    }

    #[test]
    fn reads_names_with_a_condition() {
        let name = "_ZN9__gnu_cxxeqIPKdSt6vectorIdSaIdEEEEbRKNS_17__normal_iteratorIT_T0_EESB_QrqXeqcldtfp_4baseEcldtfp0_4baseERSt14convertible_toIbEE";
        assert_eq!(short(&readable(name)), "__gnu_cxx::operator==");
        assert_eq!(readable("main"), "main");
        assert_eq!(readable("_Z3sumi"), "sum(int)");
    }

    #[test]
    fn reads_names_of_visual_studio() {
        for (name, whole, shorter) in [
            (
                "?worth@Till@shop@@QEBAJXZ",
                "shop::Till::worth() const",
                "shop::Till::worth",
            ),
            (
                "?twice@@YAJAEBUTill@shop@@@Z",
                "twice(shop::Till const&)",
                "twice",
            ),
            (
                "??$total@N@@YANAEBV?$vector@NV?$allocator@N@std@@@std@@@Z",
                "total<double>(std::vector<double, std::allocator<double> > const&)",
                "total",
            ),
            ("??RWork@@QEAAXXZ", "Work::operator()()", "Work::operator()"),
            ("?nothing", "?nothing", "?nothing"),
        ] {
            assert_eq!(readable(name), whole);
            assert_eq!(short(&readable(name)), shorter);
        }
    }
}
