//! A project as a garden: each file is a plant. Its kind says what it is, its height
//! how long it is. The plants bend in the wind and under a hand, and grow when their
//! files do.

use std::f32::consts::{PI, TAU};

use super::{Grid, Ink, Leaf, Random, band, draw_leaf, noise_at, smooth};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    /// A source file of C.
    Clover,
    /// A source file of C++.
    Daisy,
    /// A header.
    Fern,
    /// A notebook.
    Bells,
    /// Notes in Markdown.
    Mushroom,
    /// A file that says how to build.
    Cactus,
    /// Everything else.
    Reed,
}

/// What is known about a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Seed {
    pub species: Species,
    /// Plants of the same bed grow beside each other.
    pub bed: usize,
    pub lines: usize,
    /// Each has a leaf that falls.
    pub todos: usize,
    /// Each is a berry.
    pub tests: usize,
    /// A butterfly visits it.
    pub is_fresh: bool,
}

/// What the mouse does, in the units of the garden.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    pub x: f32,
    pub y: f32,
    /// How fast it moves to the right.
    pub speed: f32,
}

struct Plant {
    seed: Seed,
    x: f32,
    /// How high it is now, and how high it wants to be.
    tall: f32,
    goal: f32,
    /// How far the top is pushed to the side, and how fast that changes.
    bend: f32,
    speed: f32,
    phase: f32,
    lean: f32,
    /// From 0 to 1, for small differences between plants of one kind.
    own: f32,
}

struct Bed {
    name: String,
    from: f32,
    to: f32,
}

/// Something light that the wind carries.
struct Speck {
    x: f32,
    y: f32,
    push: f32,
    phase: f32,
}

pub struct Garden {
    plants: Vec<Plant>,
    beds: Vec<Bed>,
    specks: Vec<Speck>,
    /// How far the garden goes to the right.
    pub width: f32,
    /// Of the sky and the plants, without the ground.
    height: f32,
    longest: f32,
    time: f32,
}

/// Rows below the plants, for the names of the beds.
const SOIL: usize = 2;
const MARGIN: f32 = 8.;

impl Garden {
    /// The seeds of a bed have to be beside each other. `height` is the one of the
    /// grid that it will be drawn on, in widths of a character.
    pub fn new(seeds: Vec<Seed>, beds: &[String], height: f32, aspect: f32) -> Self {
        let mut random = Random(11);
        let height = (height - SOIL as f32 * aspect).max(1.);
        let longest = seeds.iter().map(|seed| seed.lines).max().unwrap_or(0);
        let mut garden = Self {
            plants: Vec::new(),
            beds: Vec::new(),
            specks: Vec::new(),
            width: 0.,
            height,
            // A few short files alone are no big plants.
            longest: longest.max(300) as f32,
            time: 0.,
        };
        let mut x = MARGIN;
        let mut last = None;
        for seed in seeds {
            if last != Some(seed.bed) {
                if last.is_some() {
                    x += 7.;
                }
                garden.beds.push(Bed {
                    name: beds.get(seed.bed).cloned().unwrap_or_default(),
                    from: x,
                    to: x,
                });
                last = Some(seed.bed);
            }
            let goal = garden.height_for(&seed, seed.lines);
            let half = reach(seed.species, goal) * 0.85 + 0.5;
            // A name needs room below its bed, even for a single plant.
            x += half;
            garden.plants.push(Plant {
                x,
                tall: 0.,
                goal,
                bend: 0.,
                speed: 0.,
                phase: random.next() * TAU,
                lean: (random.next() - 0.5) * 3.,
                own: random.next(),
                seed,
            });
            x += half + random.next() * 2.5;
            if let Some(bed) = garden.beds.last_mut() {
                x = x.max(bed.from + bed.name.chars().count() as f32 + 2.);
                bed.to = x;
            }
        }
        garden.width = x + MARGIN;
        let count = (garden.width / 9.).clamp(12., 140.) as usize;
        garden.specks = (0..count)
            .map(|_| Speck {
                x: random.next() * garden.width,
                y: height * (0.1 + 0.8 * random.next()),
                push: 0.,
                phase: random.next() * TAU,
            })
            .collect();
        garden
    }

    /// Long files are much longer than short ones, so the height follows the root.
    fn height_for(&self, seed: &Seed, lines: usize) -> f32 {
        if lines == 0 {
            return 0.;
        }
        let part = (lines as f32 / self.longest).sqrt().min(1.);
        let room = match seed.species {
            Species::Clover | Species::Daisy | Species::Reed => 0.69,
            Species::Bells => 0.66,
            Species::Fern => 0.55,
            Species::Cactus => 0.5,
            Species::Mushroom => 0.38,
        };
        let least = 4.5_f32.min(self.height * 0.5);
        least + (self.height * room - least).max(0.) * part
    }

    /// Lets a plant grow to the height for this many lines.
    pub fn grow_to(&mut self, plant: usize, lines: usize) {
        let Some(seed) = self.plants.get(plant).map(|plant| plant.seed.clone()) else {
            return;
        };
        self.plants[plant].goal = self.height_for(&seed, lines);
    }

    /// The plant of a file that was here before, in another garden, goes on growing.
    pub fn take_over(&mut self, plant: usize, old: &Self, before: usize) {
        self.time = old.time;
        let (Some(plant), Some(before)) = (self.plants.get_mut(plant), old.plants.get(before))
        else {
            return;
        };
        plant.tall = before.tall * self.height / old.height.max(1.);
        plant.bend = before.bend;
        plant.speed = before.speed;
        plant.phase = before.phase;
        plant.lean = before.lean;
        plant.own = before.own;
    }

    /// The same for all plants of a garden with the same files.
    pub fn take_all_over(&mut self, old: &Self) {
        for index in 0..self.plants.len() {
            self.take_over(index, old, index);
        }
    }

    /// Everything as high as it wants to be, for windows where nothing moves.
    pub fn finish(&mut self) {
        for plant in &mut self.plants {
            plant.tall = plant.goal;
        }
    }

    /// Goes on for a moment. `held` is a plant that the hand holds.
    pub fn step(&mut self, passed: f32, hand: Option<Hand>, held: Option<usize>) {
        // After a pause, one long step would throw everything around.
        let passed = passed.clamp(0., 0.1);
        self.time += passed;
        let ground = self.height;
        for (index, plant) in self.plants.iter_mut().enumerate() {
            plant.tall += (plant.goal - plant.tall) * (passed * 3.2).min(1.);
            if plant.goal == 0. && plant.tall < 0.3 {
                plant.tall = 0.;
            }
            let mut push = 0.;
            if let Some(hand) = hand {
                if held == Some(index) {
                    let most = plant.tall * 0.9;
                    let wanted = (hand.x - plant.x).clamp(-most, most);
                    plant.bend += (wanted - plant.bend) * (passed * 14.).min(1.);
                    plant.speed = 0.;
                    continue;
                }
                let near = band(hand.x - plant.x, 9.);
                let above = ground - plant.tall - 8.;
                if hand.y > above && hand.y < ground {
                    push = hand.speed.clamp(-90., 90.) * near * 3.2;
                }
            }
            // A spring: two small steps stay calm where one long step would shake.
            for _ in 0..2 {
                let step = passed / 2.;
                plant.speed += (push - 34. * plant.bend - 3.4 * plant.speed) * step;
                plant.bend += plant.speed * step;
            }
            let most = plant.tall * 0.8;
            plant.bend = plant.bend.clamp(-most, most);
        }
        for speck in &mut self.specks {
            if let Some(hand) = hand {
                let near = band((hand.x - speck.x).hypot(hand.y - speck.y), 12.);
                speck.push += hand.speed.clamp(-90., 90.) * near * passed * 4.;
            }
            speck.push *= 1. - (passed * 1.5).min(1.);
            speck.x += (speck.push + 1.2 + (self.time * 0.4 + speck.phase).sin()) * passed;
            speck.y += (self.time * 0.8 + speck.phase).cos() * passed * 1.6;
            speck.x = speck.x.rem_euclid(self.width.max(1.));
        }
    }

    /// The top of a plant.
    fn tip(&self, plant: &Plant) -> (f32, f32) {
        let stem = self.stem(plant);
        stem.at(1.)
    }

    fn stem(&self, plant: &Plant) -> Stem {
        let calm = (self.time * 0.5 - plant.x * 0.05).sin() * 0.05 * plant.tall.min(24.);
        let stiff = match plant.seed.species {
            Species::Cactus | Species::Mushroom => 0.35,
            _ => 1.,
        };
        Stem {
            x: plant.x,
            ground: self.height,
            tall: plant.tall,
            side: (plant.lean + calm + plant.bend) * stiff,
        }
    }

    /// Which plant is at a place.
    pub fn plant_at(&self, x: f32, y: f32) -> Option<usize> {
        let near = |(index, plant): (usize, &Plant)| {
            if plant.tall == 0. {
                return None;
            }
            let reach = reach(plant.seed.species, plant.tall);
            let stem = self.stem(plant);
            let up = ((self.height - y) / plant.tall.max(1.)).clamp(0., 1.);
            let (top_x, top_y) = stem.at(1.);
            let from_top = (x - top_x).hypot(y - top_y);
            let from_stem = (x - stem.at(up).0).abs();
            let is_inside = y > top_y - reach && y < self.height + 2.;
            let is_near = is_inside && from_stem < (reach * 0.5).max(2.2);
            (is_near || from_top < reach * 1.05).then_some((index, from_stem.min(from_top)))
        };
        let found = self.plants.iter().enumerate().filter_map(near);
        found
            .min_by(|one, other| one.1.total_cmp(&other.1))
            .map(|(index, _)| index)
    }

    /// Where the top of a plant is, for its name.
    pub fn top_of(&self, plant: usize) -> Option<(f32, f32)> {
        let plant = self.plants.get(plant)?;
        let (x, y) = self.tip(plant);
        Some((x, y - reach(plant.seed.species, plant.tall)))
    }

    /// Draws what is seen from `from` on to the right.
    pub fn draw(&self, grid: &mut Grid, from: f32, chosen: Option<usize>) {
        grid.clear();
        self.draw_sky(grid, from);
        self.draw_ground(grid, from);
        let right = from + grid.columns as f32;
        let is_seen = |plant: &Plant| {
            let reach = reach(plant.seed.species, plant.tall) + plant.bend.abs() + 4.;
            plant.x + reach > from && plant.x - reach < right
        };
        // The chosen one last, so that nothing covers it.
        let order = (0..self.plants.len()).filter(|&index| Some(index) != chosen);
        for index in order.chain(chosen) {
            if let Some(plant) = self.plants.get(index).filter(|plant| is_seen(plant)) {
                self.draw_plant(grid, plant, from, Some(index) == chosen);
            }
        }
        self.draw_specks(grid, from);
    }

    /// Hills far away, which move slower than the garden, and a few stars.
    fn draw_sky(&self, grid: &mut Grid, from: f32) {
        let rows = grid.rows as f32 - SOIL as f32;
        for column in 0..grid.columns as i32 {
            let x = column as f32 + from * 0.25;
            let hill = (x * 0.021).sin() * 0.5 + (x * 0.047 + 1.7).sin() * 0.3 + 0.8;
            let top = (rows * (0.86 - hill * 0.16)) as i32;
            for row in top.max(0)..rows as i32 {
                let deep = (row - top) as f32;
                if noise_at(column + from as i32 / 4 + row * 977) > 0.45 + deep * 0.08 {
                    grid.put(column, row, 0.07, if deep < 1. { b'.' } else { b':' });
                }
            }
            let star = noise_at((x as i32) * 13 + 5);
            if star > 0.9 {
                let row = (noise_at(x as i32 * 7) * rows * 0.6) as i32;
                let shine = (self.time * (0.6 + star) + star * 90.).sin() * 0.5 + 0.5;
                grid.ink = Ink::Quiet;
                grid.put(
                    column,
                    row,
                    0.08 + shine * 0.2,
                    if star > 0.96 { b'+' } else { b'.' },
                );
                grid.ink = Ink::Green;
            }
        }
    }

    fn draw_ground(&self, grid: &mut Grid, from: f32) {
        let last = grid.rows as i32 - SOIL as i32 - 1;
        for column in 0..grid.columns as i32 {
            let x = column as f32 + from;
            let at = x.floor() as i32;
            let tuft = (x * 0.21).sin() + (x * 0.083).sin();
            let blade = noise_at(at);
            if blade < 0.62 + tuft * 0.25 {
                let near = self.nearest(x);
                let wind = (self.time * 0.8 - x * 0.11).sin() + near * 0.35;
                let shape = match wind {
                    _ if blade < 0.12 => b',',
                    wind if wind > 0.6 => b'/',
                    wind if wind < -0.6 => b'\\',
                    _ => b'|',
                };
                let light = 0.3 + blade * 0.35 + 0.1 * wind.clamp(-1., 1.);
                grid.put(column, last, light, shape);
                if blade > 0.3 && tuft > 0.6 {
                    let tip = if wind > 0. { b'\'' } else { b'`' };
                    grid.put(column, last - 1, light * 0.6, tip);
                }
            }
            grid.ink = Ink::Quiet;
            let crumbs = b"=~-="[(noise_at(at * 3) * 4.) as usize % 4];
            grid.put(column, last + 1, 0.2 + noise_at(at * 5) * 0.16, crumbs);
            grid.ink = Ink::Green;
        }
        grid.ink = Ink::Quiet;
        for bed in &self.beds {
            // A name stays readable as long as something of its bed is seen.
            let long = bed.name.chars().count() as f32;
            let start = bed
                .from
                .max(from + 1.)
                .min((bed.to - long - 1.).max(bed.from));
            for (i, char) in bed.name.chars().enumerate() {
                let char = if char.is_ascii_graphic() {
                    char as u8
                } else {
                    b'_'
                };
                let column = (start - from) as i32 + i as i32;
                grid.put(column, last + 2, 0.75, char);
            }
        }
        grid.ink = Ink::Green;
    }

    /// How far the plant near a place is bent, for the grass below it.
    fn nearest(&self, x: f32) -> f32 {
        let next = self.plants.partition_point(|plant| plant.x < x);
        let near = |index: usize| self.plants.get(index).map(|it| ((it.x - x).abs(), it.bend));
        let two = [next.checked_sub(1).and_then(near), near(next)];
        let nearest = two
            .into_iter()
            .flatten()
            .min_by(|one, other| one.0.total_cmp(&other.0));
        nearest.map_or(0., |(far, bend)| bend * band(far, 6.))
    }

    fn draw_plant(&self, grid: &mut Grid, plant: &Plant, from: f32, is_chosen: bool) {
        if plant.tall < 0.8 {
            return;
        }
        let mut stem = self.stem(plant);
        stem.x -= from;
        // Light passes over the garden from time to time.
        let passes = band((self.time * 16. - plant.x).rem_euclid(230.) - 20., 9.);
        let pen = Pen {
            shade: 0.9 + 0.45 * passes + if is_chosen { 0.22 } else { 0. },
            radius: reach(plant.seed.species, plant.tall),
            time: self.time,
            plant,
        };
        match plant.seed.species {
            Species::Clover => pen.clover(grid, &stem),
            Species::Daisy => pen.daisy(grid, &stem),
            Species::Fern => pen.fern(grid, &stem),
            Species::Bells => pen.bells(grid, &stem),
            Species::Mushroom => pen.mushroom(grid, &stem),
            Species::Cactus => pen.cactus(grid, &stem),
            Species::Reed => pen.reed(grid, &stem),
        }
        pen.berries(grid, &stem);
        pen.falling(grid, &stem);
        if plant.seed.is_fresh {
            pen.butterfly(grid, &stem);
        }
        grid.ink = Ink::Green;
    }

    fn draw_specks(&self, grid: &mut Grid, from: f32) {
        grid.ink = Ink::Gold;
        for speck in &self.specks {
            let glow = (self.time * 1.3 + speck.phase).sin() * 0.5 + 0.5;
            let light = 0.12 + glow * 0.5 + speck.push.abs().min(20.) * 0.02;
            let shape = if glow > 0.8 { b'*' } else { b'.' };
            let row = grid.row_at(speck.y);
            grid.put_behind((speck.x - from).floor() as i32, row, light, shape);
        }
        grid.ink = Ink::Green;
    }
}

/// How far the flower or the leaves of a plant go around its top.
fn reach(species: Species, tall: f32) -> f32 {
    match species {
        Species::Clover => (2.6 + tall * 0.2).min(12.),
        Species::Daisy => (2.6 + tall * 0.19).min(11.5),
        Species::Fern => (3. + tall * 0.5).min(17.),
        Species::Bells => (3. + tall * 0.17).min(8.5),
        Species::Mushroom => (2.6 + tall * 0.5).min(12.),
        Species::Cactus => (1.8 + tall * 0.2).min(6.5),
        Species::Reed => (1.8 + tall * 0.08).min(4.),
    }
}

struct Stem {
    x: f32,
    ground: f32,
    tall: f32,
    side: f32,
}

impl Stem {
    /// A place on it, from 0 at the ground to 1 at the top.
    fn at(&self, up: f32) -> (f32, f32) {
        let side = self.side * up * up;
        // What leans far to the side is less high.
        let lower = (self.side * up).abs() * up * 0.28;
        (self.x + side, self.ground - self.tall * up + lower)
    }

    fn stroke_at(&self, up: f32) -> u8 {
        let (low, high) = (self.at(up - 0.06), self.at(up + 0.06));
        stroke((high.0 - low.0) / (low.1 - high.1).max(0.01))
    }
}

/// The character for a line with this slope: how far it goes right on its way up.
fn stroke(slope: f32) -> u8 {
    match slope {
        slope if slope.abs() > 1.6 => b'_',
        slope if slope > 0.3 => b'/',
        slope if slope < -0.3 => b'\\',
        _ => b'|',
    }
}

/// What draws one plant.
struct Pen<'a> {
    plant: &'a Plant,
    shade: f32,
    radius: f32,
    time: f32,
}

impl Pen<'_> {
    fn put(&self, grid: &mut Grid, x: f32, y: f32, light: f32, glyph: u8) {
        let light = (light * self.shade).clamp(0., 1.);
        let row = grid.row_at(y);
        grid.put(x.floor() as i32, row, light, glyph);
    }

    fn stem(&self, grid: &mut Grid, stem: &Stem, to: f32) {
        let steps = (stem.tall * 1.4) as usize + 2;
        for step in 0..=steps {
            let up = step as f32 / steps as f32 * to;
            let (x, y) = stem.at(up);
            self.put(grid, x, y - 0.1, 0.42 + up * 0.2, stem.stroke_at(up));
        }
    }

    /// An oval that is lit from above. It hides what is behind it.
    fn oval(&self, grid: &mut Grid, (x, y): (f32, f32), (wide, high): (f32, f32), turn: f32) {
        let (sin, cos) = turn.sin_cos();
        let most = wide.max(high);
        for row in grid.row_at(y - most)..=grid.row_at(y + most) {
            for column in (x - most) as i32 - 1..=(x + most) as i32 + 1 {
                let dx = column as f32 + 0.5 - x;
                let dy = (row as f32 + 0.5) * grid.aspect - y;
                let along = (dx * cos + dy * sin) / wide;
                let across = (dy * cos - dx * sin) / high;
                let distance = along.hypot(across);
                if distance < 1. {
                    let light = 0.62 - dy / most * 0.3 - distance * 0.22 - dx / most * 0.1;
                    grid.put(column, row, (light * self.shade).clamp(0.05, 1.), 0);
                }
            }
        }
    }

    /// Small leaves in pairs along the stem of a high plant.
    fn side_leaves(&self, grid: &mut Grid, stem: &Stem, long: f32) {
        let pairs = (stem.tall / 9.) as usize;
        for pair in 0..pairs {
            let up = (pair as f32 + 0.8) / (pairs as f32 + 0.9);
            let (x, y) = stem.at(up);
            let side = if pair % 2 == 0 { 1. } else { -1. };
            let size = long * (1.1 - up * 0.45);
            let turn = -0.45 * side + stem.side * 0.012;
            self.oval(
                grid,
                (x + side * size * 0.95, y - size * 0.35),
                (size, size * 0.42),
                turn,
            );
        }
    }

    fn clover(&self, grid: &mut Grid, stem: &Stem) {
        self.side_leaves(grid, stem, self.radius * 0.5);
        let (x, y) = stem.at(1.);
        let sway = stem.side * 0.05;
        draw_leaf(
            grid,
            &Leaf {
                x,
                y,
                radius: self.radius,
                turn: self.plant.phase + sway + (self.time * 0.3 + self.plant.phase).sin() * 0.1,
                hearts: if self.plant.own < 0.25 { 4 } else { 3 },
                shade: self.shade,
            },
        );
        self.stem(grid, stem, 1.);
    }

    fn daisy(&self, grid: &mut Grid, stem: &Stem) {
        self.side_leaves(grid, stem, self.radius * 0.6);
        self.stem(grid, stem, 0.97);
        let (x, y) = stem.at(1.);
        let petals = 7. + (self.plant.own * 3.).floor();
        let turn = self.plant.phase + stem.side * 0.05;
        let radius = self.radius;
        for row in grid.row_at(y - radius)..=grid.row_at(y + radius) {
            for column in (x - radius) as i32 - 1..=(x + radius) as i32 + 1 {
                let dx = (column as f32 + 0.5 - x) / radius;
                let dy = ((row as f32 + 0.5) * grid.aspect - y) / radius;
                let distance = dx.hypot(dy);
                let part = ((dy.atan2(dx) + turn) * petals / 2.).cos().abs();
                if distance < 0.34 {
                    grid.ink = Ink::Gold;
                    let light = 0.85 - distance - dy * 0.4;
                    grid.put(column, row, (light * self.shade).clamp(0., 1.), 0);
                } else if distance < 0.62 + 0.42 * part {
                    grid.ink = Ink::Blue;
                    let light = 0.3 + part * 0.45 - dy * 0.16 + distance * 0.12;
                    grid.put(column, row, (light * self.shade).clamp(0.05, 1.), 0);
                } else if distance < 1. {
                    grid.put(column, row, 0., 0);
                }
            }
        }
    }

    /// Leaves that go up and fall over to both sides, with smaller ones along them.
    fn fern(&self, grid: &mut Grid, stem: &Stem) {
        let count = 3 + (stem.tall / 5.).min(4.) as i32;
        for i in 0..count {
            // From the outer ones to the one in the middle.
            let place = (i as f32 + 0.5) / count as f32 * 2. - 1.;
            let wide = place * self.radius + stem.side * 0.8;
            let high = stem.tall * (1. - place.abs() * 0.35);
            let sway = (self.time * 0.6 + self.plant.phase + i as f32).sin() * 0.35;
            let steps = (high * 1.2) as usize + 3;
            let at = |up: f32| {
                let x = stem.x + (wide + sway) * up.powf(1.3);
                let fall = place.abs() * high * 0.75 * up.powi(3);
                (x, stem.ground - high * (up * (PI / 2.)).sin() + fall)
            };
            for step in 0..=steps {
                let up = step as f32 / steps as f32;
                let (x, y) = at(up);
                let next = at(up + 0.05);
                let slope = (next.0 - x) / (y - next.1).max(0.01);
                let light = 0.36 + up * 0.35;
                self.put(grid, x, y, light, stroke(slope));
                if up > 0.3 && step % 3 == 0 {
                    let long = ((1. - up) * 3.2 + 0.6).min(high * 0.12);
                    for side in [-1., 1.] {
                        for far in 1..=(long as i32) {
                            let x = x + side * far as f32;
                            let shape = if side < 0. { b'~' } else { b'=' };
                            let y = y - far as f32 * 0.25;
                            self.put(grid, x, y, light * (1. - far as f32 * 0.14), shape);
                        }
                    }
                }
            }
        }
    }

    /// A stem that bows under bells, which glow slowly.
    fn bells(&self, grid: &mut Grid, stem: &Stem) {
        self.side_leaves(grid, stem, self.radius * 0.55);
        self.stem(grid, stem, 1.);
        let count = 2 + (stem.tall / 8.).min(4.) as usize;
        for i in 0..count {
            let up = 1. - i as f32 * 0.6 / count as f32;
            let side = if i % 2 == 0 { 1. } else { -1. };
            let (x, y) = stem.at(up);
            let size = self.radius * (0.42 + 0.1 * (i as f32).min(2.));
            let swing = (self.time * 1.1 + self.plant.phase + i as f32).sin() * 0.3
                - self.plant.speed * 0.02;
            let (x, y) = (x + side * size * 1.1 + swing, y + size * 0.4);
            let glow = (self.time * 0.9 + self.plant.phase + i as f32 * 1.4).sin() * 0.5 + 0.5;
            grid.ink = Ink::Violet;
            for row in grid.row_at(y - size)..=grid.row_at(y + size) {
                let down = ((row as f32 + 0.5) * grid.aspect - y) / size;
                // Narrow at the top, wide at the opening.
                let half = size * (0.42 + 0.5 * smooth(-1., 1., down));
                if !(-1. ..=1.).contains(&down) {
                    continue;
                }
                for column in (x - half).round() as i32..=(x + half).round() as i32 {
                    let across = (column as f32 + 0.5 - x) / half.max(0.5);
                    let light = 0.4 + glow * 0.35 - across.abs() * 0.2 - down * 0.12;
                    grid.put(column, row, (light * self.shade).clamp(0.05, 1.), 0);
                }
            }
            grid.ink = Ink::Gold;
            self.put(grid, x, y + size + 0.4, 0.4 + glow * 0.5, b'o');
            grid.ink = Ink::Green;
        }
    }

    fn mushroom(&self, grid: &mut Grid, stem: &Stem) {
        let (x, y) = stem.at(1.);
        let radius = self.radius;
        grid.ink = Ink::Quiet;
        let foot = (radius * 0.24).max(0.8);
        let mut down = y;
        while down < stem.ground {
            let up = ((stem.ground - down) / stem.tall).clamp(0., 1.);
            let middle = stem.at(up).0;
            for column in (middle - foot).round() as i32..=(middle + foot).round() as i32 {
                let across = (column as f32 + 0.5 - middle) / foot;
                self.put(grid, column as f32, down, 0.62 - across.abs() * 0.2, 0);
            }
            down += grid.aspect * 0.9;
        }
        let tilt = stem.side * 0.03;
        for row in grid.row_at(y - radius * 0.75)..=grid.row_at(y + radius * 0.2) {
            for column in (x - radius) as i32 - 1..=(x + radius) as i32 + 1 {
                let dx = (column as f32 + 0.5 - x) / radius;
                let dy = ((row as f32 + 0.5) * grid.aspect - y) / radius - dx * tilt;
                let cap = if dy < 0. { dy / 0.75 } else { dy / 0.2 };
                let distance = dx.hypot(cap);
                if distance > 1. {
                    continue;
                }
                // Round spots, which follow the shape of the cap.
                let spot = (dx * 5.5 + self.plant.phase).sin() * (dy * 9. + 1.).sin();
                grid.ink = if spot > 0.45 { Ink::Gold } else { Ink::Rose };
                let light = 0.55 - dy * 0.45 - distance * 0.18 + if spot > 0.45 { 0.3 } else { 0. };
                grid.put(column, row, (light * self.shade).clamp(0.05, 1.), 0);
            }
        }
        grid.ink = Ink::Green;
    }

    fn cactus(&self, grid: &mut Grid, stem: &Stem) {
        let thick = (self.radius * 0.42).max(1.3);
        let column_of = |grid: &mut Grid, x: f32, low: f32, high: f32, thick: f32| {
            let mut y = low;
            while y > high {
                let round = ((y - high) / thick).clamp(0., 1.);
                let half = thick * (1. - (1. - round).powi(2)).sqrt().max(0.35);
                let lean = stem.at(((stem.ground - y) / stem.tall).clamp(0., 1.)).0 - stem.x;
                let middle = x + lean;
                for column in (middle - half).round() as i32..=(middle + half).round() as i32 {
                    let across = (column as f32 + 0.5 - middle) / thick;
                    let rib = (across * 5.).cos() * 0.13;
                    let light = 0.52 - across * 0.2 + rib;
                    let shape = if noise_at(column * 31 + (y * 7.) as i32) > 0.9 {
                        b'*'
                    } else {
                        0
                    };
                    self.put(grid, column as f32, y, light, shape);
                }
                y -= grid.aspect * 0.9;
            }
        };
        let top = stem.ground - stem.tall;
        if stem.tall > 7. {
            for (side, low, high) in [(1., 0.34, 0.72), (-1., 0.48, 0.88)] {
                let thin = thick * 0.6;
                let x = stem.x + side * (thick + thin + 1.2);
                let low = stem.ground - stem.tall * low;
                column_of(grid, x, low, stem.ground - stem.tall * high, thin);
                let mut near = thick * 0.6;
                while near < thick + thin + 1.2 {
                    self.put(grid, stem.x + side * near, low, 0.5, b'=');
                    near += 1.;
                }
            }
        }
        column_of(grid, stem.x, stem.ground - 0.2, top, thick);
        grid.ink = Ink::Rose;
        let tip = stem.at(1.).0;
        for (dx, shape, light) in [(-1.6, b'\\', 0.6), (-0.5, b'@', 0.95), (0.6, b'/', 0.6)] {
            self.put(grid, tip + dx, top - grid.aspect * 0.5, light, shape);
        }
        grid.ink = Ink::Green;
    }

    fn reed(&self, grid: &mut Grid, stem: &Stem) {
        for i in 0..3 {
            let side = i as f32 - 1.;
            let part = [0.72, 1., 0.86][i];
            let one = Stem {
                x: stem.x + side * 1.8,
                ground: stem.ground,
                tall: stem.tall * part,
                side: stem.side * part + side * self.radius * 0.7,
            };
            self.stem(grid, &one, 1.);
            let long = (one.tall * 0.24).max(1.9);
            let mut far = 0.;
            grid.ink = Ink::Gold;
            while far < long {
                let (x, y) = one.at(1. - far / one.tall);
                for column in -1..=0 {
                    let light = 0.62 - far / long * 0.2 + column as f32 * 0.12;
                    self.put(grid, x + column as f32 + 0.5, y, light, b'#');
                }
                far += grid.aspect * 0.8;
            }
            grid.ink = Ink::Green;
        }
    }

    /// One for each test, up to as many as one can still count.
    fn berries(&self, grid: &mut Grid, stem: &Stem) {
        let count = self.plant.seed.tests.min(9);
        grid.ink = Ink::Rose;
        for i in 0..count {
            let up = 0.88 - i as f32 * 0.7 / count as f32;
            let (x, y) = stem.at(up);
            let side = if i % 2 == 0 { 1.6 } else { -1.6 };
            let glow = (self.time * 1.7 + i as f32 * 2.).sin() * 0.12;
            self.put(grid, x + side, y, 0.8 + glow, b'O');
        }
        grid.ink = Ink::Green;
    }

    /// Yellow leaves for what is still to do. They fall, and come again.
    fn falling(&self, grid: &mut Grid, stem: &Stem) {
        let (x, y) = stem.at(0.95);
        grid.ink = Ink::Gold;
        for i in 0..self.plant.seed.todos.min(6) {
            let own = noise_at(i as i32 * 97 + self.plant.x as i32);
            let way = (self.time * (0.07 + own * 0.04) + own).fract();
            let swing = (way * 11. + own * TAU).sin();
            let x = x + (own - 0.5) * self.radius * 2. + swing * 2.2 + way * 2.;
            let y = y + (stem.ground - y - 1.) * way;
            let shape = if swing > 0. { b'/' } else { b'\\' };
            self.put(grid, x, y, 0.9 * (1. - smooth(0.92, 1., way)), shape);
            self.put(grid, x + 1., y, 0.7 * (1. - smooth(0.92, 1., way)), b'_');
        }
        grid.ink = Ink::Green;
    }

    fn butterfly(&self, grid: &mut Grid, stem: &Stem) {
        let (x, y) = stem.at(1.);
        let turn = self.time * 0.7 + self.plant.phase;
        let away = self.radius + 3.;
        let x = x + turn.cos() * away + (self.time * 2.1).sin();
        let y = y - away * 0.5 + (turn * 1.7).sin() * away * 0.4;
        let is_open = (self.time * 5. + self.plant.phase).sin() > 0.;
        grid.ink = if self.plant.own < 0.5 {
            Ink::Violet
        } else {
            Ink::Blue
        };
        let wings: &[(f32, f32, u8)] = if is_open {
            &[
                (-2., -1., b'('),
                (-1., -1., b'%'),
                (1., -1., b'%'),
                (2., -1., b')'),
                (-1., 0., b'{'),
                (1., 0., b'}'),
            ]
        } else {
            &[
                (-1., -1., b'\\'),
                (1., -1., b'/'),
                (-1., 0., b'\''),
                (1., 0., b'\''),
            ]
        };
        for &(dx, rows, shape) in wings {
            grid.put(
                (x + dx).floor() as i32,
                grid.row_at(y) + rows as i32,
                0.9,
                shape,
            );
        }
        grid.put(x.floor() as i32, grid.row_at(y) - 1, 0.6, b'|');
        grid.put(x.floor() as i32, grid.row_at(y), 0.6, b'|');
        grid.ink = Ink::Green;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn seed(species: Species, bed: usize, lines: usize) -> Seed {
        Seed {
            species,
            bed,
            lines,
            todos: 2,
            tests: 3,
            is_fresh: true,
        }
    }

    fn all() -> Vec<Seed> {
        use Species::*;
        let kinds = [Clover, Daisy, Fern, Bells, Mushroom, Cactus, Reed];
        let lines = [0, 1, 40, 900, 5000];
        let mut seeds = Vec::new();
        for (bed, lines) in lines.into_iter().enumerate() {
            seeds.extend(kinds.map(|kind| seed(kind, bed, lines)));
        }
        seeds
    }

    #[test]
    fn draws_every_plant_at_every_size() {
        for (columns, rows) in [(0, 0), (1, 1), (9, 3), (140, 40), (260, 70)] {
            let names = ["src", "été", "", "a/b", "tests"].map(str::to_owned);
            let mut grid = Grid::new(columns, rows, 1.9);
            let mut garden = Garden::new(all(), &names, rows as f32 * 1.9, 1.9);
            let hand = Hand {
                x: 30.,
                y: 40.,
                speed: 400.,
            };
            for step in 0..60 {
                garden.step(0.05, Some(hand), (step > 30).then_some(9));
                garden.draw(&mut grid, step as f32 * 5., Some(step));
            }
        }
    }

    #[test]
    fn plants_come_back_after_a_gust_of_wind() {
        let mut garden = Garden::new(vec![seed(Species::Clover, 0, 400)], &[], 80., 1.9);
        garden.finish();
        let (x, y) = garden.tip(&garden.plants[0]);
        let hand = Hand { x, y, speed: 60. };
        for _ in 0..6 {
            garden.step(0.03, Some(hand), None);
        }
        let bent = garden.plants[0].bend;
        assert!(bent > 2., "{bent}");
        for _ in 0..200 {
            garden.step(0.03, None, None);
        }
        assert!(garden.plants[0].bend.abs() < 0.1);
    }

    #[test]
    fn finds_the_plant_under_the_hand() {
        let mut garden = Garden::new(all(), &[], 80., 1.9);
        garden.finish();
        for (index, plant) in garden.plants.iter().enumerate() {
            let (x, y) = garden.tip(plant);
            let found = garden.plant_at(x, y);
            assert_eq!(found, (plant.tall > 0.).then_some(index), "{index}");
        }
        assert_eq!(garden.plant_at(-50., 10.), None);
    }

    #[test]
    fn longer_files_are_higher() {
        let mut garden = Garden::new(
            [3, 30, 300, 3000]
                .map(|lines| seed(Species::Clover, 0, lines))
                .into(),
            &[],
            80.,
            1.9,
        );
        assert!(
            garden
                .plants
                .is_sorted_by(|one, other| one.goal < other.goal)
        );
        garden.grow_to(3, 0);
        for _ in 0..200 {
            garden.step(0.05, None, None);
        }
        assert_eq!(garden.plants[3].tall, 0.);
    }
}
