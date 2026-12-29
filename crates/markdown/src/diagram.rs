//! Mermaid diagrams, drawn with Merman.

use clover_words::t;
use merman::theme::{Appearance, ThemeCompiler, ThemeSelection};
use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgRequest};
use serde_json::json;

use crate::{Drawing, Ink, guarded, hex, reason};

/// Longer ones only come from mistakes, and take long.
const MOST_LETTERS: usize = 50_000;

/// The colors and letters of the window.
fn theme(ink: &Ink) -> Result<ThemeSelection, String> {
    let document = json!({
        "schema_version": 2,
        "extends": "studio",
        "form": { "elevation": "flat" },
        "seed": {
            "canvas": hex(ink.back),
            "surface": hex(ink.fill),
            "ink": hex(ink.text),
            "accent": hex(ink.accent),
            "callout": hex(ink.soft_fill),
        },
        "roles": {
            "surface.container": hex(ink.soft_fill),
            "stroke.border": hex(ink.accent),
            "stroke.connector": hex(ink.muted),
            "text.muted": hex(ink.muted),
            "text.callout": hex(ink.text),
        },
    });
    let appearance = if ink.is_dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let theme =
        ThemeCompiler::new().compile_json(document.to_string().as_bytes(), Some(appearance));
    let theme = theme.map_err(|error| error.to_string())?;
    Ok(ThemeSelection::compiled(theme))
}

pub fn draw_diagram(source: &str, ink: &Ink) -> Result<Drawing, String> {
    if source.len() > MOST_LETTERS {
        return Err(t("This diagram is too long to draw.").to_owned());
    }
    guarded(|| {
        let look = SvgRequest::default().with_native_theme(theme(ink)?);
        let request = RenderRequest::svg(source, OperationControl::new(), look);
        let drawn = Renderer::new().render(request);
        let drawn = drawn.map_err(|error| reason(&error, "Diagram parse error"))?;
        let RenderOutput::Svg(Some(picture)) = drawn else {
            return Err(t("The first line doesn't name a type of diagram.").to_owned());
        };
        let svg = picture.svg().to_owned();
        let length = |name: &str| {
            let (_, after) = svg.split_once(&format!(" {name}=\""))?;
            after.split_once('"')?.0.parse::<f64>().ok()
        };
        let (Some(width), Some(height)) = (length("width"), length("height")) else {
            return Err(t("The size of this diagram is missing.").to_owned());
        };
        Ok(Drawing {
            svg,
            width,
            height,
            baseline: height,
        })
    })
}

#[cfg(test)]
pub mod tests {
    use super::draw_diagram;
    use crate::Ink;

    pub const INK: Ink = Ink {
        text: 0x00e6_e6e6,
        muted: 0x00a0_a0a0,
        fill: 0x0026_3530,
        soft_fill: 0x002c_2c2c,
        back: 0x0022_2222,
        accent: 0x000a_e2a2,
        is_dark: true,
    };

    #[test]
    fn draws_diagrams() {
        for source in [
            "flowchart LR\n A[\"Read file\"] --> B{Valid?}\n B -->|yes| C[(Store)]",
            "sequenceDiagram\n A->>B: push(3)\n B-->>A: ok",
            "classDiagram\n class Node { +int value\n +push(int) void }\n List o-- Node : owns",
            "stateDiagram-v2\n [*] --> Idle\n Idle --> Busy: start",
            "pie title Time\n \"Parse\": 40\n \"Run\": 35",
            "erDiagram\n A ||--o{ B : has",
            "gitGraph\n commit\n branch x\n commit",
        ] {
            let drawing = draw_diagram(source, &INK).unwrap();
            assert!(drawing.width > 40. && drawing.height > 40., "{source}");
            // Only a browser shows this.
            assert!(!drawing.svg.contains("foreignObject"), "{source}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        let error = draw_diagram("flowchart LR\n A[one", &INK).unwrap_err();
        assert!(error.starts_with("Unterminated node label"), "{error}");
        assert!(draw_diagram("hello", &INK).is_err());
        assert!(draw_diagram("", &INK).is_err());
    }
}
