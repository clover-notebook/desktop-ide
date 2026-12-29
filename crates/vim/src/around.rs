//! Commands that move the screen, use macros and marks, or are for the program around
//! the editor.

use crate::session::{Done, Session, beep, complain};
use crate::text::{column, first_letter, last_row, line_end, line_start, row_of, row_start};
use crate::{Ask, Key, Next, Scroll, Shape};
use clover_words::t;

impl Session<'_> {
    pub fn act_around(&mut self, name: &str, letter: Option<char>, count: Option<usize>) -> Done {
        let times = count.unwrap_or(1);
        let at = self.me.cursor;
        match name {
            "q" => self.record(letter),
            "@" => self.play_macro(letter.unwrap_or('@'), times),
            "@@" | "Q" => self.play_macro('@', times),
            "@:" => match self.vim.history[0].last().cloned() {
                Some(line) => self.run_line(&line),
                None => beep(),
            },
            "m" => match letter {
                Some(letter @ ('a'..='z' | 'A'..='Z' | '\'' | '`' | '[' | ']' | '<' | '>')) => {
                    let letter = if letter == '`' { '\'' } else { letter };
                    self.me.marks.insert(letter, at);
                    Ok(())
                }
                _ => beep(),
            },
            "zz" | "z." | "zt" | "z<CR>" | "zb" | "z-" => {
                if let Some(count) = count {
                    let row = (count - 1).min(last_row(&self.text));
                    self.me.cursor = row_start(&self.text, row);
                }
                if matches!(name, "z." | "z<CR>" | "z-") {
                    self.me.cursor = first_letter(&self.text, self.me.cursor);
                }
                self.out.scroll = Some(match name {
                    "zz" | "z." => Scroll::Middle,
                    "zt" | "z<CR>" => Scroll::Top,
                    _ => Scroll::Bottom,
                });
                Ok(())
            }
            "<C-d>" | "<C-u>" | "<C-f>" | "<C-b>" | "<PageDown>" | "<PageUp>" => {
                let height = self.look.screen.len().max(2);
                let (rows, is_down) = match name {
                    "<C-d>" | "<C-u>" => (count.unwrap_or(height / 2), name == "<C-d>"),
                    _ => (
                        (height - 2).max(1) * times,
                        matches!(name, "<C-f>" | "<PageDown>"),
                    ),
                };
                self.scroll_with_cursor(rows, is_down)
            }
            "<C-e>" | "<C-y>" => {
                let by = if name == "<C-e>" {
                    times as isize
                } else {
                    -(times as isize)
                };
                self.out.scroll = Some(Scroll::By(by));
                // The cursor stays in sight.
                let screen = &self.look.screen;
                let last = last_row(&self.text);
                let first = screen.start.saturating_add_signed(by).min(last);
                let end = screen.end.saturating_add_signed(by).max(first + 1);
                let row = row_of(&self.text, at);
                let to = row.clamp(first, (end - 1).min(last).max(first));
                if to != row {
                    let want = self.wanted();
                    self.me.want = Some(want);
                    self.me.cursor = self.at_wanted(to, want);
                }
                self.keeps_want = true;
                Ok(())
            }
            "<C-o>" => self.go_to_jump(times, true),
            "<C-i>" | "<Tab>" => self.go_to_jump(times, false),
            "g;" => self.go_to_change(times, true),
            "g," => self.go_to_change(times, false),
            "<C-t>" => self.ask(Ask::Back),
            "gd" | "<C-]>" => {
                self.note_jump();
                self.ask(Ask::Definition)
            }
            "gD" => {
                self.note_jump();
                self.ask(Ask::Declaration)
            }
            "gr" => self.ask(Ask::References),
            "K" | "gh" => self.ask(Ask::Explain),
            "gf" => self.ask(Ask::OpenNamed),
            "gt" => self.ask(count.map_or(Ask::NextTab, |count| Ask::Tab(count - 1))),
            "gT" => self.ask(Ask::PreviousTab),
            "ZZ" => self.ask(Ask::SaveAndClose),
            "ZQ" => self.ask(Ask::Close { is_forced: true }),
            "za" | "zA" => self.ask(Ask::Fold('a')),
            "zo" | "zO" => self.ask(Ask::Fold('o')),
            "zc" | "zC" => self.ask(Ask::Fold('c')),
            "zR" | "zM" => self.ask(Ask::Fold(if name == "zR" { 'R' } else { 'M' })),
            "]c" | "[c" => self.ask(Ask::NextChange {
                is_back: name == "[c",
            }),
            "]d" | "[d" => self.ask(Ask::NextProblem {
                is_back: name == "[d",
            }),
            "<C-^>" => self.ask(Ask::PreviousTab),
            "<C-w>" => self.ask(match letter {
                Some('v') => Ask::SplitRight,
                Some('s') => Ask::SplitDown,
                Some('q' | 'c') => Ask::Close { is_forced: false },
                Some(side @ ('h' | 'j' | 'k' | 'l' | 'w')) => Ask::Side(side),
                _ => return beep(),
            }),
            "<C-g>" => {
                let row = row_of(&self.text, at) + 1;
                let rows = last_row(&self.text) + 1;
                let column = column(&self.text, at, self.look.tab) + 1;
                let percent = row * 100 / rows;
                self.out.message = Some(t!(
                    "Line {row} of {rows} ({percent}%), column {column}",
                    row,
                    rows,
                    percent,
                    column
                ));
                Ok(())
            }
            _ => beep(),
        }
    }

    fn scroll_with_cursor(&mut self, rows: usize, is_down: bool) -> Done {
        let row = row_of(&self.text, self.me.cursor);
        let last = last_row(&self.text);
        if (is_down && row == last) || (!is_down && row == 0) {
            return beep();
        }
        let to = if is_down {
            (row + rows).min(last)
        } else {
            row.saturating_sub(rows)
        };
        let want = self.wanted();
        self.me.want = Some(want);
        self.keeps_want = true;
        self.me.cursor = self.at_wanted(to, want);
        self.out.scroll = Some(Scroll::By(if is_down {
            rows as isize
        } else {
            -(rows as isize)
        }));
        Ok(())
    }

    fn record(&mut self, letter: Option<char>) -> Done {
        if let Some((name, mut keys)) = self.vim.recording.take() {
            // The `q` that ends it doesn't belong to it.
            keys.pop();
            let text = crate::key::write(&keys);
            let register = crate::registers::Register {
                text,
                shape: Shape::Char,
            };
            let taken = crate::registers::Taken::Copied;
            let last = self.vim.registers.get('"').cloned();
            self.vim.registers.keep(Some(name), register, taken);
            if let Some(last) = last {
                self.vim.registers.set('"', last);
            }
            return Ok(());
        }
        match letter {
            Some(name) if name.is_ascii_alphanumeric() || name == '"' => {
                self.vim.recording = Some((name, Vec::new()));
                Ok(())
            }
            _ => beep(),
        }
    }

    fn play_macro(&mut self, name: char, count: usize) -> Done {
        let name = match name {
            '@' => match self.vim.last_macro {
                Some(last) => last,
                None => return complain(t("No macro ran before")),
            },
            name => name,
        };
        let Some(register) = self.register(Some(name)) else {
            return complain(t!("Nothing is in the register {name}", name));
        };
        self.vim.last_macro = Some(name);
        let mut keys = crate::key::read(&register.text);
        if register.shape == Shape::Line && keys.last() != Some(&Key::Enter) {
            keys.push(Key::Enter);
        }
        if keys.len().saturating_mul(count) > 1_000_000 {
            return complain(t("The macro is too long to run so often"));
        }
        for _ in 0..count {
            for key in keys.iter().rev() {
                self.vim.queue.push_front(Next {
                    key: *key,
                    is_live: false,
                });
            }
        }
        Ok(())
    }

    pub fn line_of(&self, row: usize) -> &str {
        let start = row_start(&self.text, row);
        &self.text[line_start(&self.text, start)..line_end(&self.text, start)]
    }
}
