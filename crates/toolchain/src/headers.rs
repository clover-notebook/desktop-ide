//! The libraries made for Clover Notebook, which every program can include without
//! installing anything. `scripts/clover-libraries.sh` takes them from their own
//! repository.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// No header, but it goes with them: what the linker of GCC for Windows needs for them.
pub(crate) const NAMES: &str = "drawings.ld";

const ALL: &[(&str, &str)] = &[
    ("plot.h", include_str!("../../../libraries/clover/plot.h")),
    (
        "picture.h",
        include_str!("../../../libraries/clover/picture.h"),
    ),
    ("sound.h", include_str!("../../../libraries/clover/sound.h")),
    ("stats.h", include_str!("../../../libraries/clover/stats.h")),
    // It only helps programs that have both of its libraries.
    (
        "microui_raylib.h",
        include_str!("../../../libraries/clover/microui_raylib.h"),
    ),
    (NAMES, include_str!("drawings.ld")),
];

/// Puts them in a folder below `cache`, where the compiler finds them. Files that
/// are already right aren't touched, because other builds may read them.
pub fn unpack(cache: &Path) -> io::Result<PathBuf> {
    let folder = cache.join("headers");
    fs::create_dir_all(&folder)?;
    for (name, text) in ALL {
        let path = folder.join(name);
        if !fs::read(&path).is_ok_and(|known| known == text.as_bytes()) {
            fs::write(path, text)?;
        }
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_only_what_is_wrong() {
        let cache = tempfile::tempdir().unwrap();
        let folder = unpack(cache.path()).unwrap();
        let written = |name: &str| fs::metadata(folder.join(name)).unwrap().modified().unwrap();
        let before = written("plot.h");
        fs::write(folder.join("sound.h"), "damaged").unwrap();
        unpack(cache.path()).unwrap();
        assert_eq!(written("plot.h"), before);
        let sound = fs::read_to_string(folder.join("sound.h")).unwrap();
        assert!(sound.contains("play_sound"));
    }
}
