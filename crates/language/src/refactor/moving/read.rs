//! Asks clangd about code that someone wants to move.

use std::ops::Range;
use std::path::PathBuf;

use clover_words::t;
use lsp_types::request::{
    GotoDeclaration, GotoDeclarationParams, HoverRequest, References, SemanticTokensFullRequest,
};
use lsp_types::{
    GotoDefinitionResponse, HoverContents, HoverParams, Location, Position, ReferenceContext,
    ReferenceParams, SemanticTokensParams, SemanticTokensResult, SemanticTokensServerCapabilities,
    ServerCapabilities, TextDocumentIdentifier, TextDocumentPositionParams, Uri,
};

use super::{Moving, Need, Origin, Use};
use crate::convert::Lines;
use crate::outline::Kind;
use crate::server::Server;

/// What only the caller knows about files.
pub trait Files {
    /// The file behind an address of clangd, or why it can't change.
    fn path(&self, uri: &Uri) -> Result<PathBuf, String>;
    /// As clangd knows it now.
    fn text(&self, path: &std::path::Path) -> Option<String>;
    /// Whether a file belongs to the project.
    fn is_ours(&self, path: &std::path::Path) -> bool;
}

/// Which numbers this clangd has for names that are known in the whole file.
#[derive(Clone, Debug, Default)]
pub struct Signs {
    is_name: Vec<bool>,
    outer: u32,
    /// The same, and members of classes too.
    seen: u32,
}

impl Signs {
    pub fn of(capabilities: &ServerCapabilities) -> Self {
        use SemanticTokensServerCapabilities as Tokens;
        let options = match &capabilities.semantic_tokens_provider {
            Some(Tokens::SemanticTokensOptions(options)) => options,
            Some(Tokens::SemanticTokensRegistrationOptions(options)) => {
                &options.semantic_tokens_options
            }
            None => return Self::default(),
        };
        let is_name = |kind: &str| !matches!(kind, "namespace" | "typeParameter" | "comment");
        let kinds = &options.legend.token_types;
        let bits = |wanted: &[&str]| {
            let modifiers = options.legend.token_modifiers.iter().zip(0..);
            let found = modifiers.filter(|(name, _)| wanted.contains(&name.as_str()));
            found.fold(0, |all, (_, bit)| all | 1 << bit)
        };
        Self {
            is_name: kinds.iter().map(|kind| is_name(kind.as_str())).collect(),
            outer: bits(&["fileScope", "globalScope"]),
            seen: bits(&["fileScope", "globalScope", "classScope"]),
        }
    }
}

/// A name in the file from which code is moved.
pub(crate) struct Word {
    pub place: Position,
    pub bytes: Range<usize>,
}

impl Moving {
    /// Finds out what the chosen pieces need and who uses them, and takes along what only
    /// they use.
    pub async fn read(
        &mut self,
        server: &Server,
        signs: &Signs,
        uri: &Uri,
        files: &impl Files,
    ) -> Result<(), String> {
        let words = words(server, signs, (uri, &self.from.text), false).await?;
        loop {
            let new = self.chosen.iter().copied();
            let new: Vec<_> = new
                .filter(|index| !self.needs.contains_key(index))
                .collect();
            for index in new {
                self.read_needs(index, &words, server, uri, files).await?;
            }
            let mut wanted = self.left_behind();
            wanted.extend(&self.chosen);
            wanted.retain(|index| !self.uses.contains_key(index));
            for index in wanted {
                self.read_uses(index, server, uri, files).await?;
            }
            if !self.take_helpers() {
                return Ok(());
            }
        }
    }

    async fn read_needs(
        &mut self,
        index: usize,
        words: &[Word],
        server: &Server,
        uri: &Uri,
        files: &impl Files,
    ) -> Result<(), String> {
        let piece = &self.pieces[index];
        let inside = |word: &&Word| {
            piece.range.start <= word.bytes.start && word.bytes.end <= piece.range.end
        };
        let lines = Lines::new(&self.from.text);
        let mut needs: Vec<Need> = Vec::new();
        let mut asked = Vec::new();
        for word in words.iter().filter(inside) {
            let place = || {
                let document = TextDocumentIdentifier::new(uri.clone());
                TextDocumentPositionParams::new(document, word.place)
            };
            let declared = server.request::<GotoDeclaration>(GotoDeclarationParams {
                text_document_position_params: place(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
            let hover = server.request::<HoverRequest>(HoverParams {
                text_document_position_params: place(),
                work_done_progress_params: Default::default(),
            });
            asked.push((word, declared, hover));
        }
        for (word, declared, hover) in asked {
            let declared = declared.get().await.map_err(|error| error.to_string())?;
            let name = self.from.text[word.bytes.clone()].to_owned();
            let mut origin = Origin::Unknown;
            if let Some(place) = first(declared) {
                let path = files.path(&place.uri)?;
                if path == self.from.path {
                    origin = Origin::Here(lines.offset(place.range.start));
                } else if files.is_ours(&path) {
                    origin = Origin::File(path);
                }
            }
            if origin == Origin::Unknown
                && let Some(header) = hover.get().await.ok().flatten().and_then(header)
            {
                origin = Origin::Header(header);
            }
            needs.push(Need {
                name,
                place: word.bytes.start,
                origin,
            });
        }
        self.needs.insert(index, needs);
        Ok(())
    }

    async fn read_uses(
        &mut self,
        index: usize,
        server: &Server,
        uri: &Uri,
        files: &impl Files,
    ) -> Result<(), String> {
        let piece = &self.pieces[index];
        let place = Lines::new(&self.from.text).position(piece.place.start);
        let document = TextDocumentIdentifier::new(uri.clone());
        let found = server.request::<References>(ReferenceParams {
            text_document_position: TextDocumentPositionParams::new(document, place),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: true,
            },
        });
        let found = found.get().await.map_err(|error| error.to_string())?;
        let mut uses: Vec<Use> = Vec::new();
        let mut last: Option<(PathBuf, String)> = None;
        for place in found.unwrap_or_default() {
            let path = files.path(&place.uri)?;
            if last.as_ref().is_none_or(|(known, _)| *known != path) {
                let text = match path == self.from.path {
                    true => Some(self.from.text.clone()),
                    false => files.text(&path),
                };
                let text = text.ok_or_else(|| {
                    t!(
                        "“{name}” is used in {path}, which can't be read.",
                        name = piece.name,
                        path = path.display()
                    )
                })?;
                last = Some((path.clone(), text));
            }
            let Some((_, text)) = &last else { continue };
            let lines = Lines::new(text);
            uses.push(Use {
                path,
                range: lines.offset(place.range.start)..lines.offset(place.range.end),
            });
        }
        // clangd always knows at least the place itself. Without it, it didn't understand
        // the question, and everything else would be a guess.
        if uses.is_empty() && piece.kind != Kind::Macro {
            return Err(t!(
                "clangd doesn't know who uses “{name}”, so nothing was changed.",
                name = piece.name
            ));
        }
        self.uses.insert(index, uses);
        Ok(())
    }
}

/// The names in a file that are known outside of a function. `members` adds those that
/// belong to a class.
pub(crate) async fn words(
    server: &Server,
    signs: &Signs,
    (uri, text): (&Uri, &str),
    members: bool,
) -> Result<Vec<Word>, String> {
    let wanted = if members { signs.seen } else { signs.outer };
    if signs.outer == 0 {
        return Err(t("This clangd is too old for this.").into());
    }
    let answer = server.request::<SemanticTokensFullRequest>(SemanticTokensParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let answer = answer.get().await.map_err(|error| error.to_string())?;
    let Some(SemanticTokensResult::Tokens(tokens)) = answer else {
        return Err(t("clangd didn't explain this file.").into());
    };
    let lines = Lines::new(text);
    let mut at = Position::default();
    let mut words = Vec::new();
    for token in tokens.data {
        if token.delta_line > 0 {
            at = Position::new(at.line + token.delta_line, 0);
        }
        at.character += token.delta_start;
        let is_name = signs.is_name.get(token.token_type as usize) == Some(&true);
        if is_name && token.token_modifiers_bitset & wanted != 0 {
            let end = Position::new(at.line, at.character + token.length);
            words.push(Word {
                place: at,
                bytes: lines.offset(at)..lines.offset(end),
            });
        }
    }
    Ok(words)
}

pub(crate) fn first(answer: Option<GotoDefinitionResponse>) -> Option<Location> {
    match answer? {
        GotoDefinitionResponse::Scalar(place) => Some(place),
        GotoDefinitionResponse::Array(places) => places.into_iter().next(),
        GotoDefinitionResponse::Link(links) => links
            .into_iter()
            .next()
            .map(|link| Location::new(link.target_uri, link.target_selection_range)),
    }
}

/// The header that has a name, as clangd shows it.
pub(crate) fn header(hover: lsp_types::Hover) -> Option<String> {
    let HoverContents::Markup(text) = hover.contents else {
        return None;
    };
    let mut lines = text.value.lines();
    let line = lines.find_map(|line| line.trim().strip_prefix("provided by "))?;
    let name = line.trim().trim_matches('`');
    let is_name = name.starts_with(['<', '"']) && name.len() > 2;
    is_name.then(|| name.to_owned())
}
