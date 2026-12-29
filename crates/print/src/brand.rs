//! The logos of the brand kit as shapes, the same as in `src/ui/Brand.tsx` of the web
//! IDE. Never redraw or recolor them.

use kurbo::{Affine, BezPath};

/// Whose color a part of the logo has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Ink,
    Hearts,
    Second,
}

const LETTER: &str =
    "M220 0H690L800 110V222H338L230 330V670L338 778H800V890L690 1000H220L0 780V220Z";
const HEART: &str = "M0 -20L-108 -128C-149 -169 -119 -240 -64 -240C-36 -240 -15 -226 0 -204C15 -226 36 -240 64 -240C119 -240 149 -169 108 -128Z";
/// In a small mark the hearts sit further apart, or they would merge.
const SMALL_HEART: &str = "M0 -31L-104 -135C-147 -178 -116 -241 -63 -241C-36 -241 -16 -225 0 -205C16 -225 36 -241 63 -241C116 -241 147 -178 104 -135Z";

/// The letters after the C, each with its horizontal position.
const CLOVER: [(f64, &str); 5] = [
    (0., "M0 0H26V76H73V100H0Z"),
    (
        80.,
        "M22 0H69L91 22V78L69 100H22L0 78V22ZM32 23L26 29V71L32 77H59L65 71V29L59 23Z",
    ),
    (173., "M0 0H28L50 64L72 0H100L62 100H38Z"),
    (276., "M0 0H76V22H26V39H68V60H26V78H76V100H0Z"),
    (
        363.,
        "M0 0H65L84 19V48L66 66L89 100H58L38 68H26V100H0ZM26 22V46H52L58 40V28L52 22Z",
    ),
];
const NOTEBOOK: [(f64, &str); 8] = [
    (0., "M0 100V0H18L65 67V0H84V100H66L19 33V100Z"),
    (
        180.,
        "M50 -1.5C80 -1.5 100 19 100 50S80 101.5 50 101.5S0 81 0 50S20 -1.5 50 -1.5ZM50 16C31 16 19 29 19 50S31 84 50 84S81 71 81 50S69 16 50 16Z",
    ),
    (376., "M0 0H84V17H51.5V100H32.5V17H0Z"),
    (556., "M0 0H72V17H19V41H66V58H19V83H72V100H0Z"),
    (
        724.,
        "M0 0H43C64 0 76 9 76 26C76 36 70 44 61 48C73 51 80 59 80 72C80 90 66 100 45 100H0ZM19 16V41.5H42C52 41.5 57 37 57 29C57 20 52 16 42 16ZM19 57V84H45C55 84 61 79 61 70C61 62 55 57 45 57Z",
    ),
    (
        900.,
        "M50 -1.5C80 -1.5 100 19 100 50S80 101.5 50 101.5S0 81 0 50S20 -1.5 50 -1.5ZM50 16C31 16 19 29 19 50S31 84 50 84S81 71 81 50S69 16 50 16Z",
    ),
    (
        1096.,
        "M50 -1.5C80 -1.5 100 19 100 50S80 101.5 50 101.5S0 81 0 50S20 -1.5 50 -1.5ZM50 16C31 16 19 29 19 50S31 84 50 84S81 71 81 50S69 16 50 16Z",
    ),
    (
        1292.,
        "M0 0H19V45L62 0H86L45 44L89 100H65L32 57L19 70V100H0Z",
    ),
];

fn shape(outline: &str, place: Affine) -> BezPath {
    // The outlines are the ones above, which a test reads.
    place * BezPath::from_svg(outline).unwrap_or_default()
}

fn symbol(heart: &str, place: Affine) -> Vec<(Part, BezPath)> {
    let mut hearts = BezPath::new();
    for quarter in 0..4 {
        let turn = Affine::rotate(f64::from(quarter) * std::f64::consts::FRAC_PI_2);
        let turned = place * Affine::translate((520., 500.)) * turn;
        hearts.extend(shape(heart, turned));
    }
    vec![(Part::Ink, shape(LETTER, place)), (Part::Hearts, hearts)]
}

/// The C with its hearts, `height` high and 0.8 times as wide.
pub fn mark(left: f64, top: f64, height: f64) -> Vec<(Part, BezPath)> {
    let place = Affine::translate((left, top)) * Affine::scale(height / 1000.);
    symbol(SMALL_HEART, place)
}

/// The name on two lines beside the C.
pub fn title(left: f64, top: f64, height: f64) -> Vec<(Part, BezPath)> {
    let place = Affine::translate((left, top)) * Affine::scale(height / 156.);
    let symbol_place = place * Affine::translate((3., 3.)) * Affine::scale(0.15);
    let mut parts = symbol(HEART, symbol_place);
    let line = |letters: &[(f64, &str)], place: Affine| {
        let mut line = BezPath::new();
        for (across, outline) in letters {
            line.extend(shape(outline, place * Affine::translate((*across, 0.))));
        }
        line
    };
    let clover = line(&CLOVER, place * Affine::translate((134., 0.)));
    let second = Affine::translate((136., 120.)) * Affine::scale_non_uniform(0.3244, 0.29);
    parts.push((Part::Ink, clover));
    parts.push((Part::Second, line(&NOTEBOOK, place * second)));
    parts
}

#[cfg(test)]
mod tests {
    use kurbo::Shape;

    use super::*;

    #[test]
    fn every_outline_can_be_read() {
        let letters = CLOVER.iter().chain(&NOTEBOOK).map(|(_, outline)| *outline);
        for outline in letters.chain([LETTER, HEART, SMALL_HEART]) {
            assert!(BezPath::from_svg(outline).is_ok_and(|it| it.area() != 0.));
        }
        let (_, name) = &title(10., 20., 30.)[2];
        let area = name.bounding_box();
        assert!(
            area.x0 > 35. && area.x1 < 10. + 592. * 30. / 156.,
            "{area:?}"
        );
        assert_eq!((area.y0, area.y1.round()), (20., 39.));
    }
}
