//! Types as Clang writes them, and how to declare something with them.

/// The type in a line of Clang: `'size_t':'unsigned long'` has the name first and
/// what it stands for behind it.
pub fn first(line: &str) -> Option<&str> {
    let start = line.find('\'')? + 1;
    let end = line[start..].find('\'')?;
    let name = &line[start..start + end];
    // With `auto`, Clang leaves out the namespace, which people have to write.
    let head = |name: &'_ str| name.find('<').unwrap_or(name.len());
    let whole = full(line).filter(|whole| {
        let outer = &whole[..head(whole)];
        outer
            .rsplit_once("::")
            .is_some_and(|(_, last)| last == &name[..head(name)])
    });
    Some(known(whole.unwrap_or(name)))
}

/// What the name of a type stands for.
pub fn full(line: &str) -> Option<&str> {
    let start = line.find('\'')? + 1;
    let mut parts = line[start..].split('\'');
    let first = parts.next()?;
    match parts.next() {
        Some(":") => parts.next(),
        _ => Some(first),
    }
}

/// Newer versions have names of their own for the types of `sizeof` and the like.
fn known(name: &str) -> &str {
    match name {
        "__size_t" => "size_t",
        "__ptrdiff_t" => "ptrdiff_t",
        name => name,
    }
}

pub fn without_const(name: &str) -> &str {
    if name.ends_with('*') || name.contains("(*") {
        return name;
    }
    let name = name.strip_prefix("const ").unwrap_or(name);
    name.strip_suffix("*const")
        .map_or(name, |pointer| &name[..pointer.len() + 1])
}

/// The name of strings that people write. What the library makes can come with all its
/// parts and, from newer versions of Clang, without its namespace.
fn short(kind: &str) -> String {
    const WHOLE: &str = "basic_string<char, std::char_traits<char>, std::allocator<char>>";
    let kind = kind
        .replace("std::__1::", "std::")
        .replace(WHOLE, "basic_string<char>");
    let kind = kind.replace("std::basic_string<char>", "std::string");
    kind.replace("basic_string<char>", "std::string")
}

/// Such as `int *name`, `int name[3]` or `void (*name)(int)`.
pub fn declare(kind: &str, name: &str) -> String {
    let kind = short(kind);
    let kind = kind.as_str();
    if let Some(at) = kind.find("(*") {
        let end = kind[at..].find(')').map_or(kind.len(), |end| at + end);
        let space = if kind[..end].ends_with('*') { "" } else { " " };
        return format!("{}{space}{name}{}", &kind[..end], &kind[end..]);
    }
    if let Some(at) = kind.find('[') {
        return format!("{} {name}{}", kind[..at].trim_end(), &kind[at..]);
    }
    let space = if kind.ends_with(['*', '&']) { "" } else { " " };
    format!("{kind}{space}{name}")
}

pub fn pointer_to(kind: &str) -> String {
    match kind {
        kind if kind.contains("(*") => kind.replacen("(*", "(**", 1),
        kind if kind.ends_with('*') => format!("{kind}*"),
        kind => format!("{kind} *"),
    }
}

/// An array as a parameter. Its first size doesn't matter there.
pub fn without_first_size(kind: &str) -> String {
    let (Some(start), Some(end)) = (kind.find('['), kind.find(']')) else {
        return kind.to_owned();
    };
    format!("{}{}", &kind[..=start], &kind[end..])
}

pub fn is_array(kind: &str) -> bool {
    kind.contains('[') && !kind.contains("(*")
}

/// Whether people can write it, everywhere in the file.
pub fn can_be_written(kind: &str) -> bool {
    let secret = [
        "<dependent",
        "(unnamed",
        "(anonymous",
        "(lambda",
        "type-parameter",
        "<overloaded",
        "<bound member",
        "<recovery",
    ];
    // The size of an array can be a variable, which isn't known elsewhere.
    let mut sizes = without_first_size(kind);
    sizes.retain(|letter| !letter.is_ascii_digit());
    let has_variable_size =
        sizes.contains('[') && sizes.split('[').skip(1).any(|size| !size.starts_with(']'));
    !kind.is_empty() && !has_variable_size && !secret.iter().any(|part| kind.contains(part))
}

/// Whether a copy of it costs nothing.
pub fn is_small(line: &str) -> bool {
    let Some(kind) = full(line) else {
        return false;
    };
    let kind = without_const(kind);
    let words = [
        "unsigned", "signed", "int", "long", "short", "char", "float", "double", "bool", "_Bool",
        "wchar_t", "char8_t", "char16_t", "char32_t", "__int128", "enum",
    ];
    kind.ends_with('*')
        || kind.contains("(*")
        || kind.starts_with("enum ")
        || kind.split(' ').all(|word| words.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declares_every_kind_of_type() {
        for (kind, declared) in [
            ("int", "int a"),
            ("char *", "char *a"),
            ("char *const", "char *const a"),
            ("int[3]", "int a[3]"),
            ("int[][4]", "int a[][4]"),
            ("double (*)[4]", "double (*a)[4]"),
            ("void (*)(int)", "void (*a)(int)"),
            ("std::string &", "std::string &a"),
            (
                "basic_string<char, std::char_traits<char>, std::allocator<char>>",
                "std::string a",
            ),
            (
                "const std::vector<std::__1::basic_string<char>> &",
                "const std::vector<std::string> &a",
            ),
        ] {
            assert_eq!(declare(kind, "a"), declared);
        }
        assert_eq!(declare(&pointer_to("char *"), "a"), "char **a");
        assert_eq!(
            declare(&pointer_to("void (*)(int)"), "a"),
            "void (**a)(int)"
        );
        assert_eq!(without_first_size("int[3][4]"), "int[][4]");
        assert_eq!(without_const("const int"), "int");
        assert_eq!(without_const("char *const"), "char *");
        assert_eq!(without_const("const char *"), "const char *");
    }

    #[test]
    fn names_types_so_that_they_are_found() {
        let line = "VarDecl 0x1 <a> col:9 used a 'basic_string<char, char_traits<char>>':'std::basic_string<char>' cinit";
        assert_eq!(declare(first(line).unwrap(), "a"), "std::string a");
        assert_eq!(first("'Id':'std::basic_string<char>'"), Some("Id"));
        assert_eq!(first("'Point':'ns::Point'"), Some("ns::Point"));
    }

    #[test]
    fn knows_what_can_be_written() {
        assert!(can_be_written("int[n]") && can_be_written("std::vector<int>"));
        assert!(!can_be_written("double[4][n]"));
        assert!(!can_be_written("struct (unnamed struct at a.c:1:1)"));
        let line = "DeclRefExpr 0x1 <a.c:1:1> 'size_t':'unsigned long' lvalue Var 0x2 'n' 'size_t'";
        assert_eq!(
            (first(line), full(line)),
            (Some("size_t"), Some("unsigned long"))
        );
        assert!(is_small(line) && !is_small("'vector<int>':'std::vector<int>'"));
    }
}
