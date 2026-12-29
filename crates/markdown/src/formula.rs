//! Formulas between dollar signs, by the rules of GitHub, drawn with RaTeX. The web
//! IDE follows the same rules and lists their cases in tests/markdown/math.md.

use clover_words::t;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_parser::parser::parse;
use ratex_svg::{SvgOptions, render_to_svg};
use ratex_types::color::Color;
use ratex_types::math_style::MathStyle;

use crate::{Drawing, Ink, guarded, reason};

/// Longer ones only come from mistakes, and take long.
const MOST_LETTERS: usize = 20_000;
/// How often braces and brackets may be inside each other.
const MOST_DEPTH: usize = 100;
/// In the size of the letters around it. A formula can ask for any size.
const MOST_SIZE: f64 = 400.;
const LETTER: f64 = 40.;
/// Some letters reach over the edge of their place.
const EDGE: f64 = 0.06;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formula {
    pub text: String,
    /// On a line of its own, where sums and fractions are larger.
    pub is_large: bool,
}

impl Formula {
    pub fn large(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_large: true,
        }
    }

    /// Reads a text such as `$x$`. Prices such as "$5 and $10" look the same to
    /// Markdown, so what is around it counts too.
    pub fn read(before: Option<char>, written: &str, after: Option<char>) -> Option<Self> {
        let marks = written.bytes().take_while(|&byte| byte == b'$').count();
        if !(1..=2).contains(&marks) || written.len() <= marks * 2 {
            return None;
        }
        let text = written.strip_prefix(&"$"[..].repeat(marks))?;
        let text = text.strip_suffix(&"$"[..].repeat(marks))?;
        if before.is_some_and(|letter| !letter.is_whitespace() && letter != '(')
            || after.is_some_and(|letter| letter.is_alphanumeric() || letter == '_')
        {
            return None;
        }
        // $`x`$ keeps Markdown away from the formula.
        let inside = text
            .strip_prefix('`')
            .and_then(|text| text.strip_suffix('`'));
        if let Some(inside) = inside.filter(|inside| !inside.is_empty()) {
            return Some(Self {
                text: inside.to_owned(),
                is_large: false,
            });
        }
        let ends_with_escape =
            text.bytes().rev().take_while(|&byte| byte == b'\\').count() % 2 == 1;
        let starts_with_space = text.starts_with(char::is_whitespace);
        if text.contains('$') || starts_with_space || ends_with_escape {
            return None;
        }
        Some(Self {
            text: text.to_owned(),
            is_large: false,
        })
    }
}

/// The formulas of a paragraph that has only `$$…$$` in it.
pub fn only_formulas(paragraph: &str) -> Option<Vec<Formula>> {
    let mut rest = paragraph.trim();
    let mut found = Vec::new();
    while !rest.is_empty() {
        let (text, after) = rest.strip_prefix("$$")?.split_once("$$")?;
        if text.trim().is_empty() {
            return None;
        }
        found.push(Formula::large(text.trim()));
        rest = after.trim_start();
    }
    (!found.is_empty()).then_some(found)
}

/// Deeper ones could use up the memory for calls, which ends the whole app.
fn is_too_deep(text: &str) -> bool {
    let mut depth = 0_usize;
    for (at, _) in text.match_indices(['{', '[', '(', '\\', '^', '_', '}', ']', ')']) {
        let rest = &text[at..];
        if rest.starts_with(['{', '[', '(', '^', '_'])
            || rest.starts_with("\\left")
            || rest.starts_with("\\begin")
        {
            depth += 1;
        } else if rest.starts_with(['}', ']', ')']) {
            depth = depth.saturating_sub(1);
        }
        if rest.starts_with(['^', '_']) {
            // These end with what follows, so only many in a row count.
            let next = rest[1..].trim_start();
            if !next.starts_with(['^', '_']) {
                depth = depth.saturating_sub(1);
            }
        }
        if depth > MOST_DEPTH {
            return true;
        }
    }
    false
}

pub fn draw_formula(formula: &Formula, ink: &Ink) -> Result<Drawing, String> {
    if formula.text.len() > MOST_LETTERS || is_too_deep(&formula.text) {
        return Err(t("This formula is too long to draw.").to_owned());
    }
    guarded(|| {
        let parsed = parse(&formula.text).map_err(|error| reason(&error, "ParseError"))?;
        let part = |shift: u32| (ink.text >> shift & 255) as f32 / 255.;
        let options = LayoutOptions {
            style: if formula.is_large {
                MathStyle::Display
            } else {
                MathStyle::Text
            },
            color: Color {
                r: part(16),
                g: part(8),
                b: part(0),
                a: 1.,
            },
            ..LayoutOptions::default()
        };
        let placed = layout(&parsed, &options);
        validate_layout(&placed)?;
        let list = to_display_list(&placed);
        let (width, height) = (list.width, list.height + list.depth);
        if !(width + height).is_finite() || width.max(height) > MOST_SIZE {
            return Err(t("This formula is too large to draw.").to_owned());
        }
        let svg = render_to_svg(
            &list,
            &SvgOptions {
                font_size: LETTER,
                padding: EDGE * LETTER,
                embed_glyphs: true,
                ..SvgOptions::default()
            },
        );
        Ok(Drawing {
            svg,
            width: width + 2. * EDGE,
            height: height + 2. * EDGE,
            baseline: list.height + EDGE,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{Formula, draw_formula, only_formulas};
    use crate::diagram::tests::INK;

    fn read(before: &str, written: &str, after: &str) -> Option<String> {
        let formula = Formula::read(before.chars().last(), written, after.chars().next());
        formula.map(|formula| formula.text)
    }

    #[test]
    fn tells_formulas_from_prices() {
        assert_eq!(read("", "$x^2$", "").as_deref(), Some("x^2"));
        assert_eq!(read("(", "$x$", ")").as_deref(), Some("x"));
        assert_eq!(read(" ", "$a $", ".").as_deref(), Some("a "));
        assert_eq!(read(" ", "$$a+b$$", " ").as_deref(), Some("a+b"));
        assert_eq!(read("", "$`a_1 * b`$", "").as_deref(), Some("a_1 * b"));
        assert_eq!(read(" ", "$a\\\\$", " ").as_deref(), Some("a\\\\"));
        for (before, written, after) in [
            (" ", "$5 and $", "10"),
            ("5", "$ and 6$", ","),
            ("US", "$5 to US$", "7"),
            (" ", "$ a$", ""),
            ("a", "$x$", ""),
            ("", "$x$", "é"),
            ("", "$x$", "_"),
            ("", "$a\\$", "b"),
            ("", "$$", ""),
        ] {
            assert_eq!(read(before, written, after), None, "{written}");
        }
    }

    #[test]
    fn finds_paragraphs_of_formulas() {
        let texts = |text| {
            let found = only_formulas(text)?;
            Some(found.into_iter().map(|one| one.text).collect::<Vec<_>>())
        };
        assert_eq!(texts("$$a$$ $$b$$").unwrap(), ["a", "b"]);
        assert_eq!(texts("$$a\nb$$").unwrap(), ["a\nb"]);
        assert_eq!(texts("$$a$$."), None);
        assert_eq!(texts("$x$"), None);
        assert_eq!(texts("$$ $$"), None);
        assert_eq!(texts(""), None);
    }

    #[test]
    fn draws_formulas() {
        let small = draw_formula(&Formula::read(None, "$x$", None).unwrap(), &INK).unwrap();
        assert!(small.svg.contains("<path") && !small.svg.contains("<text"));
        assert!(small.width < 1. && small.baseline < 0.6, "{small:?}");
        let large = r"\begin{aligned} a &= \frac{-b \pm \sqrt{b^2-4ac}}{2a} \\ &= \sum_{k=1}^n \begin{pmatrix} 1 & k \\ 0 & 1 \end{pmatrix} \end{aligned}";
        let large = draw_formula(&Formula::large(large), &INK).unwrap();
        assert!(large.height > 4. && large.baseline > 2.);
    }

    #[test]
    fn says_what_is_wrong() {
        let draw = |text: &str| draw_formula(&Formula::large(text), &INK).unwrap_err();
        assert!(!draw(r"\frac{1}").is_empty());
        assert_eq!(draw(r"\nonsense"), r"Undefined control sequence: \nonsense");
        for text in [
            "{".repeat(5000),
            "{".repeat(5000) + &"}".repeat(5000),
            "x^".repeat(5000) + "x",
            r"\sqrt".repeat(3000) + "x",
            r"\left(".repeat(2000) + &r"\right)".repeat(2000),
            r"\def\a{\a\a}\a".to_owned(),
            r"\rule{99999em}{99999em}".to_owned(),
        ] {
            draw(&text);
        }
    }
}
