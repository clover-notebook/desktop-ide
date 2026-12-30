//! Ports say where they work, such as `!(uwp | arm) & x64`.

/// What is true for a compiler.
pub fn facts(target: &str, for_windows: bool) -> Vec<&'static str> {
    let mut facts = vec!["native", "static"];
    if for_windows {
        facts.extend(["windows", "mingw"]);
    } else if is_apple(target) {
        facts.push("osx");
    } else {
        facts.push("linux");
    }
    match architecture(target) {
        // Theirs is the name for both kinds of ARM.
        "arm64" => facts.extend(["arm64", "arm"]),
        other => facts.push(other),
    }
    facts
}

pub fn is_apple(target: &str) -> bool {
    target.contains("apple") || target.contains("darwin")
}

/// In the words of vcpkg.
pub fn architecture(target: &str) -> &'static str {
    match target.split('-').next().unwrap_or_default() {
        "aarch64" | "arm64" => "arm64",
        "i386" | "i586" | "i686" => "x86",
        "riscv64" => "riscv64",
        "loongarch64" => "loongarch64",
        "ppc64le" | "powerpc64le" => "ppc64le",
        "s390x" => "s390x",
        other if other.starts_with("arm") => "arm",
        _ => "x64",
    }
}

/// Whether a port works with these facts. One that isn't understood is tried.
pub fn is_true(expression: &str, facts: &[&str]) -> bool {
    let mut reader = Reader {
        rest: expression.trim(),
        facts,
    };
    let result = reader.either();
    match result {
        Some(result) if reader.rest.is_empty() => result,
        _ => true,
    }
}

struct Reader<'a> {
    rest: &'a str,
    facts: &'a [&'a str],
}

impl Reader<'_> {
    fn takes(&mut self, sign: char) -> bool {
        match self.rest.strip_prefix(sign) {
            Some(rest) => {
                self.rest = rest.trim_start();
                true
            }
            None => false,
        }
    }

    fn either(&mut self) -> Option<bool> {
        let mut result = self.all()?;
        while self.takes('|') || self.takes(',') {
            result |= self.all()?;
        }
        Some(result)
    }

    fn all(&mut self) -> Option<bool> {
        let mut result = self.one()?;
        while self.takes('&') {
            result &= self.one()?;
        }
        Some(result)
    }

    fn one(&mut self) -> Option<bool> {
        if self.takes('!') {
            return Some(!self.one()?);
        }
        if self.takes('(') {
            let result = self.either()?;
            return self.takes(')').then_some(result);
        }
        let is_part = |sign: char| sign.is_ascii_alphanumeric() || sign == '-' || sign == '_';
        let end = self.rest.find(|sign| !is_part(sign));
        let (name, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        self.rest = rest.trim_start();
        (!name.is_empty()).then(|| self.facts.contains(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_where_a_port_works() {
        let linux = facts("x86_64-linux-gnu", false);
        let windows = facts("x86_64-w64-windows-gnu", true);
        let mac = facts("arm64-apple-darwin25.1.0", false);
        for (expression, expected) in [
            ("windows", [false, true, false]),
            ("!(uwp | mingw)", [true, false, true]),
            ("windows & !mingw", [false, false, false]),
            ("linux | osx", [true, false, true]),
            ("!arm, x64", [true, true, false]),
            ("(x64 & linux) | (arm64 & osx)", [true, false, true]),
            // Nobody knows what this means.
            ("x64 && (", [true, true, true]),
        ] {
            let found = [&linux, &windows, &mac].map(|facts| is_true(expression, facts));
            assert_eq!(found, expected, "{expression}");
        }
    }
}
