//! Prepares a program for being measured.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clover_toolchain::compiler::Compiler;
use clover_toolchain::part;
use clover_words::t;

use clover_toolchain::wsl::Wsl;

use crate::{Memory, Profile, memory, read};

/// Both start with the same functions.
const SAMPLER: &str = concat!(include_str!("stacks.c"), include_str!("sampler.c"));
const MEMORY: &str = concat!(include_str!("stacks.c"), include_str!("memory.c"));

/// What someone wants to know about a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Time,
    Memory,
}

/// The answer.
pub enum Read {
    Time(Profile),
    Memory(Box<Memory>),
}

#[derive(Clone)]
pub struct Profiler {
    pub what: What,
    /// To link into the program, see `Options::profiler` and `Options::memory`.
    pub object: PathBuf,
    record: PathBuf,
    /// Where the program runs, if that isn't Windows itself.
    wsl: Option<Wsl>,
}

impl Profiler {
    /// Where `new` puts what is linked into the program.
    pub fn object_in(output: &Path, what: What) -> PathBuf {
        let name = match what {
            What::Time => "sampler.o",
            What::Memory => "memory.o",
        };
        output.join("profile").join(name)
    }

    /// `output` is the folder for the build of the program.
    pub fn new(compiler: &Compiler, output: &Path, what: What) -> Result<Self, String> {
        if compiler.boxed {
            return Err(t("The profiler can't look into the safe box. Choose another compiler in Settings to measure this program.").to_owned());
        }
        let folder = output.join("profile");
        let profiler = Self {
            what,
            object: Self::object_in(output, what),
            record: folder.join("samples"),
            wsl: compiler.linux(),
        };
        let (name, source) = match what {
            What::Time => ("sampler", SAMPLER),
            What::Memory => ("memory", MEMORY),
        };
        part::object(compiler, &folder, name, source, &[])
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
        let name = match self.what {
            What::Time => "CLOVER_PROFILE",
            What::Memory => "CLOVER_MEMORY",
        };
        Ok(vec![(name.to_owned(), place)])
    }

    /// What a program did until now, or until it ended in any way. `None` if it never
    /// worked long enough for anyone to look, or never asked for memory. `is_own` knows
    /// the files of the project.
    pub fn read(&self, is_own: &dyn Fn(&Path) -> bool) -> io::Result<Option<Read>> {
        let bytes = match fs::read(&self.record) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };
        // It is large, and most of it is empty.
        let _ = fs::remove_file(&self.record);
        Ok(match self.what {
            What::Time => read::record(&bytes)
                .and_then(|record| read::profile(&record, self.wsl.as_ref(), is_own))
                .map(Read::Time),
            What::Memory => {
                memory::read(&bytes, self.wsl.as_ref(), is_own).map(|it| Read::Memory(Box::new(it)))
            }
        })
    }
}
