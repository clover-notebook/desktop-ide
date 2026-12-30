//! Writing in one folder with other people. `clover-together` has the connection and the
//! shared files. This knows how they relate to the folder on this disk, and what the
//! window shows about the others. `workbench/together.rs` brings changes to the editors
//! and the disk, and takes them from there.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use async_channel::Receiver;
use clover_cells::file::Mode;
use clover_settings::themes::Color;
use clover_together::RELAY;
use clover_together::files::{Cell, Content, File, Files, new_id};
use clover_together::folder;
use clover_together::guest::{Ending, Guest, Phase};
use clover_together::host::{Asking, Host};
use clover_together::link::Invitation;
use clover_together::messages::{Member, Place, Role};
use clover_together::wire::News;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use crate::look::{Look, c, look, u, zoom};
use crate::notebook::CellText;
use crate::places;
use crate::widgets::{in_language, medium};

/// How long the name of someone stays beside their cursor.
const NAMED: Duration = Duration::from_millis(2400);
const FADES: Duration = Duration::from_millis(250);
/// A question that just appeared doesn't take a click that was meant for something else.
const SETTLES: Duration = Duration::from_millis(600);

enum Session {
    Host(Box<Host>),
    Guest(Box<Guest>),
}

/// What the window shows. Only a change of it is worth drawing something.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// Only for whoever shares.
    pub link: Option<String>,
    pub is_connected: bool,
    /// Only for whoever joins.
    pub phase: Option<Phase>,
    pub code: Option<String>,
    pub members: Vec<Member>,
    pub me: u32,
    pub asking: Vec<Asking>,
    pub is_closed: bool,
    /// The files where the others are.
    pub at: BTreeMap<u32, String>,
}

/// Someone else's folder that is open here.
pub struct Visit {
    pub root: PathBuf,
    /// Who shares it.
    pub person: String,
    /// What was open before.
    pub before: Option<PathBuf>,
    /// Its files are still being written for the first time.
    pub is_coming: bool,
    /// Once it is over.
    pub ending: Option<Ending>,
}

/// What of the folder to read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Again {
    Files(BTreeSet<String>),
    Everything,
}

/// How the shared files relate to those on this disk. Each file is known by its id, and
/// `names` says where it is here.
#[derive(Default)]
pub struct Here {
    pub names: HashMap<String, String>,
    /// The ids of the cells of an open notebook, by the numbers that they have there.
    cells: HashMap<String, (EntityId, HashMap<u64, String>)>,
    /// Closed files that others changed and that still have to be written.
    pub unwritten: BTreeSet<String>,
    pub writing: BTreeSet<String>,
    pub last_change: Option<Instant>,
    /// Those that couldn't be written.
    pub failed: BTreeSet<String>,
    /// Those that wait for a name of their own.
    pub held: BTreeSet<String>,
    pub folders: BTreeSet<String>,
    pub left_out: BTreeSet<String>,
    pub again: Option<Again>,
    pub is_reading: bool,
    /// The names that changed since the reading began, so that it has old news of them.
    pub touched: HashSet<String>,
}

impl Here {
    pub fn id_of(&self, name: &str) -> Option<&str> {
        let mut names = self.names.iter();
        let found = names.find(|(_, known)| *known == name);
        found.map(|(id, _)| id.as_str())
    }

    /// Whether another file has this name. Windows and Macs don't tell large letters from
    /// small ones.
    pub fn is_taken(&self, name: &str, id: &str) -> bool {
        let name = name.to_lowercase();
        let mut names = self.names.iter();
        names.any(|(other, known)| other != id && known.to_lowercase() == name)
    }

    pub fn wants_again(&mut self, more: Again) {
        self.again = Some(match (self.again.take(), more) {
            (Some(Again::Files(mut files)), Again::Files(more)) => {
                files.extend(more);
                Again::Files(files)
            }
            (None, more) => more,
            _ => Again::Everything,
        });
    }

    /// Whether the disk lags behind for this name, so that it says nothing about it.
    pub fn is_behind(&self, name: &str) -> bool {
        let is = |id: &String| self.names.get(id).is_some_and(|it| it == name);
        self.touched.contains(name)
            || self.unwritten.iter().any(is)
            || self.writing.iter().any(is)
            || self.failed.iter().any(is)
    }

    pub fn forget(&mut self, id: &str) -> Option<String> {
        self.cells.remove(id);
        for ids in [&mut self.unwritten, &mut self.failed, &mut self.held] {
            ids.remove(id);
        }
        let name = self.names.remove(id)?;
        self.touched.insert(name.clone());
        Some(name)
    }

    /// The content of an open notebook, whose cells keep the ids that they have.
    pub fn cells_of(
        &mut self,
        id: &str,
        view: EntityId,
        cells: Vec<CellText>,
        mode: Mode,
        language: Option<String>,
        known: Option<&File>,
    ) -> Content {
        let mut ids = match self.cells.remove(id) {
            Some((of, ids)) if of == view => ids,
            _ => HashMap::new(),
        };
        let numbers: Vec<u64> = cells.iter().map(|cell| cell.id).collect();
        let cells = cells.into_iter().map(|cell| Cell {
            id: ids.remove(&cell.id).unwrap_or_default(),
            kind: cell.kind,
            source: cell.source,
        });
        let mut content = Content::Notebook {
            cells: cells.collect(),
            mode,
            language,
        };
        let now = with_ids(&mut content, known);
        let ids = numbers.into_iter().zip(now).collect();
        self.cells.insert(id.to_owned(), (view, ids));
        content
    }

    pub fn has_cells(&self, id: &str, view: EntityId) -> bool {
        self.cells.get(id).is_some_and(|(of, _)| *of == view)
    }

    pub fn note_cells(&mut self, id: &str, view: EntityId, ids: HashMap<u64, String>) {
        self.cells.insert(id.to_owned(), (view, ids));
    }

    /// The number that a cell has in the notebook here.
    pub fn number_of(&self, id: &str, cell: &str) -> Option<u64> {
        let (_, ids) = self.cells.get(id)?;
        let found = ids.iter().find(|(_, id)| *id == cell);
        found.map(|(number, _)| *number)
    }

    pub fn id_of_cell(&self, id: &str, number: u64) -> Option<&str> {
        self.cells.get(id)?.1.get(&number).map(String::as_str)
    }
}

/// Gives cells without an id one: the one that they had, if they were read again, or a new
/// one. Answers with all of them.
fn with_ids(content: &mut Content, known: Option<&File>) -> Vec<String> {
    let mut again = File {
        name: String::new(),
        content: content.clone(),
        format: Default::default(),
    };
    if let Some(known) = known {
        folder::keep_ids(&mut again, known);
    }
    let (Content::Notebook { cells, .. }, Content::Notebook { cells: old, .. }) =
        (content, again.content)
    else {
        return Vec::new();
    };
    let mut used: HashSet<String> = cells.iter().map(|cell| cell.id.clone()).collect();
    for (cell, old) in cells.iter_mut().zip(old) {
        if cell.id.is_empty() {
            let is_free = !old.id.is_empty() && used.insert(old.id.clone());
            cell.id = if is_free { old.id } else { new_id() };
        }
    }
    cells.iter().map(|cell| cell.id.clone()).collect()
}

#[derive(Default)]
pub struct Together {
    session: Option<Session>,
    news: Option<Receiver<News>>,
    pub running: Option<Task<()>>,
    /// The folder that is shared, or the copy of someone else's.
    pub root: Option<PathBuf>,
    seen: Seen,
    pub visit: Option<Visit>,
    /// The files are still being read.
    pub is_starting: bool,
    pub problem: Option<String>,
    /// What stays only here.
    pub left_out: BTreeSet<String>,
    /// The last link, to try it again.
    pub invitation: Option<Invitation>,
    /// Why joining didn't work.
    pub refusal: Option<Ending>,
    /// Who is asking first, and since when.
    asked: Option<(u32, Instant)>,
    /// Where the others are, and since when.
    places: HashMap<u32, (Place, Instant)>,
    /// Cursors have to be found again.
    pub is_moved: bool,
    /// Where the own cursor was last.
    pub own: Option<(String, Option<String>, usize, usize)>,
    /// Who changed how the project is built, while nobody here looked at it yet.
    pub built_by: Option<(String, String)>,
}

/// Where people meet. In a build for development it can be another relay, to try
/// things with.
pub fn relay() -> Option<String> {
    let other = std::env::var("CLOVER_RELAY").ok();
    let other = other.filter(|_| cfg!(debug_assertions));
    other.or_else(|| RELAY.map(str::to_owned))
}

/// Where the copies of other people's folders are.
pub fn visits() -> PathBuf {
    places::data().join("visits")
}

pub fn is_visit(path: &Path) -> bool {
    path.starts_with(visits())
}

impl Together {
    pub fn share(&mut self, root: PathBuf, files: Files, name: &str) {
        let (host, news) = Host::new(&relay().unwrap_or_default(), files, name);
        self.begin(Session::Host(Box::new(host)), news);
        self.root = Some(root);
        self.is_starting = false;
    }

    pub fn join(&mut self, invitation: Invitation, name: &str) {
        self.invitation = Some(invitation.clone());
        let (guest, news) = Guest::new(&relay().unwrap_or_default(), invitation, name);
        self.begin(Session::Guest(Box::new(guest)), news);
    }

    fn begin(&mut self, session: Session, news: Receiver<News>) {
        self.stop();
        (self.session, self.news) = (Some(session), Some(news));
        self.is_moved = true;
    }

    /// Tells the others and forgets everything but the visit.
    pub fn stop(&mut self) {
        match &mut self.session {
            Some(Session::Host(host)) => host.stop(),
            Some(Session::Guest(guest)) => guest.stop(),
            None => {}
        }
        *self = Self {
            visit: self.visit.take(),
            invitation: self.invitation.take(),
            is_moved: true,
            ..Self::default()
        };
    }

    pub fn is_on(&self) -> bool {
        self.session.is_some()
    }

    pub fn is_host(&self) -> bool {
        matches!(self.session, Some(Session::Host(_)))
    }

    pub fn is_guest(&self) -> bool {
        matches!(self.session, Some(Session::Guest(_)))
    }

    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    pub fn files(&self) -> Option<&Files> {
        match self.session.as_ref()? {
            Session::Host(host) => Some(&host.files),
            Session::Guest(guest) => Some(&guest.files),
        }
    }

    pub fn files_mut(&mut self) -> Option<&mut Files> {
        match self.session.as_mut()? {
            Session::Host(host) => Some(&mut host.files),
            Session::Guest(guest) => Some(&mut guest.files),
        }
    }

    /// Whether own changes count.
    pub fn may_write(&self) -> bool {
        match &self.session {
            Some(Session::Host(_)) => true,
            Some(Session::Guest(guest)) => guest.phase() == Phase::In && guest.can_edit(),
            None => false,
        }
    }

    /// Whether someone is in who may only look.
    pub fn only_looks(&self) -> bool {
        match &self.session {
            Some(Session::Guest(guest)) => guest.phase() == Phase::In && !guest.can_edit(),
            _ => false,
        }
    }

    /// Takes everything that came since the last time. Says whether files changed.
    pub fn hear(&mut self) -> bool {
        let mut has_files = false;
        while let Some(news) = self.news.as_ref().and_then(|news| news.try_recv().ok()) {
            has_files |= match &mut self.session {
                Some(Session::Host(host)) => host.hear(news).files,
                Some(Session::Guest(guest)) => guest.hear(news).files,
                None => false,
            };
        }
        self.is_moved |= has_files;
        has_files
    }

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        match &mut self.session {
            Some(Session::Host(host)) => host.tick(now),
            Some(Session::Guest(guest)) => guest.tick(now),
            None => {}
        }
        let places = self.places_now();
        self.places
            .retain(|id, _| places.iter().any(|(other, _)| other == id));
        for (id, place) in places {
            if self.places.get(&id).is_none_or(|(old, _)| *old != place) {
                self.places.insert(id, (place, now));
                self.is_moved = true;
            }
        }
        self.look_again(cx);
    }

    fn places_now(&self) -> Vec<(u32, Place)> {
        match &self.session {
            Some(Session::Host(host)) => host.places(),
            Some(Session::Guest(guest)) => guest.places(),
            None => Vec::new(),
        }
    }

    pub fn place_of(&self, person: u32) -> Option<&Place> {
        self.places.get(&person).map(|(place, _)| place)
    }

    /// Notices what the window shows.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        let mut seen = match &self.session {
            Some(Session::Host(host)) => Seen {
                link: Some(host.link()),
                is_connected: host.is_connected(),
                members: host.members(),
                asking: host.asking().to_vec(),
                is_closed: host.is_closed(),
                ..Seen::default()
            },
            Some(Session::Guest(guest)) => Seen {
                is_connected: guest.is_connected(),
                phase: Some(guest.phase()),
                code: guest.code().map(str::to_owned),
                members: guest.members().to_vec(),
                me: guest.me().unwrap_or(u32::MAX),
                ..Seen::default()
            },
            None => Seen::default(),
        };
        let known = self.files().map(Files::known);
        let files = self
            .places
            .iter()
            .filter_map(|(id, (place, _))| Some((*id, known?.get(&place.file)?.name.clone())));
        seen.at = files.collect();
        let first = seen.asking.first().map(|asking| asking.connection);
        if self.asked.map(|(asked, _)| asked) != first {
            self.asked = first.map(|asking| (asking, Instant::now()));
        }
        if self.seen != seen {
            self.seen = seen;
            cx.notify();
        }
    }

    /// Whether the question about this person was there long enough to be read.
    pub fn is_settled(&self, connection: u32) -> bool {
        self.asked
            .is_some_and(|(asked, since)| asked == connection && since.elapsed() > SETTLES)
    }

    /// Something that only the host decides.
    pub fn decide(&mut self, act: impl FnOnce(&mut Host), cx: &mut Context<Self>) {
        if let Some(Session::Host(host)) = &mut self.session {
            act(host);
            self.look_again(cx);
        }
    }

    pub fn move_to(&mut self, place: Option<Place>) {
        match &mut self.session {
            Some(Session::Host(host)) => host.move_to(place),
            Some(Session::Guest(guest)) => guest.move_to(place),
            None => {}
        }
    }

    /// Sends what was put into the files.
    pub fn changed(&mut self) {
        self.is_moved = true;
        match &mut self.session {
            Some(Session::Host(host)) => host.changed(),
            Some(Session::Guest(guest)) => guest.changed(),
            None => {}
        }
    }

    /// The cursors of the others: the file, the cell and what is drawn there.
    pub fn cursors(&self) -> Vec<(String, Option<String>, Caret)> {
        let Some(files) = self.files() else {
            return Vec::new();
        };
        let members = self.seen.members.iter().filter(|member| !member.away);
        let cursors = members.filter_map(|member| {
            let (place, since) = self.places.get(&member.id)?;
            let (anchor, head) = files.find(place)?;
            let caret = Caret {
                anchor,
                head,
                name: member.name.clone().into(),
                color: member.color,
                since: *since,
            };
            Some((place.file.clone(), place.cell.clone(), caret))
        });
        cursors.collect()
    }
}

/// The cursor of someone else, or what they selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Caret {
    pub anchor: usize,
    pub head: usize,
    pub name: SharedString,
    pub color: usize,
    /// Its name shows for a moment after it moved.
    pub since: Instant,
}

impl Caret {
    /// How visible its name is.
    fn name_share(&self) -> f32 {
        let over = self.since.elapsed().saturating_sub(NAMED);
        1. - (over.as_secs_f32() / FADES.as_secs_f32()).min(1.)
    }
}

/// What is drawn in each editor.
#[derive(Default)]
pub struct Carets {
    of: HashMap<EntityId, (WeakEntity<EditorState>, Vec<Caret>)>,
}

impl Global for Carets {}

impl Carets {
    /// Shows these from now on, and draws only the editors where something changed.
    pub fn show(all: Vec<(Entity<EditorState>, Caret)>, cx: &mut App) {
        let mut of: HashMap<EntityId, (WeakEntity<EditorState>, Vec<Caret>)> = HashMap::new();
        for (editor, caret) in all {
            let entry = of.entry(editor.entity_id());
            let (_, carets) = entry.or_insert_with(|| (editor.downgrade(), Vec::new()));
            carets.push(caret);
        }
        let old = std::mem::take(&mut cx.default_global::<Self>().of);
        let mut changed = Vec::new();
        for (id, (editor, carets)) in &of {
            if old.get(id).is_none_or(|(_, old)| old != carets) {
                changed.push(editor.clone());
            }
        }
        let gone = old.into_iter().filter(|(id, _)| !of.contains_key(id));
        changed.extend(gone.map(|(_, (editor, _))| editor));
        cx.default_global::<Self>().of = of;
        for editor in changed {
            let _ = editor.update(cx, |_, cx| cx.notify());
        }
    }

    /// Draws those once more whose name starts to fade.
    pub fn let_names_fade(cx: &mut App) {
        let Some(carets) = cx.try_global::<Self>() else {
            return;
        };
        let fades = |caret: &Caret| {
            let share = caret.name_share();
            share > 0. && share < 1.
        };
        let fading = carets.of.values().filter(|(_, all)| all.iter().any(fades));
        let fading: Vec<_> = fading.map(|(editor, _)| editor.clone()).collect();
        for editor in fading {
            let _ = editor.update(cx, |_, cx| cx.notify());
        }
    }
}

/// The color of a person, from those that the theme has for code.
pub fn color_of(look: &Look, color: usize) -> Color {
    let colors = [
        look.accent,
        look.type_,
        look.number,
        look.keyword,
        look.meta,
        look.string,
        look.bad,
        look.doc_comment,
    ];
    colors[color % colors.len()]
}

/// A circle with the first letters of someone's name.
pub fn face(member: &Member, size: f32, cx: &App) -> Div {
    let look = look(cx);
    let words = member.name.split_whitespace();
    let letters: String = words
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect();
    let color = c(color_of(look, member.color));
    in_language(div())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(size))
        .rounded_full()
        .bg(if member.away {
            color.opacity(0.4)
        } else {
            color
        })
        .text_size(u(size * 0.42))
        .font_weight(medium())
        .text_color(c(look.bg))
        .child(letters.to_uppercase())
}

/// Draws the cursors of the others over an editor.
pub fn around(view: AnyElement, editor: &Entity<EditorState>, cx: &App) -> AnyElement {
    let carets = cx.try_global::<Carets>();
    let carets = carets.and_then(|carets| carets.of.get(&editor.entity_id()));
    let Some((_, carets)) = carets.cloned() else {
        return view;
    };
    let editor = editor.clone();
    // After the editor, because only then it is known where its letters are.
    let over = canvas(
        |_, _, _| (),
        move |frame, (), window, cx| paint(&carets, &editor, frame, window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .size_full()
        .child(view)
        .child(over)
        .into_any_element()
}

fn paint(
    carets: &[Caret],
    editor: &Entity<EditorState>,
    frame: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let look = look(cx).clone();
    let scale = zoom(cx);
    let state = editor.read(cx);
    let mut inner = frame;
    let edge = state.text_origin_offset().unwrap_or_default();
    // A cursor at the start of a line is half beside it.
    inner.origin.x += edge - px(1.);
    inner.size.width -= edge - px(1.);
    let most = state.text().len();
    let mut quads = Vec::new();
    let mut names = Vec::new();
    for caret in carets {
        let color = c(color_of(&look, caret.color));
        let (anchor, head) = (caret.anchor.min(most), caret.head.min(most));
        for range in lines_of(state, anchor.min(head)..anchor.max(head)) {
            let place = state.range_to_bounds(&range);
            quads.extend(place.map(|place| fill(place, color.opacity(0.24))));
        }
        let Some(mut place) = state.range_to_bounds(&(head..head)) else {
            continue;
        };
        place.origin.x -= px(1.);
        place.size.width = px(2.);
        quads.push(fill(place, color));
        let share = caret.name_share();
        if share > 0. {
            names.push((caret.name.clone(), place, color, share));
        }
        if share > 0. && share < 1. {
            window.request_animation_frame();
        }
    }
    window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
        for quad in quads {
            window.paint_quad(quad);
        }
    });
    window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
        for (name, place, color, share) in names {
            let run = TextRun {
                len: name.len(),
                font: window.text_style().font(),
                color: c(look.bg).opacity(share),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let system = window.text_system().clone();
            let shaped = system.shape_line(name, px(11. * scale), &[run], None);
            let high = px(17. * scale);
            let size = size(shaped.width + px(10. * scale), high);
            // Above the line, or below it where nothing is above.
            let top = match place.top() - high < frame.top() {
                true => place.bottom(),
                false => place.top() - high,
            };
            let left = place.left().min(frame.right() - size.width);
            let label = Bounds::new(point(left, top), size);
            window.paint_quad(fill(label, color.opacity(share)).corner_radii(px(4. * scale)));
            let origin = point(left + px(5. * scale), top);
            let _ = shaped.paint(origin, high, TextAlign::Left, None, window, cx);
        }
    });
}

/// The part of each visible line that a selection covers.
fn lines_of(
    state: &EditorState,
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = std::ops::Range<usize>> {
    use gpui_kit::component::input::RopeExt;
    let text = state.text();
    let row = |at: usize| text.offset_to_position(at).line as usize;
    let rows = match range.is_empty() {
        true => 0..0,
        false => row(range.start)..row(range.end) + 1,
    };
    let seen = state.visible_row_range().unwrap_or(0..0);
    let rows = rows.start.max(seen.start)..rows.end.min(seen.end + 1);
    rows.filter_map(move |row| {
        let start = text.line_start_offset(row);
        let end = start + text.line_len(row);
        let part = range.start.max(start)..range.end.min(end);
        (part.start < part.end).then_some(part)
    })
}

/// What someone may do, for a menu.
pub fn role_words(role: Role) -> &'static str {
    match role {
        Role::Edit => clover_words::t("Can edit"),
        Role::View => clover_words::t("Can only look"),
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_cells::file::Kind;

    use super::*;

    fn cell(id: &str, source: &str) -> Cell {
        Cell {
            id: id.into(),
            kind: Kind::Code,
            source: source.into(),
        }
    }

    fn notebook(cells: Vec<Cell>) -> Content {
        Content::Notebook {
            cells,
            mode: Mode::Free,
            language: None,
        }
    }

    #[test]
    fn cells_keep_their_ids() {
        let known = File {
            name: "a.ccnb".into(),
            content: notebook(vec![cell("a", "1"), cell("b", "2"), cell("c", "3")]),
            format: Default::default(),
        };
        // The first is still known, the second was read again and the third is new.
        let mut now = notebook(vec![cell("a", "1"), cell("", "2"), cell("", "new")]);
        let ids = with_ids(&mut now, Some(&known));
        assert_eq!(ids[..2], ["a", "b"]);
        assert!(!ids[2].is_empty());
        // A copy never gets the id of the cell that it was made from.
        let mut now = notebook(vec![cell("a", "1"), cell("", "1")]);
        let ids = with_ids(&mut now, Some(&known));
        assert!(ids[0] == "a" && ids[1] != "a");
    }

    #[test]
    fn knows_when_the_disk_lags_behind() {
        let mut here = Here::default();
        here.names.insert("a".into(), "src/A.c".into());
        assert!(here.is_taken("SRC/a.c", "b") && !here.is_taken("src/a.c", "a"));
        assert!(!here.is_behind("src/A.c"));
        here.unwritten.insert("a".into());
        assert!(here.is_behind("src/A.c"));
        here.wants_again(Again::Files(["x".into()].into()));
        here.wants_again(Again::Files(["y".into()].into()));
        assert_eq!(
            here.again,
            Some(Again::Files(["x".into(), "y".into()].into()))
        );
        here.wants_again(Again::Everything);
        assert_eq!(here.again, Some(Again::Everything));
        assert_eq!(here.forget("a").as_deref(), Some("src/A.c"));
        assert!(here.is_behind("src/A.c") && here.unwritten.is_empty());
    }
}
