//! The snippets that come with the app.

use crate::Snippet;
use clover_words::{msg, t};

/// Where a snippet belongs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Both,
    C,
    /// C with declarations in a loop, and C++.
    Newer,
    /// C from before 1999.
    Older,
    Cpp,
}

/// The word, the name and the code.
#[rustfmt::skip]
const ALL: &[(For, &str, &str, &str)] = &[
    (For::C, "main", msg("Main function"), "int main(void)\n{\n\t$0\n\treturn 0;\n}"),
    (For::Cpp, "main", msg("Main function"), "int main()\n{\n\t$0\n}"),
    (For::Both, "mainargs", msg("Main function with arguments"), "int main(int argc, char *argv[])\n{\n\t$0\n\treturn 0;\n}"),
    (For::Both, "fn", msg("Function"), "${1:void} ${2:name}(${3:void})\n{\n\t$0\n}"),
    (For::Newer, "for", msg("Loop that counts up"), "for (int ${1:i} = 0; $1 < ${2:count}; $1++) {\n\t$0\n}"),
    (For::Older, "for", msg("Loop that counts up"), "for (${1:i} = 0; $1 < ${2:count}; $1++) {\n\t$0\n}"),
    (For::Newer, "forr", msg("Loop that counts down"), "for (int ${1:i} = ${2:count} - 1; $1 >= 0; $1--) {\n\t$0\n}"),
    (For::Older, "forr", msg("Loop that counts down"), "for (${1:i} = ${2:count} - 1; $1 >= 0; $1--) {\n\t$0\n}"),
    (For::Cpp, "fore", msg("Loop over all items"), "for (const auto &${1:item} : ${2:items}) {\n\t$0\n}"),
    (For::Both, "while", msg("Loop"), "while (${1:condition}) {\n\t$0\n}"),
    (For::Both, "do", msg("Loop that runs at least once"), "do {\n\t$0\n} while (${1:condition});"),
    (For::Both, "if", msg("Condition"), "if (${1:condition}) {\n\t$0\n}"),
    (For::Both, "ife", msg("Condition with an else"), "if (${1:condition}) {\n\t$2\n} else {\n\t$0\n}"),
    (For::Both, "switch", msg("Choice between values"), "switch (${1:value}) {\ncase ${2:first}:\n\t$0\n\tbreak;\ndefault:\n\tbreak;\n}"),
    (For::C, "struct", msg("Structure with a name of its own"), "typedef struct {\n\t$0\n} ${1:Name};"),
    (For::Cpp, "struct", msg("Structure"), "struct ${1:Name} {\n\t$0\n};"),
    (For::C, "enum", msg("List of names"), "typedef enum {\n\t$0\n} ${1:Name};"),
    (For::Cpp, "enum", msg("List of names"), "enum class ${1:Name} {\n\t$0\n};"),
    (For::Both, "inc", msg("Include a header of a library"), "#include <${1:stdio.h}>\n$0"),
    (For::Both, "incl", msg("Include a header of the project"), "#include \"${1:header.h}\"\n$0"),
    (For::Both, "guard", msg("Guard of a header"), "#ifndef ${1:${HEADER_GUARD:HEADER_H}}\n#define $1\n\n$0\n\n#endif"),
    (For::Both, "once", msg("Read a header only once"), "#pragma once\n\n$0"),
    (For::Both, "def", msg("Macro"), "#define ${1:NAME} ${2:value}\n$0"),
    (For::Both, "ifdef", msg("Code only with a macro"), "#ifdef ${1:NAME}\n$0\n#endif"),
    (For::C, "print", msg("Print a line"), "printf(\"$1\\\\n\"$2);\n$0"),
    (For::Cpp, "cout", msg("Print a line"), "std::cout << $1 << '\\\\n';\n$0"),
    (For::C, "alloc", msg("Memory for several values"), "${1:int} *${2:values} = malloc(${3:count} * sizeof *$2);\nif ($2 == NULL) {\n\t$0\n}"),
    (For::C, "file", msg("Open a file and close it again"), "FILE *${1:file} = fopen(\"${2:name.txt}\", \"${3|r,w,a,rb,wb|}\");\nif ($1 == NULL) {\n\tperror(\"$2\");\n\t${4:return 1;}\n}\n$0\nfclose($1);"),
    (For::Cpp, "class", msg("Class"), "class ${1:Name} {\npublic:\n\t$1($2);\n\t$0\n\nprivate:\n};"),
    (For::Cpp, "ns", msg("Namespace"), "namespace ${1:name} {\n\n$0\n\n} // namespace $1"),
    (For::Cpp, "tem", msg("Template"), "template <typename ${1:T}>\n$0"),
    (For::Cpp, "try", msg("Catch exceptions"), "try {\n\t$0\n} catch (const std::exception &${1:error}) {\n\t$2\n}"),
    (For::Cpp, "lam", msg("Function without a name"), "[${1:&}]($2) {\n\t$0\n}"),
    (For::Cpp, "uptr", msg("Pointer with one owner"), "std::unique_ptr<${1:Type}> ${2:name} = std::make_unique<$1>($3);\n$0"),
];

/// What can go around code that someone has chosen: the name and the code.
#[rustfmt::skip]
const AROUND: &[(For, &str, &str)] = &[
    (For::Both, "if", "if (${1:condition}) {\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Both, "if, else", "if (${1:condition}) {\n\t$TM_SELECTED_TEXT\n} else {\n\t$0\n}"),
    (For::Newer, "for", "for (int ${1:i} = 0; $1 < ${2:count}; $1++) {\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Older, "for", "for (${1:i} = 0; $1 < ${2:count}; $1++) {\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Cpp, msg("for, over all items"), "for (const auto &${1:item} : ${2:items}) {\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Both, "while", "while (${1:condition}) {\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Both, "do, while", "do {\n\t$TM_SELECTED_TEXT\n} while (${1:condition});$0"),
    (For::Cpp, "try, catch", "try {\n\t$TM_SELECTED_TEXT\n} catch (const std::exception &${1:error}) {\n\t$0\n}"),
    (For::Both, "{ }", "{\n\t$TM_SELECTED_TEXT\n}$0"),
    (For::Both, "#if", "#if ${1:0}\n$TM_SELECTED_TEXT\n#endif$0"),
    (For::Both, "#ifdef", "#ifdef ${1:NAME}\n$TM_SELECTED_TEXT\n#endif$0"),
    (For::Cpp, "namespace", "namespace ${1:name} {\n\n$TM_SELECTED_TEXT\n\n} // namespace $1$0"),
];

/// Those for a file in C or C++. `year` is the standard of C.
pub fn all(is_cpp: bool, year: u32) -> Vec<Snippet> {
    let fits = |place: &For| match place {
        For::Both => true,
        For::C => !is_cpp,
        For::Newer => is_cpp || year >= 1999,
        For::Older => !is_cpp && year < 1999,
        For::Cpp => is_cpp,
    };
    let language = if is_cpp { "cpp" } else { "c" };
    let make = |name: &str, word: Option<&str>, body: &str| Snippet {
        name: name.to_owned(),
        words: word.into_iter().map(str::to_owned).collect(),
        body: body.to_owned(),
        languages: vec![language.to_owned()],
        is_statement: !matches!(word, Some("lam" | "uptr")),
    };
    let written = ALL.iter().filter(|(place, ..)| fits(place));
    let around = AROUND.iter().filter(|(place, ..)| fits(place));
    written
        .map(|(_, word, name, body)| make(t(name), Some(word), body))
        .chain(around.map(|(_, name, body)| make(t(name), None, body)))
        .collect()
}
