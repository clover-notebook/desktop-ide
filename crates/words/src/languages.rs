//! The languages of the interface, the same as in the web IDE.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    French,
    Spanish,
    Italian,
    German,
    Portuguese,
    Russian,
    Chinese,
    Japanese,
    Korean,
    Arabic,
}

use Language::*;

impl Language {
    pub const ALL: [Self; 11] = [
        English, French, Spanish, Italian, German, Portuguese, Russian, Chinese, Japanese, Korean,
        Arabic,
    ];

    /// The short name in the settings and in the names of the catalogs.
    pub fn id(self) -> &'static str {
        match self {
            English => "en",
            French => "fr",
            Spanish => "es",
            Italian => "it",
            German => "de",
            Portuguese => "pt",
            Russian => "ru",
            Chinese => "zh",
            Japanese => "ja",
            Korean => "ko",
            Arabic => "ar",
        }
    }

    /// In the language itself, so that people find their own.
    pub fn name(self) -> &'static str {
        match self {
            English => "English",
            French => "Français",
            Spanish => "Español",
            Italian => "Italiano",
            German => "Deutsch",
            Portuguese => "Português (Brasil)",
            Russian => "Русский",
            Chinese => "简体中文",
            Japanese => "日本語",
            Korean => "한국어",
            Arabic => "العربية",
        }
    }

    pub fn is_right_to_left(self) -> bool {
        self == Arabic
    }

    /// The language of its short name.
    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.id() == id)
    }

    /// The language of a name that systems use, such as `fr_FR.UTF-8` or `pt-BR`.
    pub fn of_system(name: &str) -> Option<Self> {
        let id = name.split(['-', '_', '.', '@']).next()?.to_lowercase();
        Self::of_id(&id)
    }

    /// Which form a language uses for a number of things, as Unicode lists them.
    pub fn plural(self, count: u64) -> Form {
        let (ten, hundred) = (count % 10, count % 100);
        match self {
            French | Portuguese if count < 2 => Form::One,
            // Such as "un million de fichiers".
            French | Spanish | Italian | Portuguese
                if count != 0 && count.is_multiple_of(1_000_000) =>
            {
                Form::Many
            }
            Russian if ten == 1 && hundred != 11 => Form::One,
            Russian if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) => Form::Few,
            Russian => Form::Many,
            Arabic => match count {
                0 => Form::Zero,
                1 => Form::One,
                2 => Form::Two,
                _ if (3..=10).contains(&hundred) => Form::Few,
                _ if hundred >= 11 => Form::Many,
                _ => Form::Other,
            },
            English | Spanish | Italian | German if count == 1 => Form::One,
            _ => Form::Other,
        }
    }

    /// The forms that a catalog of this language has to have.
    pub fn forms(self) -> &'static [Form] {
        use Form::*;
        match self {
            Chinese | Japanese | Korean => &[Other],
            Russian => &[One, Few, Many, Other],
            Arabic => &[Zero, One, Two, Few, Many, Other],
            _ => &[One, Other],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Form {
    pub fn id(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_names_of_systems() {
        for (name, language) in [
            ("fr_FR.UTF-8", Some(French)),
            ("pt-BR", Some(Portuguese)),
            ("zh-Hans-CN", Some(Chinese)),
            ("EN", Some(English)),
            ("C.UTF-8", None),
            ("", None),
        ] {
            assert_eq!(Language::of_system(name), language, "{name}");
        }
    }

    #[test]
    fn counts_as_each_language_does() {
        use Form::*;
        let forms = |language: Language, counts: &[u64]| -> Vec<Form> {
            counts.iter().map(|&count| language.plural(count)).collect()
        };
        assert_eq!(forms(English, &[0, 1, 2]), [Other, One, Other]);
        assert_eq!(forms(French, &[0, 1, 2]), [One, One, Other]);
        assert_eq!(forms(Japanese, &[0, 1, 2]), [Other, Other, Other]);
        assert_eq!(
            forms(Russian, &[1, 3, 5, 11, 12, 21, 22, 111]),
            [One, Few, Many, Many, Many, One, Few, Many]
        );
        assert_eq!(
            forms(Arabic, &[0, 1, 2, 3, 11, 100, 103]),
            [Zero, One, Two, Few, Many, Other, Few]
        );
    }
}
