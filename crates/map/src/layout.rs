//! Which blocks a drawing has, and where they are.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::{Kind, LinkKind, Map};

pub const WIDTH: f32 = 264.;
pub const HEAD: f32 = 62.;
pub const ROW: f32 = 24.;
/// Below the rows.
pub const FOOT: f32 = 8.;
const COLUMN_GAP: f32 = 96.;
const CARD_GAP: f32 = 32.;
/// Between parts that have nothing to do with each other.
const PART_GAP: f32 = 72.;
/// A block with more variables than this says how many it leaves out.
const MOST_ROWS: usize = 10;
/// More than these are no picture that anyone can read.
pub const MOST_CARDS: usize = 180;
const MOST_EDGES: usize = 900;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// These sources, and what is directly connected with them.
    Sources(HashSet<usize>),
    /// This symbol, and what is directly connected with it.
    Around(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    pub scope: Scope,
    /// The variables inside of the blocks, and global ones as blocks.
    pub variables: bool,
    /// What no source of the project has.
    pub library: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    In,
    Variable,
    Out,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    pub text: String,
    /// Nothing for what a function gives back.
    pub symbol: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub symbol: usize,
    pub x: f32,
    pub y: f32,
    pub height: f32,
    pub rows: Vec<Row>,
    /// Variables without a row.
    pub others: usize,
}

impl Card {
    pub fn right(&self) -> f32 {
        self.x + WIDTH
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Call,
    /// Something that only a run shows is called.
    PointerCall,
    Use,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    /// Numbers of cards.
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    /// How many places in the code.
    pub count: usize,
    /// For each column in between, the gap between its blocks where the arrow passes:
    /// the left side of the column and the height.
    pub gaps: Vec<Spot>,
}

pub type Spot = (f32, f32);

/// A curve to its last point, bent towards the two before.
pub type Curve = [Spot; 3];

/// Curves one after the other. The last one ends with an arrow.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub start: Spot,
    pub curves: Vec<Curve>,
    /// 1 if the arrow points to the right, or -1.
    pub direction: f32,
}

impl Route {
    pub fn end(&self) -> Spot {
        self.curves.last().map_or(self.start, |curve| curve[2])
    }

    /// The middle of its first curve.
    fn middle(&self) -> Spot {
        let [first, second, end] = self.curves.first().copied().unwrap_or([self.start; 3]);
        let mix = |get: fn(Spot) -> f32| {
            (get(self.start) + 3. * get(first) + 3. * get(second) + get(end)) / 8.
        };
        (mix(|it| it.0), mix(|it| it.1))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub cards: Vec<Card>,
    pub edges: Vec<Edge>,
    /// Blocks that had no room.
    pub left_out: usize,
}

impl Layout {
    pub fn new(map: &Map, choices: &Choices) -> Self {
        let connections = connections(map, choices);
        let (symbols, left_out) = chosen(map, choices, &connections);
        let mut cards: Vec<_> = symbols
            .iter()
            .map(|&symbol| card(map, symbol, choices.variables))
            .collect();
        let number: HashMap<_, _> = symbols
            .iter()
            .enumerate()
            .map(|(at, &it)| (it, at))
            .collect();
        let mut edges: Vec<_> = connections
            .into_iter()
            .filter_map(|((from, to), (kind, count))| {
                Some(Edge {
                    from: *number.get(&from)?,
                    to: *number.get(&to)?,
                    kind,
                    count,
                    gaps: Vec::new(),
                })
            })
            .collect();
        if edges.len() > MOST_EDGES {
            // Calls say more than uses.
            edges.sort_by_key(|edge| edge.kind == EdgeKind::Use);
            edges.truncate(MOST_EDGES);
        }
        place(&mut cards, &mut edges);
        Self {
            cards,
            edges,
            left_out,
        }
    }

    pub fn card_of(&self, symbol: usize) -> Option<usize> {
        self.cards.iter().position(|card| card.symbol == symbol)
    }

    /// The left upper and the right lower corner.
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let start = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let bounds = self.cards.iter().fold(start, |all, card| {
            (
                all.0.min(card.x),
                all.1.min(card.y),
                all.2.max(card.right()),
                all.3.max(card.y + card.height),
            )
        });
        match self.cards.is_empty() {
            true => (0., 0., 0., 0.),
            false => bounds,
        }
    }

    /// Puts a block where someone wants it. Its arrows go there directly.
    pub fn put(&mut self, card: usize, (x, y): Spot) {
        (self.cards[card].x, self.cards[card].y) = (x, y);
        for edge in &mut self.edges {
            if edge.from == card || edge.to == card {
                edge.gaps.clear();
            }
        }
    }

    /// Where the number of an arrow has room.
    pub fn number_spot(&self, edge: &Edge) -> Spot {
        let (x, y) = self.route(edge).middle();
        match edge.from == edge.to {
            true => (x + 14., y + 4.),
            false => (x, y - 5.),
        }
    }

    pub fn route(&self, edge: &Edge) -> Route {
        let (from, to) = (&self.cards[edge.from], &self.cards[edge.to]);
        let middle = HEAD / 2.;
        let (from_y, to_y) = (from.y + middle, to.y + middle);
        if edge.from == edge.to {
            let x = from.right();
            return Route {
                start: (x, from_y - 10.),
                curves: vec![[
                    (x + 52., from_y - 34.),
                    (x + 52., from_y + 34.),
                    (x, from_y + 10.),
                ]],
                direction: -1.,
            };
        }
        let space = 16.;
        let (start, end, direction) = if to.x >= from.right() + space {
            (from.right(), to.x, 1.)
        } else if to.right() + space <= from.x {
            (from.x, to.right(), -1.)
        } else {
            // Around the right side of both.
            let (start, end) = (from.right(), to.right());
            let bend = 56. + (to_y - from_y).abs().min(400.) / 8.;
            let out = start.max(end) + bend;
            return Route {
                start: (start, from_y),
                curves: vec![[(out, from_y), (out, to_y), (end, to_y)]],
                direction: -1.,
            };
        };
        let mut curves = Vec::new();
        let mut at = (start, from_y);
        let mut go = |to: Spot| {
            let bend = ((to.0 - at.0).abs() / 2.).clamp(12., 160.) * direction;
            curves.push([(at.0 + bend, at.1), (to.0 - bend, to.1), to]);
            at = to;
        };
        for &(left, y) in &edge.gaps {
            let sides = match direction > 0. {
                true => [left - space, left + WIDTH + space],
                false => [left + WIDTH + space, left - space],
            };
            for x in sides {
                go((x, y));
            }
        }
        go((end, to_y));
        Route {
            start: (start, from_y),
            curves,
            direction,
        }
    }
}

type Connections = BTreeMap<(usize, usize), (EdgeKind, usize)>;

/// Whether a symbol is a block of its own.
fn is_block(kind: Kind, choices: &Choices) -> bool {
    match kind {
        Kind::Function | Kind::Lambda | Kind::Cell | Kind::Unclear | Kind::Macro => true,
        // Without its code, a function is as good as one of a library.
        Kind::External | Kind::Pointer | Kind::Prototype => choices.library,
        Kind::Global => choices.variables,
        Kind::Parameter | Kind::Local => false,
    }
}

fn connections(map: &Map, choices: &Choices) -> Connections {
    let mut all = Connections::new();
    for link in &map.links {
        let (from, to) = (map.card_of(link.from), map.card_of(link.to));
        let kinds = [map.symbols[from].kind, map.symbols[to].kind];
        // A macro that isn't called is only a value.
        let is_value = kinds[1] == Kind::Macro && !link.kind.is_call();
        let is_own = from == to && link.kind != LinkKind::Call;
        if is_own || is_value || !kinds.iter().all(|&kind| is_block(kind, choices)) {
            continue;
        }
        let kind = match link.kind {
            LinkKind::Call => EdgeKind::Call,
            LinkKind::PointerCall => EdgeKind::PointerCall,
            _ => EdgeKind::Use,
        };
        let entry = all.entry((from, to)).or_insert((kind, 0));
        // An arrow for a call counts only the calls.
        let rank = |kind: EdgeKind| match kind {
            EdgeKind::Call => 2,
            EdgeKind::PointerCall => 1,
            EdgeKind::Use => 0,
        };
        if rank(kind) > rank(entry.0) {
            *entry = (kind, 1);
        } else if kind == entry.0 {
            entry.1 += 1;
        }
    }
    all
}

/// The symbols that get a block, in the order of the code, and how many don't.
fn chosen(map: &Map, choices: &Choices, connections: &Connections) -> (Vec<usize>, usize) {
    let mut links: HashMap<usize, usize> = HashMap::new();
    for &(from, to) in connections.keys() {
        *links.entry(from).or_default() += 1;
        *links.entry(to).or_default() += 1;
    }
    let is_inside = |symbol: usize| match &choices.scope {
        Scope::All => true,
        Scope::Sources(sources) => {
            let place = map.symbols[symbol].place;
            place.is_some_and(|place| sources.contains(&place.source))
        }
        Scope::Around(center) => map.card_of(*center) == symbol,
    };
    let mut wanted: HashSet<usize> = (0..map.symbols.len())
        .filter(|&symbol| {
            let kind = map.symbols[symbol].kind;
            // The rest only comes with what uses it.
            let is_own = matches!(
                kind,
                Kind::Function | Kind::Lambda | Kind::Cell | Kind::Global
            );
            let is_center = matches!(choices.scope, Scope::Around(_));
            (is_own && is_block(kind, choices) || is_center) && is_inside(symbol)
        })
        .collect();
    let first = wanted.clone();
    for &(from, to) in connections.keys() {
        if first.contains(&from) || first.contains(&to) {
            wanted.extend([from, to]);
        }
    }
    let entry = map.entry(|_| true);
    let mut wanted: Vec<_> = wanted.into_iter().collect();
    let count = wanted.len();
    if count > MOST_CARDS {
        let rank = |symbol: &usize| {
            let is_first =
                Some(*symbol) == entry || is_inside(*symbol) && choices.scope != Scope::All;
            let links = links.get(symbol).copied().unwrap_or_default();
            (!is_first, usize::MAX - links, *symbol)
        };
        wanted.sort_by_key(rank);
        wanted.truncate(MOST_CARDS);
    }
    wanted.sort_unstable();
    let left_out = count - wanted.len();
    (wanted, left_out)
}

fn card(map: &Map, symbol: usize, variables: bool) -> Card {
    let mut rows = Vec::new();
    let mut others = 0;
    if variables {
        let own = map.symbols.iter().enumerate();
        let own = own.filter(|(_, it)| it.owner == Some(symbol));
        for (index, it) in own {
            let kind = match it.kind {
                Kind::Parameter => RowKind::In,
                Kind::Local => RowKind::Variable,
                _ => continue,
            };
            if rows.len() >= MOST_ROWS {
                others += 1;
                continue;
            }
            rows.push(Row {
                kind,
                text: it.declaration.clone(),
                symbol: Some(index),
            });
        }
        rows.extend(map.result(symbol).map(|text| Row {
            kind: RowKind::Out,
            text,
            symbol: None,
        }));
    }
    let lines = rows.len() + usize::from(others > 0);
    let foot = if lines > 0 { FOOT } else { 0. };
    Card {
        symbol,
        x: 0.,
        y: 0.,
        height: HEAD + lines as f32 * ROW + foot,
        rows,
        others,
    }
}

fn place(cards: &mut [Card], edges: &mut [Edge]) {
    let mut neighbors = vec![Vec::new(); cards.len()];
    for edge in edges.iter().filter(|edge| edge.from != edge.to) {
        neighbors[edge.from].push(edge.to);
        neighbors[edge.to].push(edge.from);
    }
    let columns = columns(cards.len(), edges);
    let mut seen = vec![false; cards.len()];
    let mut parts = Vec::new();
    let mut part_of = vec![0; cards.len()];
    for first in 0..cards.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut part = vec![first];
        let mut waiting = VecDeque::from([first]);
        while let Some(card) = waiting.pop_front() {
            for &next in &neighbors[card] {
                if !std::mem::replace(&mut seen[next], true) {
                    part.push(next);
                    waiting.push_back(next);
                }
            }
        }
        part.sort_unstable();
        for &card in &part {
            part_of[card] = parts.len();
        }
        let size = place_part(&part, cards, &columns, &neighbors);
        parts.push((part, size));
    }
    // Large parts first, then what stands alone.
    parts.sort_by_key(|(part, _)| (usize::MAX - part.len(), part[0]));
    let area: f32 = parts
        .iter()
        .map(|(_, (w, h))| (w + PART_GAP) * (h + PART_GAP))
        .sum();
    let widest = parts.iter().map(|(_, size)| size.0).fold(0., f32::max);
    let limit = widest.max((area * 1.7).sqrt());
    let (mut x, mut y, mut tallest) = (0., 0., 0_f32);
    for (part, (width, height)) in parts {
        // Blocks without any arrow can be near each other.
        let gap = if part.len() == 1 { CARD_GAP } else { PART_GAP };
        if x > 0. && x + width > limit {
            x = 0.;
            y += tallest + gap;
            tallest = 0.;
        }
        for card in part {
            cards[card].x += x;
            cards[card].y += y;
        }
        x += width + gap;
        tallest = tallest.max(height);
    }
    find_gaps(cards, edges, &part_of);
}

/// Leads long arrows between the blocks of the columns that they pass.
fn find_gaps(cards: &[Card], edges: &mut [Edge], part_of: &[usize]) {
    // For each part, its columns from the left with their blocks from above.
    let mut columns: BTreeMap<usize, Vec<(f32, Vec<usize>)>> = BTreeMap::new();
    let mut order: Vec<_> = (0..cards.len()).collect();
    order.sort_by(|&a, &b| {
        let place = |it: usize| (part_of[it], cards[it].x, cards[it].y);
        let (a, b) = (place(a), place(b));
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    for card in order {
        let columns = columns.entry(part_of[card]).or_default();
        match columns.last_mut() {
            Some((x, all)) if *x == cards[card].x => all.push(card),
            _ => columns.push((cards[card].x, vec![card])),
        }
    }
    // Arrows in one gap lie beside each other.
    let mut used: HashMap<(usize, usize), usize> = HashMap::new();
    for edge in edges {
        let (from, to) = (&cards[edge.from], &cards[edge.to]);
        let part = part_of[edge.from];
        let (left, right) = (from.x.min(to.x), from.x.max(to.x));
        let mut between: Vec<_> = columns[&part]
            .iter()
            .enumerate()
            .filter(|(_, (x, _))| *x > left && *x < right)
            .collect();
        if to.x < from.x {
            between.reverse();
        }
        let (mut x, mut y) = (from.x, from.y + HEAD / 2.);
        let (end_x, end_y) = (to.x, to.y + HEAD / 2.);
        for (number, (column, blocks)) in between {
            // Straight to the end from here.
            let wanted = y + (end_y - y) * (column - x) / (end_x - x);
            let above = cards[blocks[0]].y - CARD_GAP / 2.;
            let below = blocks
                .iter()
                .map(|&it| cards[it].y + cards[it].height + CARD_GAP / 2.);
            let gaps = std::iter::once(above).chain(below).enumerate();
            let far = |y: f32| (y - wanted).abs();
            let best = gaps.min_by(|(_, a), (_, b)| far(*a).total_cmp(&far(*b)));
            let Some((gap, middle)) = best else { continue };
            let gap_number = number * 10_000 + gap;
            let count = used.entry((part, gap_number)).or_default();
            // 0, 5, -5, 10, -10 and again from the middle.
            let step = (*count % 5).div_ceil(2) as f32 * 5.;
            let side = if *count % 2 == 1 { 1. } else { -1. };
            *count += 1;
            // Blocks can leave the straight way open.
            let is_free = blocks.iter().all(|&it| {
                let card = &cards[it];
                wanted < card.y - 8. || wanted > card.y + card.height + 8.
            });
            y = if is_free {
                wanted
            } else {
                middle + side * step
            };
            x = *column;
            edge.gaps.push((x, y));
        }
    }
}

/// How many callers are before each card at most. Circles are cut open.
fn columns(count: usize, edges: &[Edge]) -> Vec<usize> {
    let mut next = vec![Vec::new(); count];
    let mut has_caller = vec![false; count];
    for edge in edges.iter().filter(|edge| edge.from != edge.to) {
        next[edge.from].push(edge.to);
        has_caller[edge.to] = true;
    }
    // Starting with those that nobody calls cuts circles where people would.
    let starts = (0..count).filter(|&it| !has_caller[it]);
    let starts = starts.chain((0..count).filter(|&it| has_caller[it]));
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let mut state = vec![State::New; count];
    let mut done = Vec::new();
    let mut kept = vec![Vec::new(); count];
    for start in starts {
        if state[start] != State::New {
            continue;
        }
        state[start] = State::Open;
        let mut path = vec![(start, 0)];
        while let Some((card, at)) = path.last_mut() {
            let card = *card;
            let Some(&to) = next[card].get(*at) else {
                state[card] = State::Done;
                done.push(card);
                path.pop();
                continue;
            };
            *at += 1;
            if state[to] != State::Open {
                kept[card].push(to);
            }
            if state[to] == State::New {
                state[to] = State::Open;
                path.push((to, 0));
            }
        }
    }
    let mut columns = vec![0; count];
    for &card in done.iter().rev() {
        for &to in &kept[card] {
            columns[to] = columns[to].max(columns[card] + 1);
        }
    }
    columns
}

/// Puts connected cards into columns, and says how much room they need.
fn place_part(
    part: &[usize],
    cards: &mut [Card],
    column_of: &[usize],
    neighbors: &[Vec<usize>],
) -> (f32, f32) {
    let count = part.iter().map(|&card| column_of[card]).max().unwrap_or(0) + 1;
    let first = part.iter().map(|&card| column_of[card]).min().unwrap_or(0);
    let mut columns = vec![Vec::new(); count - first];
    for &card in part {
        columns[column_of[card] - first].push(card);
    }
    let mut rank = vec![0.; cards.len()];
    let note = |column: &[usize], rank: &mut [f32]| {
        for (at, &card) in column.iter().enumerate() {
            rank[card] = (at as f32 + 0.5) / column.len() as f32;
        }
    };
    for column in &columns {
        note(column, &mut rank);
    }
    // Each round brings cards closer to those that they are connected with.
    for round in 0..8 {
        let mut order: Vec<usize> = (0..columns.len()).collect();
        if round % 2 == 1 {
            order.reverse();
        }
        for at in order {
            let is_side = |other: usize| match round % 2 {
                0 => column_of[other] < at + first,
                _ => column_of[other] > at + first,
            };
            let mut average = HashMap::new();
            for &card in &columns[at] {
                let side = neighbors[card].iter().filter(|&&other| is_side(other));
                let (mut sum, mut count) = (0., 0.);
                for &other in side {
                    sum += rank[other];
                    count += 1.;
                }
                average.insert(card, if count > 0. { sum / count } else { rank[card] });
            }
            columns[at].sort_by(|a, b| average[a].total_cmp(&average[b]));
            note(&columns[at], &mut rank);
        }
    }
    // A column that is much taller than wide is hard to look at, so it gets several.
    let sizes: Vec<f32> = cards.iter().map(|card| card.height).collect();
    let heights = |column: &[usize]| -> f32 {
        let sum: f32 = column.iter().map(|&card| sizes[card] + CARD_GAP).sum();
        sum - CARD_GAP
    };
    let all: f32 = columns.iter().map(|column| heights(column)).sum();
    let limit = (all * (WIDTH + COLUMN_GAP) / 1.3).sqrt().max(1000.);
    let mut split: Vec<Vec<usize>> = Vec::new();
    for column in columns {
        let pieces = (heights(&column) / limit).ceil().max(1.) as usize;
        let size = column.len().div_ceil(pieces).max(1);
        split.extend(column.chunks(size).map(<[usize]>::to_vec));
    }
    let tallest = split
        .iter()
        .map(|column| heights(column))
        .fold(0., f32::max);
    let mut x = 0.;
    for column in &split {
        let mut y = (tallest - heights(column)) / 2.;
        for &card in column {
            cards[card].x = x;
            cards[card].y = y;
            y += cards[card].height + CARD_GAP;
        }
        x += WIDTH + COLUMN_GAP;
    }
    (x - COLUMN_GAP, tallest)
}
