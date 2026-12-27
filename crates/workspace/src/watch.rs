//! Notices what other programs change in a folder.

use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// Watches until it is dropped.
pub struct Watch {
    _watcher: RecommendedWatcher,
}

impl Watch {
    /// Calls `changed` from another thread with the paths that changed. Several
    /// calls can come for one change, so collect them for a moment.
    pub fn start(
        folder: &Path,
        changed: impl Fn(Vec<PathBuf>) + Send + 'static,
    ) -> Result<Self, String> {
        let root = folder.to_owned();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let paths = match event {
                    Ok(event) if matches!(event.kind, EventKind::Access(_)) => return,
                    Ok(event) => event.paths,
                    // Events were lost, so anything may have changed.
                    Err(_) => vec![root.clone()],
                };
                let ours = |path: &PathBuf| {
                    path.file_name()
                        .is_none_or(|name| !name.to_string_lossy().starts_with(".clover-"))
                };
                let paths: Vec<_> = paths.into_iter().filter(ours).collect();
                if !paths.is_empty() {
                    changed(paths);
                }
            })
            .map_err(|error| error.to_string())?;
        watcher
            .watch(folder, RecursiveMode::Recursive)
            .map_err(|error| error.to_string())?;
        Ok(Self { _watcher: watcher })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn notices_a_new_file() {
        let folder = tempfile::tempdir().unwrap();
        // macOS reports the real path of its temporary folder.
        let root = folder.path().canonicalize().unwrap();
        let (sender, receiver) = mpsc::channel();
        let _watch = Watch::start(&root, move |paths| {
            let _ = sender.send(paths);
        })
        .unwrap();
        crate::save::write(&root.join("new.c"), b"").unwrap();
        loop {
            let paths = receiver
                .recv_timeout(Duration::from_secs(20))
                .expect("a change");
            assert!(
                paths
                    .iter()
                    .all(|path| !path.to_string_lossy().contains(".clover-"))
            );
            if paths.iter().any(|path| path.ends_with("new.c")) {
                break;
            }
        }
    }
}
