//! An SVG picture can be anyone's. The package that draws it calls itself for each level
//! of texts, so thousands of them close the app. It also opens every file that the picture
//! names, and a name such as `\\computer\folder` has Windows sign in on that computer.

use std::io::Cursor;
use std::ops::Range;

use image::ImageReader;
use roxmltree::{Document, ParsingOptions};

use super::{checked, decoded};

/// Real drawings stay far below.
const DEEPEST: usize = 300;

/// The picture without anything from outside of it, or nothing if it can't be shown.
pub fn safe_svg(bytes: &[u8]) -> Option<String> {
    let mut svg = str::from_utf8(bytes).ok()?.to_owned();
    let mut outside = links_to_outside(&svg)?;
    if outside.is_empty() {
        return Some(svg);
    }
    // Entities can stand at several places.
    outside.sort_unstable_by_key(|range| range.start);
    outside.dedup();
    for range in outside.into_iter().rev() {
        svg.get(range.clone())?;
        svg.replace_range(range, "");
    }
    links_to_outside(&svg)?.is_empty().then_some(svg)
}

/// Where the addresses stand that lead out of the picture. Nothing if it is no picture or
/// goes too deep.
fn links_to_outside(svg: &str) -> Option<Vec<Range<usize>>> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(svg, options).ok()?;
    let mut depths = Vec::new();
    let mut outside = Vec::new();
    // Every node comes after the one around it.
    for node in document.descendants() {
        let around = node
            .parent()
            .map_or(0, |node| depths[node.id().get_usize()]);
        depths.push(around + 1);
        if around >= DEEPEST {
            return None;
        }
        let links = node.attributes().filter(|it| it.name() == "href");
        let bad = links.filter(|link| !link.value().is_empty() && !is_inside(link.value()));
        outside.extend(bad.map(|link| link.range_value()));
    }
    Some(outside)
}

/// Another part of the picture, or pixels written into it. An SVG picture inside of this
/// one would have to be looked through too, and hardly any has one.
fn is_inside(address: &str) -> bool {
    address.starts_with('#')
        || decoded(address).is_some_and(|(kind, bytes)| {
            kind != gpui_kit::ImageFormat::Svg
                && image::guess_format(&bytes).is_ok()
                && checked(ImageReader::new(Cursor::new(&bytes))).is_ok()
        })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn svg(inside: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">{inside}</svg>"#
        )
    }

    #[test]
    fn leaves_usual_pictures_as_they_are() {
        let pixel = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let usual = svg(&format!(
            r##"<g id="a"><text>é</text></g><use xlink:href="#a"/><image href="data:image/png;base64,{pixel}"/>"##
        ));
        assert_eq!(safe_svg(usual.as_bytes()), Some(usual));
        assert_eq!(safe_svg(b"no picture"), None);
    }

    #[test]
    fn leaves_out_what_is_not_in_the_picture() {
        for address in [
            r"\\computer\folder\a.svg",
            "/etc/a.png",
            "a.png",
            "https://example.com/a.png",
            "data:image/svg+xml;base64,PHN2Zy8+",
            "data:text/plain;base64,PHN2Zy8+",
            "data:image/png;base64,PHN2Zy8+",
        ] {
            let picture = svg(&format!(
                r#"<image href="{address}"/><image xlink:href='{address}' x="1"/><text>é</text>"#
            ));
            let safe = svg(r#"<image href=""/><image xlink:href='' x="1"/><text>é</text>"#);
            assert_eq!(safe_svg(picture.as_bytes()), Some(safe), "{address}");
        }
    }

    #[test]
    fn finds_addresses_behind_entities() {
        let start =
            r#"<!DOCTYPE svg [<!ENTITY a "/etc/a.png"><!ENTITY b "<image href='/etc/b.png'/>">]>"#;
        let picture = format!("{start}{}", svg(r#"<image href="&a;"/>&b;&b;"#));
        let safe = safe_svg(picture.as_bytes());
        assert!(safe.is_none_or(|safe| links_to_outside(&safe).unwrap().is_empty()));
    }

    #[test]
    fn refuses_what_goes_too_deep() {
        let deep = |levels: usize| {
            let inside = "<tspan>".repeat(levels) + "a" + &"</tspan>".repeat(levels);
            safe_svg(svg(&format!("<text>{inside}</text>")).as_bytes())
        };
        assert!(deep(100).is_some());
        assert!(deep(9000).is_none());
    }
}
