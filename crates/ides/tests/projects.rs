//! Reads projects as Code::Blocks and Visual Studio write them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_cmake::model::{Kind, Model, Target};
use clover_cmake::project::Outcome;
use clover_ides::Ide;
use clover_make::add_options;
use clover_toolchain::build::{Outcome as Built, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::options::{CppStandard, Options};
use tempfile::TempDir;

struct Project(TempDir);

impl Project {
    fn new() -> Self {
        Self(tempfile::Builder::new().prefix("été ").tempdir().unwrap())
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn read(&self, ide: Ide, kind: &str, for_windows: bool) -> (Model, Vec<String>) {
        assert_eq!(Ide::of(self.0.path()), Some(ide));
        let compiler = Compiler {
            family: Family::Clang,
            included: false,
            c: "clang".into(),
            cpp: "clang++".into(),
            version: "18.1.3".into(),
            major: 18,
            target: String::new(),
            for_windows,
            boxed: false,
            headers: None,
            visual_studio: None,
            wsl: None,
        };
        match ide.read(self.0.path(), &compiler, kind).unwrap() {
            Outcome::Done { result, warnings } => {
                let words = warnings.into_iter().map(|it| it.message).collect();
                (result, words)
            }
            Outcome::Failed { problems, .. } => panic!("{problems:?}"),
            Outcome::Stopped => panic!("it stopped"),
        }
    }

    /// Builds a program like the app does and says what it prints. Nothing without a
    /// compiler.
    fn run(&self, model: &Model, name: &str) -> Option<String> {
        let compiler = find_all(Path::new(""), Path::new("")).into_iter().next()?;
        let target = model.configurations[0].target(name).unwrap();
        let mut options = Options::default();
        add_options(model, target, &mut options);
        let folder = self.at("built");
        let outcome = build(&Request {
            compiler: &compiler,
            options: &options,
            main: &target.sources[0],
            files: &target.sources,
            folder: self.0.path(),
            output: &folder,
            stop: &AtomicBool::new(false),
        });
        match outcome.unwrap() {
            Built::Built { program, .. } => {
                let output = Command::new(program).output().unwrap();
                Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
            }
            other => panic!("{other:?}"),
        }
    }
}

fn target<'a>(model: &'a Model, name: &str) -> &'a Target {
    let known = &model.configurations[0];
    let names: Vec<&String> = known.targets.iter().map(|it| &it.name).collect();
    known
        .target(name)
        .unwrap_or_else(|| panic!("{name} isn't one of {names:?}"))
}

fn command(model: &Model, file: &Path) -> String {
    let mut all = model.commands.iter();
    let entry = all.find(|entry| Path::new(entry["file"].as_str().unwrap()) == file);
    entry.unwrap()["command"].as_str().unwrap().to_owned()
}

const CODEBLOCKS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>
<CodeBlocks_project_file>
	<FileVersion major="1" minor="6" />
	<Project>
		<Option title="Shapes" />
		<Option pch_mode="2" />
		<Option compiler="gcc" />
		<Build>
			<Target title="Debug">
				<Option output="bin/Debug/Shapes" prefix_auto="1" extension_auto="1" />
				<Option object_output="obj/Debug/" />
				<Option type="1" />
				<Option compiler="gcc" />
				<Compiler>
					<Add option="-g" />
					<Add option="-DLEVEL=2" />
				</Compiler>
			</Target>
			<Target title="Release">
				<Option output="bin/Release/Shapes" prefix_auto="1" extension_auto="1" />
				<Option type="1" />
				<Compiler>
					<Add option="-O2" />
					<Add option="-DLEVEL=1" />
				</Compiler>
				<Linker>
					<Add option="-s" />
				</Linker>
			</Target>
		</Build>
		<Compiler>
			<Add option="-Wall" />
			<Add option="-std=c++17" />
			<Add directory="include" />
			<Add directory="$(\#boost.include)" />
		</Compiler>
		<Linker>
			<Add library="m" />
			<Add library="gdi32" />
		</Linker>
		<Unit filename="include\area.h" />
		<Unit filename="main.cpp" />
		<Unit filename="src\area.c">
			<Option compilerVar="CC" />
		</Unit>
		<Unit filename="src\old.c">
			<Option compilerVar="CC" />
			<Option compile="0" />
			<Option link="0" />
		</Unit>
		<Unit filename="src\gone.c">
			<Option compilerVar="CC" />
			<Option target="Release" />
		</Unit>
		<Extensions />
	</Project>
</CodeBlocks_project_file>
"#;

#[test]
fn reads_and_builds_a_project_of_codeblocks() {
    let project = Project::new();
    let file = project.write("Shapes.cbp", &CODEBLOCKS.replace("$(\\#", "$(#"));
    let main = project.write(
        "main.cpp",
        "#include <iostream>\nextern \"C\" {\n#include \"area.h\"\n}\n\
         int main() { std::cout << area(3) * LEVEL << '\\n'; }\n",
    );
    project.write("include/area.h", "int area(int side);\n");
    let area = project.write(
        "src/area.c",
        "#include \"area.h\"\nint area(int side) { return side * side; }\n",
    );
    project.write("src/old.c", "this is no C\n");
    let (model, warnings) = project.read(Ide::CodeBlocks, "Debug", false);
    assert_eq!(model.files, [file]);
    let shapes = target(&model, "Shapes");
    assert_eq!(model.configurations[0].targets.len(), 1);
    assert_eq!(shapes.kind, Kind::Program);
    assert_eq!(shapes.sources, [main.clone(), area.clone()]);
    assert_eq!(shapes.links, ["-lm"]);
    assert!(command(&model, &main).contains("-std=c++17"));
    // The C file isn't in C++17, whatever the project says for all.
    let of_area = command(&model, &area);
    assert!(
        of_area.starts_with("clang ") && !of_area.contains("-std"),
        "{of_area}"
    );
    assert!(of_area.contains("-DLEVEL=2") && !of_area.contains("LEVEL=1"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("$(#boost.include)"));
    let printed = project.run(&model, "Shapes");
    assert!(printed.is_none_or(|text| text == "18"));

    let (model, warnings) = project.read(Ide::CodeBlocks, "Release", true);
    assert!(command(&model, &main).contains("LEVEL=1"));
    assert_eq!(target(&model, "Shapes").links, ["-lm", "-lgdi32"]);
    assert!(warnings.iter().any(|words| words.contains("gone.c")));
}

#[test]
fn reads_a_workspace_with_a_library() {
    let project = Project::new();
    project.write(
        "all.workspace",
        r#"<?xml version="1.0" ?><CodeBlocks_workspace_file><Workspace title="all">
        <Project filename="app\app.cbp" active="1"><Depends filename="lib\lib.cbp" /></Project>
        <Project filename="lib\lib.cbp" /><Project filename="away.cbp" />
        </Workspace></CodeBlocks_workspace_file>"#,
    );
    let one = |title: &str, kind: u8, output: &str, more: &str| {
        format!(
            r#"<CodeBlocks_project_file><Project><Option title="{title}" /><Build>
            <Target title="default"><Option output="{output}" /><Option type="{kind}" /></Target>
            </Build>{more}</Project></CodeBlocks_project_file>"#
        )
    };
    project.write(
        "app/app.cbp",
        &one(
            "app",
            1,
            "app",
            r#"<Compiler><Add directory="../lib" /></Compiler><Linker>
            <Add library="..\lib\bin\libnumbers.a" /></Linker><Unit filename="main.c" />"#,
        ),
    );
    project.write(
        "lib/lib.cbp",
        &one("lib", 2, "bin/libnumbers.a", r#"<Unit filename="one.c" />"#),
    );
    project.write(
        "app/main.c",
        "#include <stdio.h>\n#include \"one.h\"\nint main(void) { printf(\"%d\\n\", one()); }\n",
    );
    project.write("lib/one.h", "int one(void);\n");
    let one = project.write("lib/one.c", "int one(void) { return 1; }\n");
    let (model, warnings) = project.read(Ide::CodeBlocks, "Debug", false);
    assert_eq!(target(&model, "lib").kind, Kind::Library);
    let app = target(&model, "app");
    assert!(app.sources.contains(&one), "{app:?}");
    assert_eq!(app.links, Vec::<String>::new());
    assert!(
        warnings.len() == 1 && warnings[0].contains("away.cbp"),
        "{warnings:?}"
    );
    assert!(project.run(&model, "app").is_none_or(|text| text == "1"));
}

const VISUAL_STUDIO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Project DefaultTargets="Build" xmlns="http://schemas.microsoft.com/developer/msbuild/2003">
  <ItemGroup Label="ProjectConfigurations">
    <ProjectConfiguration Include="Debug|Win32"><Configuration>Debug</Configuration><Platform>Win32</Platform></ProjectConfiguration>
    <ProjectConfiguration Include="Release|x64"><Configuration>Release</Configuration><Platform>x64</Platform></ProjectConfiguration>
    <ProjectConfiguration Include="Debug|x64"><Configuration>Debug</Configuration><Platform>x64</Platform></ProjectConfiguration>
  </ItemGroup>
  <PropertyGroup Label="Globals"><RootNamespace>App</RootNamespace></PropertyGroup>
  <Import Project="$(VCTargetsPath)\Microsoft.Cpp.Default.props" />
  <PropertyGroup Condition="'$(Configuration)|$(Platform)'=='Debug|x64'" Label="Configuration">
    <ConfigurationType>Application</ConfigurationType>
    <CharacterSet>Unicode</CharacterSet>
  </PropertyGroup>
  <ImportGroup Label="PropertySheets">
    <Import Project="$(SolutionDir)shared.props" Condition="'$(Platform)' != 'ARM64'" />
    <Import Project="$(UserRootDir)\Microsoft.Cpp.$(Platform).user.props" Condition="exists('$(UserRootDir)\Microsoft.Cpp.$(Platform).user.props')" />
  </ImportGroup>
  <ItemDefinitionGroup Condition="'$(Configuration)|$(Platform)'=='Debug|Win32'">
    <ClCompile><PreprocessorDefinitions>WRONG;%(PreprocessorDefinitions)</PreprocessorDefinitions></ClCompile>
  </ItemDefinitionGroup>
  <ItemDefinitionGroup Condition="'$(Configuration)|$(Platform)'=='Debug|x64'">
    <ClCompile>
      <WarningLevel>Level3</WarningLevel>
      <PreprocessorDefinitions>_DEBUG;SIZE=4;%(PreprocessorDefinitions)</PreprocessorDefinitions>
      <LanguageStandard>stdcpp20</LanguageStandard>
      <AdditionalIncludeDirectories>$(ProjectDir)..\numbers;%(AdditionalIncludeDirectories)</AdditionalIncludeDirectories>
    </ClCompile>
    <Link><SubSystem>Console</SubSystem><AdditionalDependencies>ws2_32.lib;%(AdditionalDependencies)</AdditionalDependencies></Link>
  </ItemDefinitionGroup>
  <ItemGroup>
    <ClInclude Include="app.h" />
    <ClCompile Include="main.cpp" />
    <ClCompile Include="other.cpp">
      <ExcludedFromBuild Condition="'$(Configuration)|$(Platform)'=='Debug|x64'">true</ExcludedFromBuild>
    </ClCompile>
  </ItemGroup>
  <ItemGroup><ProjectReference Include="..\numbers\numbers.vcxproj"><Project>{1}</Project></ProjectReference></ItemGroup>
  <Import Project="$(VCTargetsPath)\Microsoft.Cpp.targets" />
</Project>
"#;

#[test]
fn reads_and_builds_a_solution_of_visual_studio() {
    let project = Project::new();
    project.write(
        "App.sln",
        "\u{feff}\r\nMicrosoft Visual Studio Solution File, Format Version 12.00\r\n\
         Project(\"{8BC9CEB8}\") = \"App\", \"App\\App.vcxproj\", \"{A}\"\r\nEndProject\r\n\
         Project(\"{8BC9CEB8}\") = \"numbers\", \"numbers\\numbers.vcxproj\", \"{B}\"\r\nEndProject\r\n\
         Project(\"{2150E333}\") = \"Notes\", \"Notes\", \"{C}\"\r\nEndProject\r\nGlobal\r\nEndGlobal\r\n",
    );
    project.write("App/App.vcxproj", VISUAL_STUDIO);
    let shared = project.write(
        "shared.props",
        r#"<Project xmlns="http://schemas.microsoft.com/developer/msbuild/2003"><ItemDefinitionGroup>
        <ClCompile><PreprocessorDefinitions>SHARED=3;%(PreprocessorDefinitions)</PreprocessorDefinitions></ClCompile>
        </ItemDefinitionGroup></Project>"#,
    );
    project.write(
        "numbers/numbers.vcxproj",
        r#"<Project xmlns="http://schemas.microsoft.com/developer/msbuild/2003">
        <PropertyGroup><ConfigurationType>StaticLibrary</ConfigurationType></PropertyGroup>
        <ItemGroup><ClCompile Include="two.cpp" /></ItemGroup></Project>"#,
    );
    let main = project.write(
        "App/main.cpp",
        "#pragma comment(lib, \"winmm.lib\")\n#include <cstdio>\n#include \"two.h\"\n\
         int main() { std::printf(\"%d\\n\", two() * SIZE * SHARED); }\n",
    );
    project.write("App/other.cpp", "this is no C++\n");
    project.write("numbers/two.h", "int two();\n");
    let two = project.write("numbers/two.cpp", "int two() { return 2; }\n");
    let (model, warnings) = project.read(Ide::VisualStudio, "Debug", false);
    assert_eq!(warnings, Vec::<String>::new());
    assert!(model.files.contains(&shared), "{:?}", model.files);
    let app = target(&model, "App");
    assert_eq!(app.sources, [main.clone(), two]);
    assert_eq!(app.links, Vec::<String>::new());
    let of_main = command(&model, &main);
    for option in [
        "-D_DEBUG",
        "-DSIZE=4",
        "-DSHARED=3",
        "-DUNICODE",
        "-std=gnu++20",
    ] {
        assert!(of_main.contains(option), "{option} isn't in {of_main}");
    }
    assert!(!of_main.contains("WRONG"));
    let mut options = Options::default();
    add_options(&model, app, &mut options);
    assert_eq!(options.cpp_standard, CppStandard::Gnu20);
    assert!(project.run(&model, "App").is_none_or(|text| text == "24"));

    let (model, _) = project.read(Ide::VisualStudio, "Debug", true);
    let links = &target(&model, "App").links;
    assert_eq!(*links, ["-lws2_32", "-lwinmm"]);
}

#[test]
fn says_where_a_file_is_wrong() {
    let project = Project::new();
    let file = project.write(
        "a.cbp",
        "<CodeBlocks_project_file>\n<Project>\n</Projekt>\n",
    );
    let compiler = find_all(Path::new(""), Path::new("")).into_iter().next();
    let Some(compiler) = compiler else { return };
    let result = Ide::CodeBlocks.read(project.0.path(), &compiler, "Debug");
    let Outcome::Failed { problems, .. } = result.unwrap() else {
        panic!("a mistake was missed")
    };
    assert_eq!((&problems[0].file, problems[0].line), (&file, 3));
}

#[test]
fn knows_which_files_open_a_project() {
    let folder = |name: &str| Ide::folder_of(Path::new(name)).map(Path::to_owned);
    for name in [
        "App.sln",
        "App.SLNX",
        "App.vcxproj",
        "app.cbp",
        "all.workspace",
    ] {
        assert_eq!(
            folder(&format!("code/{name}")),
            Some("code".into()),
            "{name}"
        );
    }
    assert_eq!(folder("code/shared.props"), None);
    assert_eq!(folder("code/main.c"), None);
}
