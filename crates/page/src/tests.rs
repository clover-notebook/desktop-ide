use std::fs;

use clover_settings::themes::find;
use serde_json::json;

use super::*;

fn plain(_: &str, _: &str) -> Styles {
    Vec::new()
}

fn write(parts: &[Part], folder: Option<&Path>) -> String {
    let theme = find("light").unwrap();
    let page = Page {
        title: "a <b>.ccnb",
        palette: &theme.palette,
        is_dark: false,
        code_font: "Fira Code\"; } body { display: none",
        has_ligatures: false,
        folder,
        prints: false,
        color: &plain,
    };
    page.write(parts)
}

fn note(text: &str) -> String {
    let page = write(&[Part::Note(text.to_owned())], None);
    let (_, inside) = page.split_once("<section class=\"note\">\n").unwrap();
    inside.split_once("</section>").unwrap().0.to_owned()
}

#[test]
fn writes_markdown() {
    assert_eq!(
        note("# One `x`\n\ntext *a* **b** ~~c~~  \nnext\n\n# One x"),
        "<h1 id=\"one-x\">One <code>x</code></h1>\n<p>text <em>a</em> <strong>b</strong> \
         <del>c</del><br>\nnext</p>\n<h1 id=\"one-x-1\">One x</h1>\n"
    );
    assert_eq!(
        note("3. a\n4. b\n\n- [x] done\n- [ ] open"),
        "<ol start=\"3\">\n<li>a</li>\n<li>b</li>\n</ol>\n<ul>\n\
         <li class=\"task\"><input type=\"checkbox\" disabled checked> done</li>\n\
         <li class=\"task\"><input type=\"checkbox\" disabled> open</li>\n</ul>\n"
    );
    assert_eq!(
        note("|a|b|\n|-|-:|\n|1|*2*|"),
        "<table>\n<tr><th>a</th><th class=\"right\">b</th></tr>\n\
         <tr><td>1</td><td class=\"right\"><em>2</em></td></tr>\n</table>\n"
    );
    assert_eq!(
        note("[a][x] <https://b.org>\n\n[x]: https://a.org/?a&b"),
        "<p><a href=\"https://a.org/?a&amp;b\">a</a> \
         <a href=\"https://b.org\">https://b.org</a></p>\n"
    );
    assert_eq!(
        note("> [!TIP]\n> *a*"),
        "<blockquote class=\"alert tip\">\n<p><b>Tip</b></p>\n<p><em>a</em></p>\n</blockquote>\n"
    );
    let footnote = note("a[^1]\n\n[^1]: why");
    assert!(
        footnote.contains("<a href=\"#note-1-1\">1</a>"),
        "{footnote}"
    );
    assert!(
        footnote.contains("<li id=\"note-1-1\"><p>why</p>"),
        "{footnote}"
    );
}

#[test]
fn draws_formulas_and_diagrams() {
    let formula = note("It is $x^2$, for $5 and $6.");
    assert!(
        formula.contains("<img class=\"formula\" style=\"width:"),
        "{formula}"
    );
    assert!(
        formula.contains("alt=\"x^2\">, for $5 and $6."),
        "{formula}"
    );
    assert!(note("$$a+b$$").starts_with("<div class=\"drawn\"><img class=\"formula\""));
    let diagram = note("```mermaid\ngraph TD; A-->B;\n```");
    assert!(diagram.starts_with("<div class=\"drawn\"><img src=\"data:image/svg+xml;base64,"));
    assert!(note("$$\\frac{1}$$").contains("<code class=\"bad\" title="));
}

#[test]
fn keeps_only_harmless_html() {
    assert_eq!(
        note("Press <kbd onclick=\"x()\">Ctrl</kbd><br>H<sub>2</sub>O &eacute;"),
        "<p>Press <kbd>Ctrl</kbd><br>H<sub>2</sub>O é</p>\n"
    );
    for text in [
        "<script>alert(1)</script>",
        "a <script>alert(1)</script> b",
        "<img src=x onerror=alert(1)>",
        "<svg onload=alert(1)>",
        "<iframe src=\"https://a.org\"></iframe>",
        "[a](javascript:alert(1))",
        "[a](  JaVaScRiPt:alert(1))",
        "[a](java&#10;script:alert(1))",
        "[a](data:text/html,alert)",
        "![a](javascript:alert(1))",
        "![a](data:text/html,alert)",
        "<div style=\"position:fixed\">",
        "<a href=\"javascript:alert(1)\">a</a>",
        "<!-- <script>alert(1)</script> -->",
        "<scr<script>ipt>alert(1)</script>",
        "<style>body{display:none}</style>",
    ] {
        let html = note(text);
        for bad in [
            "<script",
            "onerror",
            "onload",
            "<iframe",
            "javascript:",
            "text/html",
            "style=",
        ] {
            assert!(!html.to_lowercase().contains(bad), "{text}: {html}");
        }
        assert_eq!(html.matches("<div").count(), html.matches("</div").count());
    }
    // It can't leave its own place in the page.
    assert_eq!(note("</section></main>a"), "a");
    assert_eq!(note("</div>a\n\n<div>\n\nb"), "a<div><p>b</p>\n</div>");
}

#[test]
fn takes_pictures_beside_the_note() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("my plot.png"), "png").unwrap();
    fs::write(folder.path().join("secret.txt"), "secret").unwrap();
    let show = |text: &str| write(&[Part::Note(text.to_owned())], Some(folder.path()));
    let found = "<img src=\"data:image/png;base64,cG5n\"";
    assert!(show("![a](my%20plot.png)").contains(&format!("{found} alt=\"a\">")));
    assert!(show("<img src='my plot.png' width=40>").contains(&format!("{found} width=\"40\"")));
    assert!(show("![a](https://a.org/b.png)").contains("<img src=\"https://a.org/b.png\""));
    assert!(show("![a](secret.txt)").contains("<span class=\"missing\">a</span>"));
}

#[test]
fn colors_each_line_of_code() {
    let theme = find("dark").unwrap();
    let comment = Style {
        color: 0x12_34_56,
        is_italic: true,
        is_bold: false,
    };
    let page = Page {
        title: "x",
        palette: &theme.palette,
        is_dark: true,
        code_font: "Fira Code",
        has_ligatures: true,
        folder: None,
        prints: true,
        color: &|language, _| {
            assert_eq!(language, "c");
            vec![(2..9, comment)]
        },
    };
    let html = page.code("a /*é\n*/ < b\n", "c", true);
    assert_eq!(
        html,
        "<pre class=\"numbers\"><code><span class=\"line\">a \
         <span style=\"color:#123456;font-style:italic\">/*é</span>\n</span>\
         <span class=\"line\"><span style=\"color:#123456;font-style:italic\">*/</span> &lt; b\n\
         </span></code></pre>\n"
    );
    let printed = page.write(&[]);
    assert!(printed.contains("print()") && printed.contains("color-scheme: dark"));
}

#[test]
fn shows_what_a_cell_wrote() {
    let picture = Picture {
        title: "p".into(),
        width: 1,
        height: 1,
        png: media::encode_png(&[1, 2, 3], 1, 1, 3).unwrap(),
    };
    let output = Output {
        text: "\x1b[31m1 < 2\x1b[0m\n".into(),
        series: vec![json!({"name": "up & down", "points": [[0, 1], [1, 2]]})],
        pictures: Some(json!([picture.to_value()])),
        ..Output::default()
    };
    let page = write(
        &[Part::Output(output), Part::Output(Output::default())],
        None,
    );
    assert!(page.contains("<pre>1 &lt; 2</pre>"));
    assert_eq!(page.matches("<section").count(), 1);
    assert!(page.contains("</i>up &amp; down</span>"), "{page}");
    assert!(page.contains("<img class=\"small\" src=\"data:image/png;base64,"));
    // Neither a name nor a setting breaks out of its place.
    assert!(page.contains("<title>a &lt;b&gt;.ccnb</title>"));
    assert!(page.contains("--code-font: \"Fira Code  body  display none\";"));
    assert!(!page.contains("<script"));
}
