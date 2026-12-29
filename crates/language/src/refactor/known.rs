//! The changes that clangd makes by itself, in words that say what happens.

use clover_words::{msg, t};
use lsp_types::{CodeAction, CodeActionOrCommand};

/// clangd's own way to make a function, for lines in a class.
const EXTRACT_FUNCTION: &str = "ExtractFunction";
/// The name that it gives such a function.
pub const NAME_OF_CLANGD: &str = "extracted";

const TITLES: [(&str, &str); 13] = [
    ("AddUsing", msg("Add “using” for this name")),
    ("DefineInline", msg("Move the body to the declaration")),
    ("DefineOutline", msg("Move the body to the source file")),
    ("ExpandDeducedType", msg("Write the type instead of “auto”")),
    ("ExpandMacro", msg("Replace the macro with its code")),
    ("MemberwiseConstructor", msg("Write a constructor")),
    ("OverridePureVirtuals", msg("Write the missing overrides")),
    ("PopulateSwitch", msg("Add the missing cases")),
    ("RawStringLiteral", msg("Write as a raw string")),
    ("RemoveUsingNamespace", msg("Remove “using namespace”")),
    ("ScopifyEnum", msg("Turn into an “enum class”")),
    ("SpecialMembers", msg("Declare copying and moving")),
    ("SwapIfBranches", msg("Swap “if” and “else”")),
];

/// What `action` is called in clangd. Its titles differ between versions.
fn id(action: &CodeAction) -> Option<&str> {
    let command = action.command.as_ref()?;
    let first = command.arguments.as_ref()?.first()?;
    first.get("tweakID")?.as_str()
}

/// Those that are worth offering, with our titles. The others are for people who work
/// on clangd, or ones that we do better.
pub fn offers(answer: Vec<CodeActionOrCommand>) -> Vec<CodeAction> {
    let offers = answer.into_iter().filter_map(|action| {
        let CodeActionOrCommand::CodeAction(mut action) = action else {
            return None;
        };
        let known = id(&action)?;
        let (_, title) = TITLES.iter().find(|(id, _)| *id == known)?;
        action.title = t(title).to_owned();
        Some(action)
    });
    offers.collect()
}

pub fn extracting(answer: Vec<CodeActionOrCommand>) -> Option<CodeAction> {
    answer.into_iter().find_map(|action| match action {
        CodeActionOrCommand::CodeAction(action) if id(&action) == Some(EXTRACT_FUNCTION) => {
            Some(action)
        }
        _ => None,
    })
}

/// The function that is called here but doesn't exist, as Clang says it.
pub fn missing_function(problem: &lsp_types::Diagnostic) -> Option<&str> {
    let words = problem.message.lines().next()?;
    let is_call = words.contains("undeclared function")
        || words.contains("undeclared identifier")
        || words.contains("implicit declaration of function");
    let name = words.split('\'').nth(1)?;
    is_call.then_some(name)
}
