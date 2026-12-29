//! What clangd knows about who calls whom and which types come from which.

use std::collections::BTreeMap;
use std::rc::Rc;

use clover_language::hierarchy::body;
use clover_language::lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyPrepareParams, DocumentSymbolParams, Location, Position, SemanticTokensParams,
    SemanticTokensResult, TextDocumentIdentifier, TextDocumentPositionParams, TypeHierarchyItem,
    TypeHierarchyPrepareParams, TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, Uri,
    request,
};
use clover_language::outline::{self, kind_of};
use clover_language::server::{Failure, Server};
use clover_language::{clangd, hierarchy::Signs};
use clover_words::t;
use clover_workspace::text;
use gpui_kit::*;

use super::{Asked, Code, LARGEST, Sheets, ask_definition_at, definitions};
use crate::hierarchy::{Direction, Found, Target};
use crate::notebook::cell_of;

/// A function with more calls than this is a list that nobody reads to its end.
const MOST_CALLS: usize = 200;

type Answer = Result<Vec<Found>, String>;

/// The function at a place, if there is one.
pub async fn function_at(
    server: &Server,
    place: TextDocumentPositionParams,
) -> Result<Option<CallHierarchyItem>, Failure> {
    let params = CallHierarchyPrepareParams {
        text_document_position_params: place,
        work_done_progress_params: Default::default(),
    };
    let answer = server.request::<request::CallHierarchyPrepare>(params);
    Ok(answer.get().await?.unwrap_or_default().into_iter().next())
}

pub async fn type_at(asked: &Asked) -> Result<Option<TypeHierarchyItem>, Failure> {
    let params = TypeHierarchyPrepareParams {
        text_document_position_params: asked.place(),
        work_done_progress_params: Default::default(),
    };
    let answer = asked
        .server
        .request::<request::TypeHierarchyPrepare>(params);
    Ok(answer.get().await?.unwrap_or_default().into_iter().next())
}

pub fn function(item: CallHierarchyItem, sheets: &Sheets) -> Found {
    let place = Location::new(item.uri.clone(), item.selection_range);
    Found {
        name: full_name(&item.name, item.detail.as_deref()),
        kind: Some(kind_of(item.kind)),
        place: known_place(place, sheets),
        times: 1,
        target: Some(Target::Function(Box::new(item))),
    }
}

pub fn type_(item: TypeHierarchyItem, sheets: &Sheets) -> Found {
    let place = Location::new(item.uri.clone(), item.selection_range);
    Found {
        name: full_name(&item.name, item.detail.as_deref()),
        kind: Some(kind_of(item.kind)),
        place: known_place(place, sheets),
        times: 1,
        target: Some(Target::Type(Box::new(item))),
    }
}

/// Newer versions of clangd also say what a name belongs to.
fn full_name(name: &str, detail: Option<&str>) -> String {
    let full = detail.filter(|detail| detail.ends_with(name) && !detail.contains(' '));
    full.unwrap_or(name).to_owned()
}

pub fn known_place(place: Location, sheets: &Sheets) -> Option<(std::path::PathBuf, Position)> {
    let place = sheets.location(place)?;
    Some((clangd::path(&place.uri)?, place.range.start))
}

impl Code {
    pub fn related(
        &mut self,
        target: &Target,
        direction: Direction,
        cx: &mut Context<Self>,
    ) -> Task<Answer> {
        let Some(server) = self.server.clone() else {
            return Task::ready(Err(t("clangd isn't running.").to_owned()));
        };
        self.send_all(cx);
        let sheets = self.sheets();
        let failed = |error: Failure| error.to_string();
        match (target.clone(), direction) {
            (Target::File(_), _) => Task::ready(Ok(Vec::new())),
            (Target::Function(item), Direction::Up) => {
                let params = CallHierarchyIncomingCallsParams {
                    item: *item,
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                };
                let answer = server.request::<request::CallHierarchyIncomingCalls>(params);
                cx.background_executor().spawn(async move {
                    let calls = answer.get().await.map_err(failed)?.unwrap_or_default();
                    let calls = calls.into_iter();
                    Ok(calls.flat_map(|call| callers(call, &sheets)).collect())
                })
            }
            (Target::Function(item), Direction::Down) => cx.spawn(async move |this, cx| {
                called(this, server, item.uri, item.selection_range.start, cx).await
            }),
            (Target::Type(item), _) => {
                let item = *item;
                let answer = if direction == Direction::Up {
                    let params = TypeHierarchySupertypesParams {
                        item,
                        work_done_progress_params: Default::default(),
                        partial_result_params: Default::default(),
                    };
                    let answer = server.request::<request::TypeHierarchySupertypes>(params);
                    cx.background_executor().spawn(answer.get())
                } else {
                    let params = TypeHierarchySubtypesParams {
                        item,
                        work_done_progress_params: Default::default(),
                        partial_result_params: Default::default(),
                    };
                    let answer = server.request::<request::TypeHierarchySubtypes>(params);
                    cx.background_executor().spawn(answer.get())
                };
                cx.background_executor().spawn(async move {
                    let types = answer.await.map_err(failed)?.unwrap_or_default();
                    Ok(types.into_iter().map(|it| type_(it, &sheets)).collect())
                })
            }
        }
    }

    /// clangd only explains the words of files that it was shown. Says whether this one
    /// is only there for now.
    pub(super) fn show_for_now(&mut self, uri: &Uri) -> bool {
        let Some(path) = clangd::path(uri) else {
            return false;
        };
        let is_open = self.open.values().any(|open| open.place == path);
        if is_open || self.kept.contains_key(&path) {
            return false;
        }
        let source = std::fs::read(&path).ok();
        let source = source.and_then(|bytes| Some(text::decode(&bytes)?.source));
        let Some(source) = source.filter(|source| source.len() <= LARGEST) else {
            return false;
        };
        self.keep(path, source);
        true
    }
}

/// Shows the calls, because these are what someone wants to see.
fn callers(call: CallHierarchyIncomingCall, sheets: &Sheets) -> Vec<Found> {
    let uri = call.from.uri.clone();
    let places = call.from_ranges.iter();
    let places = places.filter_map(|range| known_place(Location::new(uri.clone(), *range), sheets));
    let places: Vec<_> = places.collect();
    let found = function(call.from, sheets);
    if found.place.is_some() {
        let times = places.len();
        let first = places.into_iter().next();
        let place = first.map(|place| Found {
            place: Some(place),
            times,
            ..found
        });
        return place.into_iter().collect();
    }
    // The function around the cells of a notebook is none of its own, so each cell
    // counts as one.
    let mut cells: BTreeMap<usize, Found> = BTreeMap::new();
    for place in places {
        let Some((_, cell)) = cell_of(&place.0) else {
            continue;
        };
        let known = cells.entry(cell).or_insert_with(|| Found {
            name: t!("Cell {cell}", cell = cell + 1),
            place: Some(place),
            times: 0,
            target: None,
            ..found.clone()
        });
        known.times += 1;
    }
    cells.into_values().collect()
}

async fn called(
    this: WeakEntity<Code>,
    server: Rc<Server>,
    mut uri: Uri,
    mut place: Position,
    cx: &mut AsyncApp,
) -> Answer {
    let gone = |_| t("The window was closed.").to_owned();
    let mut is_second = false;
    loop {
        let (for_now, sheets, signs) = this
            .update(cx, |code, _| {
                (code.show_for_now(&uri), code.sheets(), code.signs.clone())
            })
            .map_err(gone)?;
        let answer = calls_in(&server, &uri, place, &signs, &sheets).await;
        // A header only declares it. What it calls is where it is defined.
        let is_empty = answer.as_ref().is_ok_and(Vec::is_empty);
        let next = if is_empty && !is_second {
            let answer = ask_definition_at(&server, at(&uri, place)).get().await;
            let links = answer
                .ok()
                .map(|answer| definitions(answer, &Sheets::default()));
            links.and_then(|links| links.into_iter().next())
        } else {
            None
        };
        if for_now {
            let path = clangd::path(&uri);
            this.update(cx, |code, _| path.map(|path| code.let_go(&path)))
                .map_err(gone)?;
        }
        let Some(link) = next else {
            return answer.map_err(|error| error.to_string());
        };
        is_second = true;
        (uri, place) = (link.target_uri, link.target_selection_range.start);
    }
}

fn at(uri: &Uri, place: Position) -> TextDocumentPositionParams {
    TextDocumentPositionParams::new(TextDocumentIdentifier::new(uri.clone()), place)
}

/// The functions that the one at this place calls, each once, in their order.
async fn calls_in(
    server: &Server,
    uri: &Uri,
    place: Position,
    signs: &Signs,
    sheets: &Sheets,
) -> Result<Vec<Found>, Failure> {
    let names = server.request::<request::DocumentSymbolRequest>(DocumentSymbolParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let words = server.request::<request::SemanticTokensFullRequest>(SemanticTokensParams {
        text_document: TextDocumentIdentifier::new(uri.clone()),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let names = outline::names(names.get().await?);
    let Some(body) = body(&names, place) else {
        return Ok(Vec::new());
    };
    let Some(SemanticTokensResult::Tokens(words)) = words.get().await? else {
        return Ok(Vec::new());
    };
    let calls = signs.calls(&words, body).into_iter().take(MOST_CALLS);
    // All are asked at once, because clangd answers them from the same reading.
    let asked: Vec<_> = calls
        .map(|call| {
            let params = CallHierarchyPrepareParams {
                text_document_position_params: at(uri, call),
                work_done_progress_params: Default::default(),
            };
            let item = server.request::<request::CallHierarchyPrepare>(params);
            (item, ask_definition_at(server, at(uri, call)))
        })
        .collect();
    let mut found: Vec<Found> = Vec::new();
    for (item, defined) in asked {
        let items = item.get().await?.unwrap_or_default();
        let Some(mut item) = items.into_iter().next() else {
            continue;
        };
        let defined = definitions(defined.get().await?, &Sheets::default());
        if let Some(link) = defined.into_iter().next() {
            (item.uri, item.selection_range) = (link.target_uri, link.target_selection_range);
        }
        let function = function(item, sheets);
        match found.iter_mut().find(|known| known.place == function.place) {
            Some(known) => known.times += 1,
            None => found.push(function),
        }
    }
    Ok(found)
}
