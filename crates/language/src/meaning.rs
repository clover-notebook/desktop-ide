//! What each name in a file is, for its color. Only clangd knows whether a word is a
//! macro, a field or a parameter.

use lsp_types::{
    Position, Range, SemanticTokens, SemanticTokensLegend, SemanticTokensServerCapabilities,
    ServerCapabilities,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meaning {
    Macro,
    Field,
    Parameter,
    Type,
    /// One of the names in an enum.
    Constant,
    Function,
}

/// Which numbers of this clangd stand for what.
#[derive(Clone, Debug, Default)]
pub struct Legend {
    kinds: Vec<Option<Meaning>>,
    /// Marks words such as `auto`, which stay keywords.
    deduced: u32,
}

impl Legend {
    pub fn of(capabilities: &ServerCapabilities) -> Self {
        use SemanticTokensServerCapabilities as Server;
        match &capabilities.semantic_tokens_provider {
            Some(Server::SemanticTokensOptions(options)) => Self::read(&options.legend),
            Some(Server::SemanticTokensRegistrationOptions(options)) => {
                Self::read(&options.semantic_tokens_options.legend)
            }
            None => Self::default(),
        }
    }

    fn read(legend: &SemanticTokensLegend) -> Self {
        let meaning = |name: &str| match name {
            "macro" => Some(Meaning::Macro),
            "property" => Some(Meaning::Field),
            "parameter" => Some(Meaning::Parameter),
            "class" | "enum" | "interface" | "type" | "typeParameter" | "concept" => {
                Some(Meaning::Type)
            }
            "enumMember" => Some(Meaning::Constant),
            "function" | "method" => Some(Meaning::Function),
            _ => None,
        };
        let mut modifiers = legend.token_modifiers.iter();
        let deduced = modifiers.position(|name| name.as_str() == "deduced");
        Self {
            kinds: legend
                .token_types
                .iter()
                .map(|name| meaning(name.as_str()))
                .collect(),
            deduced: deduced.map_or(0, |place| 1 << place),
        }
    }

    /// The names with a meaning, in their order.
    pub fn names(&self, tokens: &SemanticTokens) -> Vec<(Range, Meaning)> {
        let mut at = Position::default();
        let mut found = Vec::new();
        for token in &tokens.data {
            if token.delta_line > 0 {
                at = Position::new(at.line + token.delta_line, 0);
            }
            at.character += token.delta_start;
            let kind = self.kinds.get(token.token_type as usize).copied().flatten();
            if let Some(kind) = kind.filter(|_| token.token_modifiers_bitset & self.deduced == 0) {
                let end = Position::new(at.line, at.character + token.length);
                found.push((Range::new(at, end), kind));
            }
        }
        found
    }
}
