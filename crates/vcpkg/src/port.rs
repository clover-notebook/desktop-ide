//! What vcpkg says about each of its libraries, which it calls ports.

use clover_libraries::Files;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// They only help to build others.
const HELPERS: [&str; 3] = ["vcpkg-", "boost-cmake", "boost-uninstall"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Some don't say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Where it works, if not everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports: Option<String>,
}

impl Port {
    /// What it is, in one sentence.
    pub fn summary(&self) -> &str {
        let text = self.description.trim();
        match text.find(". ") {
            Some(end) => &text[..=end],
            None => text,
        }
    }

    /// How well it fits some words in small letters: 0 is best.
    fn rank(&self, words: &str) -> Option<usize> {
        let all = format!("{} {}", self.name, self.description).to_lowercase();
        // People write "open cv" and "nlohmann json" for `opencv` and `nlohmann-json`.
        let joined = words.replace([' ', '_'], "-");
        let close = words.replace([' ', '-', '_'], "");
        let is_close = self.name.replace('-', "").starts_with(&close) && !close.is_empty();
        if self.name == joined {
            return Some(0);
        }
        let mut fits = words.split_whitespace();
        if !is_close && !fits.all(|word| all.contains(word)) {
            return None;
        }
        Some(match () {
            () if self.name.starts_with(&joined) || is_close => 1,
            () if self.name.contains(&joined) => 2,
            () => 3,
        })
    }
}

/// Reads the ports in the files of vcpkg, by their names.
pub fn read(files: &Files) -> Vec<Port> {
    let found = files.iter().filter_map(|(path, bytes)| {
        let inner = path.strip_prefix("ports/")?.strip_suffix("/vcpkg.json")?;
        (!inner.contains('/')).then(|| read_one(bytes))?
    });
    let mut ports: Vec<Port> = found.collect();
    ports.sort_by(|one, other| one.name.cmp(&other.name));
    ports
}

fn read_one(bytes: &[u8]) -> Option<Port> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let text = |name: &str| match &value[name] {
        Value::String(text) => Some(text.trim().to_owned()),
        // The first is a sentence, the others are paragraphs.
        Value::Array(parts) => Some(parts.first()?.as_str()?.trim().to_owned()),
        _ => None,
    };
    let name = text("name")?;
    if HELPERS.iter().any(|helper| name.starts_with(helper)) {
        return None;
    }
    let versions = [
        "version",
        "version-string",
        "version-semver",
        "version-date",
    ];
    Some(Port {
        version: versions.iter().find_map(|it| text(it))?,
        description: text("description").filter(|it| !it.is_empty())?,
        homepage: text("homepage").filter(|it| it.starts_with("https://")),
        license: text("license"),
        supports: text("supports"),
        name,
    })
}

/// Those that fit some words, the best first.
pub fn search<'a>(ports: &'a [Port], words: &str) -> Vec<&'a Port> {
    let words = words.trim().to_lowercase();
    let found = ports
        .iter()
        .filter_map(|port| Some((port.rank(&words)?, port)));
    let mut found: Vec<_> = found.collect();
    found.sort_by_key(|(rank, port)| (*rank, port.name.len(), &port.name));
    found.into_iter().map(|(_, port)| port).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports() -> Vec<Port> {
        let file = |name: &str, text: &str| (format!("ports/{name}/vcpkg.json"), text.into());
        read(&Files::from([
            file(
                "opencv4",
                r#"{"name":"opencv4","version":"4.12","description":"Computer vision library","license":"Apache-2.0"}"#,
            ),
            file(
                "opencv",
                r#"{"name":"opencv","version":"4.12","description":"Computer vision library"}"#,
            ),
            file(
                "mimalloc",
                r#"{"name":"mimalloc","version-string":"3","description":["Compact allocator. It is fast.","More words."],"homepage":"javascript:alert()"}"#,
            ),
            file(
                "vcpkg-cmake",
                r#"{"name":"vcpkg-cmake","version-date":"2026-01-01","description":"Helps"}"#,
            ),
            file("broken", "{"),
            ("ports/a/b/vcpkg.json".into(), "{}".into()),
        ]))
    }

    #[test]
    fn reads_what_people_can_use() {
        let ports = ports();
        let names: Vec<_> = ports.iter().map(|port| port.name.as_str()).collect();
        assert_eq!(names, ["mimalloc", "opencv", "opencv4"]);
        assert_eq!(ports[0].summary(), "Compact allocator.");
        assert_eq!(ports[0].homepage, None);
        assert_eq!(ports[2].license.as_deref(), Some("Apache-2.0"));
    }

    #[test]
    fn finds_the_best_first() {
        let ports = ports();
        let names = |words: &str| -> Vec<String> {
            let found = search(&ports, words);
            found.iter().map(|port| port.name.clone()).collect()
        };
        assert_eq!(names("OpenCV"), ["opencv", "opencv4"]);
        assert_eq!(names("open cv 4"), ["opencv4"]);
        assert_eq!(names("vision"), ["opencv", "opencv4"]);
        assert_eq!(names("fast allocator"), ["mimalloc"]);
        assert_eq!(names("slow allocator"), Vec::<String>::new());
        assert_eq!(names("compact alloc"), ["mimalloc"]);
    }
}
