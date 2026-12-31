//! Moving pictures made of characters, the same as in the web IDE. A scene only
//! says how bright each cell is. `view` gives them the colors of the theme.

mod clovers;
pub mod garden;
mod hills;
pub mod view;

/// From the lightest to the densest character.
const RAMP: &[u8] = b" .,:;-~=+*oxX#%@";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneKind {
    /// Clovers that grow at the right edge of an empty terminal.
    Clovers,
    /// A flight over hills at night, for the start page.
    Hills,
}

/// Which color of the theme a character gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    #[default]
    Green,
    Blue,
    Violet,
    Gold,
    Rose,
    /// For names and the ground.
    Quiet,
}

/// Positions of scenes are in widths of one character, in both directions.
pub struct Grid {
    pub columns: usize,
    pub rows: usize,
    /// How much taller than wide one character is.
    pub aspect: f32,
    light: Vec<f32>,
    /// 0 lets the brightness choose the character.
    glyph: Vec<u8>,
    inks: Vec<Ink>,
    /// The color of everything that is drawn from now on.
    ink: Ink,
}

impl Grid {
    pub fn new(columns: usize, rows: usize, aspect: f32) -> Self {
        Self {
            columns,
            rows,
            aspect,
            light: vec![0.; columns * rows],
            glyph: vec![0; columns * rows],
            inks: vec![Ink::Green; columns * rows],
            ink: Ink::Green,
        }
    }

    fn height(&self) -> f32 {
        self.rows as f32 * self.aspect
    }

    fn clear(&mut self) {
        self.light.fill(0.);
        self.glyph.fill(0);
        self.ink = Ink::Green;
    }

    fn cell(&self, column: i32, row: i32) -> Option<usize> {
        let inside =
            (0..self.columns as i32).contains(&column) && (0..self.rows as i32).contains(&row);
        inside.then(|| row as usize * self.columns + column as usize)
    }

    /// Covers a cell. What was there before is gone.
    fn put(&mut self, column: i32, row: i32, light: f32, glyph: u8) {
        if let Some(cell) = self.cell(column, row) {
            self.light[cell] = light;
            self.glyph[cell] = glyph;
            self.inks[cell] = self.ink;
        }
    }

    /// Draws only where nothing brighter is yet.
    fn put_behind(&mut self, column: i32, row: i32, light: f32, glyph: u8) {
        if self
            .cell(column, row)
            .is_some_and(|cell| self.light[cell] <= light)
        {
            self.put(column, row, light, glyph);
        }
    }

    fn row_at(&self, y: f32) -> i32 {
        (y / self.aspect).floor() as i32
    }

    /// The characters of a row with their brightness and color.
    pub fn row(&self, row: usize) -> impl Iterator<Item = (char, f32, Ink)> {
        let cells = row * self.columns..(row + 1) * self.columns;
        cells.map(|cell| {
            let light = self.light[cell];
            let glyph = match (light, self.glyph[cell]) {
                (light, _) if light <= 0.02 => b' ',
                (_, 0) => RAMP[(1 + (light * RAMP.len() as f32) as usize).min(RAMP.len() - 1)],
                (_, glyph) => glyph,
            };
            (glyph as char, light, self.inks[cell])
        })
    }
}

/// Random numbers that are the same every time for the same seed.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = (self.0 ^ self.0 >> 15).wrapping_mul(1 | self.0);
        t = t.wrapping_add((t ^ t >> 7).wrapping_mul(61 | t)) ^ t;
        (t ^ t >> 14) as f32 / 4_294_967_296.
    }
}

/// A fixed random number from 0 to 1 for every cell.
fn noise_at(i: i32) -> f32 {
    let mut t = (i as u32 ^ 0x5bd1_e995).wrapping_mul(0x27d4_eb2d);
    t = (t ^ t >> 15).wrapping_mul(0x85eb_ca6b);
    (t ^ t >> 13) as f32 / 4_294_967_296.
}

/// Goes smoothly from 0 to 1 while `x` goes from `from` to `to`.
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// From 0 to 1, slightly too far and back, like a leaf that opens.
fn unfold(t: f32) -> f32 {
    let back = t.clamp(0., 1.) - 1.;
    1. + 2.4 * back.powi(3) + 1.4 * back.powi(2)
}

/// A band of light that crosses the picture again and again.
fn band(position: f32, width: f32) -> f32 {
    (-(position / width).powi(2)).exp()
}

/// How deep a point is inside one heart of a clover leaf that points along x:
/// 0 at the edge, up to 1 inside.
fn heart_depth(x: f32, y: f32) -> f32 {
    const X: f32 = 0.66;
    const Y: f32 = 0.225;
    const LOBE: f32 = 0.285;
    let side = y.abs();
    let t = ((x * X + side * Y) / (X * X + Y * Y)).clamp(0., 1.);
    let distance = (x - X * t).hypot(side - Y * t);
    (LOBE * t - distance) / LOBE
}

struct Leaf {
    x: f32,
    y: f32,
    radius: f32,
    turn: f32,
    hearts: u8,
    shade: f32,
}

fn draw_leaf(grid: &mut Grid, leaf: &Leaf) {
    let Leaf { x, y, radius, .. } = *leaf;
    if radius < 0.6 {
        return;
    }
    let part = std::f32::consts::TAU / f32::from(leaf.hearts);
    let (sin, cos) = leaf.turn.sin_cos();
    for row in grid.row_at(y - radius)..=grid.row_at(y + radius) {
        for column in (x - radius) as i32 - 1..=(x + radius).ceil() as i32 + 1 {
            let dx = (column as f32 + 0.5 - x) / radius;
            let dy = ((row as f32 + 0.5) * grid.aspect - y) / radius;
            let along = dx * cos + dy * sin;
            let across = dy * cos - dx * sin;
            let distance = along.hypot(across);
            if distance > 1.1 {
                continue;
            }
            let own = across.atan2(along);
            let angle = own - (own / part).round() * part;
            let depth = heart_depth(distance * angle.cos(), distance * angle.sin());
            if depth > 0.13 {
                let light = (0.3 + 0.6 * distance.powf(1.5) - dy * 0.14) * leaf.shade;
                grid.put(column, row, light.clamp(0., 1.), 0);
            } else if depth > -0.25 {
                // Hides what is right behind, so that the hearts stay apart.
                grid.put(column, row, 0., 0);
            }
        }
    }
}

trait Scene {
    fn draw(&self, grid: &mut Grid, time: f32);
}

/// A scene with its grid.
pub struct Picture {
    pub grid: Grid,
    scene: Box<dyn Scene>,
    /// The moment shown when nothing may move.
    still: f32,
}

impl Picture {
    pub fn new(kind: SceneKind, columns: usize, rows: usize, aspect: f32, seed: u32) -> Self {
        let grid = Grid::new(columns, rows, aspect);
        let random = Random(seed);
        let (scene, still): (Box<dyn Scene>, f32) = match kind {
            SceneKind::Clovers => (Box::new(clovers::Clovers::new(&grid, random)), 40.),
            SceneKind::Hills => (Box::new(hills::Hills::new(random)), 4.),
        };
        Self { grid, scene, still }
    }

    /// `time` is in seconds. Without one, the picture stands still.
    pub fn draw(&mut self, time: Option<f32>) {
        self.grid.clear();
        self.scene.draw(&mut self.grid, time.unwrap_or(self.still));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn draws_at_every_size() {
        for kind in [SceneKind::Clovers, SceneKind::Hills] {
            for (columns, rows) in [(0, 0), (1, 1), (7, 3), (90, 14), (240, 60)] {
                let mut picture = Picture::new(kind, columns, rows, 1.9, 7);
                for time in [None, Some(0.), Some(3.5), Some(500.)] {
                    picture.draw(time);
                }
            }
            let mut picture = Picture::new(kind, 120, 30, 1.9, 7);
            picture.draw(None);
            let shown = (0..30)
                .flat_map(|row| picture.grid.row(row))
                .filter(|(char, ..)| *char != ' ')
                .count();
            assert!(shown > 150, "{kind:?} shows {shown}");
        }
    }
}
