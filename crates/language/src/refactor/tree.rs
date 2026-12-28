//! What clangd says about a function, in a form where every part knows its parent.

use std::collections::HashSet;
use std::ops::{Index, Range};

use lsp_types::TextDocumentIdentifier;
use lsp_types::request::Request;
use serde::{Deserialize, Serialize};

use super::types;
use crate::convert::Lines;

/// How clangd read a part of a file. The question for it isn't in the protocol.
pub enum ReadTree {}

impl Request for ReadTree {
    type Params = ReadTreeParams;
    type Result = Option<Node>;
    const METHOD: &'static str = "textDocument/ast";
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTreeParams {
    pub text_document: TextDocumentIdentifier,
    pub range: lsp_types::Range,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    /// Such as `expression` or `declaration`.
    pub role: String,
    pub kind: String,
    pub detail: String,
    /// The line about it that Clang prints for its own developers.
    pub arcana: String,
    pub range: Option<lsp_types::Range>,
    pub children: Vec<Node>,
}

pub struct Part<'a> {
    pub node: &'a Node,
    pub range: Option<Range<usize>>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// All parts of a function, each before what is inside of it.
pub struct Tree<'a> {
    pub text: &'a str,
    parts: Vec<Part<'a>>,
}

impl<'a> Index<usize> for Tree<'a> {
    type Output = Part<'a>;

    fn index(&self, part: usize) -> &Part<'a> {
        &self.parts[part]
    }
}

/// What happens to a variable at one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Read,
    /// It changes, or something gets a way to change it.
    Write,
}

/// One place where a variable is named.
#[derive(Clone, Copy, Debug)]
pub struct Mention {
    pub part: usize,
    pub declaration: usize,
}

impl<'a> Tree<'a> {
    pub fn new(text: &'a str, function: &'a Node) -> Self {
        let mut tree = Self {
            text,
            parts: Vec::new(),
        };
        tree.add(function, None, &Lines::new(text));
        tree
    }

    fn add(&mut self, node: &'a Node, parent: Option<usize>, lines: &Lines) -> usize {
        let this = self.parts.len();
        let range = node.range.map(|range| {
            let start = lines.offset(range.start);
            start..lines.offset(range.end).max(start)
        });
        self.parts.push(Part {
            node,
            range,
            parent,
            children: Vec::new(),
        });
        let children = node.children.iter();
        let children = children.map(|child| self.add(child, Some(this), lines));
        let children: Vec<_> = children.collect();
        self.parts[this].children = children;
        this
    }

    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn kind(&self, part: usize) -> &'a str {
        &self.parts[part].node.kind
    }

    pub fn detail(&self, part: usize) -> &'a str {
        &self.parts[part].node.detail
    }

    pub fn arcana(&self, part: usize) -> &'a str {
        &self.parts[part].node.arcana
    }

    pub fn is_expression(&self, part: usize) -> bool {
        self.parts[part].node.role == "expression"
    }

    pub fn range(&self, part: usize) -> Option<Range<usize>> {
        self.parts[part].range.clone()
    }

    pub fn written(&self, part: usize) -> &'a str {
        self.range(part).map_or("", |range| &self.text[range])
    }

    /// The part and everything around it, from the inside out.
    pub fn around(&self, part: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(part), |&part| self.parts[part].parent)
    }

    /// The part and everything inside of it.
    pub fn inside(&self, part: usize) -> Range<usize> {
        let mut last = part;
        while let Some(&child) = self.parts[last].children.last() {
            last = child;
        }
        part..last + 1
    }

    /// The braces of the function.
    pub fn body(&self) -> Option<usize> {
        let children = self.parts.first()?.children.iter();
        children
            .copied()
            .find(|&part| self.kind(part) == "Compound")
    }

    /// The type of a value or variable as people write it.
    pub fn type_of(&self, part: usize) -> Option<&'a str> {
        types::first(self.arcana(part))
    }

    /// The parts of the function that declare variables, with where Clang keeps them.
    fn declared(&self, address: &str) -> Option<usize> {
        (0..self.len()).find(|&part| {
            matches!(self.kind(part), "Var" | "ParmVar" | "Binding")
                && self.arcana(part).split(' ').nth(1) == Some(address)
        })
    }

    /// Where the variables of this function are named, in this range of parts.
    pub fn mentions(&self, inside: Range<usize>) -> Vec<Mention> {
        let is_name = |&part: &usize| self.kind(part) == "DeclRef";
        let mentions = inside.filter(is_name).filter_map(|part| {
            let mut words = self.arcana(part).split(' ');
            words.find(|word| matches!(*word, "Var" | "ParmVar" | "Binding"))?;
            Some(Mention {
                part,
                declaration: self.declared(words.next()?)?,
            })
        });
        mentions.collect()
    }

    pub fn is_cast(&self, part: usize, kinds: &[&str]) -> bool {
        self.kind(part) == "ImplicitCast" && kinds.contains(&self.detail(part))
    }

    /// What happens to the variable that is named here.
    pub fn use_of(&self, mention: usize) -> Use {
        let mut part = mention;
        while let Some(parent) = self.parts[part].parent {
            if self
                .type_of(part)
                .is_some_and(|it| it.starts_with("const "))
            {
                return Use::Read;
            }
            let goes_on = match self.kind(parent) {
                "Paren" => true,
                "ArraySubscript" => true,
                "Member" => self.arcana(parent).contains(" ."),
                "UnaryExprOrTypeTrait" => return Use::Read,
                "ImplicitCast" => match self.detail(parent) {
                    "LValueToRValue" => return Use::Read,
                    "NoOp"
                        if self
                            .type_of(parent)
                            .is_some_and(|it| it.starts_with("const ")) =>
                    {
                        return Use::Read;
                    }
                    // An array is only an address, which stays as it is.
                    "ArrayToPointerDecay" if part == mention => return Use::Read,
                    "ArrayToPointerDecay" => {
                        let above = self.parts[parent].parent;
                        above.is_some_and(|above| self.kind(above) == "ArraySubscript")
                    }
                    "UncheckedDerivedToBase" | "DerivedToBase" | "NoOp" => true,
                    _ => return Use::Write,
                },
                _ if !self.is_expression(parent) && self.kind(parent) != "Var" => return Use::Read,
                _ => return Use::Write,
            };
            if !goes_on {
                return Use::Write;
            }
            part = parent;
        }
        Use::Write
    }

    /// Whether asking for this value does more than that, or could tell something else
    /// at another moment.
    pub fn is_fragile(&self, part: usize) -> bool {
        self.inside(part).any(|part| match self.kind(part) {
            "Call"
            | "CXXOperatorCall"
            | "CXXMemberCall"
            | "CXXNew"
            | "CXXDelete"
            | "Lambda"
            | "StmtExpr"
            | "CompoundAssignOperator"
            | "CXXConstruct"
            | "CXXTemporaryObject"
            | "Recovery"
            | "Atomic"
            | "CXXThrow"
            | "VAArg" => true,
            "BinaryOperator" => self.detail(part) == "=",
            "UnaryOperator" => matches!(self.detail(part), "++" | "--" | "*"),
            "ArraySubscript" => true,
            "Member" => self.arcana(part).contains("->"),
            _ => false,
        })
    }

    /// Types that are only known inside of the function.
    pub fn own_types(&self) -> HashSet<&'a str> {
        let is_type = |&part: &usize| {
            let kinds = ["Record", "CXXRecord", "Enum", "Typedef", "TypeAlias"];
            self.parts[part].node.role == "declaration" && kinds.contains(&self.kind(part))
        };
        let types = (0..self.len()).filter(is_type);
        types.map(|part| self.detail(part)).collect()
    }
}
