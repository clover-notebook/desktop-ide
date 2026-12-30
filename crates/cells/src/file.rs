//! Reading and writing `.ccnb` and `.cppcnb` files. The form is described in
//! `docs/ccnb.md` of the web IDE, and what one writes, the other opens.

use std::path::Path;

use clover_words::t;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::media::MOST_SAVED;

pub const MOST_CELLS: usize = 200;
const FORMAT: &str = "clover-c-notebook";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Statements inside of `main`.
    Code,
    /// Functions, types and macros, outside of `main`.
    Declarations,
    Markdown,
}

impl Kind {
    pub fn runs(self) -> bool {
        self != Self::Markdown
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Each cell goes on from what ran last.
    #[default]
    Free,
    /// Each run starts again from the first cell.
    TopToBottom,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub text: String,
    /// Lines of the first chart.
    #[serde(default)]
    pub series: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Value>,
    /// The cell changed after it ran.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub error: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // Serde gives it this way.
fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub kind: Kind,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Output>,
}

impl Cell {
    pub fn new(kind: Kind, source: impl Into<String>) -> Self {
        Self {
            kind,
            source: source.into(),
            output: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notebook {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "is_free")]
    pub execution_mode: Mode,
    /// Only the first C++ notebooks have it. Now the name of the file decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    pub cells: Vec<Cell>,
    /// What a later version may write there. It isn't lost here.
    #[serde(flatten)]
    others: Map<String, Value>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_free(mode: &Mode) -> bool {
    *mode == Mode::Free
}

impl Default for Notebook {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: 1,
            execution_mode: Mode::Free,
            language: None,
            cells: vec![Cell::new(Kind::Code, "")],
            others: Map::new(),
        }
    }
}

pub fn is_notebook(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "ccnb" || extension == "cppcnb")
}

impl Notebook {
    pub fn read(text: &str) -> Result<Self, String> {
        let head: Value = serde_json::from_str(text)
            .map_err(|error| t!("This notebook can't be read: {error}.", error))?;
        if head["format"] != FORMAT {
            return Err(t("This file isn't a notebook of Clover Notebook.").into());
        }
        if head["version"] != 1 {
            return Err(t("This notebook is from a newer version of Clover Notebook.").into());
        }
        let mut notebook: Self = serde_json::from_value(head)
            .map_err(|error| t!("This notebook is damaged: {error}.", error))?;
        if notebook.cells.len() > MOST_CELLS {
            return Err(t!(
                "A notebook can have up to {MOST_CELLS} cells.",
                MOST_CELLS
            ));
        }
        if !matches!(notebook.language.as_deref(), None | Some("c" | "c++")) {
            return Err(t("This notebook is in a language that the app doesn't know.").into());
        }
        if notebook.cells.is_empty() {
            notebook.cells.push(Cell::new(Kind::Code, ""));
        }
        Ok(notebook)
    }

    /// The same text as the web IDE writes, so that Git shows only real changes.
    /// Pictures that are too much for a file aren't in it.
    pub fn write(&self) -> String {
        let size = |picture: &Value| picture["png"].as_str().map_or(0, str::len) + 4096;
        let pictures = self.cells.iter().filter_map(|cell| cell.output.as_ref());
        let pictures = pictures.filter_map(|output| output.pictures.as_ref()?.as_array());
        if pictures.flatten().map(size).sum::<usize>() <= MOST_SAVED {
            return self.write_all();
        }
        let mut space = MOST_SAVED;
        let mut copy = self.clone();
        let outputs = copy.cells.iter_mut();
        for output in outputs.filter_map(|cell| cell.output.as_mut()) {
            if let Some(Value::Array(pictures)) = &mut output.pictures {
                pictures.retain(|picture| {
                    let fits = size(picture) <= space;
                    if fits {
                        space -= size(picture);
                    }
                    fits
                });
            }
        }
        copy.write_all()
    }

    fn write_all(&self) -> String {
        let text = serde_json::to_string_pretty(self).expect("a notebook is only text");
        let mut result = String::with_capacity(text.len() + 1);
        // The values of a chart are on one line, not one line for each value.
        // Texts can't look like this, because JSON writes their line breaks as \n.
        let mut rest = text.as_str();
        const START: &str = "\"values\": [\n";
        while let Some(at) = rest.find(START) {
            let Some(length) = rest[at + START.len()..].find(']') else {
                break;
            };
            let end = at + START.len() + length;
            result.push_str(&rest[..at + START.len() - 1]);
            for line in rest[at + START.len()..end].lines() {
                result.push_str(line.trim_start());
            }
            rest = &rest[end..];
        }
        result.push_str(rest);
        result.push('\n');
        result
    }

    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    pub fn set_language(&mut self, language: Option<String>) {
        self.language = language;
    }

    pub fn is_cpp(&self, path: &Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension == "cppcnb")
            || self.language.as_deref() == Some("c++")
    }

    /// The cells one after the other, for people who compare two notebooks. It has
    /// no outputs.
    pub fn as_markdown(&self, path: &Path) -> String {
        let language = if self.is_cpp(path) { "cpp" } else { "c" };
        let cells = self.cells.iter().map(|cell| {
            let kind = match cell.kind {
                Kind::Markdown => return cell.source.clone(),
                Kind::Code => "cell",
                Kind::Declarations => "declarations",
            };
            format!("```{language} {kind}\n{}\n```", cell.source)
        });
        cells.collect::<Vec<_>>().join("\n\n") + "\n"
    }

    /// The same without what its programs wrote.
    pub fn without_outputs(&self) -> Self {
        let mut copy = self.clone();
        for cell in &mut copy.cells {
            cell.output = None;
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r##"{
  "format": "clover-c-notebook",
  "version": 1,
  "executionMode": "top-to-bottom",
  "cells": [
    {
      "kind": "markdown",
      "source": "# Été"
    },
    {
      "kind": "code",
      "source": "printf(\"%d\\n\", 42);",
      "output": {
        "text": "42\n",
        "series": [],
        "charts": [
          {
            "kind": "histogram",
            "series": [
              {
                "name": "a \"values\": [",
                "values": [1,2.5,null]
              }
            ]
          }
        ],
        "stale": true
      }
    }
  ]
}
"##;

    #[test]
    fn writes_what_it_read() {
        let notebook = Notebook::read(EXAMPLE).unwrap();
        assert_eq!(notebook.execution_mode, Mode::TopToBottom);
        assert_eq!(notebook.cells[0].kind, Kind::Markdown);
        assert!(notebook.cells[1].output.as_ref().unwrap().stale);
        assert_eq!(notebook.write(), EXAMPLE);
        let empty = Notebook::default();
        assert_eq!(Notebook::read(&empty.write()).unwrap(), empty);
        assert!(!notebook.without_outputs().write().contains("42\\n"));
    }

    #[test]
    fn keeps_what_it_does_not_know() {
        let text = EXAMPLE.replace("\"version\": 1,", "\"version\": 1,\n  \"later\": [1],");
        let written = Notebook::read(&text).unwrap().write();
        assert!(written.contains("\"later\""), "{written}");
    }

    #[test]
    fn leaves_out_pictures_that_are_too_much() {
        let picture = |length| serde_json::json!({ "png": "A".repeat(length) });
        let mut notebook = Notebook::default();
        notebook.cells[0].output = Some(Output {
            pictures: Some(vec![picture(1_500_000), picture(900_000), picture(10)].into()),
            ..Output::default()
        });
        let written = Notebook::read(&notebook.write()).unwrap();
        let output = written.cells[0].output.as_ref().unwrap();
        let kept = output.pictures.as_ref().unwrap().as_array().unwrap();
        assert_eq!(*kept, [picture(1_500_000), picture(10)]);
    }

    #[test]
    fn says_what_is_wrong() {
        let wrong = |text: &str| Notebook::read(text).unwrap_err();
        assert!(wrong("{").contains("can't be read"));
        assert!(wrong("{}").contains("isn't a notebook"));
        assert!(wrong(&EXAMPLE.replace(": 1,", ": 2,")).contains("newer"));
        assert!(wrong(&EXAMPLE.replace("markdown", "song")).contains("damaged"));
        let many = vec![Cell::new(Kind::Code, ""); MOST_CELLS + 1];
        let many = Notebook {
            cells: many,
            ..Notebook::default()
        };
        assert!(wrong(&many.write()).contains("200"));
    }

    #[test]
    fn is_readable_as_markdown() {
        let mut notebook = Notebook {
            cells: vec![
                Cell::new(Kind::Markdown, "# Boats"),
                Cell::new(Kind::Declarations, "int boats;"),
                Cell::new(Kind::Code, "boats = 3;\nboats++;"),
            ],
            ..Notebook::default()
        };
        let text = notebook.as_markdown(Path::new("a.ccnb"));
        assert_eq!(
            text,
            "# Boats\n\n```c declarations\nint boats;\n```\n\n```c cell\nboats = 3;\nboats++;\n```\n"
        );
        notebook.cells[2].output = Some(Output::default());
        assert_eq!(notebook.as_markdown(Path::new("a.ccnb")), text);
        assert!(
            notebook
                .as_markdown(Path::new("a.cppcnb"))
                .contains("```cpp cell")
        );
    }

    #[test]
    fn the_name_decides_the_language() {
        let notebook = Notebook::default();
        assert!(!notebook.is_cpp(Path::new("a.ccnb")));
        assert!(notebook.is_cpp(Path::new("a.cppcnb")));
        let old = EXAMPLE.replace(
            "\"version\": 1,",
            "\"version\": 1,\n  \"language\": \"c++\",",
        );
        assert!(Notebook::read(&old).unwrap().is_cpp(Path::new("a.ccnb")));
    }
}
