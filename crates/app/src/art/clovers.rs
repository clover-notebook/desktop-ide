use super::{Grid, Leaf, Random, Scene, band, draw_leaf, noise_at, smooth, unfold};

struct Plant {
    x: f32,
    radius: f32,
    tall: f32,
    start: f32,
    hearts: u8,
    phase: f32,
    lean: f32,
}

struct Speck {
    x: f32,
    start: f32,
    speed: f32,
    phase: f32,
}

/// Clovers come up one after the other: a few tall ones on the right, and small
/// ones here and there in the grass.
pub struct Clovers {
    plants: Vec<Plant>,
    pollen: Vec<Speck>,
    seed: i32,
}

impl Clovers {
    pub fn new(grid: &Grid, mut random: Random) -> Self {
        let columns = grid.columns as f32;
        let room = grid.height().min(46.);
        let mut places = Vec::new();
        let mut x = columns - 62.;
        while x > 4. {
            let radius = 2.6 + random.next() * 1.2;
            let tall = room * (0.14 + random.next() * 0.16);
            places.push((x, radius, tall, 4. + random.next() * 24.));
            x -= 22. + random.next() * 26.;
        }
        for (i, (from_right, part)) in [(38., 0.34), (24., 0.5), (9., 0.68)]
            .into_iter()
            .enumerate()
        {
            let order = 2. - i as f32;
            places.push((
                columns - from_right + random.next() * 3.,
                (room * 0.2).clamp(3., 7.) * (1. - order * 0.14),
                room * (part + random.next() * 0.07),
                1. + order * 6.,
            ));
        }
        let plants = places
            .into_iter()
            .map(|(x, radius, tall, start)| Plant {
                x,
                radius,
                tall,
                start,
                hearts: if random.next() < 0.35 { 4 } else { 3 },
                phase: random.next() * std::f32::consts::TAU,
                lean: (random.next() - 0.5) * 5.,
            })
            .collect();
        let count = ((grid.columns * grid.rows) as f32 / 200.).clamp(3., 26.) as usize;
        let pollen = (0..count)
            .map(|_| Speck {
                x: random.next() * columns,
                start: random.next(),
                speed: 0.45 + random.next() * 0.5,
                phase: random.next() * std::f32::consts::TAU,
            })
            .collect();
        Self {
            plants,
            pollen,
            seed: (random.next() * 500.) as i32,
        }
    }

    /// Tufts of grass along the bottom that lean in a slow wind.
    fn draw_grass(&self, grid: &mut Grid, time: f32) {
        let last = grid.rows as i32 - 1;
        for column in 0..grid.columns as i32 {
            let x = column as f32;
            let tuft = (x * 0.21 + self.seed as f32).sin() + (x * 0.083).sin();
            let blade = noise_at(column + self.seed * 31);
            let grown = smooth(0., 1., time / 4. - noise_at(column * 7 + self.seed));
            if blade > 0.5 + tuft * 0.3 || grown == 0. {
                continue;
            }
            let wind =
                (time * 0.7 - x * 0.11).sin() + (noise_at(column * 3 + self.seed) - 0.5) * 0.9;
            let shape = match wind {
                _ if blade < 0.12 => b',',
                wind if wind > 0.55 => b'/',
                wind if wind < -0.55 => b'\\',
                _ => b'|',
            };
            let light = (0.35 + blade * 0.4 + 0.12 * wind) * grown;
            grid.put(column, last, light, shape);
            if blade > 0.3 && tuft > 0.7 {
                grid.put(
                    column,
                    last - 1,
                    light * 0.7,
                    if wind > 0. { b'\'' } else { b'`' },
                );
            }
        }
    }
}

impl Scene for Clovers {
    fn draw(&self, grid: &mut Grid, time: f32) {
        self.draw_grass(grid, time);
        let ground = grid.height() - grid.aspect / 2.;
        for plant in &self.plants {
            let &Plant {
                x,
                tall,
                start,
                phase,
                ..
            } = plant;
            let grown = smooth(0., 13., time - start);
            if grown == 0. {
                continue;
            }
            let sway = (time * 0.45 - x * 0.05).sin() * 1.1 + plant.lean;
            let stem_at = |up: f32| x + sway * up * up;
            let top = ground - tall * grown;
            // Light passes over the leaves from time to time.
            let shine = band((time * 7. + x).rem_euclid(170.), 9.);
            draw_leaf(
                grid,
                &Leaf {
                    x: stem_at(grown),
                    y: top,
                    radius: plant.radius * unfold(smooth(5., 16., time - start)),
                    turn: phase + sway * 0.05 + (time * 0.3 + phase).sin() * 0.12,
                    hearts: plant.hearts,
                    shade: 0.95 + 0.55 * shine,
                },
            );
            // Afterwards, so that it reaches the middle between the hearts.
            let mut y = ground;
            while y > top {
                let up = (ground - y) / tall;
                let slope = stem_at(up + 0.1) - stem_at(up - 0.1);
                let stroke = match slope {
                    slope if slope > 0.7 => b'/',
                    slope if slope < -0.7 => b'\\',
                    _ => b'|',
                };
                let row = grid.row_at(y);
                grid.put_behind(stem_at(up).floor() as i32, row, 0.42 + 0.2 * up, stroke);
                y -= grid.aspect;
            }
        }
        for speck in &self.pollen {
            let way = (speck.start + time * speck.speed / grid.height()).fract();
            let glint = (time * 0.8 + speck.phase).sin().max(0.).powi(3);
            let light = smooth(0., 0.2, way)
                * (1. - smooth(0.7, 1., way))
                * smooth(0., 3., time)
                * (0.35 + 0.45 * glint);
            let column = speck.x + (time * 0.3 + speck.phase).sin() * 4.;
            let row = ((1. - way) * grid.rows as f32) as i32;
            grid.put_behind(
                column as i32,
                row,
                light,
                if light > 0.6 { b'+' } else { b'.' },
            );
        }
    }
}
