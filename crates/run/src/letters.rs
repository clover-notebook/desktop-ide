//! The letters of a terminal on Windows. It begins with those of MS-DOS, in which "é" from
//! a program shows as two other signs, because compilers write UTF-8.

use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, SlavePty};
use windows_registry::LOCAL_MACHINE;

const PLACE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// Windows 11 24H2. Before it, programs in a terminal with UTF-8 can't read letters such as
/// "é" that someone types, which is worse than wrong signs in the output.
const FIRST_BUILD: u32 = 26100;

const PATIENCE: Duration = Duration::from_secs(2);

/// The letters belong to the terminal and stay after the program that chose them, so a
/// command of Windows does it before the real program starts.
pub fn use_utf8(terminal: &(dyn SlavePty + Send)) {
    if build() < FIRST_BUILD {
        return;
    }
    let shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    let mut command = CommandBuilder::new(shell);
    command.args(["/d", "/c", "chcp", "65001", ">nul"]);
    // Without it, everything works as before.
    let Ok(mut child) = terminal.spawn_command(command) else {
        return;
    };
    let start = Instant::now();
    while let Ok(None) = child.try_wait() {
        if start.elapsed() > PATIENCE {
            let _ = child.kill();
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn build() -> u32 {
    let key = LOCAL_MACHINE.open(PLACE);
    let number = key.and_then(|key| key.get_string("CurrentBuildNumber"));
    number
        .ok()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}
