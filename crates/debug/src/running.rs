//! The programs that run on this computer, for people who want to look into one.

use std::path::{Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub number: u32,
    pub name: String,
    pub program: PathBuf,
}

impl Running {
    /// Its number and its folder, which tell those of the same name apart.
    pub fn detail(&self) -> String {
        let folder = self.program.parent().unwrap_or(Path::new(""));
        format!("{}   {}", self.number, folder.display())
    }
}

/// Those that the debugger may look into, the ones from these folders first and then the
/// newest. Programs of the system and of other people hide where they are.
pub fn list(folders: &[PathBuf]) -> Result<Vec<Running>, String> {
    let mut system = System::new().map_err(|error| error.to_string())?;
    let wanted = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, wanted);
    let mut found: Vec<_> = system
        .processes()
        .values()
        .filter(|process| process.thread_kind().is_none())
        .filter_map(|process| {
            let program = process.exe()?.to_owned();
            let running = Running {
                number: process.pid().as_u32(),
                name: program.file_name()?.to_string_lossy().into_owned(),
                program,
            };
            Some((process.start_time(), running))
        })
        .filter(|(_, running)| running.number != std::process::id())
        .collect();
    // One folder can have several names, such as /tmp on a Mac.
    let real = |path: &Path| path.canonicalize().unwrap_or(path.to_owned());
    let folders: Vec<_> = folders.iter().map(|folder| real(folder)).collect();
    found.sort_by_cached_key(|(start, running)| {
        let program = real(&running.program);
        let mut known = folders.iter().filter(|folder| folder.is_absolute());
        let is_own = known.any(|folder| program.starts_with(folder));
        (!is_own, std::cmp::Reverse((*start, running.number)))
    });
    Ok(found.into_iter().map(|(_, running)| running).collect())
}
