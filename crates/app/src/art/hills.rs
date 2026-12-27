use super::{Grid, Random, Scene, band, noise_at, smooth};

/// A flight over hills in the wind, with curtains of light in the sky.
pub struct Hills {
    offset: f32,
    drift: f32,
    /// How far away each line of the ground is.
    steps: Vec<f32>,
}

impl Hills {
    pub fn new(mut random: Random) -> Self {
        let steps = std::iter::successors(Some(9.), |far| Some(far * 1.04));
        Self {
            offset: random.next() * 100.,
            drift: if random.next() < 0.5 { 1. } else { -1. },
            steps: steps.take_while(|far| *far < 210.).collect(),
        }
    }

    fn hill(&self, x: f32, z: f32) -> f32 {
        (x * 0.055 + self.offset).sin() * 5.
            + (z * 0.075 + x * 0.02).sin() * 6.
            + (x * 0.13 - z * 0.11 + self.offset).sin() * 1.8
    }
}

impl Scene for Hills {
    fn draw(&self, grid: &mut Grid, time: f32) {
        let (offset, drift) = (self.offset, self.drift);
        let height = grid.height();
        let horizon = height * 0.6;
        let risen = smooth(0., 1.8, time);
        let ahead = time * 9.;
        for column in 0..grid.columns as i32 {
            let across = (column as f32 - grid.columns as f32 / 2.) / grid.columns as f32;
            // Curtains of light: a few slow waves decide where they hang.
            let curtain = (across * 9. + time * 0.35 * drift + offset).sin()
                + (across * 23. - time * 0.5 + offset * 2.).sin() * 0.6;
            let lower = height * (0.34 + 0.07 * (across * 6. + time * 0.3).sin());
            let strength = (curtain * 0.5 + 0.25).clamp(0., 1.) * risen;
            let fold = 0.7 + 0.3 * (column as f32 * 0.45 + time * 1.4).sin();
            for row in 0..grid.row_at(horizon) + 1 {
                let y = row as f32 * grid.aspect;
                let cell = row * grid.columns as i32 + column;
                let shape = if y < lower {
                    (y / lower).powf(1.6)
                } else {
                    band(y - lower, 4.)
                };
                let glow = strength * fold * 0.7 * shape;
                if glow > 0.05 {
                    let glyph = if glow > 0.2 {
                        b'|'
                    } else if glow > 0.1 {
                        b':'
                    } else {
                        b'.'
                    };
                    grid.put(column, row, glow, glyph);
                } else if noise_at(cell) > 0.985 {
                    let light = risen * (0.3 + 0.25 * (time * 2. + cell as f32).sin());
                    let glyph = if noise_at(cell + 7) > 0.8 { b'+' } else { b'.' };
                    grid.put(column, row, light, glyph);
                }
            }
            // From near to far, a hill hides everything behind it that is lower.
            let mut covered = grid.rows as i32;
            for &z in &self.steps {
                if covered <= 0 {
                    break;
                }
                let x = across * z * 1.9 + time * 2. * drift;
                let far = z + ahead;
                let top = self.hill(x, far);
                let y = horizon + ((17. - top * risen) * height * 0.62) / z;
                let row = grid.row_at(y).max(0);
                if row >= covered {
                    continue;
                }
                let slope_x = self.hill(x + 1., far) - top;
                let slope_z = self.hill(x, far + 1.) - top;
                let lit = (0.4 + slope_x * 0.85 * drift - slope_z * 1.1).clamp(0., 1.);
                let fog = (1.12 - z / 215.).clamp(0., 1.);
                // Gusts of wind bend the grass, and it shines there.
                let gust = band((x * 0.06 + far * 0.045 - time * 1.6).sin() - 1., 0.16);
                let tuft = noise_at((x * 1.3).floor() as i32 * 977 + (far * 1.3).floor() as i32);
                let light =
                    (0.06 + 0.6 * lit + 0.5 * gust * lit + (tuft - 0.5) * 0.24) * fog * risen;
                let light = light.clamp(0.05, 1.);
                for at in row..covered {
                    grid.put(
                        column,
                        at,
                        if at == row {
                            (light + 0.1).min(1.)
                        } else {
                            light
                        },
                        0,
                    );
                }
                covered = row;
            }
        }
    }
}
