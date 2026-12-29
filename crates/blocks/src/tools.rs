//! The blocks that people can add, as the code that each one starts with. A tab stands for
//! one step of indentation.

use crate::names::{Known, Sort};
use crate::{Kind, Program, Role};
use clover_words::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    File,
    Steps,
    Flow,
    Values,
    Other,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::File,
        Self::Steps,
        Self::Flow,
        Self::Values,
        Self::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::File => t("File"),
            Self::Steps => t("Steps"),
            Self::Flow => t("Choices and loops"),
            Self::Values => t("Values"),
            Self::Other => t("Other"),
        }
    }
}

macro_rules! tools {
    ($($group:ident: $($tool:ident $title:literal $about:literal,)*;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Tool { $($($tool,)*)* }

        impl Tool {
            pub const ALL: &[Self] = &[$($(Self::$tool,)*)*];

            pub fn title(self) -> &'static str {
                match self { $($(Self::$tool => t($title),)*)* }
            }

            pub fn about(self) -> &'static str {
                match self { $($(Self::$tool => t($about),)*)* }
            }

            pub fn group(self) -> Group {
                match self { $($(Self::$tool => Group::$group,)*)* }
            }
        }
    };
}

tools! {
    File:
        Main "Main" "Where the program starts",
        Function "Function" "Steps with a name, which others can call",
        Include "Include" "Makes the names of a header known",
        Define "Constant" "A name for a value, with #define",
        Struct "Structure" "Values that belong together",
        Class "Class" "Values and the functions that work with them",
        Enum "Enumeration" "Names for the values of one kind",
        Namespace "Namespace" "Names that are kept apart from others",
    ;
    Steps:
        Variable "Variable" "Keeps one value",
        Array "Array" "Keeps many values of one type",
        Assign "Set" "Gives a variable another value",
        SetItem "Set item" "Gives an item of an array another value",
        Change "Count up" "Adds one to a variable",
        PrintText "Print text" "Shows words in the terminal",
        PrintValue "Print value" "Shows what a variable has",
        Read "Read number" "Waits until someone types a number",
        Call "Call" "Runs the steps of a function",
        Return "Return" "Ends the function and gives a value back",
    ;
    Flow:
        If "If" "Runs steps only when something is true",
        IfElse "If, else" "Runs one of two groups of steps",
        Repeat "Repeat" "Runs steps a number of times and counts",
        Each "For each" "Runs steps once for each item",
        While "While" "Runs steps as long as something is true",
        Do "Do, while" "Like While, but at least once",
        Switch "Switch" "Chooses steps by a value",
        Case "Case" "Steps for one value of a Switch",
        Break "Break" "Leaves the loop or the Switch",
        Continue "Continue" "Goes on with the next turn of the loop",
    ;
    Values:
        Number "Number" "",
        Text "Text" "Words between quotation marks",
        Operation "Calculation" "Two values with + - * /",
        Compare "Comparison" "Whether one value is smaller, larger or the same",
        Logic "And, or" "Whether both or one of two things are true",
        Not "Not" "The opposite",
        Result "Result of a function" "Runs a function and takes what it returns",
        Lookup "Item of an array" "The first one has the number 0",
        List "List" "All values of an array",
        Choose "Choose" "One of two values, by a condition",
    ;
    Other:
        Comment "Comment" "Words for people, which the compiler skips",
        Code "Code" "Any line of code",
    ;
}

/// The tools that fit into a list.
pub fn tools(role: Role, is_cpp: bool) -> impl Iterator<Item = Tool> {
    let fits = move |tool: &Tool| {
        if !is_cpp && matches!(tool, Tool::Class | Tool::Namespace | Tool::Each) {
            return false;
        }
        let is_type = matches!(tool, Tool::Struct | Tool::Class | Tool::Enum);
        let is_kept = matches!(tool, Tool::Variable | Tool::Array);
        match (role, tool.group()) {
            (_, Group::Values | Group::Other) => role != Role::Cases,
            (Role::Cases, _) => *tool == Tool::Case,
            (Role::File, Group::File) => true,
            (Role::File, _) => is_kept,
            (Role::Members, _) => is_kept || is_type || (is_cpp && *tool == Tool::Function),
            (_, Group::File) => false,
            (..) => *tool != Tool::Case,
        }
    };
    Tool::ALL.iter().copied().filter(fits)
}

/// What a new block starts with, and the header that it needs.
pub struct Start {
    pub text: String,
    pub header: Option<&'static str>,
}

/// How `printf` and `scanf` name this type, if they know it.
fn format(kind: &str, reads: bool) -> Option<&'static str> {
    let words = kind.split_whitespace();
    let skipped = ["const", "static", "volatile", "extern", "register"];
    let words: Vec<_> = words.filter(|word| !skipped.contains(word)).collect();
    if reads && kind.split_whitespace().any(|word| word == "const") {
        return None;
    }
    Some(match words.join(" ").as_str() {
        "int" | "signed" | "signed int" => "%d",
        "bool" | "_Bool" if !reads => "%d",
        "short" | "short int" => "%hd",
        "long" | "long int" => "%ld",
        "long long" | "long long int" => "%lld",
        "unsigned" | "unsigned int" => "%u",
        "unsigned long" => "%lu",
        "unsigned long long" => "%llu",
        "unsigned char" if !reads => "%d",
        "size_t" => "%zu",
        "char" => match reads {
            true => " %c",
            false => "%c",
        },
        "float" => "%f",
        "double" => match reads {
            true => "%lf",
            false => "%f",
        },
        "char *" | "char*" if !reads => "%s",
        _ => return None,
    })
}

fn call(function: Option<&Known>) -> String {
    let Some(function) = function else {
        return "function()".to_owned();
    };
    format!(
        "{}({})",
        function.name,
        vec!["0"; function.values].join(", ")
    )
}

impl Program {
    /// `names` are known at the place of the new block, which is in a list of this role.
    pub fn start_of(&self, tool: Tool, names: &[Known], role: Role) -> Start {
        let is_cpp = self.is_cpp;
        let new = |base: &str| self.new_name(base);
        let of = |sort: Sort| names.iter().find(|name| name.sort == sort);
        let function = names
            .iter()
            .find(|name| name.sort == Sort::Function && name.name != "main");
        let changeable = |name: &&Known| {
            name.sort == Sort::Variable && !name.kind.split_whitespace().any(|it| it == "const")
        };
        let variable = names.iter().find(changeable);
        let variable = variable.map_or("value", |name| &*name.name);
        let array = of(Sort::Array).map_or("items", |name| &*name.name);
        let std = match self.text.contains("using namespace std;") {
            true => "",
            false => "std::",
        };
        // C has no values for the fields of a structure.
        let is_plain = role == Role::Members && !is_cpp;
        let (input, header) = match is_cpp {
            true => ("", "iostream"),
            false => ("void", "stdio.h"),
        };
        let mut needs = None;
        let text = match tool {
            Tool::Main => format!("int main({input}) {{\n\treturn 0;\n}}"),
            Tool::Function => {
                format!(
                    "int {}(int value) {{\n\treturn value;\n}}",
                    new("calculate")
                )
            }
            Tool::Include => format!("#include <{header}>"),
            Tool::Define => format!("#define {} 10", new("LIMIT")),
            Tool::Struct => format!("struct {} {{\n\tint value;\n}};", new("Item")),
            Tool::Class => format!("class {} {{\npublic:\n\tint value = 0;\n}};", new("Item")),
            Tool::Enum => {
                let first = new("First");
                format!("enum {} {{ {first}, {} }};", new("Choice"), new("Second"))
            }
            Tool::Namespace => format!("namespace {} {{\n}}", new("tools")),
            Tool::Variable if is_plain => format!("int {};", new("value")),
            Tool::Variable => format!("int {} = 0;", new("value")),
            Tool::Array if is_plain => format!("int {}[3];", new("items")),
            Tool::Array => format!("int {}[] = {{1, 2, 3}};", new("items")),
            Tool::Assign => format!("{variable} = 0;"),
            Tool::SetItem => format!("{array}[0] = 0;"),
            Tool::Change => format!("{variable}++;"),
            Tool::PrintText => {
                needs = Some(header);
                match is_cpp {
                    true => format!("{std}cout << \"Hello\\n\";"),
                    false => "puts(\"Hello\");".to_owned(),
                }
            }
            Tool::PrintValue => {
                needs = Some(header);
                let known = names.iter().find_map(|name| {
                    let sign = format(&name.kind, false)?;
                    (name.sort == Sort::Variable).then_some((&*name.name, sign))
                });
                let (name, sign) = known.unwrap_or(("0", "%d"));
                match is_cpp {
                    true => format!("{std}cout << {name} << \"\\n\";"),
                    false => format!("printf(\"{sign}\\n\", {name});"),
                }
            }
            Tool::Read => {
                needs = Some(header);
                let known = names.iter().find_map(|name| {
                    let sign = format(&name.kind, true)?;
                    (name.sort == Sort::Variable).then_some((&*name.name, sign))
                });
                let (name, sign) = known.unwrap_or(("value", "%d"));
                match is_cpp {
                    true => format!("{std}cin >> {name};"),
                    false => format!("scanf(\"{sign}\", &{name});"),
                }
            }
            Tool::Call => format!("{};", call(function)),
            Tool::Return => "return 0;".to_owned(),
            Tool::If => "if (1 < 2) {\n}".to_owned(),
            Tool::IfElse => "if (1 < 2) {\n} else {\n}".to_owned(),
            Tool::Repeat => {
                let name = new("i");
                format!("for (int {name} = 0; {name} < 10; {name}++) {{\n}}")
            }
            Tool::Each => format!("for (const auto& {} : {array}) {{\n}}", new("item")),
            Tool::While => "while (1 < 2) {\n\tbreak;\n}".to_owned(),
            Tool::Do => "do {\n} while (1 > 2);".to_owned(),
            Tool::Switch => {
                format!("switch ({variable}) {{\n\tcase 1:\n\t\tbreak;\n\tdefault:\n\t\tbreak;\n}}")
            }
            Tool::Case => "case 1:\n\tbreak;".to_owned(),
            Tool::Break => "break;".to_owned(),
            Tool::Continue => "continue;".to_owned(),
            Tool::Number => "1".to_owned(),
            Tool::Text => "\"Hello\"".to_owned(),
            Tool::Operation => format!("{} + 1", self.some_value(names)),
            Tool::Compare => format!("{} < 10", self.some_value(names)),
            Tool::Logic => "1 && 1".to_owned(),
            Tool::Not => "!0".to_owned(),
            Tool::Result => call(function),
            Tool::Lookup => format!("{array}[0]"),
            Tool::List => "{1, 2, 3}".to_owned(),
            Tool::Choose => "1 ? 1 : 0".to_owned(),
            Tool::Comment => "// Note".to_owned(),
            Tool::Code => ";".to_owned(),
        };
        Start {
            text,
            header: needs,
        }
    }

    fn some_value<'a>(&self, names: &'a [Known]) -> &'a str {
        let known = names.iter().find(|name| name.sort == Sort::Variable);
        known.map_or("1", |name| &*name.name)
    }

    /// Whether this block can become something else as a whole.
    pub fn can_replace(&self, block: usize) -> bool {
        self.blocks[block].kind.is_value() && self.blocks[block].kind != Kind::Parameter
    }
}
