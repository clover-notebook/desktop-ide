//! Moves functions, types and macros to another file, and decides what each file needs
//! afterwards: which `#include` lines, and whether a declaration stays behind.
//!
//! clangd says what every name in the moved code belongs to and who uses what moves.
//! Where a file would lack something afterwards, nothing changes and the person learns
//! what is in the way.

mod layout;
mod read;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

use clover_project::includes::{self, Graph};
use clover_words::t;

use super::{above, code_of, line_end, line_start};
use crate::convert::Lines;
use crate::outline::{Kind, Name};
use layout::{Layout, UNNAMED};
pub use read::{Files, Signs};
pub(crate) use read::{first, header, words};

/// One thing at the outermost level of a file, or directly in a namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub name: String,
    pub kind: Kind,
    detail: String,
    /// Where the name is.
    pub place: Range<usize>,
    /// Without what is before and after it.
    core: Range<usize>,
    /// Whole lines, with the comments above.
    pub range: Range<usize>,
    namespace: Vec<String>,
    /// Something else is on the same line.
    is_crowded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The file that the code is moved from.
    Here(usize),
    File(PathBuf),
    /// A header of the system or a library, as an `#include` line names it.
    Header(String),
    Unknown,
}

/// Something that moved code names.
#[derive(Clone, Debug)]
pub struct Need {
    pub name: String,
    pub place: usize,
    pub origin: Origin,
}

#[derive(Clone, Debug)]
pub struct Use {
    pub path: PathBuf,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct File {
    pub path: PathBuf,
    pub text: String,
    pub is_header: bool,
    pub is_cpp: bool,
}

/// What is known about the code that someone wants to move.
#[derive(Debug, Default)]
pub struct Moving {
    pub from: File,
    pub pieces: Vec<Piece>,
    /// By their number in `pieces`.
    pub chosen: BTreeSet<usize>,
    /// Which of these nobody asked for, but only the others use them.
    pub helpers: BTreeSet<usize>,
    pub needs: BTreeMap<usize, Vec<Need>>,
    pub uses: BTreeMap<usize, Vec<Use>>,
    pub graph: Graph,
    pub include_folders: Vec<PathBuf>,
}

/// The files with their new texts.
pub type Changes = BTreeMap<PathBuf, String>;

/// The things in a file that can move. `names` has its macros too.
pub fn pieces(text: &str, names: &[Name]) -> Vec<Piece> {
    let lines = Lines::new(text);
    let layout = Layout::new(text);
    let bytes = |range: lsp_types::Range| lines.offset(range.start)..lines.offset(range.end);
    let mut around: Vec<(usize, String)> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for name in names {
        around.retain(|(depth, _)| *depth < name.depth);
        if name.kind == Kind::Namespace {
            if around.len() == name.depth {
                let own = match name.is_unnamed {
                    true => UNNAMED,
                    false => &name.name,
                };
                around.push((name.depth, own.to_owned()));
            }
            continue;
        }
        if around.len() < name.depth {
            continue;
        }
        let core = bytes(name.range);
        let end = match name.kind {
            Kind::Macro => {
                let mut end = line_end(text, core.end);
                while text[..end].trim_end().ends_with('\\') && end < text.len() {
                    end = line_end(text, end);
                }
                end
            }
            Kind::Function if text[core.clone()].ends_with('}') => core.end,
            _ if text[core.clone()].ends_with(';') => core.end,
            _ => layout.sign(b';', core.end).map_or(core.end, |at| at + 1),
        };
        let start = line_start(text, core.start);
        let rest = &text[end..line_end(text, end)];
        let is_alone = code_of(rest).is_empty() || name.kind == Kind::Macro;
        // `typedef` can stand before what clangd counts as the type.
        let before = text[start..core.start].split_whitespace();
        let mut before = before.filter(|word| !matches!(*word, "typedef" | "static" | "extern"));
        let is_first = before.next().is_none() || name.kind == Kind::Macro;
        let end = match name.kind {
            Kind::Macro => end,
            _ => line_end(text, end),
        };
        let range = above(text, start)..end;
        let mut is_crowded = !is_alone || !is_first;
        for other in &mut pieces {
            if other.range.start < range.end && range.start < other.range.end {
                other.is_crowded = true;
                is_crowded = true;
            }
        }
        pieces.push(Piece {
            name: name.name.clone(),
            kind: name.kind,
            detail: name.detail.clone(),
            place: bytes(name.place),
            core,
            range,
            namespace: around.iter().map(|(_, name)| name.clone()).collect(),
            is_crowded,
        });
    }
    pieces
}

fn short(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Moving {
    /// The things that a selection reaches, or the one around the cursor.
    pub fn choose(&mut self, selection: &Range<usize>) {
        let is_in = |piece: &Piece| {
            let range = &piece.range;
            match selection.is_empty() {
                true => range.start <= selection.start && selection.start < range.end,
                false => range.start < selection.end && selection.start < range.end,
            }
        };
        let pieces = self.pieces.iter().enumerate();
        let chosen = pieces.filter(|(_, piece)| is_in(piece));
        self.chosen = chosen.map(|(index, _)| index).collect();
        self.add_twins();
    }

    /// Other declarations of the same function in the file.
    pub fn add_twins(&mut self) {
        let twins = self.pieces.iter().enumerate().filter(|(_, piece)| {
            let mut chosen = self.chosen.iter().map(|&index| &self.pieces[index]);
            chosen.any(|other| {
                (&other.name, other.kind, &other.detail, &other.namespace)
                    == (&piece.name, piece.kind, &piece.detail, &piece.namespace)
            })
        });
        let twins: Vec<_> = twins.map(|(index, _)| index).collect();
        self.chosen.extend(twins);
    }

    fn piece_at(&self, at: usize) -> Option<usize> {
        let mut pieces = self.pieces.iter();
        pieces.position(|piece| piece.range.contains(&at))
    }

    /// What stays in the file although moved code names it.
    pub fn left_behind(&self) -> BTreeSet<usize> {
        let needs = self.chosen.iter().filter_map(|index| self.needs.get(index));
        let here = needs.flatten().filter_map(|need| match need.origin {
            Origin::Here(at) => self.piece_at(at),
            _ => None,
        });
        here.filter(|index| !self.chosen.contains(index)).collect()
    }

    /// Takes what only the moved code uses along. Answers whether there was any, whose
    /// own needs aren't known yet.
    pub fn take_helpers(&mut self) -> bool {
        // What a header has can be meant for everyone.
        if self.from.is_header {
            return false;
        }
        let only_used_there = |index: &usize| {
            let Some(uses) = self.uses.get(index) else {
                return false;
            };
            let mut uses = uses.iter();
            uses.all(|it| {
                let piece = self.piece_at(it.range.start);
                it.path == self.from.path
                    && piece.is_some_and(|piece| piece == *index || self.chosen.contains(&piece))
            })
        };
        let helpers = self.left_behind();
        let helpers: Vec<_> = helpers.into_iter().filter(only_used_there).collect();
        let before = self.chosen.clone();
        self.chosen.extend(&helpers);
        self.add_twins();
        let new: Vec<_> = self.chosen.difference(&before).copied().collect();
        self.helpers.extend(&new);
        !new.is_empty()
    }

    /// The names of what moves, first what someone asked for.
    pub fn names(&self) -> (Vec<&str>, Vec<&str>) {
        let names = |are_helpers: bool| {
            let mut names: Vec<&str> = Vec::new();
            for index in &self.chosen {
                let name = self.pieces[*index].name.as_str();
                if self.helpers.contains(index) == are_helpers && !names.contains(&name) {
                    names.push(name);
                }
            }
            names
        };
        (names(false), names(true))
    }

    /// Where the name of the first thing is in the text that it was moved to, from line 1.
    pub fn new_place(&self, text: &str) -> Option<(u32, u32)> {
        let mut asked = self.chosen.difference(&self.helpers);
        let piece = &self.pieces[*asked.next()?];
        // Only what is before the name can change.
        let at = text.find(&self.from.text[piece.place.start..piece.range.end])?;
        let line = text[..at].matches('\n').count() + 1;
        let column = at - line_start(text, at) + 1;
        Some((line as u32, column as u32))
    }

    fn is_chosen_at(&self, at: usize) -> bool {
        let mut chosen = self.chosen.iter();
        chosen.any(|&index| self.pieces[index].range.contains(&at))
    }

    /// The texts of all files afterwards. `header` belongs to a source file `to`, and
    /// gets the declarations that others need. `others` has the files with uses.
    pub fn plan(
        &self,
        to: &File,
        header: Option<&File>,
        others: &HashMap<PathBuf, String>,
    ) -> Result<Changes, String> {
        Plan::new(self, to, header, others)?.finish()
    }
}

/// How a function begins, before its name.
struct Head {
    is_static: bool,
    is_inline: bool,
    is_template: bool,
    is_constant: bool,
}

struct Plan<'a> {
    moving: &'a Moving,
    to: &'a File,
    header: Option<&'a File>,
    others: &'a HashMap<PathBuf, String>,
    layout: Layout<'a>,
    /// What stays in the place of a piece.
    left: BTreeMap<usize, String>,
    /// The new texts of the pieces.
    moved: BTreeMap<usize, String>,
    /// What the header gets.
    declared: Vec<(usize, String)>,
    /// Which file includes what.
    lines: BTreeMap<PathBuf, BTreeSet<Line>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Line {
    /// As it is written, with its signs.
    Written(String),
    File(PathBuf),
}

impl<'a> Plan<'a> {
    fn new(
        moving: &'a Moving,
        to: &'a File,
        header: Option<&'a File>,
        others: &'a HashMap<PathBuf, String>,
    ) -> Result<Self, String> {
        let from = &moving.from;
        if to.path == from.path {
            return Err(t("The code is in this file already.").into());
        }
        if !to.is_header && !from.is_header && to.is_cpp != from.is_cpp {
            return Err(t("One of these files is C and the other C++.").into());
        }
        if moving.chosen.is_empty() {
            return Err(t("There is nothing here that can move.").into());
        }
        let mut plan = Self {
            moving,
            to,
            header: header.filter(|_| !to.is_header),
            others,
            layout: Layout::new(&from.text),
            left: BTreeMap::new(),
            moved: BTreeMap::new(),
            declared: Vec::new(),
            lines: BTreeMap::new(),
        };
        for &index in &moving.chosen {
            plan.check_place(index)?;
            plan.decide(index)?;
        }
        plan.add_needs()?;
        if to.is_header && plan.needs_using() {
            return Err(format!(
                "This code relies on “{}”, which everyone who includes {} would get too. Write names such as “std::” in full first.",
                plan.layout.usings()[0],
                short(&to.path)
            ));
        }
        Ok(plan)
    }

    /// Whether something may only be found because of a `using` line of the file.
    fn needs_using(&self) -> bool {
        let from = &self.moving.from;
        let chosen = self.moving.chosen.iter();
        let mut needs = chosen
            .filter_map(|index| self.moving.needs.get(index))
            .flatten();
        let is_open = |need: &Need| {
            !matches!(need.origin, Origin::Here(_))
                && !from.text[..need.place].trim_end().ends_with("::")
        };
        from.is_cpp && !self.layout.usings().is_empty() && needs.any(is_open)
    }

    fn check_place(&self, index: usize) -> Result<(), String> {
        let piece = &self.moving.pieces[index];
        let name = &piece.name;
        if piece.is_crowded {
            return Err(t!(
                "“{name}” shares a line with something else. Give each its own line first.",
                name
            ));
        }
        if self.layout.is_conditional(piece.core.start) {
            return Err(t!(
                "“{name}” is inside of an “#if”, so it can't move alone.",
                name
            ));
        }
        if self.to.is_header && piece.namespace.iter().any(|name| name == UNNAMED) {
            return Err(t!(
                "“{name}” is in a namespace without a name, which only makes sense in a source file.",
                name
            ));
        }
        // `World::update` belongs to its class, and a word alone says little.
        if name.contains("::") || name.starts_with("operator") {
            return Ok(());
        }
        let uses = self.uses(index).filter(|it| it.path == self.to.path);
        let known: Vec<_> = uses.map(|it| it.range.clone()).collect();
        if Layout::new(&self.to.text).has_other(name, &known) {
            let file = short(&self.to.path);
            return Err(t!(
                "{file} already uses the name “{name}” for something else.",
                file,
                name
            ));
        }
        Ok(())
    }

    fn uses(&self, index: usize) -> impl Iterator<Item = &'a Use> {
        self.moving.uses.get(&index).into_iter().flatten()
    }

    /// Those in code that doesn't move.
    fn outside(&self, index: usize) -> impl Iterator<Item = &'a Use> {
        let moving = self.moving;
        self.uses(index)
            .filter(move |it| it.path != moving.from.path || !moving.is_chosen_at(it.range.start))
    }

    /// Whether something that stays where it is declares it. For `World::update`, that is
    /// always the class.
    fn is_declared(&self, index: usize) -> bool {
        let piece = &self.moving.pieces[index];
        let needs = self.moving.needs.get(&index).into_iter().flatten();
        let mut own = needs.filter(|need| need.place == piece.place.start);
        piece.name.contains("::") || own.any(|need| matches!(need.origin, Origin::File(_)))
    }

    fn head(&self, piece: &Piece) -> Head {
        let mut head = Head {
            is_static: false,
            is_inline: false,
            is_template: false,
            is_constant: false,
        };
        for word in self.layout.words(piece.range.start..piece.place.start) {
            match word {
                "static" => head.is_static = true,
                "inline" => head.is_inline = true,
                "template" => head.is_template = true,
                "constexpr" | "consteval" => head.is_constant = true,
                "const" => head.is_constant |= piece.kind == Kind::Variable,
                _ => {}
            }
        }
        head
    }

    /// Whether it is only the first line of a function, which is written elsewhere.
    fn is_prototype(&self, piece: &Piece) -> bool {
        piece.kind == Kind::Function && !self.moving.from.text[piece.core.clone()].ends_with('}')
    }

    fn decide(&mut self, index: usize) -> Result<(), String> {
        let piece = &self.moving.pieces[index];
        let text = &self.moving.from.text[piece.range.clone()];
        let new = match (self.to.is_header, piece.kind) {
            (true, Kind::Function) => self.function_in_header(index, piece, text)?,
            (true, Kind::Variable) => {
                let head = self.head(piece);
                let is_shared = text.trim_start().starts_with("extern");
                if !(is_shared || head.is_constant || head.is_inline) {
                    return Err(t!(
                        "“{name}” is a variable, and each file that includes {short} would get its own.",
                        name = piece.name,
                        short = short(&self.to.path)
                    ));
                }
                text.to_owned()
            }
            (true, _) => text.to_owned(),
            (false, Kind::Function) => self.function_in_source(index, piece, text)?,
            (false, _) => {
                self.check_nobody_else(index, piece)?;
                text.to_owned()
            }
        };
        if !new.is_empty() {
            self.moved.insert(index, new);
        }
        Ok(())
    }

    fn function_in_header(
        &self,
        index: usize,
        piece: &Piece,
        text: &str,
    ) -> Result<String, String> {
        let head = self.head(piece);
        if self.is_prototype(piece) || head.is_inline || head.is_template || head.is_constant {
            return Ok(text.to_owned());
        }
        if head.is_static && !self.is_declared(index) {
            return Ok(text.replacen("static", "static inline", 1));
        }
        Err(t!(
            "“{name}” is a whole function, which belongs in a source file. If that has a header beside it, others can use the function through it.",
            name = piece.name
        ))
    }

    fn function_in_source(
        &mut self,
        index: usize,
        piece: &Piece,
        text: &str,
    ) -> Result<String, String> {
        let head = self.head(piece);
        let twins = self.moving.chosen.iter().copied().filter(|&other| {
            let other = &self.moving.pieces[other];
            other.name == piece.name && other.detail == piece.detail
        });
        let twins: Vec<_> = twins.collect();
        let is_written = |&index: &usize| !self.is_prototype(&self.moving.pieces[index]);
        if !twins.iter().any(is_written) {
            // Only a declaration, so all who use it have to find it there.
            self.check_nobody_else(index, piece)?;
            return Ok(text.to_owned());
        }
        if head.is_template || head.is_constant {
            self.check_nobody_else(index, piece)?;
            return Ok(text.to_owned());
        }
        let from_header = self.moving.from.is_header;
        let is_used = twins.iter().any(|&twin| {
            let mut uses = self.outside(twin);
            uses.any(|it| it.path != self.to.path || from_header)
        });
        if !is_used || self.is_declared(index) {
            return Ok(text.to_owned());
        }
        if piece.namespace.iter().any(|name| name == UNNAMED) {
            return Err(self.stays_needed(index, piece));
        }
        let shared = without(text, &["static", "inline"]);
        let declaration = match self.is_prototype(piece) {
            true => shared.clone(),
            false => {
                let start = piece.core.start.min(piece.place.start);
                let body = self.layout.body(piece.place.end).ok_or_else(|| {
                    t!(
                        "It isn't clear where “{name}” begins, so nothing was changed.",
                        name = piece.name
                    )
                })?;
                let line = self.moving.from.text[start..body].trim_end();
                format!("{};\n", without(line, &["static", "inline"]))
            }
        };
        let is_first = twins.first() == Some(&index);
        // The header of the new place is where people look for it.
        let header = self
            .header
            .filter(|header| header.path != self.moving.from.path);
        match header.filter(|_| !from_header) {
            Some(header) if is_first => {
                self.declared.push((index, declaration));
                for file in [&self.moving.from.path, &self.to.path] {
                    self.include(file, Line::File(header.path.clone()))?;
                }
            }
            None if is_first => {
                self.left.insert(index, declaration);
            }
            _ => {}
        }
        match self.is_prototype(piece) {
            true => Ok(String::new()),
            false => Ok(shared),
        }
    }

    fn check_nobody_else(&self, index: usize, piece: &Piece) -> Result<(), String> {
        let mut others = self.outside(index).filter(|it| it.path != self.to.path);
        match others.next() {
            Some(_) => Err(self.stays_needed(index, piece)),
            None => Ok(()),
        }
    }

    fn stays_needed(&self, index: usize, piece: &Piece) -> String {
        let mut others = self.outside(index).filter(|it| it.path != self.to.path);
        let user = others.next().map_or(&self.moving.from.path, |it| &it.path);
        t!(
            "“{name}” is also used in {short}. Choose a header, so that both can use it.",
            name = piece.name,
            short = short(user)
        )
    }

    fn include(&mut self, file: &Path, line: Line) -> Result<(), String> {
        if let Line::File(header) = &line {
            if header == file {
                return Ok(());
            }
            if reaches(&self.moving.graph, header, file) {
                return Err(t!(
                    "{one} and {other} would need each other. Move more of the code, or choose another file.",
                    one = short(file),
                    other = short(header)
                ));
            }
            if reaches(&self.moving.graph, file, header) {
                return Ok(());
            }
        }
        let lines = self.lines.entry(file.to_owned()).or_default();
        lines.insert(line);
        Ok(())
    }

    /// The files have to know all names in what they get.
    fn add_needs(&mut self) -> Result<(), String> {
        let moving = self.moving;
        let from = &moving.from;
        for &index in &moving.chosen {
            let piece = &moving.pieces[index];
            for need in moving.needs.get(&index).into_iter().flatten() {
                let is_declared = self.declared.iter().any(|(declared, _)| *declared == index)
                    && self
                        .layout
                        .body(piece.place.end)
                        .is_none_or(|body| need.place < body);
                let header = self.header.filter(|_| is_declared);
                let files = std::iter::once(self.to).chain(header);
                for file in files {
                    self.add_need(file, need, piece)?;
                }
            }
            // Who used it before has to find it in the new place.
            if self.to.is_header && !self.is_declared(index) {
                let users: BTreeSet<_> = self.outside(index).map(|it| &it.path).collect();
                let is_needed_here = users.contains(&from.path);
                for user in users {
                    let is_reached = is_needed_here && from.is_header && *user != from.path;
                    if *user != self.to.path && !is_reached {
                        self.include(user, Line::File(self.to.path.clone()))?;
                    }
                }
            }
        }
        // A declaration that stays in a header has to fit the function.
        if !self.left.is_empty() && from.is_header {
            self.include(&self.to.path, Line::File(from.path.clone()))?;
        }
        let gets = |plan: &Self, file: &Path, header: &Path| {
            let lines = plan.lines.get(file);
            lines.is_some_and(|lines| lines.contains(&Line::File(header.to_owned())))
        };
        if gets(self, &from.path, &self.to.path) && gets(self, &self.to.path, &from.path) {
            return Err(t!(
                "{one} and {other} would need each other. Move more of the code, or choose another file.",
                one = short(&from.path),
                other = short(&self.to.path)
            ));
        }
        Ok(())
    }

    fn add_need(&mut self, file: &File, need: &Need, piece: &Piece) -> Result<(), String> {
        let from = &self.moving.from;
        match &need.origin {
            Origin::Here(at) if self.moving.is_chosen_at(*at) => Ok(()),
            Origin::Here(_) if from.is_header => {
                self.include(&file.path, Line::File(from.path.clone()))
            }
            Origin::Here(_) => Err(t!(
                "“{name}” uses “{other}”, which other code in {short} needs too. Move that to a header first.",
                name = piece.name,
                other = need.name,
                short = short(&from.path)
            )),
            Origin::File(path) if *path == file.path => Ok(()),
            Origin::File(path) => {
                let included = self.moving.graph.of(&from.path).iter();
                let mut included = included.filter_map(|included| included.path.as_deref());
                // Some headers only work through the one that includes them.
                let direct = included
                    .find(|&header| header == path || reaches(&self.moving.graph, header, path));
                let header = direct.unwrap_or(path).to_owned();
                self.include(&file.path, Line::File(header))
            }
            Origin::Header(name) => self.include(&file.path, Line::Written(name.clone())),
            Origin::Unknown => {
                let source = &from.text;
                let lines = source.lines().filter_map(|line| {
                    let rest = line.trim().strip_prefix('#')?.trim_start();
                    let name = rest.strip_prefix("include")?.trim_start();
                    let end = name.strip_prefix('<')?.find('>')?;
                    Some(name[..end + 2].to_owned())
                });
                for line in lines.collect::<Vec<_>>() {
                    self.include(&file.path, Line::Written(line))?;
                }
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<Changes, String> {
        let from = &self.moving.from;
        let mut changes = Changes::new();
        changes.insert(from.path.clone(), self.what_stays());
        let to = self.add(self.to, &self.moved, self.has_to_come_first()?)?;
        changes.insert(self.to.path.clone(), to);
        if let Some(header) = self.header.filter(|_| !self.declared.is_empty()) {
            let declared = self.declared.iter().cloned().collect();
            changes.insert(header.path.clone(), self.add(header, &declared, false)?);
        }
        for (path, lines) in &self.lines {
            let text = match changes.remove(path) {
                Some(text) => text,
                None => self.others.get(path).cloned().ok_or_else(|| {
                    t!(
                        "{file} uses this code but can't be changed.",
                        file = short(path)
                    )
                })?,
            };
            changes.insert(path.clone(), self.with_lines(path, text, lines));
        }
        if self.needs_using()
            && let Some(text) = changes.get_mut(&self.to.path)
        {
            let layout = Layout::new(text);
            let known = layout.usings();
            let new = self.layout.usings().into_iter();
            let new: Vec<_> = new.filter(|line| !known.contains(line)).collect();
            if !new.is_empty() {
                *text = insert(text, layout.top(), &new.join("\n"));
            }
        }
        Ok(changes)
    }

    /// Whether the new file uses the code above the place where it would go.
    fn has_to_come_first(&self) -> Result<bool, String> {
        let mut chosen = self.moving.chosen.iter();
        let used = chosen.find(|&&index| {
            let is_known = self.is_declared(index) || !self.left.is_empty();
            !is_known && self.uses(index).any(|it| it.path == self.to.path)
        });
        let Some(&used) = used else {
            return Ok(false);
        };
        let needs = self.moving.chosen.iter();
        let mut needs = needs
            .filter_map(|index| self.moving.needs.get(index))
            .flatten();
        let is_in_new = |need: &Need| need.origin == Origin::File(self.to.path.clone());
        match needs.find(|need| is_in_new(need)) {
            Some(need) => Err(t!(
                "{file} uses “{name}”, which itself needs “{other}” from there, so there is no right place for it.",
                file = short(&self.to.path),
                name = self.moving.pieces[used].name,
                other = need.name
            )),
            None => Ok(true),
        }
    }

    fn what_stays(&self) -> String {
        let text = &self.moving.from.text;
        let mut new = String::new();
        let mut at = 0;
        for &index in &self.moving.chosen {
            let range = &self.moving.pieces[index].range;
            new += &text[at..range.start];
            at = range.end;
            if let Some(left) = self.left.get(&index) {
                new += left;
                continue;
            }
            // One empty line is enough where there were two.
            let is_open = new.is_empty() || new.ends_with("\n\n") || new.ends_with("{\n");
            while is_open && text[at..].starts_with('\n') {
                at += 1;
            }
        }
        new += &text[at..];
        let is_shorter = new.ends_with("\n\n") && !text.ends_with("\n\n");
        match is_shorter {
            true => format!("{}\n", new.trim_end_matches('\n')),
            false => new,
        }
    }

    /// A file with these pieces of code in it.
    fn add(
        &self,
        file: &File,
        new: &BTreeMap<usize, String>,
        is_first: bool,
    ) -> Result<String, String> {
        let mut groups: Vec<(&[String], String, usize)> = Vec::new();
        for (&index, code) in new {
            let piece = &self.moving.pieces[index];
            let code = code.trim_end_matches('\n');
            match groups.last_mut() {
                Some((namespace, text, end)) if *namespace == piece.namespace => {
                    // What stood together stays together.
                    let gap = if *end == piece.range.start {
                        "\n"
                    } else {
                        "\n\n"
                    };
                    *text = format!("{text}{gap}{code}");
                    *end = piece.range.end;
                }
                _ => groups.push((&piece.namespace, code.to_owned(), piece.range.end)),
            }
        }
        if is_first {
            // From the last, because each goes to the same place.
            groups.reverse();
        }
        let mut text = file.text.clone();
        for (namespace, code, _) in groups {
            let layout = Layout::new(&text);
            let (at, around) = match is_first {
                true => (layout.top(), namespace.to_vec()),
                false => layout.end(namespace, file.is_cpp && self.moving.from.is_cpp),
            };
            let code = match around.is_empty() {
                true => code,
                false => {
                    let open = around.iter().map(|name| match name.as_str() {
                        UNNAMED => "namespace {\n".to_owned(),
                        name => format!("namespace {name} {{\n"),
                    });
                    let close = "\n}".repeat(around.len());
                    format!("{}\n{code}\n{close}", open.collect::<String>())
                }
            };
            text = insert(&text, at, &code);
        }
        Ok(text)
    }

    fn with_lines(&self, path: &Path, mut text: String, lines: &BTreeSet<Line>) -> String {
        let folder = path.parent().unwrap_or(Path::new(""));
        for line in lines {
            let name = match line {
                Line::Written(name) => name.clone(),
                Line::File(header) => {
                    let name = includes::name_from(folder, header, &self.moving.include_folders);
                    format!("\"{}\"", name.unwrap_or_else(|| short(header)))
                }
            };
            if let Some((at, new)) = includes::insertion(&text, &format!("#include {name}")) {
                text.insert_str(at, &new);
            }
        }
        text
    }
}

/// Puts code between empty lines.
fn insert(text: &str, at: usize, code: &str) -> String {
    let (before, after) = text.split_at(at);
    let start = match before {
        "" => "",
        _ if before.ends_with("\n\n") => "",
        _ if before.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let end = match after {
        "" => "\n",
        _ if after.starts_with('\n') => "\n",
        _ => "\n\n",
    };
    format!("{before}{start}{code}{end}{after}")
}

/// Takes the first of each of these words out, before the name of a function.
fn without(text: &str, words: &[&str]) -> String {
    let mut text = text.to_owned();
    for word in words {
        let layout = Layout::new(&text);
        let end = layout.sign(b'(', 0).unwrap_or(text.len());
        if let Some(range) = layout.place_of(word, end) {
            let rest = text[range.end..].trim_start_matches([' ', '\t']).len();
            let end = text.len() - rest;
            text.replace_range(range.start..end, "");
        }
    }
    text
}

/// Whether one file includes another, also through others.
fn reaches(graph: &Graph, from: &Path, to: &Path) -> bool {
    let mut seen = BTreeSet::new();
    let mut next = vec![from];
    while let Some(file) = next.pop() {
        let included = graph.of(file).iter();
        for path in included.filter_map(|included| included.path.as_deref()) {
            if path == to {
                return true;
            }
            if seen.insert(path) {
                next.push(path);
            }
        }
    }
    false
}
