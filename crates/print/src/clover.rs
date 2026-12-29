//! The clover of the title page, drawn with characters like the scenes of the app.

const SHADES: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
pub const COLUMNS: usize = 92;
pub const LINES: usize = 46;

/// The four hearts of the logo. Zero or less is inside a heart whose tip is at the
/// center and that points along `along`.
fn heart(along: f64, across: f64) -> f64 {
    let x = across * 1.02;
    let y = along * 1.12 - 1.24;
    let round = x * x + y * y - 1.;
    round.powi(3) - x * x * y.powi(3)
}

fn brightness(line: usize, column: usize) -> usize {
    // A character is about twice as high as it is wide.
    let x = ((column as f64 + 0.5) / COLUMNS as f64 - 0.5) * 5.;
    let y = ((line as f64 + 0.5) / LINES as f64 - 0.5) * 5.;
    let is_vertical = y.abs() > x.abs();
    let (along, across) = if is_vertical { (y, x) } else { (x, y) };
    let depth = -heart(along.abs(), across);
    if depth <= 0. {
        return 0;
    }
    // Light comes from the upper left. A vein runs through every leaf, and the edge is
    // bright, so that the four stay apart.
    let light = 0.66 - 0.11 * (x + y);
    let vein = (0.35 + across.abs() * 3.4).min(1.);
    let edge = if depth < 0.16 {
        1.25
    } else {
        0.72 + 0.2 * (depth * 7.).sin()
    };
    (9. * light * vein * edge).round().clamp(1., 9.) as usize
}

/// The parts of a line that have the same tone, from 1 to 3, with their first column.
pub fn line(line: usize) -> Vec<(usize, usize, String)> {
    let mut parts: Vec<(usize, usize, String)> = Vec::new();
    for column in 0..COLUMNS {
        let brightness = brightness(line, column);
        let tone = brightness.div_ceil(3);
        if tone == 0 {
            continue;
        }
        let shade = SHADES[brightness];
        match parts.last_mut() {
            Some((from, last, text)) if *last == tone && *from + text.len() == column => {
                text.push(shade);
            }
            _ => parts.push((column, tone, shade.into())),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_four_leaves() {
        // Half above the middle, a line crosses one leaf, and in the middle it crosses two.
        let leaves = |number: usize| {
            let mut text = " ".repeat(COLUMNS);
            for (from, _, part) in line(number) {
                text.replace_range(from..from + part.len(), &part);
            }
            text.split_whitespace().count()
        };
        assert_eq!((leaves(12), leaves(LINES / 2)), (1, 2));
        assert_eq!(line(0), []);
    }
}
