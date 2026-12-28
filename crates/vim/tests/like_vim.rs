//! Compares this crate with the real Vim. `cases.json` has what Vim did, so that the
//! tests run without it. To try thousands of new combinations where Vim is installed:
//!
//! ```sh
//! VIM_ROUNDS=5000 cargo test -p clover-vim --test like_vim -- --ignored --nocapture
//! ```

use std::process::Command;

use clover_vim::{Ask, Key, Local, Look, Mode, Shape, Vim, read};
use serde_json::{Value, json};

/// The smallest editor that can be driven.
struct Editor {
    vim: Vim,
    me: Local,
    text: String,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    selection: std::ops::Range<usize>,
    is_reversed: bool,
}

impl Editor {
    fn new(text: &str, cursor: usize) -> Self {
        Editor {
            vim: Vim::default(),
            me: Local::default(),
            text: text.to_owned(),
            undo: Vec::new(),
            redo: Vec::new(),
            selection: cursor..cursor,
            is_reversed: false,
        }
    }

    fn press(&mut self, key: Key) {
        let mut is_first = true;
        loop {
            let look = Look {
                text: &self.text,
                selection: self.selection.clone(),
                is_reversed: self.is_reversed,
                screen: 0..20,
                tab: 4,
                indent: "    ",
                comment: "//",
                clipboard: &|| None,
            };
            let was_typing = self.me.is_typing();
            let before = (self.text.clone(), self.me.cursor());
            let outcome = match is_first {
                true => self.vim.key(key, &mut self.me, &look),
                false => self.vim.go_on(&mut self.me, &look),
            };
            is_first = false;
            if !outcome.edits.is_empty() && !was_typing {
                self.undo.push(before);
                self.redo.clear();
            }
            for edit in &outcome.edits {
                self.text.replace_range(edit.range.clone(), &edit.text);
            }
            let (ranges, is_reversed) = self.me.selections(&self.text, 4);
            self.selection = ranges[0].start..ranges[ranges.len() - 1].end;
            self.is_reversed = is_reversed;
            if !outcome.is_taken && was_typing {
                self.write(key);
            }
            match outcome.ask {
                Some(Ask::Undo(count)) => (0..count).for_each(|_| self.go(true)),
                Some(Ask::Redo(count)) => (0..count).for_each(|_| self.go(false)),
                _ => {}
            }
            if !outcome.has_more {
                break;
            }
        }
    }

    /// Types as an editor does by itself.
    fn write(&mut self, key: Key) {
        let at = self.selection.end;
        let (range, new) = match key {
            Key::Char(letter) => (at..at, letter.to_string()),
            Key::Enter => {
                let start = self.text[..at].rfind('\n').map_or(0, |found| found + 1);
                let line = &self.text[start..at];
                let blank = line.len() - line.trim_start().len();
                let after = &self.text[at..];
                let skipped = after.len() - after.trim_start_matches(' ').len();
                (at..at + skipped, format!("\n{}", &line[..blank]))
            }
            Key::Tab => {
                let start = self.text[..at].rfind('\n').map_or(0, |found| found + 1);
                let column = self.text[start..at].chars().count();
                (at..at, " ".repeat(4 - column % 4))
            }
            Key::Backspace if at > 0 => {
                let last = self.text[..at]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf8);
                (at - last..at, String::new())
            }
            _ => return,
        };
        if self.undo.last().is_none_or(|(old, _)| *old != self.text) {
            self.undo.push((self.text.clone(), at));
        }
        self.text.replace_range(range.clone(), &new);
        let at = range.start + new.len();
        self.selection = at..at;
    }

    fn go(&mut self, is_back: bool) {
        let (from, to) = match is_back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        if let Some((text, at)) = from.pop() {
            to.push((std::mem::replace(&mut self.text, text), self.selection.end));
            self.selection = at..at;
        }
    }

    fn all(&mut self, keys: &str) {
        read(keys).into_iter().for_each(|key| self.press(key));
    }

    /// What is compared, in the form that the script for Vim writes too.
    fn state(&self) -> Value {
        let text = self.text.strip_suffix('\n').unwrap_or(&self.text);
        let at = self.me.cursor().min(text.len());
        let row = text[..at].matches('\n').count();
        let column = at - text[..at].rfind('\n').map_or(0, |found| found + 1);
        let mode = match self.me.mode {
            Mode::Normal => "n",
            Mode::Insert => "i",
            Mode::Replace => "R",
            Mode::Visual(Shape::Char) => "v",
            Mode::Visual(Shape::Line) => "V",
            Mode::Visual(Shape::Block) => "\u{16}",
        };
        json!({
            "text": text,
            "row": row,
            "column": column,
            "mode": mode,
            "register": self.vim.text_of('"').unwrap_or_default(),
        })
    }
}

fn ours(case: &Value) -> Value {
    let text = case["text"].as_str().unwrap();
    let row = case["row"].as_u64().unwrap() as usize;
    let start: usize = text.split_inclusive('\n').take(row).map(str::len).sum();
    let mut editor = Editor::new(text, start + case["column"].as_u64().unwrap() as usize);
    editor.all(case["keys"].as_str().unwrap());
    editor.state()
}

const SCRIPT: &str = r#"
set nocompatible autoindent expandtab shiftwidth=4 tabstop=4 belloff=all noswapfile viminfo=
set nrformats=bin,hex backspace=indent,eol,start nojoinspaces encoding=utf-8 undolevels=100
set nofoldenable wrapscan startofline maxfuncdepth=1000
set lines=40 columns=200
let s:out = []
for s:case in json_decode(join(readfile($CASES), "\n"))
  enew!
  call setreg('"', '')
  let @/ = 'zzqq'
  call setline(1, split(s:case.text, "\n", 1))
  silent! $g/^$/d _
  let &undolevels = &undolevels
  call cursor(s:case.row + 1, s:case.column + 1)
  try
    call feedkeys(s:case.raw, 'xt')
  catch
  endtry
  let s:pos = getpos('.')
  let s:mode = mode()
  if s:mode !=# 'n'
    let s:pos = getpos('.')
    execute "normal! \<Esc>"
  endif
  call add(s:out, {'text': join(getline(1, '$'), "\n"), 'row': s:pos[1] - 1, 'column': s:pos[2] - 1, 'mode': s:mode, 'register': getreg('"')})
endfor
call writefile([json_encode(s:out)], $RESULTS)
qall!
"#;

/// What the real Vim does with each case.
fn theirs(cases: &[Value]) -> Vec<Value> {
    let folder = tempfile::tempdir().unwrap();
    let raw = |keys: &str| -> String {
        let letters = read(keys).into_iter().map(|key| match key {
            Key::Char(letter) => letter,
            Key::Ctrl(letter) => char::from(letter as u8 & 0x1f),
            Key::Escape => '\u{1b}',
            Key::Enter => '\r',
            Key::Tab => '\t',
            Key::Backspace => '\u{8}',
            other => panic!("{other:?} has no letter"),
        });
        letters.collect()
    };
    let with_raw: Vec<Value> = cases
        .iter()
        .map(|case| {
            let mut case = case.clone();
            case["raw"] = json!(raw(case["keys"].as_str().unwrap()));
            case
        })
        .collect();
    let path = |name: &str| folder.path().join(name);
    std::fs::write(path("cases"), serde_json::to_string(&with_raw).unwrap()).unwrap();
    std::fs::write(path("script.vim"), SCRIPT).unwrap();
    let output = Command::new("vim")
        .args([
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-N",
            "-n",
            "-X",
            "--not-a-term",
            "-S",
        ])
        .arg(path("script.vim"))
        .env("CASES", path("cases"))
        .env("RESULTS", path("results"))
        .env("TERM", "dumb")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("Vim is needed for this test");
    let results = std::fs::read_to_string(path("results"))
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stdout)));
    let results: Vec<Value> = serde_json::from_str(&results).unwrap();
    assert_eq!(results.len(), cases.len(), "Vim stopped early");
    results
}

/// Random numbers that are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % sides
    }

    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.roll(all.len())]
    }
}

const TEXTS: &[&str] = &[
    "int main(void) {\n    int count = 0;\n    for (int i = 0; i < 10; i++) {\n        count += i;\n    }\n\n    printf(\"%d\\n\", count);\n    return 0;\n}\n",
    "one two  three\nfour, five.six\n\n  seven eight\nnine\n",
    "a\n\n\nb c\n   \nd  e\n",
    "add(one, two(3, 4), \"a b\");\nx = y[2] + { 1, 2 };\n",
    "word\n",
    "  if (a && b) {\n  x->y = 'c';\n  }\nlong_name other-name\n\n    end\n",
    "été foo bär\nab cd\n    ef gh ij\nkl\n",
    "foo bar foo\nbar foo\n    foo\nfoobar foo\n",
    "abc def\nabcdefghij\nab\nabcdef gh\n",
];

fn keys(dice: &mut Dice) -> String {
    let motions = [
        "h", "l", "j", "k", "w", "b", "e", "ge", "W", "B", "E", "gE", "0", "^", "$", "g_", "G",
        "gg", "{", "}", "%", "fo", "Fo", "to", "To", "f ", "t(", "+", "-", "_", "3l", "2j", "2w",
        "3b", "2e", "3|", "2}", "2$", " ", "<BS>", "2fo", "/o<CR>", "?a<CR>", "*", "#", "5G",
    ];
    let objects = [
        "iw", "aw", "iW", "aW", "i(", "a(", "i{", "a{", "i\"", "a\"", "ip", "ap", "i[", "a[",
        "2iw", "2aw", "3aw", "2ip", "2ap", "3iw",
    ];
    // Something for `.` and `p`, as what came before is another case.
    let mut out = String::from("ix<Esc>xyl");
    for _ in 0..dice.roll(3) + 1 {
        let part = match dice.roll(16) {
            0..=2 => dice.pick(&motions).to_owned(),
            3..=5 => {
                let operator = dice.pick(&["d", "y", "gu", "gU", "g~", ">", "<lt>", "d", "d", "y"]);
                let target = if dice.roll(3) == 0 {
                    dice.pick(&objects)
                } else {
                    dice.pick(&motions)
                };
                // Without any text, Vim changes the case of the whole line by mistake.
                let is_odd = operator.starts_with('g') && ["0", "^", "3|"].contains(&target);
                format!("{operator}{}", if is_odd { "w" } else { target })
            }
            6 => {
                let target = if dice.roll(2) == 0 {
                    dice.pick(&objects)
                } else {
                    dice.pick(&motions)
                };
                format!("c{target}{}<Esc>", dice.pick(&["new", "", "x y", "p<CR>q"]))
            }
            7..=8 => dice
                .pick(&[
                    "x", "X", "D", "J", "gJ", "~", "3x", "rz", "2rz", "dd", "2dd", ">>",
                    "<lt><lt>", "3~", "3J", "r<CR>", "yyp", "yyP", "2D", "guu", "g~~", "5x",
                    "yy2p", "ddp", "yyjp", "ylgp", "yygp", "yygP", "cc", "dG", "dgg", "3>>",
                ])
                .replace("cc", "ccnew<Esc>"),
            9..=10 => {
                let enter = dice.pick(&[
                    "i", "a", "I", "A", "o", "O", "3i", "2a", "2o", "s", "S", "C", "gI",
                ]);
                format!(
                    "{enter}{}<Esc>",
                    dice.pick(&["new", "", "x y", "a<CR>b", "é", "  "])
                )
            }
            11 => dice
                .pick(&["p", "P", "2p", "gp", "gP", "yiwP", "yiwp", "yapp"])
                .to_owned(),
            12 => {
                let start = dice.pick(&["v", "V", "v", "<C-v>"]);
                let first = dice.pick(&motions).replace(['/', '?'], "j");
                let first = first.replace("<CR>", "");
                let second = dice.pick(&["", "l", "j", "w", "$", "o", "k", "2l", "jl"]);
                let end = dice.pick(&[
                    "d",
                    "y",
                    "x",
                    "~",
                    "u",
                    "U",
                    "J",
                    ">",
                    "p",
                    "rz",
                    "cnew<Esc>",
                    "Anew<Esc>",
                    "Inew<Esc>",
                    "<Esc>",
                    "D",
                    "Y",
                    "X",
                    "snew<Esc>",
                    "gJ",
                    "P",
                    "<lt>",
                ]);
                // Beside a selection without a block, Vim types at odd places.
                let is_beside = end.starts_with(['A', 'I']);
                let start = if is_beside { "<C-v>" } else { start };
                format!("{start}{first}{second}{end}")
            }
            13 => dice.pick(&[".", "2.", "j.", "w."]).to_owned(),
            14 => dice
                .pick(&[
                    "fo;", "fo,", "to;", "Fo;", "2fo,", "/o<CR>n", "/o<CR>N", "*n",
                ])
                .to_owned(),
            15 => dice
                .pick(&[
                    "maj`a",
                    "majd'a",
                    "maGd`a",
                    "qaxjq@a",
                    "qaA;<lt>q",
                    "Rab<Esc>",
                    "2Rab<Esc>",
                    "R<Esc>",
                ])
                .replace("qaA;<lt>q", "qaA;<Esc>jq2@a"),
            _ => dice.pick(&motions).to_owned(),
        };
        out.push_str(&part);
    }
    out
}

/// Lines after `:` and what is typed with control keys.
fn lines(dice: &mut Dice) -> String {
    let mut out = String::from("ix<Esc>xyl");
    let ranges = [
        "", "", "%", ".,+1", "2,3", "1,$", ".,$", "$", "2", ".+1", "/o/", "-1", "2;+1", "1,.",
        "'a,.",
    ];
    let commands = [
        "s/o/0/",
        "s/o/0/g",
        "s/\\w\\+/<&>/",
        "s/\\(\\w\\)\\(\\w\\)/\\2\\1/g",
        "s/ *$/;/",
        "s/^/# /",
        "s/o\\|e/X/g",
        "s/\\<\\w/\\u&/g",
        "s/$/!/",
        "s/ /\\r/",
        "s/x*/-/g",
        "s/a.*b/[&]/",
        "d",
        "d",
        "y",
        "y a",
        "m0",
        "m$",
        "m+1",
        "m-2",
        "t.",
        "t0",
        "t$",
        "co2",
        "j",
        "j!",
        ">",
        "<lt>",
        ">>",
        "normal Ax",
        "normal dw",
        "normal I# ",
        "g/o/d",
        "v/o/d",
        "g/e/s/e/E/g",
        "g/o/m0",
        "g/o/t.",
        "g/ /normal A;",
        "g/o/j",
        "g/^$/d",
        "sort",
        "sort!",
        "sort u",
        "k b",
        "s/\\s\\+/ /g",
        "s/[aeiou]/*/g",
        "s/\\v(\\w+)/{\\1}/",
        "s/n\\ze//",
        "pu",
        "pu!",
        "g!/o/d",
        "d 2",
        "d|",
        "s/o/a\\&b/",
        "s#o#/#g",
        "s/o/Q/<CR>:&&",
        "s/o/Q/<CR>:s",
        "s/O/z/i",
        "g/o/normal x",
        "g/o/>",
        "s/\\d/<&>/g",
        "",
        "",
        "s/\\n//",
        "s/e\\n/E/",
    ];
    for _ in 0..dice.roll(3) + 1 {
        let part = match dice.roll(6) {
            0..=3 => {
                let command = dice.pick(&commands);
                if command.ends_with('|') || command.contains("\\ze") {
                    continue;
                }
                format!(":{}{command}<CR>", dice.pick(&ranges))
            }
            4 => {
                let keys = dice.pick(&["j", "w", "G", "gg", "yy", "yiw", "$", "2k", "dd", "ma"]);
                keys.to_owned()
            }
            _ => dice
                .pick(&[
                    "ione two<C-w>x<Esc>",
                    "aab<C-u>c<Esc>",
                    "A<CR>x<Esc>",
                    "ox<C-t>y<Esc>",
                    "I<C-t><Esc>",
                    "A<C-w><C-w><Esc>",
                    "a<C-r>\"<Esc>",
                    "A<BS><BS>z<Esc>",
                    "ix<CR><CR>y<Esc>",
                    "A;<C-d><Esc>",
                    "o<C-y><C-y><Esc>",
                    "A<C-e><Esc>",
                    "ab<C-o>xc<Esc>",
                    "A b<C-o>0c<Esc>",
                    "i<Tab>x<Esc>",
                    "<C-a>",
                    "3<C-x>",
                    "12<C-a>",
                    "V:s/o/0/<CR>",
                    "Vj:d<CR>",
                    "vj<C-a>",
                    "2ia<BS>b<Esc>.",
                    "Rab<BS>c<Esc>",
                    "R<CR>a<Esc>",
                    "vl<Esc>gvd",
                    "viwd.",
                    "vjd.",
                    "<C-v>jd.",
                    "Vjy2jp",
                    "g;",
                    "/o<CR>cgnX<Esc>.",
                    "ylvp",
                    "2yyP",
                    "yyVp",
                    "ggVGp",
                ])
                .to_owned(),
        };
        out.push_str(&part);
    }
    out
}

fn case(text: &str, row: usize, column: usize, keys: &str) -> Value {
    json!({ "text": text, "row": row, "column": column, "keys": keys })
}

#[test]
#[ignore = "needs Vim, and is for finding new differences"]
fn does_the_same_as_vim() {
    let number = |name: &str, or: u64| {
        std::env::var(name)
            .ok()
            .and_then(|it| it.parse().ok())
            .unwrap_or(or)
    };
    let mut dice = Dice(number("VIM_SEED", 88_172_645_463_325_252));
    let mut cases = Vec::new();
    for _ in 0..number("VIM_ROUNDS", 2000) {
        let text = dice.pick(TEXTS);
        let rows: Vec<&str> = text.lines().collect();
        let row = dice.roll(rows.len());
        let mut column = dice.roll(rows[row].len().max(1));
        while !rows[row].is_char_boundary(column) {
            column -= 1;
        }
        let keys = if number("VIM_LINES", 0) == 1 {
            lines(&mut dice)
        } else {
            keys(&mut dice)
        };
        cases.push(case(text, row, column, &keys));
    }
    let expected = theirs(&cases);
    let mut wrong = Vec::new();
    let mut right = Vec::new();
    for (case, expected) in cases.iter().zip(expected) {
        let got = std::panic::catch_unwind(|| ours(case)).unwrap_or(json!("panic"));
        if got == expected {
            let mut case = case.clone();
            case["then"] = expected;
            right.push(case);
        } else {
            wrong.push((case, expected, got));
        }
    }
    wrong.sort_by_key(|(case, ..)| case["keys"].as_str().unwrap().len());
    for (case, expected, got) in wrong.iter().take(number("VIM_SHOW", 25) as usize) {
        println!("{case}\n  vim  {expected}\n  ours {got}");
    }
    println!("{} of {} differ", wrong.len(), cases.len());
    if let Ok(path) = std::env::var("VIM_KEEP") {
        std::fs::write(path, serde_json::to_string(&right).unwrap()).unwrap();
    }
}

/// Whatever is typed into whatever text, nothing may break.
#[test]
fn survives_everything() {
    let texts = [
        "",
        "\n",
        "a",
        "\t",
        "a\n\tb\u{301} 漢字 🎉 {\n(\"é\")}",
        "x\n\n",
        "  \n  ",
    ];
    let mut dice = Dice(424_242);
    for round in 0..6000 {
        let text = if round % 3 == 0 {
            dice.pick(TEXTS)
        } else {
            dice.pick(&texts)
        };
        let typed = if round % 2 == 0 {
            lines(&mut dice)
        } else {
            keys(&mut dice)
        };
        let mut at = dice.roll(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let mut editor = Editor::new(text, at);
        editor.all(&typed);
        editor.all("<Esc><Esc>");
        assert_eq!(editor.me.mode, Mode::Normal, "{text:?} at {at}: {typed}");
        assert!(editor.me.cursor() <= editor.text.len());
        for _ in 0..3 {
            let letter = dice.pick(&[
                "g", "z", "[", "]", "i", "a", "\"", "'", "@", "<C-w>", "v", "c",
            ]);
            editor.all(letter);
            editor.all(dice.pick(&["g", "a", "(", "}", "<C-v>", "9", "0", "é", "<Up>", "<Del>"]));
        }
    }
}

#[test]
fn does_what_vim_did() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("cases.json")).unwrap();
    for case in cases {
        assert_eq!(ours(&case), case["then"], "{case}");
    }
}

/// Both answers to one case from the environment.
#[test]
#[ignore = "needs Vim, and is for looking at one case"]
fn shows_one_case() {
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    let place = |name: &str| get(name).parse().unwrap_or(0);
    let text = get("VIM_TEXT").replace("\\n", "\n");
    for keys in get("VIM_KEYS").split("  ;  ") {
        let case = case(&text, place("VIM_ROW"), place("VIM_COLUMN"), keys);
        println!(
            "{keys}\n  vim  {}\n  ours {}",
            theirs(std::slice::from_ref(&case))[0],
            ours(&case)
        );
    }
}
