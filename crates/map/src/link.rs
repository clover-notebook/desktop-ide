//! Finds out what each name means, also when it is declared in another source.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};

use crate::read::{Declaration, Found, Target, Use, Value, What, without_template};
use crate::{Kind, Link, LinkKind, Symbol};

/// So many names for one type, or classes above another, are a circle.
const DEEPEST: usize = 12;

pub struct Linked {
    pub symbols: Vec<Symbol>,
    pub links: Vec<Link>,
    pub is_incomplete: bool,
}

pub fn link(mut found: Found) -> Linked {
    name_after_their_class(&mut found);
    let names = Names::new(&found);
    let mut result = symbols(&found, &names);
    for it in &found.uses {
        names.add_link(it, &mut result);
    }
    Linked {
        symbols: result.symbols,
        links: result.links,
        is_incomplete: found.is_incomplete,
    }
}

struct Outcome {
    symbols: Vec<Symbol>,
    links: Vec<Link>,
    /// For each declaration, its symbol. Fields and types have none.
    symbol_of: Vec<Option<usize>>,
    /// Those that no source declares.
    others: HashMap<(Kind, String), usize>,
}

/// `void Ship::load()` after `using namespace harbour` belongs to `harbour::Ship`.
fn name_after_their_class(found: &mut Found) {
    let types: HashSet<String> = found
        .declarations
        .iter()
        .filter(|it| it.what == What::Type)
        .map(|it| it.name.clone())
        .collect();
    let all_usings: HashSet<String> = found.usings.iter().flatten().cloned().collect();
    if all_usings.is_empty() {
        return;
    }
    let mut renamed = HashMap::new();
    for it in &mut found.declarations {
        let is_function = it.what == What::Shown(Kind::Function);
        let class = it.name.rsplit_once("::").map(|(class, _)| class);
        let Some(class) = class.filter(|class| is_function && !types.contains(*class)) else {
            continue;
        };
        let mut spaces = all_usings.iter();
        if let Some(space) = spaces.find(|space| types.contains(&format!("{space}::{class}"))) {
            let name = format!("{space}::{}", it.name);
            let prefix = around(&it.name).to_owned();
            renamed.insert((it.place.source, prefix), around(&name).to_owned());
            it.name = name;
        }
    }
    for it in &mut found.uses {
        if let Some(prefix) = renamed.get(&(it.place.source, it.prefix.clone())) {
            it.prefix.clone_from(prefix);
        }
    }
}

fn last_part(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// `harbour::Ship::` for `harbour::Ship::load`.
fn around(name: &str) -> &str {
    name.rfind("::").map_or("", |at| &name[..at + 2])
}

/// The same path without `.` and `..`.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                tidy.pop();
            }
            part => tidy.push(part),
        }
    }
    tidy
}

fn shared_folders(a: &Path, b: &Path) -> usize {
    let pairs = a.components().zip(b.components());
    pairs.take_while(|(a, b)| a == b).count()
}

/// A type as it is written, and where.
#[derive(Clone)]
struct Written {
    text: String,
    prefix: String,
    source: usize,
}

struct Names<'a> {
    found: &'a Found,
    /// Everything outside of functions by its whole name.
    by_name: HashMap<&'a str, Vec<usize>>,
    /// The last parts of the names of all functions.
    functions: HashSet<&'a str>,
    /// For each group of sources, itself and all that it includes.
    reached: HashMap<usize, HashSet<usize>>,
    usings: HashMap<usize, Vec<&'a str>>,
}

impl<'a> Names<'a> {
    fn new(found: &'a Found) -> Self {
        let mut by_name: HashMap<_, Vec<_>> = HashMap::new();
        let mut functions = HashSet::new();
        for (index, it) in found.declarations.iter().enumerate() {
            let is_lambda = it.what == What::Shown(Kind::Lambda);
            let is_cell = it.what == What::Shown(Kind::Cell);
            if it.owner.is_none() && !is_lambda && !is_cell {
                by_name.entry(it.name.as_str()).or_default().push(index);
            }
            if matches!(it.what, What::Shown(Kind::Function | Kind::Prototype)) {
                functions.insert(last_part(&it.name));
            }
        }
        let reached = reached(found);
        let mut usings: HashMap<usize, Vec<&str>> = HashMap::new();
        for (&group, sources) in &reached {
            let all = sources.iter().flat_map(|&source| &found.usings[source]);
            let mut all: Vec<_> = all.map(String::as_str).collect();
            all.sort_unstable();
            all.dedup();
            usings.insert(group, all);
        }
        Self {
            found,
            by_name,
            functions,
            reached,
            usings,
        }
    }

    fn declaration(&self, index: usize) -> &'a Declaration {
        &self.found.declarations[index]
    }

    fn reaches(&self, from: usize, to: usize) -> bool {
        let group = self.found.groups[from];
        self.reached[&group].contains(&to)
    }

    /// Everything that a name can mean at a place, from the nearest namespace or class.
    fn meanings(&self, name: &str, prefix: &str, source: usize) -> Vec<usize> {
        if let Some(name) = name.strip_prefix("::") {
            return self.by_name.get(name).cloned().unwrap_or_default();
        }
        let mut prefix = prefix;
        loop {
            let full = format!("{prefix}{name}");
            if let Some(all) = self.by_name.get(full.as_str()) {
                return all.clone();
            }
            if prefix.is_empty() {
                break;
            }
            let class = prefix.trim_end_matches("::");
            if !name.contains("::")
                && let Some(class) = self.type_named(class, source)
            {
                let members = self.members(class, name, 0);
                if !members.is_empty() {
                    return members;
                }
            }
            prefix = around(class);
        }
        for space in &self.usings[&self.found.groups[source]] {
            if let Some(all) = self.by_name.get(format!("{space}::{name}").as_str()) {
                return all.clone();
            }
        }
        // `Ship::load` where Ship is another name for a type or has it from a base.
        if let Some((class, member)) = name.rsplit_once("::") {
            let written = Written {
                text: class.to_owned(),
                prefix: String::new(),
                source,
            };
            if let Some(class) = self.class(&written) {
                return self.members(class, member, 0);
            }
        }
        Vec::new()
    }

    fn type_named(&self, name: &str, source: usize) -> Option<usize> {
        let all = self.by_name.get(name)?.iter().copied();
        let types: Vec<_> = all
            .filter(|&it| self.declaration(it).what == What::Type)
            .collect();
        let near = |&&it: &&usize| self.reaches(source, self.declaration(it).place.source);
        types.iter().find(near).or(types.first()).copied()
    }

    /// The class behind a written type, also behind its other names.
    fn class(&self, written: &Written) -> Option<usize> {
        let mut written = written.clone();
        for _ in 0..DEEPEST {
            let name = without_template(&written.text);
            let name = name.trim_end_matches(['*', '&', ' ']);
            let all = self.types(name, &written);
            let index = all?;
            let it = self.declaration(index);
            let Some(other) = &it.type_name else {
                return Some(index);
            };
            written = Written {
                text: other.clone(),
                prefix: around(&it.name).to_owned(),
                source: it.place.source,
            };
        }
        None
    }

    fn types(&self, name: &str, written: &Written) -> Option<usize> {
        let mut prefix = written.prefix.as_str();
        loop {
            let full = format!("{prefix}{}", name.trim_start_matches("::"));
            if let Some(found) = self.type_named(&full, written.source) {
                return Some(found);
            }
            if prefix.is_empty() {
                break;
            }
            prefix = around(prefix.trim_end_matches("::"));
        }
        let mut spaces = self.usings[&self.found.groups[written.source]].iter();
        spaces.find_map(|space| self.type_named(&format!("{space}::{name}"), written.source))
    }

    fn members(&self, class: usize, name: &str, depth: usize) -> Vec<usize> {
        let it = self.declaration(class);
        if let Some(all) = self.by_name.get(format!("{}::{name}", it.name).as_str()) {
            return all.clone();
        }
        if depth > DEEPEST {
            return Vec::new();
        }
        for base in &it.bases {
            let written = Written {
                text: base.clone(),
                prefix: around(&it.name).to_owned(),
                source: it.place.source,
            };
            // `struct Ship : Ship` can't be, but someone may be writing it.
            if let Some(base) = self.class(&written).filter(|&base| base != class) {
                let members = self.members(base, name, depth + 1);
                if !members.is_empty() {
                    return members;
                }
            }
        }
        Vec::new()
    }

    /// The type that a declaration is or gives back.
    fn type_of(&self, index: usize, depth: usize) -> Option<Written> {
        let it = self.declaration(index);
        let around_it = it
            .owner
            .map_or(&it.name, |owner| &self.declaration(owner).name);
        let prefix = around(around_it).to_owned();
        let source = it.place.source;
        match it.type_name.as_deref() {
            Some(name) if name != "auto" && !name.starts_with("decltype") => Some(Written {
                text: name.to_owned(),
                prefix,
                source,
            }),
            _ => self.type_of_value(it.value.as_ref()?, &prefix, source, depth + 1),
        }
    }

    fn type_of_value(
        &self,
        value: &Value,
        prefix: &str,
        source: usize,
        depth: usize,
    ) -> Option<Written> {
        if depth > DEEPEST {
            return None;
        }
        let written = |text: &str| Written {
            text: text.to_owned(),
            prefix: prefix.to_owned(),
            source,
        };
        match value {
            Value::Local(index) => self.type_of(*index, depth),
            Value::Typed(text) => Some(written(text)),
            Value::This => {
                let class = prefix.trim_end_matches("::");
                (!class.is_empty()).then(|| written(&format!("::{class}")))
            }
            Value::Name(name) => {
                let all = self.meanings(name, prefix, source);
                let first = *all.first()?;
                match self.declaration(first).what {
                    What::Type => Some(written(name)),
                    _ => self.type_of(first, depth),
                }
            }
            Value::Member(object, name, is_pointer) => {
                let object = self.type_of_value(object, prefix, source, depth + 1)?;
                let class = self.class(&behind_pointer(object, *is_pointer, self)?)?;
                self.type_of(*self.members(class, name, 0).first()?, depth)
            }
            Value::Call(called) => self.type_of_value(called, prefix, source, depth + 1),
            Value::Element(all) => {
                let all = self.type_of_value(all, prefix, source, depth + 1)?;
                if !all.text.contains('<') {
                    return Some(all);
                }
                let parts = parts_of_template(&all.text);
                let is_map = last_part(&without_template(&all.text)).contains("map");
                let text = parts.get(usize::from(is_map))?.clone();
                Some(Written { text, ..all })
            }
        }
    }

    /// The best one for a call with so many arguments, if the text tells.
    fn choose(&self, all: &[usize], source: usize, arguments: Option<usize>) -> Choice {
        let mut all: Vec<_> = all
            .iter()
            .copied()
            .filter(|&it| self.is_visible(it, source))
            .collect();
        if let Some(count) = arguments {
            let fits = |&it: &usize| {
                let (least, most) = self.declaration(it).arguments;
                let is_function = matches!(
                    self.declaration(it).what,
                    What::Shown(Kind::Function | Kind::Prototype)
                );
                !is_function || (least <= count && most.is_none_or(|most| count <= most))
            };
            let fitting: Vec<_> = all.iter().copied().filter(fits).collect();
            // Unfinished calls have too few.
            if !fitting.is_empty() {
                all = fitting;
            }
        }
        let is_code = |it: &usize| {
            let it = self.declaration(*it);
            it.what != What::Shown(Kind::Prototype) && !it.is_external
        };
        let here = |it: &usize| {
            let there = self.declaration(*it).place.source;
            self.found.groups[there] == self.found.groups[source]
        };
        let near = |it: &usize| self.reaches(source, self.declaration(*it).place.source);
        let places: [&dyn Fn(&usize) -> bool; 5] = [
            &|it| here(it) && is_code(it),
            &|it| near(it) && is_code(it),
            &is_code,
            &near,
            &|_| true,
        ];
        for is_right in places {
            let right: Vec<_> = all.iter().copied().filter(is_right).collect();
            let Some(&first) = right.first() else {
                continue;
            };
            // Both sides of an #if have one, and only one of them is ever there.
            let place = |it: usize| self.declaration(it).place.source;
            let signature = |it: usize| &self.declaration(it).signature;
            let same = |&it: &usize| place(it) == place(first) && signature(it) == signature(first);
            if right.iter().all(same) {
                return Choice::One(first);
            }
            let from = &self.found.paths[source];
            let distance = |it: usize| shared_folders(from, &self.found.paths[place(it)]);
            let most = right.iter().map(|&it| distance(it)).max();
            let nearest: Vec<_> = right
                .into_iter()
                .filter(|&it| Some(distance(it)) == most)
                .collect();
            return match nearest[..] {
                [one] => Choice::One(one),
                _ => Choice::Several,
            };
        }
        Choice::None
    }

    /// Nobody else can mean what is `static` in a file.
    fn is_visible(&self, index: usize, source: usize) -> bool {
        let it = self.declaration(index);
        let is_macro = it.what == What::Shown(Kind::Macro);
        !(it.is_internal || is_macro) || self.reaches(source, it.place.source)
    }

    fn add_link(&self, it: &Use, result: &mut Outcome) {
        let count = it.kind.is_call().then_some(it.arguments.len());
        let source = it.place.source;
        let (choice, name) = match &it.target {
            Target::Known(index) => (Choice::One(*index), String::new()),
            Target::Expression(text) => {
                let to = result.other(Kind::Pointer, text.clone());
                return result.link(it, to, LinkKind::PointerCall, Vec::new());
            }
            Target::Name(name) => {
                let all = self.meanings(name, &it.prefix, source);
                (self.choose(&all, source, count), name.clone())
            }
            Target::Constructor(name) => {
                let written = Written {
                    text: name.clone(),
                    prefix: it.prefix.clone(),
                    source,
                };
                let Some(class) = self.class(&written) else {
                    return;
                };
                return self.add_constructor(it, class, result);
            }
            Target::Member(object, name, is_pointer) => {
                let object = self.type_of_value(object, &it.prefix, source, 0);
                let object = object.and_then(|it| behind_pointer(it, *is_pointer, self));
                let class = object.as_ref().and_then(|object| self.class(object));
                match (class, object) {
                    (Some(class), _) => {
                        let all = self.members(class, name, 0);
                        (self.choose(&all, source, count), name.clone())
                    }
                    (None, Some(object)) => {
                        let class = without_template(&object.text);
                        let class = class.trim_end_matches(['*', '&', ' ']);
                        let class = class.trim_start_matches("::");
                        (Choice::None, format!("{class}::{name}"))
                    }
                    (None, None) if self.functions.contains(name.as_str()) => {
                        (Choice::Several, name.clone())
                    }
                    (None, None) => (Choice::None, name.clone()),
                }
            }
        };
        let index = match choice {
            Choice::One(index) => index,
            // Enumerators, fields and names of libraries that aren't called.
            _ if !it.kind.is_call() => return,
            Choice::None => {
                let to = result.other(Kind::External, name);
                return result.link(it, to, it.kind, Vec::new());
            }
            Choice::Several => {
                let to = result.other(Kind::Unclear, name);
                return result.link(it, to, it.kind, Vec::new());
            }
        };
        self.add_known(it, index, result);
    }

    fn add_constructor(&self, it: &Use, class: usize, result: &mut Outcome) {
        let name = last_part(&self.declaration(class).name);
        let full = format!("{}::{name}", self.declaration(class).name);
        let all = self.by_name.get(full.as_str());
        let all = all.map(Vec::as_slice).unwrap_or_default();
        if let Choice::One(index) = self.choose(all, it.place.source, Some(it.arguments.len())) {
            self.add_known(it, index, result);
        }
    }

    fn add_known(&self, it: &Use, index: usize, result: &mut Outcome) {
        let target = self.declaration(index);
        let mut index = index;
        let mut kind = it.kind;
        match target.what {
            What::Type if kind.is_call() => return self.add_constructor(it, index, result),
            What::Type => return,
            What::Field if kind.is_call() => {
                let to = result.other(Kind::Pointer, target.name.clone());
                return result.link(it, to, LinkKind::PointerCall, Vec::new());
            }
            What::Field => return,
            What::Shown(Kind::Global | Kind::Local | Kind::Parameter) if kind.is_call() => {
                let operator = || {
                    let class = self.class(&self.type_of(index, 0)?)?;
                    let all = self.members(class, "operator()", 0);
                    match self.choose(&all, it.place.source, Some(it.arguments.len())) {
                        Choice::One(index) => Some(index),
                        _ => None,
                    }
                };
                match target.lambda.or_else(operator) {
                    Some(function) => index = function,
                    None => kind = LinkKind::PointerCall,
                }
            }
            What::Shown(_) => {}
        }
        let Some(to) = result.symbol_of[index] else {
            return;
        };
        let mut inputs = Vec::new();
        if kind == LinkKind::Call {
            let parameters = self
                .declaration(result.code_of(self, index))
                .parameters
                .iter();
            let parameters = parameters.filter_map(|&it| result.symbol_of[it]);
            inputs.extend(parameters.zip(it.arguments.iter().copied()));
        }
        result.link(it, to, kind, inputs);
    }
}

enum Choice {
    One(usize),
    None,
    Several,
}

impl Outcome {
    fn other(&mut self, kind: Kind, name: String) -> usize {
        let next = self.symbols.len();
        let index = *self.others.entry((kind, name.clone())).or_insert(next);
        if index == next {
            self.symbols.push(Symbol {
                declaration: name.clone(),
                name,
                kind,
                documentation: None,
                place: None,
                also_at: Vec::new(),
                owner: None,
                steps: Vec::new(),
            });
        }
        index
    }

    fn link(&mut self, it: &Use, to: usize, kind: LinkKind, inputs: Vec<(usize, crate::Place)>) {
        let Some(from) = self.symbol_of[it.from] else {
            return;
        };
        self.links.push(Link {
            from,
            to,
            kind,
            place: it.place,
            inputs,
        });
    }

    /// The declaration that has the code of the same function.
    fn code_of(&self, names: &Names, index: usize) -> usize {
        let it = names.declaration(index);
        if it.what != What::Shown(Kind::Prototype) {
            return index;
        }
        let all = names
            .by_name
            .get(it.name.as_str())
            .into_iter()
            .flatten()
            .copied();
        let mut same = all.filter(|&other| self.symbol_of[other] == self.symbol_of[index]);
        let is_code = |&it: &usize| names.declaration(it).what == What::Shown(Kind::Function);
        same.find(is_code).unwrap_or(index)
    }
}

/// What `->` leads to: `unique_ptr<Ship>` to a Ship.
fn behind_pointer(written: Written, is_pointer: bool, names: &Names) -> Option<Written> {
    if !is_pointer || !written.text.contains('<') || names.class(&written).is_some() {
        return Some(written);
    }
    let text = parts_of_template(&written.text).into_iter().next()?;
    Some(Written { text, ..written })
}

/// `int` and `list<Ship>` of `map<int, list<Ship>>`.
fn parts_of_template(text: &str) -> Vec<String> {
    let Some((start, end)) = text.find('<').zip(text.rfind('>')) else {
        return Vec::new();
    };
    let mut depth = 0;
    let mut parts = vec![String::new()];
    for letter in text.get(start + 1..end).unwrap_or("").chars() {
        match letter {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(letter);
        }
    }
    parts.iter().map(|part| part.trim().to_owned()).collect()
}

fn reached(found: &Found) -> HashMap<usize, HashSet<usize>> {
    let paths: Vec<_> = found.paths.iter().map(|path| tidy(path)).collect();
    let mut by_file: HashMap<_, Vec<usize>> = HashMap::new();
    for (index, path) in paths.iter().enumerate() {
        by_file.entry(path.file_name()).or_default().push(index);
    }
    let included = |from: usize, name: &str| {
        let name = Path::new(name);
        let all = by_file.get(&name.file_name())?;
        let beside = paths[from].parent().map(|folder| tidy(&folder.join(name)));
        if let Some(&it) = all.iter().find(|&&it| Some(&paths[it]) == beside.as_ref()) {
            return Some(it);
        }
        // The folders for headers are not known here, so the nearest one it is.
        let end = tidy(name);
        let fitting = all.iter().copied().filter(|&it| paths[it].ends_with(&end));
        fitting.max_by_key(|&it| (shared_folders(&paths[from], &paths[it]), usize::MAX - it))
    };
    let next: Vec<Vec<usize>> = (0..paths.len())
        .map(|from| {
            found.includes[from]
                .iter()
                .filter_map(|it| included(from, it))
                .collect()
        })
        .collect();
    let mut reached: HashMap<usize, HashSet<usize>> = HashMap::new();
    for (source, &group) in found.groups.iter().enumerate() {
        reached.entry(group).or_default().insert(source);
    }
    for all in reached.values_mut() {
        let mut waiting: VecDeque<_> = all.iter().copied().collect();
        while let Some(source) = waiting.pop_front() {
            waiting.extend(next[source].iter().copied().filter(|&it| all.insert(it)));
        }
    }
    reached
}

fn symbols(found: &Found, names: &Names) -> Outcome {
    // Declarations of the same thing get one symbol, the one with the code.
    let mut main: Vec<usize> = (0..found.declarations.len()).collect();
    for (index, it) in found.declarations.iter().enumerate() {
        let is_promise = it.what == What::Shown(Kind::Prototype)
            || (it.what == What::Shown(Kind::Global) && it.is_external);
        if is_promise && it.owner.is_none() {
            main[index] = names.code_behind(index);
        }
    }
    let mut symbols: Vec<Symbol> = Vec::new();
    let mut symbol_of = vec![None; main.len()];
    for (index, it) in found.declarations.iter().enumerate() {
        let What::Shown(kind) = it.what else { continue };
        if main[index] != index {
            continue;
        }
        symbol_of[index] = Some(symbols.len());
        symbols.push(Symbol {
            name: it.name.clone(),
            kind,
            declaration: it.text.clone(),
            documentation: it.documentation.clone(),
            place: Some(it.place),
            also_at: Vec::new(),
            owner: None,
            steps: it.steps.clone(),
        });
    }
    for (index, it) in found.declarations.iter().enumerate() {
        if let Some(symbol) = symbol_of[index] {
            if main[index] == index {
                symbols[symbol].owner = it.owner.and_then(|owner| symbol_of[owner]);
            }
            continue;
        }
        let Some(symbol) = symbol_of[main[index]].filter(|_| main[index] != index) else {
            continue;
        };
        symbol_of[index] = Some(symbol);
        symbols[symbol].also_at.push(it.place);
        if symbols[symbol].documentation.is_none() {
            symbols[symbol].documentation = it.documentation.clone();
        }
    }
    Outcome {
        symbols,
        links: Vec::new(),
        symbol_of,
        others: HashMap::new(),
    }
}

impl Names<'_> {
    /// Where the code of a prototype is, or the first prototype of the same function.
    fn code_behind(&self, index: usize) -> usize {
        let it = self.declaration(index);
        let source = it.place.source;
        let Some(all) = self.by_name.get(it.name.as_str()) else {
            return index;
        };
        let is_code = |other: &Declaration| match it.what {
            What::Shown(Kind::Prototype) => other.what == What::Shown(Kind::Function),
            _ => other.what == What::Shown(Kind::Global) && !other.is_external,
        };
        let group = |source: usize| self.found.groups[source];
        // The file with the code usually includes the header with the prototype.
        let can_be = |&other: &usize| {
            let there = self.declaration(other);
            let is_here = group(there.place.source) == group(source);
            is_code(there)
                && (is_here || self.reaches(there.place.source, source) || !there.is_internal)
                && (is_here || !it.is_internal || self.reaches(there.place.source, source))
        };
        let code: Vec<_> = all.iter().copied().filter(can_be).collect();
        let exact = code.iter().copied();
        let exact = exact.filter(|&other| self.declaration(other).signature == it.signature);
        let exact: Vec<_> = exact.collect();
        let code = match (exact.is_empty(), code.len()) {
            (false, _) => exact,
            // `int f(char *)` and `int f(char text[])` are the same.
            (true, 1) if self.declaration(code[0]).arguments.1 == it.arguments.1 => code,
            _ => Vec::new(),
        };
        if let Choice::One(one) = self.choose(&code, source, None) {
            return one;
        }
        if !code.is_empty() {
            return index;
        }
        let same = |&&other: &&usize| {
            let there = self.declaration(other);
            there.what == it.what
                && there.is_external == it.is_external
                && !there.is_internal
                && !it.is_internal
                && there.signature == it.signature
        };
        all.iter().find(same).copied().unwrap_or(index)
    }
}
