//! What a number in the code is worth, and how to write another one in the same way.

/// The type that a number has in C and C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Unsigned,
    Long,
    UnsignedLong,
    LongLong,
    UnsignedLongLong,
    Float,
    Double,
    LongDouble,
}

impl Kind {
    pub fn is_real(self) -> bool {
        matches!(self, Self::Float | Self::Double | Self::LongDouble)
    }

    /// The function of `live.h` that reads one.
    pub(crate) fn reader(self) -> &'static str {
        match self {
            Self::Int => "clover_live_int",
            Self::Unsigned => "clover_live_unsigned",
            Self::Long => "clover_live_long",
            Self::UnsignedLong => "clover_live_unsigned_long",
            Self::LongLong => "clover_live_long_long",
            Self::UnsignedLongLong => "clover_live_unsigned_long_long",
            Self::Float => "clover_live_float",
            Self::Double => "clover_live_double",
            Self::LongDouble => "clover_live_long_double",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Whole(i64),
    Real(f64),
}

impl Value {
    pub fn as_real(self) -> f64 {
        match self {
            Self::Whole(value) => value as f64,
            Self::Real(value) => value,
        }
    }
}

/// How a number is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Literal {
    pub kind: Kind,
    pub value: Value,
    form: Form,
    suffix: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Form {
    Whole,
    /// How many digits it has, and whether its letters are capitals.
    Hex(usize, bool),
    /// How many digits come after the point.
    Decimals(usize),
    /// Such as `1e-3`, with the digits after the point.
    Power(usize),
}

impl Literal {
    /// Reads a number with its sign, also one in brackets. Rare forms, such as octal
    /// numbers, are nothing that anyone would want to move.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(inside) = text.strip_prefix('(').and_then(|it| it.strip_suffix(')')) {
            return Self::read(inside);
        }
        let (is_negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, text),
        };
        if !digits.starts_with(|first: char| first.is_ascii_digit() || first == '.') {
            return None;
        }
        let mut read = match digits.get(..2) {
            Some("0x" | "0X") => Self::read_hex(&digits[2..]),
            _ if digits.contains(['.', 'e', 'E']) => Self::read_real(digits),
            _ => Self::read_whole(digits),
        }?;
        if is_negative {
            read.value = match read.value {
                Value::Whole(value) => Value::Whole(-value),
                Value::Real(value) => Value::Real(-value),
            };
        }
        Some(read)
    }

    fn read_hex(digits: &str) -> Option<Self> {
        let end = digits
            .find(|digit: char| !digit.is_ascii_hexdigit())
            .unwrap_or(digits.len());
        let (digits, suffix) = digits.split_at(end);
        let value = i64::from_str_radix(digits, 16).ok()?;
        let kind = match whole_kind(suffix)? {
            Kind::Int if value > i64::from(i32::MAX) => Kind::Unsigned,
            kind => kind,
        };
        // Larger ones have a type that depends on the system.
        (value <= i64::from(u32::MAX)).then(|| Self {
            kind,
            value: Value::Whole(value),
            form: Form::Hex(digits.len(), digits.contains(|it: char| it.is_uppercase())),
            suffix: suffix.to_owned(),
        })
    }

    fn read_whole(text: &str) -> Option<Self> {
        let end = text
            .find(|digit: char| !digit.is_ascii_digit())
            .unwrap_or(text.len());
        let (digits, suffix) = text.split_at(end);
        // An octal one.
        if digits.len() > 1 && digits.starts_with('0') {
            return None;
        }
        let value: i64 = digits.parse().ok()?;
        let kind = whole_kind(suffix)?;
        let fits = match kind {
            Kind::Int | Kind::Long => i32::try_from(value).is_ok(),
            Kind::Unsigned | Kind::UnsignedLong => u32::try_from(value).is_ok(),
            _ => true,
        };
        fits.then(|| Self {
            kind,
            value: Value::Whole(value),
            form: Form::Whole,
            suffix: suffix.to_owned(),
        })
    }

    fn read_real(text: &str) -> Option<Self> {
        let digits = text.trim_end_matches(['f', 'F', 'l', 'L']);
        let suffix = &text[digits.len()..];
        let kind = match suffix {
            "" => Kind::Double,
            "f" | "F" => Kind::Float,
            "l" | "L" => Kind::LongDouble,
            _ => return None,
        };
        let value: f64 = digits.parse().ok()?;
        let (before, is_power) = match digits.find(['e', 'E']) {
            Some(at) => (&digits[..at], true),
            None => (digits, false),
        };
        let decimals = before.find('.').map_or(0, |point| before.len() - point - 1);
        Some(Self {
            kind,
            value: Value::Real(value),
            form: match is_power {
                true => Form::Power(decimals),
                false => Form::Decimals(decimals),
            },
            suffix: suffix.to_owned(),
        })
    }

    /// The value for a program that was built with a number of this kind. Nothing if it
    /// needs another type, which only a new build can give it.
    pub fn for_kind(&self, kind: Kind) -> Option<Value> {
        let value = match (kind.is_real(), self.value) {
            (true, value) => Value::Real(value.as_real()),
            (false, value @ Value::Whole(_)) => value,
            (false, Value::Real(_)) => return None,
        };
        Some(value)
    }

    /// The smallest change that can be seen in how it is written.
    pub fn step(&self) -> f64 {
        match self.form {
            Form::Whole | Form::Hex(..) => 1.,
            // At least one, or "900." could only move in whole numbers.
            Form::Decimals(count) => 10_f64.powi(-(count as i32)),
            Form::Power(count) => {
                let size = self.value.as_real().abs().max(f64::MIN_POSITIVE);
                10_f64.powi(size.log10().floor() as i32 - count.max(1) as i32)
            }
        }
    }

    /// The number after a hand moved this far, in points. Large numbers move faster, so
    /// that each can be doubled in about the same way. `is_fine` is for the last bit.
    pub fn moved(&self, distance: f64, is_fine: bool) -> f64 {
        let start = self.value.as_real();
        let unit = self.step();
        let speed = (start.abs() / 160.).max(unit / 5.);
        let speed = if is_fine { speed / 10. } else { speed };
        let moved = start + distance * speed;
        let moved = (moved / unit).round() * unit;
        let is_unsigned = matches!(
            self.kind,
            Kind::Unsigned | Kind::UnsignedLong | Kind::UnsignedLongLong
        ) || matches!(self.form, Form::Hex(..));
        let (least, most) = match self.kind {
            _ if self.kind.is_real() => (f64::MIN, f64::MAX),
            _ if is_unsigned => (0., f64::from(u32::MAX)),
            _ => (f64::from(i32::MIN), f64::from(i32::MAX)),
        };
        moved.clamp(least, most)
    }

    /// Another number in the same form: `0.50f` becomes `0.75f`.
    pub fn write(&self, value: f64) -> String {
        let digits = match self.form {
            Form::Whole => format!("{}", value.round() as i64),
            Form::Hex(digits, true) => format!("0x{:0digits$X}", value.round() as u64),
            Form::Hex(digits, false) => format!("0x{:0digits$x}", value.round() as u64),
            Form::Decimals(0) => format!("{value:.0}."),
            Form::Decimals(count) => format!("{value:.count$}"),
            Form::Power(count) => format!("{value:.0$e}", count.max(1)),
        };
        // -0.00 looks like a mistake.
        let is_zero = !digits.contains(|digit: char| ('1'..='9').contains(&digit));
        let digits = match digits.strip_prefix('-') {
            Some(rest) if is_zero => rest.to_owned(),
            _ => digits,
        };
        digits + &self.suffix
    }
}

fn whole_kind(suffix: &str) -> Option<Kind> {
    Some(match suffix.to_ascii_lowercase().as_str() {
        "" => Kind::Int,
        "u" => Kind::Unsigned,
        "l" => Kind::Long,
        "ul" | "lu" => Kind::UnsignedLong,
        "ll" => Kind::LongLong,
        "ull" | "llu" => Kind::UnsignedLongLong,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(text: &str, value: f64) -> String {
        Literal::read(text).unwrap().write(value)
    }

    #[test]
    fn writes_numbers_as_they_were() {
        assert_eq!(moved("12", 15.2), "15");
        assert_eq!(moved("0.50f", 0.75), "0.75f");
        assert_eq!(moved("900.0F", 1240.06), "1240.1F");
        assert_eq!(moved("9.", 12.), "12.");
        assert_eq!(moved("0x0F", 255.), "0xFF");
        assert_eq!(moved("0xff8800u", 16.), "0x000010u");
        assert_eq!(moved("1.5e-3", 0.00123), "1.2e-3");
        assert_eq!(moved("-0.10", -0.001), "0.00");
        assert_eq!(moved("(-5)", -7.), "-7");
    }

    #[test]
    fn knows_the_type() {
        let kind = |text| Literal::read(text).map(|it| it.kind);
        assert_eq!(kind("3"), Some(Kind::Int));
        assert_eq!(kind("3uLL"), Some(Kind::UnsignedLongLong));
        assert_eq!(kind("3.f"), Some(Kind::Float));
        assert_eq!(kind("1e3"), Some(Kind::Double));
        assert_eq!(kind("0xffffffff"), Some(Kind::Unsigned));
        for text in [
            "010",
            "0b11",
            "1'000",
            "10ms",
            "x",
            "",
            "9999999999",
            "-",
            ".",
        ] {
            assert_eq!(kind(text), None, "{text}");
        }
    }

    #[test]
    fn moves_every_number_at_a_good_speed() {
        let after = |text: &str, distance| {
            let number = Literal::read(text).unwrap();
            number.write(number.moved(distance, false))
        };
        assert_eq!(after("0", 50.), "10");
        assert_eq!(after("600", 160.), "1200");
        assert_eq!(after("0.0f", 50.), "1.0f");
        assert_eq!(after("4u", -900.), "0u");
        assert_eq!(after("0.98", 80.), "1.47");
    }

    #[test]
    fn refuses_what_needs_another_type() {
        let real = Literal::read("5.5").unwrap();
        assert_eq!(real.for_kind(Kind::Int), None);
        let whole = Literal::read("5").unwrap();
        assert_eq!(whole.for_kind(Kind::Float), Some(Value::Real(5.)));
    }
}
