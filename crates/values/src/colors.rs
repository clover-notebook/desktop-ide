//! Colors that stand in code as numbers, as `"#ff8800"`, in codes for the terminal or as
//! a name of raylib. A number is only a color when a name beside it says so.

use std::ops::Range;

use crate::numbers::{self, Value};
use crate::words::{Kind, Word, split};

/// Each part from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    /// The numbers, the text in quotes or the name.
    pub range: Range<usize>,
    pub shade: Shade,
    /// Whether it can be see-through.
    pub has_alpha: bool,
    form: Form,
}

#[derive(Clone, Debug, PartialEq)]
enum Form {
    Parts(Vec<Part>, Scale),
    /// `0xff8800`, with this place for the digits.
    Digits(Range<usize>),
    /// A name of raylib.
    Name,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    number: Range<usize>,
    /// `/ 255.0f` stands behind it.
    is_divided: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scale {
    One,
    Bytes,
}

/// What is known about the file.
#[derive(Clone, Copy, Default)]
pub struct About {
    /// Names such as `RED` are those of raylib.
    pub has_raylib: bool,
    pub is_cpp: bool,
}

/// All colors, from the first to the last.
pub fn find(code: &str, about: About) -> Vec<Color> {
    let words = split(code);
    let reader = Reader {
        code,
        words: &words,
    };
    let mut found = Vec::new();
    let mut open: Vec<bool> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let text = reader.text(at);
        match word.kind {
            Kind::Sign if text == "(" || text == "{" || text == "[" => {
                let context = (text != "[").then(|| reader.context(at, open.last() == Some(&true)));
                let context = context.flatten();
                open.push(context.is_some());
                if let Some(context) = context {
                    found.extend(reader.group(at, context));
                }
            }
            Kind::Sign if text == ")" || text == "}" || text == "]" => {
                open.pop();
            }
            Kind::Number => found.extend(reader.digits(at)),
            Kind::Text => {
                in_text(code, word.range.clone(), &mut found);
            }
            Kind::Name if about.has_raylib && !reader.is_before(at, "define") => {
                found.extend(raylib(text).map(|shade| Color {
                    range: word.range.clone(),
                    shade,
                    has_alpha: true,
                    form: Form::Name,
                }));
            }
            _ => {}
        }
    }
    found
}

/// The one at this place.
pub fn at(code: &str, place: usize, about: About) -> Option<Color> {
    let mut all = find(code, about).into_iter();
    all.find(|color| color.range.start <= place && place <= color.range.end)
}

struct Context {
    /// Whether whole numbers up to 1 mean all or nothing.
    counts_to_one: bool,
}

struct Reader<'a> {
    code: &'a str,
    words: &'a [Word],
}

impl<'a> Reader<'a> {
    fn text(&self, at: usize) -> &'a str {
        let word = self.words.get(at);
        word.map_or("", |word| &self.code[word.range.clone()])
    }

    fn is_name(&self, at: usize) -> bool {
        self.words
            .get(at)
            .is_some_and(|word| word.kind == Kind::Name)
    }

    fn is_before(&self, at: usize, text: &str) -> bool {
        at > 0 && self.text(at - 1) == text
    }

    /// Whether the bracket at this place starts a color, by the names before it.
    fn context(&self, bracket: usize, is_inside: bool) -> Option<Context> {
        let mut at = bracket;
        let mut head = "";
        if at > 0 && self.is_name(at - 1) {
            at -= 1;
            head = self.text(at);
        } else if self.text(bracket) == "{" && self.is_before(at, ")") {
            // `(Color){`
            if at >= 3 && self.is_name(at - 2) {
                head = self.text(at - 2);
                at -= 3;
            }
        }
        if has_other_order(head) {
            return None;
        }
        let mut counts_to_one = is_vector(head) || takes_reals(head);
        if says_color(head) {
            return Some(Context { counts_to_one });
        }
        while at >= 3 && self.is_before(at, ":") && self.text(at - 2) == ":" {
            at -= 3;
        }
        if self.is_before(at, "=") {
            // `float color[4] = {`
            at -= 1;
            if self.is_before(at, "]") {
                while at > 0 && self.text(at) != "[" {
                    at -= 1;
                }
            }
        } else if !head.is_empty() && self.text(bracket) == "{" {
            // `Color sky{`
            at += 1;
        } else {
            let is_part = head.is_empty() || is_vector(head);
            return (is_inside && is_part).then_some(Context { counts_to_one });
        }
        let name = at.checked_sub(1).filter(|&at| self.is_name(at));
        let name = name.map_or("", |at| self.text(at));
        let kind = at.checked_sub(2).filter(|&at| self.is_name(at));
        let kind = kind.map_or("", |at| self.text(at));
        counts_to_one |= is_vector(kind) || matches!(kind, "float" | "double" | "GLfloat");
        let is_color = says_color(kind) || is_color(name);
        (is_color && !has_other_order(kind)).then_some(Context { counts_to_one })
    }

    /// The numbers inside of the bracket, if they are a color.
    fn group(&self, bracket: usize, context: Context) -> Option<Color> {
        let mut values: Vec<Option<(Part, Value)>> = Vec::new();
        let mut names = String::new();
        let mut at = bracket + 1;
        loop {
            let start = at;
            let mut depth = 0;
            loop {
                match self.text(at) {
                    "" => return None,
                    "(" | "{" | "[" => depth += 1,
                    ")" | "}" | "]" if depth == 0 => break,
                    ")" | "}" | "]" => depth -= 1,
                    "," if depth == 0 => break,
                    _ => {}
                }
                at += 1;
            }
            // More can't be the parts of one color, and a table of data may be long.
            if values.len() > 12 {
                return None;
            }
            if start < at {
                values.push(self.part(start..at, &mut names));
            }
            if self.text(at) != "," {
                break;
            }
            at += 1;
        }
        if !names.is_empty() && !"rgba".starts_with(&names) && !"xyzw".starts_with(&names) {
            return None;
        }
        let others = values.iter().take_while(|value| value.is_none()).count();
        let parts: Vec<_> = values.into_iter().skip(others).collect::<Option<_>>()?;
        if !(3..=4).contains(&parts.len()) {
            return None;
        }
        color(parts, context.counts_to_one)
    }

    /// `230`, `.r = 230` or `230 / 255.0f`
    fn part(&self, mut words: Range<usize>, names: &mut String) -> Option<(Part, Value)> {
        if self.text(words.start) == "." && self.text(words.start + 2) == "=" {
            names.push_str(self.text(words.start + 1));
            words.start += 3;
        }
        let word = self.words.get(words.start)?;
        if word.kind != Kind::Number {
            return None;
        }
        let is_divided = match words.len() {
            1 => false,
            3 if self.text(words.start + 1) == "/" => {
                let by = numbers::read(self.text(words.start + 2))?;
                (amount(&by) == Some(255.)).then_some(true)?
            }
            _ => return None,
        };
        let value = numbers::read(self.text(words.start))?;
        let part = Part {
            number: word.range.clone(),
            is_divided,
        };
        Some((part, value))
    }

    /// `GetColor(0xff8800ff)`, `#define SKY_COLOR 0x87ceeb`
    fn digits(&self, at: usize) -> Option<Color> {
        let text = self.text(at);
        let digits = text.strip_prefix("0x").or(text.strip_prefix("0X"))?;
        let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
        let mut name = at;
        if self.is_before(name, "(") && self.text(at + 1) == ")" || self.is_before(name, "=") {
            name -= 1;
        }
        let name = name.checked_sub(1).filter(|&at| self.is_name(at))?;
        let is_defined = self.text(at - 1) != self.text(name) || self.is_before(name, "define");
        let name = self.text(name);
        // Eight digits can start with the red or end with it.
        let is_clear = digits.len() == 6 || name == "GetColor" || has_word(name, &["rgba"]);
        if !is_defined || !is_clear || !says_color(name) || has_other_order(name) {
            return None;
        }
        let start = self.words[at].range.start + 2;
        let places = start..start + digits.len();
        let (shade, has_alpha) = read_digits(digits)?;
        Some(Color {
            range: self.words[at].range.clone(),
            shade,
            has_alpha,
            form: Form::Digits(places),
        })
    }
}

fn color(parts: Vec<(Part, Value)>, counts_to_one: bool) -> Option<Color> {
    let mut amounts = Vec::new();
    let mut is_real = false;
    for (part, value) in &parts {
        let amount = amount(value)?;
        is_real |= matches!(value, Value::Real { .. }) || part.is_divided;
        amounts.push(if part.is_divided {
            amount / 255.
        } else {
            amount
        });
    }
    let fits = |most: f64| amounts.iter().all(|&amount| amount <= most);
    let scale = if (is_real || counts_to_one) && fits(1.) {
        Scale::One
    } else if fits(255.) && !parts.iter().any(|(part, _)| part.is_divided) {
        Scale::Bytes
    } else {
        return None;
    };
    let most = if scale == Scale::One { 1. } else { 255. };
    let range = parts.first()?.0.number.start..parts.last()?.0.number.end;
    let has_alpha = parts.len() == 4;
    Some(Color {
        range,
        shade: Shade {
            red: amounts[0] / most,
            green: amounts[1] / most,
            blue: amounts[2] / most,
            alpha: amounts.get(3).map_or(1., |alpha| alpha / most),
        },
        has_alpha,
        form: Form::Parts(parts.into_iter().map(|(part, _)| part).collect(), scale),
    })
}

fn amount(value: &Value) -> Option<f64> {
    match value {
        Value::Whole { value, .. } => Some(*value as f64),
        Value::Real { stored, .. } => stored.parse().ok(),
    }
}

/// The words of a name, such as `im` and `COL32` in `IM_COL32`.
fn words_of(name: &str) -> impl Iterator<Item = String> {
    let mut words = vec![String::new()];
    let mut was_small = false;
    for letter in name.chars() {
        if letter == '_' || (letter.is_uppercase() && was_small) {
            words.push(String::new());
        }
        if letter != '_' {
            words
                .last_mut()
                .into_iter()
                .for_each(|word| word.extend(letter.to_lowercase()));
        }
        was_small = letter.is_lowercase() || letter.is_ascii_digit();
    }
    words.into_iter().filter(|word| !word.is_empty())
}

fn has_word(name: &str, starts: &[&str]) -> bool {
    words_of(name).any(|word| starts.iter().any(|start| word.starts_with(start)))
}

const COLORS: [&str; 4] = ["color", "colour", "rgb", "col32"];

/// Whether a function or type has to do with colors.
fn says_color(name: &str) -> bool {
    has_word(name, &COLORS) || name.starts_with("glColor") || name.ends_with("Color")
}

/// Whether a variable is a color. `colorCount` isn't one.
fn is_color(name: &str) -> bool {
    let last = words_of(name).last().unwrap_or_default();
    let last = last.trim_end_matches(|sign: char| sign.is_ascii_digit());
    let names = [
        "color", "colors", "colour", "colours", "rgb", "rgba", "palette",
    ];
    names.contains(&last)
}

/// Other parts than red, green and blue, or in another order.
fn has_other_order(name: &str) -> bool {
    has_word(
        name,
        &["hsv", "hsl", "hue", "bgr", "argb", "abgr", "cmyk", "yuv"],
    ) || name.ends_with("HSV")
        || name.ends_with("HSL")
}

fn is_vector(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(['3', '4']);
    ["vec", "imvec", "vector", "float", "fvec"].contains(&name)
}

/// `glColor3f`, `glClearColor`
fn takes_reals(name: &str) -> bool {
    name == "glClearColor"
        || name.ends_with("3f")
        || name.ends_with("4f")
        || name.ends_with("Float")
        || name.ends_with("ColorF")
        || name.ends_with("FColor")
}

fn read_digits(digits: &str) -> Option<(Shade, bool)> {
    if !digits.is_ascii() {
        return None;
    }
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 | 8 => digits.to_owned(),
        _ => return None,
    };
    let part = |at: usize| {
        let digits = long.get(at..at + 2)?;
        Some(f64::from(u8::from_str_radix(digits, 16).ok()?) / 255.)
    };
    let shade = Shade {
        red: part(0)?,
        green: part(2)?,
        blue: part(4)?,
        alpha: part(6).unwrap_or(1.),
    };
    Some((shade, long.len() == 8))
}

/// `"#ff8800"`, and `38;2;255;136;0` for the terminal.
fn in_text(code: &str, range: Range<usize>, found: &mut Vec<Color>) {
    let text = &code[range.clone()];
    if let Some(digits) = text
        .strip_prefix("\"#")
        .and_then(|text| text.strip_suffix('"'))
    {
        // `"#123"` is rather a number.
        let first = digits.bytes().next();
        let is_number = digits.len() == 3
            && digits.bytes().all(|digit| digit.is_ascii_digit())
            && digits.bytes().any(|digit| Some(digit) != first);
        if let Some((shade, has_alpha)) = read_digits(digits).filter(|_| !is_number) {
            let start = range.start + 2;
            found.push(Color {
                range,
                shade,
                has_alpha,
                form: Form::Digits(start..start + digits.len()),
            });
        }
        return;
    }
    let mut from = 0;
    while let Some(at) = text[from..].find("8;2;") {
        let start = from + at + 4;
        from = start;
        if !text[..start - 4].ends_with(['3', '4']) {
            continue;
        }
        let mut parts = Vec::new();
        let mut at = start;
        for number in text[start..].splitn(3, ';') {
            let length = number.bytes().take_while(u8::is_ascii_digit).count();
            let Ok(value) = number[..length].parse::<u8>() else {
                break;
            };
            let place = range.start + at..range.start + at + length;
            let part = Part {
                number: place,
                is_divided: false,
            };
            let value = Value::Whole {
                value: value.into(),
                base: 10,
            };
            parts.push((part, value));
            at += length + 1;
            if length != number.len() {
                break;
            }
        }
        if parts.len() == 3 {
            found.extend(color(parts, false));
        }
    }
}

fn raylib(name: &str) -> Option<Shade> {
    let (red, green, blue, alpha) = match name {
        "LIGHTGRAY" => (200, 200, 200, 255),
        "GRAY" => (130, 130, 130, 255),
        "DARKGRAY" => (80, 80, 80, 255),
        "YELLOW" => (253, 249, 0, 255),
        "GOLD" => (255, 203, 0, 255),
        "ORANGE" => (255, 161, 0, 255),
        "PINK" => (255, 109, 194, 255),
        "RED" => (230, 41, 55, 255),
        "MAROON" => (190, 33, 55, 255),
        "GREEN" => (0, 228, 48, 255),
        "LIME" => (0, 158, 47, 255),
        "DARKGREEN" => (0, 117, 44, 255),
        "SKYBLUE" => (102, 191, 255, 255),
        "BLUE" => (0, 121, 241, 255),
        "DARKBLUE" => (0, 82, 172, 255),
        "PURPLE" => (200, 122, 255, 255),
        "VIOLET" => (135, 60, 190, 255),
        "DARKPURPLE" => (112, 31, 126, 255),
        "BEIGE" => (211, 176, 131, 255),
        "BROWN" => (127, 106, 79, 255),
        "DARKBROWN" => (76, 63, 47, 255),
        "WHITE" => (255, 255, 255, 255),
        "BLACK" => (0, 0, 0, 255),
        "MAGENTA" => (255, 0, 255, 255),
        "RAYWHITE" => (245, 245, 245, 255),
        // Nothing to see.
        _ => return None,
    };
    let [red, green, blue, alpha] =
        [red, green, blue, alpha].map(|part: u8| f64::from(part) / 255.);
    Some(Shade {
        red,
        green,
        blue,
        alpha,
    })
}

impl Shade {
    fn parts(&self) -> [f64; 4] {
        [self.red, self.green, self.blue, self.alpha].map(|part| part.clamp(0., 1.))
    }

    fn bytes(&self) -> [u8; 4] {
        self.parts().map(|part| (part * 255.).round() as u8)
    }
}

impl Color {
    /// Another color, written like this one, for the same place in the code.
    pub fn write(&self, code: &str, shade: Shade, about: About) -> String {
        let start = self.range.start;
        let mut text = code[self.range.clone()].to_owned();
        match &self.form {
            Form::Name => {
                let [red, green, blue, alpha] = shade.bytes();
                let kind = if about.is_cpp { "Color" } else { "(Color)" };
                format!("{kind}{{ {red}, {green}, {blue}, {alpha} }}")
            }
            Form::Digits(places) => {
                let old = &code[places.clone()];
                let count = if self.has_alpha { 4 } else { 3 };
                let bytes = shade.bytes();
                let is_small = old.contains(|digit: char| digit.is_ascii_lowercase());
                let digits: String = bytes[..count]
                    .iter()
                    .map(|part| {
                        if is_small {
                            format!("{part:02x}")
                        } else {
                            format!("{part:02X}")
                        }
                    })
                    .collect();
                text.replace_range(places.start - start..places.end - start, &digits);
                text
            }
            Form::Parts(parts, scale) => {
                let values = shade.parts().into_iter().zip(parts).collect::<Vec<_>>();
                for (value, part) in values.into_iter().rev() {
                    let old = &code[part.number.clone()];
                    let new = if *scale == Scale::Bytes || part.is_divided {
                        whole(value, old)
                    } else {
                        real(value, old)
                    };
                    let place = part.number.start - start..part.number.end - start;
                    text.replace_range(place, &new);
                }
                text
            }
        }
    }
}

fn whole(value: f64, old: &str) -> String {
    let value = (value * 255.).round() as u8;
    if let Some(digits) = old.strip_prefix("0x").or(old.strip_prefix("0X")) {
        return if digits.contains(|digit: char| digit.is_ascii_lowercase()) {
            format!("0x{value:02x}")
        } else {
            format!("0x{value:02X}")
        };
    }
    let end = old
        .find(|sign: char| !sign.is_ascii_digit())
        .unwrap_or(old.len());
    // What stands behind the point is left out, but not the point itself or the `f`.
    match old[end..].strip_prefix('.') {
        Some(rest) => {
            let zero = if rest.starts_with(|sign: char| sign.is_ascii_digit()) {
                "0"
            } else {
                ""
            };
            format!("{value}.{zero}{}", ending(rest))
        }
        None => format!("{value}{}", &old[end..]),
    }
}

fn real(value: f64, old: &str) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0');
    if !old.contains('.') {
        // `1` for all of it, in a place that also takes parts.
        return match text {
            "0." | "1." => text[..1].to_owned(),
            _ => format!("{text}f"),
        };
    }
    let zero = if text.ends_with('.') { "0" } else { "" };
    format!("{text}{zero}{}", ending(old))
}

fn ending(number: &str) -> &str {
    let digits = number.trim_end_matches(['f', 'F', 'l', 'L']);
    &number[digits.len()..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(code: &str) -> Vec<String> {
        let about = About {
            has_raylib: true,
            is_cpp: false,
        };
        let hex = |shade: Shade| {
            let [red, green, blue, alpha] = shade.bytes();
            format!("{red:02x}{green:02x}{blue:02x}{alpha:02x}")
        };
        find(code, about)
            .into_iter()
            .map(|color| format!("{} {}", &code[color.range], hex(color.shade)))
            .collect()
    }

    fn one(code: &str, expected: &str) {
        assert_eq!(seen(code), [expected], "{code}");
    }

    #[test]
    fn finds_colors_of_libraries() {
        one(
            "DrawText(t, (Color){ 230, 41, 55, 255 });",
            "230, 41, 55, 255 e62937ff",
        );
        one(
            "Color sky = { 0x10, 0x20, 0x30 };",
            "0x10, 0x20, 0x30 102030ff",
        );
        one("Color sky{ 1, 2, 3, 4 };", "1, 2, 3, 4 01020304");
        one(
            "SDL_SetRenderDrawColor(renderer, 18, 18, 24, 255);",
            "18, 18, 24, 255 121218ff",
        );
        one("SDL_MapRGB(f->format, 255, 0, 0)", "255, 0, 0 ff0000ff");
        one("auto c = sf::Color(255, 128, 0);", "255, 128, 0 ff8000ff");
        one("IM_COL32(255, 0, 0, 128)", "255, 0, 0, 128 ff000080");
        one(
            "glClearColor(0.2f, 0.4f, 0.6f, 1.0f);",
            "0.2f, 0.4f, 0.6f, 1.0f 336699ff",
        );
        one("glColor3f(1, 0, 0);", "1, 0, 0 ff0000ff");
        one("glColor3ub(1, 0, 0);", "1, 0, 0 010000ff");
        one(
            "ImGui::TextColored(ImVec4(1, 1, 0, 1), \"x\");",
            "1, 1, 0, 1 ffff00ff",
        );
        one(
            "style.Colors[ImGuiCol_Text] = ImVec4(1.f, 0.f, 0.f, 1.f);",
            "1.f, 0.f, 0.f, 1.f ff0000ff",
        );
        one("float line_color[3] = {1, 0, 0.5};", "1, 0, 0.5 ff0080ff");
        one("GetColor(0xff880080)", "0xff880080 ff880080");
        one("#define SKY_COLOR 0x87CEEB", "0x87CEEB 87ceebff");
        one("uint32_t color = 0x87CEEBu;", "0x87CEEBu 87ceebff");
        one(
            "Color c = { .r = 255, .g = 0, .b = 0, .a = 255 };",
            "255, .g = 0, .b = 0, .a = 255 ff0000ff",
        );
        one(
            "vec3 color = vec3(51 / 255.0, 0 / 255.0, 0 / 255.0);",
            "51 / 255.0, 0 / 255.0, 0 330000ff",
        );
        one("ClearBackground(RAYWHITE);", "RAYWHITE f5f5f5ff");
        assert_eq!(
            seen("Color palette[] = {\n  { 255, 0, 0, 255 }, // red\n  {0, 255, 0, 255},\n};")
                .len(),
            2
        );
        assert_eq!(
            seen("const Vector3 colors[2] = { {1, 0, 0}, {0, 1, 0} };").len(),
            2
        );
    }

    #[test]
    fn finds_colors_in_texts() {
        one("set(\"#ff8800\");", "\"#ff8800\" ff8800ff");
        one("set(\"#fff\");", "\"#fff\" ffffffff");
        one(
            "puts(\"\\x1b[38;2;255;136;0mhi\\x1b[0m\");",
            "255;136;0 ff8800ff",
        );
        assert_eq!(
            seen("puts(\"\\033[1;38;2;1;2;3m \\033[48;2;4;5;6m\");").len(),
            2
        );
    }

    #[test]
    fn leaves_other_numbers_alone() {
        for code in [
            "int colorCount[3] = {1, 2, 3};",
            "DrawRectangle(10, 20, 30, 40, blue);",
            "Rectangle box = { 1, 2, 3, 4 };",
            "ColorFromHSV(20, 0.5, 0.5);",
            "ImColor::HSV(0.5f, 0.5f, 0.5f)",
            "color(300, 0, 0)",
            "sum(1, 2, 3)",
            "float color[] = {1, 0, 0, 1, 0, 0};",
            "// Color c = { 1, 2, 3, 4 };",
            "puts(\"issue #123\"); puts(\"#123\"); puts(\"8;2;1;2;3\");",
            "#define RED 1",
            "uint32_t mask = 0xff8800;",
            "uint32_t color = 0xff8800aa;",
            "drawColored(rect(1, 2, 3, 4))",
            "setColor(a, 1, 2",
            "Color c = { 1, 2, x, 3 };",
        ] {
            assert_eq!(seen(code), Vec::<String>::new(), "{code}");
        }
    }

    #[test]
    fn writes_another_in_the_same_way() {
        let new = Shade {
            red: 1.,
            green: 0.5,
            blue: 0.,
            alpha: 0.25,
        };
        for (code, expected) in [
            ("(Color){ 230, 41,55, 255 }", "(Color){ 255, 128,0, 64 }"),
            ("sf::Color(0xAA, 0x0b, 3)", "sf::Color(0xFF, 0x80, 0)"),
            (
                "glClearColor(0.2f, .4f, 0.6f, 1.0f)",
                "glClearColor(1.0f, 0.5f, 0.0f, 0.25f)",
            ),
            ("glColor3f(1, 0, 1)", "glColor3f(1, 0.5f, 0)"),
            (
                "vec3 color = vec3(51 / 255.0, 0./255, 1.0f/255);",
                "vec3 color = vec3(255 / 255.0, 128./255, 0.0f/255);",
            ),
            ("set(\"#abc\")", "set(\"#ff8000\")"),
            ("set(\"#ABCDEF12\")", "set(\"#FF800040\")"),
            ("GetColor(0xff880080u)", "GetColor(0xff800040u)"),
            ("f(\"\\x1b[38;2;1;2;3m\")", "f(\"\\x1b[38;2;255;128;0m\")"),
            ("f(RED)", "f((Color){ 255, 128, 0, 64 })"),
        ] {
            let about = About {
                has_raylib: true,
                is_cpp: false,
            };
            let found = find(code, about).remove(0);
            let mut text = code.to_owned();
            text.replace_range(found.range.clone(), &found.write(code, new, about));
            assert_eq!(text, expected);
        }
    }
}
