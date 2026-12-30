//! The projects that CMake, Meson or Make builds, and those of other IDEs: what they are
//! made of, and building them.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{LazyLock, Mutex, RwLock};

use clover_cmake::model::{Model, Target};
use clover_cmake::own;
use clover_cmake::presets::{self, Preset};
use clover_cmake::project::{self, Choice, Outcome};
use clover_cmake::tools::{self, Tools};
use clover_ides::Ide;
use clover_make::list;
use clover_profile::{Profiler, What};
use clover_toolchain::build::Turns;
use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::options::Options;
use clover_vcpkg::Vcpkg;
use clover_words::{msg, t};
use serde::{Deserialize, Serialize};

use crate::places;

/// The ways to build that CMake and Meson know without a preset, in our words.
pub const KINDS: [(&str, &str); 4] = [
    ("Debug", "Debug"),
    ("Release", "Release"),
    ("RelWithDebInfo", msg("Release that can be debugged")),
    ("MinSizeRel", msg("Smallest files")),
];

/// The name for everything that a project builds.
pub const ALL: &str = "all";

/// Looking through `PATH` each time would be a waste.
static MAKE: LazyLock<Option<PathBuf>> = LazyLock::new(clover_make::find_make);
/// `None` until someone asks for it.
static MESON: RwLock<Option<Option<clover_meson::Tools>>> = RwLock::new(None);

fn find_meson() -> Option<clover_meson::Tools> {
    if let Some(known) = MESON.read().expect("no thread fails").as_ref() {
        return known.clone();
    }
    let found = clover_meson::find(&own_folders());
    *MESON.write().expect("no thread fails") = Some(found.clone());
    found
}

/// The one of the computer, or that of the Linux where the compiler is.
fn meson_for(compiler: &Compiler) -> Option<clover_meson::Tools> {
    static KNOWN: Mutex<BTreeMap<String, clover_meson::Tools>> = Mutex::new(BTreeMap::new());
    let Some(wsl) = compiler.linux() else {
        return find_meson();
    };
    let mut known = KNOWN.lock().expect("no thread fails");
    if let Some(tools) = known.get(&wsl.distribution) {
        return Some(tools.clone());
    }
    let tools = clover_meson::find_in_linux(&wsl)?;
    known.insert(wsl.distribution, tools.clone());
    Some(tools)
}

fn make_for(compiler: &Compiler) -> Option<PathBuf> {
    match compiler.linux() {
        Some(wsl) => wsl.program("make"),
        None => MAKE.clone(),
    }
}

/// Our own tools are in another folder now, and Meson can use our Ninja.
pub fn forget_tools() {
    *MESON.write().expect("no thread fails") = None;
}

/// What builds a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    CMake,
    Meson,
    Make,
    /// A project of Code::Blocks or Visual Studio. The app reads it and builds it.
    Other(Ide),
    /// Nothing that we can start, but a list says how each file is compiled.
    List,
}

impl System {
    /// Without Meson or Make on the computer, the app builds such a project by itself as
    /// well as it can. CMake can be had with a button. With a compiler in WSL, the tools
    /// have to be there, and one line installs them.
    pub fn of(folder: &Path, compiler: Option<&Compiler>) -> Option<Self> {
        let in_linux = compiler.is_some_and(|it| it.wsl.is_some());
        if clover_cmake::is_project(folder) {
            return Some(Self::CMake);
        }
        if clover_meson::is_project(folder) && (in_linux || find_meson().is_some()) {
            return Some(Self::Meson);
        }
        if clover_make::is_project(folder) && (in_linux || MAKE.is_some()) {
            return Some(Self::Make);
        }
        let ide = Ide::of(folder).map(Self::Other);
        ide.or_else(|| list::file_of(folder).map(|_| Self::List))
    }

    /// Whether the app builds everything in such a project by itself.
    pub fn is_only_read(self) -> bool {
        matches!(self, Self::Other(_) | Self::List)
    }

    /// The same, for what also knows the programs of the folder.
    pub fn that_builds(folder: &Path, compiler: Option<&Compiler>) -> Option<Self> {
        Self::of(folder, compiler).filter(|system| *system != Self::List)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::CMake => "CMake",
            Self::Meson => "Meson",
            Self::Make => "Make",
            Self::Other(ide) => ide.name(),
            Self::List => "Clover Notebook",
        }
    }

    /// What to do when it is missing in the Linux where the compiler is.
    pub fn missing_in_linux(self, compiler: &Compiler) -> Option<String> {
        let linux = compiler.linux()?.distribution;
        let packages = match self {
            Self::CMake => "cmake ninja-build",
            Self::Meson => "meson",
            Self::Make => "make",
            Self::Other(_) | Self::List => return None,
        };
        let command = format!("sudo apt install {packages}");
        Some(t!(
            "{name} is missing in {linux}. Install it there first, such as with {command}",
            name = self.name(),
            linux,
            command
        ))
    }

    pub fn is_part(self, file: &Path) -> bool {
        match self {
            Self::CMake => clover_cmake::is_part(file),
            Self::Meson => clover_meson::is_part(file),
            Self::Make => clover_make::is_part(file),
            Self::Other(ide) => ide.is_part(file),
            Self::List => list::is_part(file),
        }
    }
}

/// How a project is built.
#[derive(Clone)]
pub enum Setup {
    CMake(project::Setup),
    Meson(clover_meson::Setup),
    Make(clover_make::Setup),
}

/// What a build brings back, besides what it said.
pub struct Made {
    pub outcome: Outcome<()>,
    pub model: Option<Model>,
}

impl Setup {
    /// Where it writes. Two at the same time would disturb each other.
    pub fn place(&self) -> &Path {
        match self {
            Self::CMake(setup) => &setup.place,
            Self::Meson(setup) => &setup.place,
            Self::Make(setup) => &setup.folder,
        }
    }

    pub fn compiler(&self) -> &Compiler {
        match self {
            Self::CMake(setup) => &setup.compiler,
            Self::Meson(setup) => &setup.compiler,
            Self::Make(setup) => &setup.compiler,
        }
    }

    /// What starts the tests that the project lists.
    pub fn test_starter(&self) -> Option<PathBuf> {
        match self {
            Self::CMake(setup) => Some(setup.tools.ctest()),
            Self::Meson(setup) => Some(setup.tools.meson.clone()),
            _ => None,
        }
    }

    fn read(&self, stop: &AtomicBool) -> io::Result<Outcome<Model>> {
        match self {
            Self::CMake(setup) => setup.read(stop),
            Self::Meson(setup) => setup.read(stop),
            Self::Make(setup) => setup.read(stop),
        }
    }

    /// Builds one program or library, or `ALL`. Call it away from the window.
    pub fn build(
        &self,
        name: &str,
        stop: &AtomicBool,
        on_percent: impl FnMut(u8),
    ) -> io::Result<Made> {
        let mut said = Vec::new();
        let is_read = match self {
            Self::CMake(setup) => setup.is_read(),
            Self::Meson(setup) => setup.is_read(),
            Self::Make(_) => false,
        };
        let mut model = None;
        if !is_read {
            let outcome = match self.read(stop)? {
                Outcome::Done { result, warnings } => {
                    (model, said) = (Some(result), warnings);
                    None
                }
                Outcome::Failed { problems, details } => {
                    Some(Outcome::Failed { problems, details })
                }
                Outcome::Stopped => Some(Outcome::Stopped),
            };
            if let Some(outcome) = outcome {
                return Ok(Made { outcome, model });
            }
        }
        let mut outcome = match self {
            Self::CMake(setup) => {
                let before = match model.take() {
                    Some(model) => model,
                    None => setup.model()?,
                };
                let kind = before.configuration(kind_of(&setup.choice));
                let kind = kind.map(|it| it.name.clone()).unwrap_or_default();
                let target = Some(name).filter(|name| *name != ALL);
                let outcome = setup.build(&kind, target, stop, on_percent)?;
                // A build can make CMake read the project again.
                model = Some(setup.model().unwrap_or(before));
                outcome
            }
            Self::Meson(setup) => {
                let before = match model.take() {
                    Some(model) => model,
                    None => setup.model()?,
                };
                let known = before.configurations.first();
                let target = known.and_then(|known| known.target(name));
                let goal = target.map(|target| target.goal.as_str());
                let outcome = setup.build(goal, stop, on_percent)?;
                model = Some(setup.model().unwrap_or(before));
                outcome
            }
            Self::Make(setup) => {
                let known = model.as_ref().and_then(|it| it.configurations.first());
                let target = known.and_then(|known| known.target(name));
                setup.build(target.map_or("", |target| &target.goal), stop)?
            }
        };
        if let Outcome::Done { warnings, .. } = &mut outcome {
            warnings.splice(0..0, said);
        }
        Ok(Made { outcome, model })
    }
}

/// What someone chose for a project. The session keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    /// The program that Run starts, instead of the one of the open file.
    pub target: Option<String>,
    /// One of `KINDS`. Without one it is Debug.
    pub kind: Option<String>,
    /// It takes the place of the kind.
    pub preset: Option<String>,
}

impl Chosen {
    pub fn choice(&self) -> Choice {
        match &self.preset {
            Some(preset) => Choice::Preset(preset.clone()),
            None => Choice::Kind(self.kind().to_owned()),
        }
    }

    pub fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or(KINDS[0].0)
    }
}

/// Everything that needs another reading when it changes.
#[derive(Clone, PartialEq)]
pub struct Wanted {
    pub system: System,
    pub folder: PathBuf,
    pub compiler: Compiler,
    pub choice: Choice,
}

impl Wanted {
    /// How to build it: as it was chosen, with something more for one run. Only CMake needs
    /// its tools to be known.
    pub fn setup(&self, tools: Option<&Tools>, extra: Extra) -> Option<Setup> {
        let mut wanted = self.clone();
        if let Choice::Kind(kind) = &mut wanted.choice {
            // In optimized code, lines run in another order and variables are gone.
            let is_optimized = !matches!(kind.as_str(), "Debug" | "RelWithDebInfo");
            if extra == Extra::Shared {
                if matches!(kind.as_str(), "Debug" | "RelWithDebInfo") {
                    *kind = "Release".to_owned();
                }
            } else if extra == Extra::Profiler {
                // Where slow code spends its time says little about the fast one.
                if kind == "Debug" {
                    *kind = "RelWithDebInfo".to_owned();
                }
            } else if !matches!(extra, Extra::Nothing | Extra::Memory) && is_optimized {
                *kind = "Debug".to_owned();
            }
        }
        match wanted.system {
            System::CMake => {
                let setup = setup(&wanted, tools?.clone(), extra);
                Some(Setup::CMake(setup))
            }
            System::Meson => meson_setup(&wanted, extra).map(Setup::Meson),
            System::Make => make_setup(&wanted).map(Setup::Make),
            System::Other(_) | System::List => None,
        }
    }
}

/// What reading a project brings back.
pub struct Answer {
    pub tools: Option<Tools>,
    pub presets: Vec<Preset>,
    /// Nothing if the tools are missing.
    pub outcome: Option<Outcome<Model>>,
}

/// What a build has for one run only.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Extra {
    Nothing,
    /// Code that wasn't changed to be fast.
    Debugger,
    Checks,
    Coverage,
    Profiler,
    /// The same for its memory.
    Memory,
    Races,
    /// For other people: fast and small.
    Shared,
}

/// Of a preset, nobody knows it before CMake has read the project.
pub fn kind_of(choice: &Choice) -> &str {
    match choice {
        Choice::Kind(kind) => kind,
        Choice::Preset(_) => KINDS[0].0,
    }
}

fn make_setup(wanted: &Wanted) -> Option<clover_make::Setup> {
    Some(clover_make::Setup {
        make: make_for(&wanted.compiler)?,
        folder: wanted.folder.clone(),
        compiler: wanted.compiler.clone(),
    })
}

fn meson_setup(wanted: &Wanted, extra: Extra) -> Option<clover_meson::Setup> {
    let tools = meson_for(&wanted.compiler)?;
    let place = place(wanted, extra, "meson", (&tools.meson, &tools.version));
    let (compile_flags, link_flags) = flags(wanted, extra, &place);
    Some(clover_meson::Setup {
        source: wanted.folder.clone(),
        place,
        tools,
        compiler: wanted.compiler.clone(),
        kind: kind_of(&wanted.choice).to_owned(),
        compile_flags,
        link_flags,
    })
}

fn setup(wanted: &Wanted, tools: Tools, extra: Extra) -> project::Setup {
    let place = place(wanted, extra, "cmake", (&tools.cmake, &tools.version));
    let (compile_flags, link_flags) = flags(wanted, extra, &place);
    project::Setup {
        source: wanted.folder.clone(),
        place,
        tools,
        compiler: wanted.compiler.clone(),
        choice: wanted.choice.clone(),
        compile_flags,
        link_flags,
        packages: Vcpkg::new(&places::downloads().join(places::LIBRARIES))
            .for_cmake(&wanted.compiler),
    }
}

/// For the compiler and for the linker, on top of those of the project.
fn flags(wanted: &Wanted, extra: Extra, place: &Path) -> (Vec<String>, Vec<String>) {
    let (mut compile_flags, mut link_flags) = (Vec::new(), Vec::new());
    if wanted.compiler.visual_studio.is_some() {
        // Its compiler has other options. What needs some isn't offered with it.
        return (compile_flags, link_flags);
    }
    match extra {
        Extra::Checks | Extra::Races => {
            let races = extra == Extra::Races;
            (compile_flags, link_flags) = Options::flags_of_checks(&wanted.compiler, races);
        }
        Extra::Coverage => {
            (compile_flags, link_flags) = Options::flags_of_coverage(&wanted.compiler);
        }
        Extra::Profiler => {
            let object = Profiler::object_in(place, What::Time);
            (compile_flags, link_flags) = Options::flags_of_profiler(&object);
        }
        Extra::Memory => {
            let object = Profiler::object_in(place, What::Memory);
            (compile_flags, link_flags) = Options::flags_of_memory(&wanted.compiler, &object);
        }
        Extra::Shared => link_flags = Options::flags_of_shared(&wanted.compiler),
        Extra::Nothing | Extra::Debugger => {}
    }
    if wanted.compiler.family == Family::Clang && kind_of(&wanted.choice) == "Debug" {
        // As in our own builds, for a std::string in the debugger.
        compile_flags.push("-fstandalone-debug".to_owned());
    }
    (compile_flags, link_flags)
}

/// The folder for everything that is made, another for each way to build.
fn place(wanted: &Wanted, extra: Extra, prefix: &str, tool: (&PathBuf, &String)) -> PathBuf {
    let compiler = &wanted.compiler;
    let mut hasher = DefaultHasher::new();
    // The debugger takes the usual build of its kind.
    let extra = extra.max(Extra::Debugger);
    (&wanted.folder, &wanted.choice, extra).hash(&mut hasher);
    (compiler.place(), &compiler.version, tool.0, tool.1).hash(&mut hasher);
    // Short, because Windows has trouble with long paths and CMake makes them longer.
    let name = format!("{prefix}-{:016x}", hasher.finish());
    places::cache().join("build").join(name)
}

/// Where the downloaded tools are.
pub fn shelf() -> PathBuf {
    places::downloads().join(places::TOOLS)
}

/// The folders of the tools that came with the app, then of those it downloaded.
fn own_folders() -> Vec<PathBuf> {
    let mut folders = own::folders(&places::build_tools());
    folders.extend(own::folders(&shelf()));
    folders
}

pub fn find_tools() -> Option<Tools> {
    tools::find(&own_folders(), None)
}

/// Those that can build this project with its compiler.
pub fn find_tools_for(wanted: &Wanted) -> Option<Tools> {
    match wanted.compiler.linux() {
        Some(wsl) => tools::find_in_linux(&wsl).filter(Tools::can_build),
        None => tools::find(&own_folders(), tools::needed(&wanted.folder)),
    }
}

/// Where nothing can be downloaded, CMake may still know a way.
fn is_enough(tools: &Tools, wanted: &Wanted) -> bool {
    let needed = tools::needed(&wanted.folder);
    wanted.compiler.wsl.is_some() || own::missing(Some(tools), needed).is_empty()
}

/// What the project built when it was read the last time, maybe days ago. With it,
/// everything works while the tool looks for changes.
pub fn known(wanted: &Wanted) -> Option<(Option<Tools>, Model)> {
    match wanted.system {
        System::CMake => {
            let tools = find_tools_for(wanted);
            let tools = tools.filter(|tools| is_enough(tools, wanted))?;
            let model = setup(wanted, tools.clone(), Extra::Nothing).model().ok()?;
            Some((Some(tools), model))
        }
        System::Meson => Some((None, meson_setup(wanted, Extra::Nothing)?.model().ok()?)),
        // The first leaves nothing behind that could tell, and the others are quick.
        System::Make | System::Other(_) | System::List => None,
    }
}

pub fn ask(wanted: &Wanted, turns: &Turns, stop: &AtomicBool) -> io::Result<Answer> {
    let other = match wanted.system {
        System::CMake => None,
        System::Meson => meson_setup(wanted, Extra::Nothing).map(Setup::Meson),
        System::Make => make_setup(wanted).map(Setup::Make),
        System::Other(_) | System::List => {
            let outcome = match wanted.system {
                System::Other(ide) => {
                    ide.read(&wanted.folder, &wanted.compiler, kind_of(&wanted.choice))?
                }
                _ => list::read(&wanted.folder)?,
            };
            return Ok(Answer {
                tools: None,
                presets: Vec::new(),
                outcome: Some(outcome),
            });
        }
    };
    let missing = |words| Answer {
        tools: None,
        presets: Vec::new(),
        outcome: Some(Outcome::Failed {
            problems: vec![Diagnostic::about_program(words)],
            details: String::new(),
        }),
    };
    let missing = wanted
        .system
        .missing_in_linux(&wanted.compiler)
        .map(missing);
    if let Some(setup) = other {
        return Ok(Answer {
            tools: None,
            presets: Vec::new(),
            outcome: Some(turns.take(setup.place(), || setup.read(stop))?),
        });
    }
    let mut answer = Answer {
        tools: match wanted.system {
            System::CMake => find_tools_for(wanted),
            _ => None,
        },
        presets: Vec::new(),
        outcome: None,
    };
    let tools = answer.tools.clone();
    let Some(tools) = tools.filter(|tools| is_enough(tools, wanted)) else {
        return Ok(missing.unwrap_or(answer));
    };
    match presets::list(&tools, &wanted.folder)? {
        Ok(presets) => answer.presets = presets,
        Err(words) => {
            let mut problem = Diagnostic::about_program(first_line(&words));
            (problem.file, problem.line) = (wanted.folder.join(presets::FILE_NAME), 1);
            answer.outcome = Some(Outcome::Failed {
                problems: vec![problem],
                details: words,
            });
            return Ok(answer);
        }
    }
    let setup = setup(wanted, tools, Extra::Nothing);
    answer.outcome = Some(turns.take(&setup.place, || setup.read(stop))?);
    Ok(answer)
}

/// The file of a program with `main`, for the web IDE and for people who look.
pub fn main_of(target: &Target) -> Option<PathBuf> {
    let mains = ["main(", "main (", "WinMain("];
    let has_main = |file: &&PathBuf| {
        let bytes = std::fs::read(file).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        mains.iter().any(|main| text.contains(main))
    };
    let found = target.sources.iter().find(has_main);
    found.or(target.sources.first()).cloned()
}

fn first_line(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default();
    line.trim_start_matches("CMake Error: ").to_owned()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_takes_the_place_of_the_kind() {
        let mut chosen = Chosen::default();
        assert_eq!(chosen.choice(), Choice::Kind("Debug".into()));
        chosen.kind = Some("Release".into());
        assert_eq!(kind_of(&chosen.choice()), "Release");
        chosen.preset = Some("fast".into());
        assert_eq!(chosen.choice(), Choice::Preset("fast".into()));
        // An older session has none of it.
        assert_eq!(
            serde_json::from_str::<Chosen>("{}").unwrap(),
            Chosen::default()
        );
    }
}
