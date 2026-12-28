//! What tools say, as text. Most write UTF-8. On Windows, some still write in the
//! older letters that the system has for its language, such as Make in the names of
//! folders.

/// Line by line, because tools that start others can mix both.
pub fn read(bytes: &[u8]) -> String {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.to_owned();
    }
    bytes
        .split_inclusive(|&byte| byte == b'\n')
        .map(line)
        .collect()
}

fn line(bytes: &[u8]) -> String {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.to_owned();
    }
    #[cfg(windows)]
    if let Some(letters) = old::letters() {
        return letters.decode_without_bom_handling(bytes).0.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(windows)]
mod old {
    use std::sync::OnceLock;

    use encoding_rs::*;
    use windows_registry::LOCAL_MACHINE;

    const PLACE: &str = r"SYSTEM\CurrentControlSet\Control\Nls\CodePage";

    /// The letters of this computer, which can only change with a restart.
    pub fn letters() -> Option<&'static Encoding> {
        static LETTERS: OnceLock<Option<&'static Encoding>> = OnceLock::new();
        *LETTERS.get_or_init(|| {
            let number = LOCAL_MACHINE.open(PLACE).ok()?.get_string("ACP").ok()?;
            Some(match number.as_str() {
                "874" => WINDOWS_874,
                "932" => SHIFT_JIS,
                "936" => GBK,
                "949" => EUC_KR,
                "950" => BIG5,
                "1250" => WINDOWS_1250,
                "1251" => WINDOWS_1251,
                "1252" => WINDOWS_1252,
                "1253" => WINDOWS_1253,
                "1254" => WINDOWS_1254,
                "1255" => WINDOWS_1255,
                "1256" => WINDOWS_1256,
                "1257" => WINDOWS_1257,
                "1258" => WINDOWS_1258,
                _ => return None,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_line_in_its_own_letters() {
        let text = read("été\n".as_bytes());
        assert_eq!(text, "été\n");
        let mixed = read(b"\xc3\xa9t\xc3\xa9\n'C:/\xe9t\xe9'\nend");
        let mut lines = mixed.lines();
        assert_eq!(lines.next(), Some("été"));
        let second = lines.next().unwrap();
        assert!(second.starts_with("'C:/") && second.ends_with('\''));
        #[cfg(windows)]
        if old::letters() == Some(encoding_rs::WINDOWS_1252) {
            assert_eq!(second, "'C:/été'");
        }
        assert_eq!(lines.next(), Some("end"));
    }
}
