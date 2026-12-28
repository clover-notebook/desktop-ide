//! Which functions a function calls. The question of the protocol for this is only
//! known to clangd 20 and newer, but every version says what each word of a file is.

use lsp_types::{
    Position, Range, SemanticTokenModifier, SemanticTokens, SemanticTokensLegend,
    ServerCapabilities,
};

use crate::outline::{Kind, Name};

/// The numbers that this clangd has for what we look for.
#[derive(Clone, Debug, Default)]
pub struct Signs {
    functions: Vec<u32>,
    declaration: u32,
    library: u32,
    constructor: u32,
}

impl Signs {
    pub fn of(capabilities: &ServerCapabilities) -> Self {
        use lsp_types::SemanticTokensServerCapabilities as Server;
        let options = match &capabilities.semantic_tokens_provider {
            Some(Server::SemanticTokensOptions(options)) => options,
            Some(Server::SemanticTokensRegistrationOptions(options)) => {
                &options.semantic_tokens_options
            }
            None => return Self::default(),
        };
        Self::in_legend(&options.legend)
    }

    fn in_legend(legend: &SemanticTokensLegend) -> Self {
        let sign = |name: &str| {
            let is_it = |modifier: &SemanticTokenModifier| modifier.as_str() == name;
            let place = legend.token_modifiers.iter().position(is_it);
            place.map_or(0, |place| 1 << place)
        };
        let types = legend.token_types.iter().zip(0..);
        let is_function = |name: &str| matches!(name, "function" | "method");
        Self {
            functions: types
                .filter(|(name, _)| is_function(name.as_str()))
                .map(|(_, number)| number)
                .collect(),
            declaration: sign("declaration"),
            library: sign("defaultLibrary"),
            constructor: sign("constructorOrDestructor"),
        }
    }

    /// Where a part of a file calls or names functions that aren't from the system.
    pub fn calls(&self, tokens: &SemanticTokens, inside: Range) -> Vec<Position> {
        let mut at = Position::default();
        let mut found = Vec::new();
        for token in &tokens.data {
            if token.delta_line > 0 {
                at = Position::new(at.line + token.delta_line, 0);
            }
            at.character += token.delta_start;
            let modifiers = token.token_modifiers_bitset;
            let is_function =
                self.functions.contains(&token.token_type) || modifiers & self.constructor != 0;
            let is_own = modifiers & (self.declaration | self.library) == 0;
            if is_function && is_own && inside.start <= at && at < inside.end {
                found.push(at);
            }
        }
        found
    }
}

/// Everything of the function whose name is at this place.
pub fn body(names: &[Name], place: Position) -> Option<Range> {
    let is_it = |name: &&Name| {
        name.kind == Kind::Function && name.place.start <= place && place <= name.place.end
    };
    names.iter().find(is_it).map(|name| name.range)
}

/// Everything of the function that this place is inside of.
pub fn around(names: &[Name], place: Position) -> Option<Range> {
    let is_around = |name: &&Name| {
        name.kind == Kind::Function && name.range.start <= place && place <= name.range.end
    };
    names.iter().rfind(is_around).map(|name| name.range)
}

#[cfg(test)]
mod tests {
    use lsp_types::{SemanticToken, SemanticTokenType};

    use super::*;

    #[test]
    fn finds_calls_among_all_words() {
        let types = ["variable", "function", "method", "class"];
        let modifiers = ["declaration", "defaultLibrary", "constructorOrDestructor"];
        let signs = Signs::in_legend(&SemanticTokensLegend {
            token_types: types.map(SemanticTokenType::new).into(),
            token_modifiers: modifiers.map(SemanticTokenModifier::new).into(),
        });
        let token = |delta_line, delta_start, token_type, modifiers| SemanticToken {
            delta_line,
            delta_start,
            length: 3,
            token_type,
            token_modifiers_bitset: modifiers,
        };
        let tokens = SemanticTokens {
            result_id: None,
            data: vec![
                token(0, 4, 1, 0b001),
                token(1, 4, 1, 0),
                token(0, 6, 1, 0b010),
                token(0, 6, 2, 0),
                token(1, 2, 3, 0b100),
                token(0, 5, 0, 0),
                token(3, 4, 1, 0),
            ],
        };
        let inside = Range::new(Position::new(0, 0), Position::new(3, 1));
        let expected = [
            Position::new(1, 4),
            Position::new(1, 16),
            Position::new(2, 2),
        ];
        assert_eq!(signs.calls(&tokens, inside), expected);
    }
}
