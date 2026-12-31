//! Writes the program that calls the function. It has the text of the file in it, so also
//! what only this file knows, such as `static` functions. Its `main` gets another name.

use std::path::Path;

use crate::{Function, Shape};

pub const NAME_C: &str = "clover-try.c";
pub const NAME_CPP: &str = "clover-try.cpp";

const COMMON: &str = include_str!("common.c");
const SHOW_C: &str = include_str!("show.c");
const SHOW_CPP: &str = include_str!("show.cpp");

pub fn write(path: &Path, text: &str, is_cpp: bool, function: &Function) -> String {
    let name = path
        .to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"");
    let own = if is_cpp { NAME_CPP } else { NAME_C };
    let show = if is_cpp { SHOW_CPP } else { SHOW_C };
    let mut call = String::new();
    let mut after = String::new();
    let mut names = Vec::new();
    for (at, parameter) in function.parameters.iter().enumerate() {
        let name = format!("clover_{at}");
        match &parameter.shape {
            Shape::Number { type_name, .. } => {
                call += &format!("{type_name} {name} = CLOVER_NUMBER({type_name});\n");
            }
            Shape::Text { is_string: true } => {
                call += &format!("std::string {name} = clover_text();\n");
            }
            Shape::Text { is_string: false } => {
                call += &format!("char *{name} = clover_text();\n");
                after += &format!("clover_put_text('T', {name});\n");
            }
            Shape::List { element, is_vector } => {
                call += &format!("size_t {name}_count = clover_begin_list();\n");
                let target = match is_vector {
                    true => format!("std::vector<{element}> {name}({name}_count);\n"),
                    // Room for functions that go too far, so that they do no harm.
                    false => format!(
                        "{element} *{name} = ({element} *)clover_room(sizeof({element}) * ({name}_count + 1024));\n"
                    ),
                };
                call += &target;
                call += &format!(
                    "for (size_t i = 0; i < {name}_count; i++) {name}[i] = CLOVER_NUMBER({element});\n"
                );
                after += &format!(
                    "clover_put(\"\\tL\"); for (size_t i = 0; i < {name}_count; i++) {{ CLOVER_ELEMENT({name}[i]); }}\n"
                );
            }
        }
        names.push(name);
    }
    let called = format!("{}({})", function.full_name, names.join(", "));
    let called = match function.returns.trim() {
        "void" => format!("{called}; clover_begin_answer(); clover_put(\"v\");"),
        _ if is_cpp => format!(
            "auto &&clover_result = {called}; clover_begin_answer(); clover_show(clover_result);"
        ),
        _ => format!(
            "__typeof__({called}) clover_result = {called}; clover_begin_answer(); CLOVER_SHOW(clover_result);"
        ),
    };
    let body = match is_cpp {
        true => format!(
            "try {{\n{call}{called}\n{after}}} catch (const std::exception &error) {{ clover_begin_answer(); clover_put_text('x', error.what()); }} catch (...) {{ clover_begin_answer(); clover_put(\"x\"); }}\n"
        ),
        false => format!("{{\n{call}{called}\n{after}}}\n"),
    };
    format!(
        "#define main clover_main_of_program\n#line 1 \"{name}\"\n{text}\n#undef main\n\
         #line 1 \"{own}\"\n{COMMON}\n{show}\n\
         int main(void) {{\nwhile (clover_next()) {{\n{body}clover_end_answer();\n}}\nreturn 0;\n}}\n"
    )
}
