//! Prepares a program for being measured.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::part;
use clover_words::t;

use crate::{Profile, read};

const SAMPLER: &str = include_str!("sampler.c");

#[derive(Clone)]
pub struct Profiler {
    /// To link into the program, see `Options::profiler`.
    pub object: PathBuf,
    record: PathBuf,
}

impl Profiler {
    /// Where `new` puts what is linked into the program.
    pub fn object_in(output: &Path) -> PathBuf {
        output.join("profile").join("sampler.o")
    }

    /// `output` is the folder for the build of the program.
    pub fn new(compiler: &Compiler, output: &Path) -> Result<Self, String> {
        if compiler.boxed {
            return Err(t("The profiler can't look into the safe box. Choose another compiler in Settings to measure this program.").to_owned());
        }
        let folder = output.join("profile");
        let profiler = Self {
            object: Self::object_in(output),
            record: folder.join("samples"),
        };
        part::object(compiler, &folder, "sampler", SAMPLER, &[])
            .map_err(|why| t!("What measures the program can't be built. {why}", why))?;
        Ok(profiler)
    }

    /// Forgets the last run. The variables are for the start of the program.
    pub fn start(&self) -> io::Result<Vec<(String, String)>> {
        match fs::remove_file(&self.record) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let place = self.record.display().to_string();
        Ok(vec![("CLOVER_PROFILE".to_owned(), place)])
    }

    /// What a program did until now, or until it ended in any way. `None` if it never
    /// worked long enough for anyone to look. `is_own` knows the files of the project.
    pub fn read(&self, is_own: &dyn Fn(&Path) -> bool) -> io::Result<Option<Profile>> {
        let bytes = match fs::read(&self.record) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };
        // It is large, and most of it is empty.
        let _ = fs::remove_file(&self.record);
        Ok(read::record(&bytes).and_then(|record| read::profile(&record, is_own)))
    }
}
