//! Writes the ZIP file.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_workspace::zip::Writer;

use crate::contents::inside;

/// The license of a library that is a part of the program.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Notice {
    pub library: String,
    pub file: PathBuf,
}

pub struct Parcel {
    /// For the folder in the ZIP file and for the program.
    pub name: String,
    pub program: PathBuf,
    pub libraries: Vec<PathBuf>,
    /// Where the program runs, and what it needs from there.
    pub place: PathBuf,
    pub contents: Vec<String>,
    pub notices: Vec<Notice>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    pub files: usize,
    pub bytes: u64,
}

const LICENSES: &str = "licenses";

impl Parcel {
    /// The name of the program in the ZIP file.
    pub fn program_name(&self) -> String {
        match self.program.extension() {
            Some(end) if end.eq_ignore_ascii_case("exe") => format!("{}.exe", self.name),
            _ => self.name.clone(),
        }
    }

    /// Each file with its name in the program's own folder.
    fn files(&self) -> Vec<(String, PathBuf)> {
        let mut all = vec![(self.program_name(), self.program.clone())];
        let name_of = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        all.extend(self.libraries.iter().map(|it| (name_of(it), it.clone())));
        for content in &self.contents {
            let path = self.place.join(content);
            for file in inside(&path, path.is_dir()) {
                let inner = file.strip_prefix(&self.place).unwrap_or(&file).components();
                let parts = inner.map(|part| part.as_os_str().to_string_lossy());
                all.push((parts.collect::<Vec<_>>().join("/"), file.clone()));
            }
        }
        for notice in &self.notices {
            let end = match name_of(&notice.file) {
                name if name.contains('.') => name,
                name => name + ".txt",
            };
            let name = format!("{LICENSES}/{} {end}", notice.library);
            all.push((name, notice.file.clone()));
        }
        // Two files can't have one name, also where large and small letters are the same.
        let mut names = BTreeSet::new();
        all.retain(|(name, _)| names.insert(name.to_lowercase()));
        all
    }

    /// An older file with this name stays until the new one is complete.
    pub fn write(&self, target: &Path) -> io::Result<Written> {
        let folder = target.parent().unwrap_or(Path::new("."));
        let new = tempfile::NamedTempFile::with_prefix_in(".clover-", folder)?;
        let mut writer = Writer::new(BufWriter::new(new));
        let files = self.files();
        for (index, (name, path)) in files.iter().enumerate() {
            // The archive that is written now can be in one of the folders.
            if path == target {
                continue;
            }
            let about = |error: io::Error| io::Error::new(error.kind(), format!("{name}: {error}"));
            let changed = fs::metadata(path).and_then(|facts| facts.modified());
            let changed = changed.unwrap_or(SystemTime::UNIX_EPOCH);
            let bytes = fs::read(path).map_err(about)?;
            let inner = format!("{}/{name}", self.name);
            let runs = index <= self.libraries.len();
            writer.add(&inner, &bytes, changed, runs).map_err(about)?;
        }
        let mut file = writer.finish()?;
        file.flush()?;
        let file = file.into_inner().map_err(io::IntoInnerError::into_error)?;
        clover_workspace::pack::share_normally(file.as_file())?;
        let bytes = file.as_file().metadata()?.len();
        file.persist(target)?;
        Ok(Written {
            files: files.len(),
            bytes,
        })
    }
}

/// The files with a license at the top of a library's folder.
pub fn licenses_in(folder: &Path) -> Vec<PathBuf> {
    const NAMES: [&str; 5] = ["license", "licence", "copying", "copyright", "notice"];
    let Ok(all) = clover_workspace::files::list(folder) else {
        return Vec::new();
    };
    let is_license = |name: &str| {
        let name = name.to_lowercase();
        NAMES.iter().any(|known| name.starts_with(known))
    };
    all.into_iter()
        .filter(|entry| !entry.is_folder && is_license(&entry.name))
        .map(|entry| entry.path)
        .collect()
}
