//! Asks clangd where the names in a file come from, to find out which headers it needs.

use std::path::PathBuf;

use lsp_types::request::{GotoDeclaration, GotoDeclarationParams, GotoDefinition, HoverRequest};
use lsp_types::{
    GotoDefinitionParams, HoverParams, TextDocumentIdentifier, TextDocumentPositionParams, Uri,
};

use crate::clangd;
use crate::refactor::moving::{Signs, first, header, words};
use crate::server::Server;

/// A name that belongs to another file.
#[derive(Clone, Debug)]
pub struct Origin {
    pub word: String,
    /// The header that clangd names for it, with its quotes or brackets.
    pub header: Option<String>,
    /// Where it is declared, and where its definition is.
    pub places: Vec<PathBuf>,
}

pub async fn origins(
    server: &Server,
    signs: &Signs,
    uri: &Uri,
    text: &str,
) -> Result<Vec<Origin>, String> {
    let own = clangd::path(uri);
    let mut asked = Vec::new();
    for word in words(server, signs, (uri, text), true).await? {
        let document = TextDocumentIdentifier::new(uri.clone());
        let place = TextDocumentPositionParams::new(document, word.place);
        let declared = server.request::<GotoDeclaration>(GotoDeclarationParams {
            text_document_position_params: place.clone(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
        let defined = server.request::<GotoDefinition>(GotoDefinitionParams {
            text_document_position_params: place.clone(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        });
        let hover = server.request::<HoverRequest>(HoverParams {
            text_document_position_params: place,
            work_done_progress_params: Default::default(),
        });
        asked.push((text[word.bytes].to_owned(), declared, defined, hover));
    }
    let mut found = Vec::new();
    for (word, declared, defined, hover) in asked {
        let declared = declared.get().await.map_err(|error| error.to_string())?;
        let defined = defined.get().await.map_err(|error| error.to_string())?;
        let places = [first(declared), first(defined)].into_iter().flatten();
        let places: Vec<_> = places
            .filter_map(|place| clangd::path(&place.uri))
            .collect();
        let hover = hover.get().await.map_err(|error| error.to_string())?;
        let header = hover.and_then(header);
        if header.is_some() || places.iter().any(|place| Some(place) != own.as_ref()) {
            found.push(Origin {
                word,
                header,
                places,
            });
        }
    }
    Ok(found)
}
