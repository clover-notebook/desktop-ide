//! The libraries of vcpkg: their list, and which of them this computer has.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use clover_build::system::{find_tools, shelf};
use clover_libraries::{Problem, Watch};
use clover_toolchain::compiler::Compiler;
use clover_vcpkg::installed::Installed;
use clover_vcpkg::{FOLDER, Failure, Port, Vcpkg, id};
use gpui_kit::*;

use super::Libraries;

/// What is known about them. Reading it takes a moment, so it happens in the background.
#[derive(Default)]
pub struct More {
    ports: Arc<Vec<Port>>,
    /// Everything below is about this one.
    compiler: Option<Compiler>,
    installed: Arc<Installed>,
    chosen: BTreeSet<String>,
    /// Those that couldn't be built since the start, with everything that was said.
    failures: HashMap<String, Arc<Failure>>,
}

pub fn is_of_vcpkg(job: &str) -> bool {
    job.starts_with(FOLDER)
}

impl Libraries {
    pub fn vcpkg(&self) -> Vcpkg {
        Vcpkg::new(&self.shelf.folder())
    }

    /// The whole list, or nothing until someone gets it.
    pub fn ports(&self) -> &Arc<Vec<Port>> {
        &self.more.ports
    }

    /// Whether these exist for the chosen compiler.
    pub fn can_have_more(&self) -> bool {
        let compiler = self.more.compiler.as_ref();
        Vcpkg::is_possible() && compiler.is_some_and(|compiler| !compiler.boxed)
    }

    pub fn fits(&self, port: &Port) -> bool {
        let compiler = self.more.compiler.as_ref();
        compiler.is_some_and(|compiler| Vcpkg::fits(port, compiler))
    }

    /// The names of those that someone installed for this compiler.
    pub fn chosen_of_more(&self) -> &BTreeSet<String> {
        &self.more.chosen
    }

    pub fn failure(&self, name: &str) -> Option<&Arc<Failure>> {
        self.more.failures.get(name)
    }

    /// What to write after `#include`, for one that is installed.
    pub fn header_of(&self, name: &str) -> Option<&str> {
        let package = self.more.installed.packages.get(name)?;
        package.main_header(name)
    }

    /// Some of its headers, where no name tells which is the right one.
    pub fn headers_of(&self, name: &str) -> Vec<&str> {
        let package = self.more.installed.packages.get(name);
        package.map(|it| it.first_headers()).unwrap_or_default()
    }

    /// How CMake projects use it.
    pub fn usage_of(&self, name: &str) -> Option<String> {
        self.more.installed.usage(name)
    }

    pub fn list_progress(&self) -> Option<super::Progress> {
        self.progress(FOLDER)
    }

    /// Reads what is there, for another compiler if there is one.
    pub fn look_at_more(&mut self, compiler: Option<Compiler>, cx: &mut Context<Self>) {
        if let Some(compiler) = compiler {
            if self.more.compiler.as_ref() != Some(&compiler) {
                self.more.failures.clear();
            }
            self.more.compiler = Some(compiler);
        }
        let Some(compiler) = self.more.compiler.clone() else {
            return;
        };
        let vcpkg = self.vcpkg();
        let needs_list = self.more.ports.is_empty();
        let asked = compiler.clone();
        let work = cx.background_executor().spawn(async move {
            // One that is damaged is gotten again.
            let ports = needs_list.then(|| vcpkg.ports().unwrap_or_default());
            (ports, vcpkg.installed(&asked), vcpkg.chosen(&asked))
        });
        cx.spawn(async move |this, cx| {
            let (ports, installed, chosen) = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.more.compiler.as_ref() != Some(&compiler) {
                    return;
                }
                if let Some(ports) = ports {
                    this.more.ports = Arc::new(ports);
                }
                this.more.installed = Arc::new(installed);
                this.more.chosen = chosen;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn get_list(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Problem>> {
        if self.progress(FOLDER).is_some() {
            return Task::ready(Ok(()));
        }
        let watch = Arc::new(Watch::default());
        self.start(vec![FOLDER.to_owned()], &watch, cx);
        let (vcpkg, watched) = (self.vcpkg(), watch.clone());
        let work = cx
            .background_executor()
            .spawn(async move { vcpkg.get(&watched) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.end(&watch, cx);
                this.look_at_more(None, cx);
            });
            result
        })
    }

    /// Downloads and builds one, with all that it needs. `false` means that it didn't
    /// work. Then its card says why.
    pub fn install_more(&mut self, port: Port, cx: &mut Context<Self>) -> Task<bool> {
        let job = id(&port.name);
        let compiler = self.more.compiler.clone();
        let Some(compiler) = compiler.filter(|_| self.progress(&job).is_none()) else {
            return Task::ready(false);
        };
        self.more.failures.remove(&port.name);
        let watch = Arc::new(Watch::default());
        self.start(vec![job], &watch, cx);
        let (vcpkg, watched, name) = (self.vcpkg(), watch.clone(), port.name.clone());
        let work = cx.background_executor().spawn(async move {
            let tools = find_tools();
            let ninja = tools.as_ref().and_then(|tools| tools.ninja.clone());
            let git = clover_git::program::find(&shelf());
            let programs = [tools.map(|tools| tools.cmake), ninja, git];
            let folders = programs.iter().flatten().filter_map(|it| it.parent());
            let folders: Vec<_> = folders.map(|it| it.to_owned()).collect();
            vcpkg.install(&port, &compiler, &folders, &watched)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let is_good = result.is_ok();
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(())
                    | Err(Failure {
                        problem: Problem::Stopped,
                        ..
                    }) => {}
                    Err(failure) => {
                        this.more.failures.insert(name, Arc::new(failure));
                    }
                }
                this.end(&watch, cx);
                this.look_at_more(None, cx);
            });
            is_good
        })
    }

    pub fn remove_more(
        &mut self,
        name: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let Some(compiler) = self.more.compiler.clone() else {
            return Task::ready(Ok(()));
        };
        let vcpkg = self.vcpkg();
        let work = cx
            .background_executor()
            .spawn(async move { vcpkg.remove(&name, &compiler) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                cx.emit(super::Arrived);
                this.look_at_more(None, cx);
            });
            result.map_err(|failure| failure.problem.to_string())
        })
    }
}
