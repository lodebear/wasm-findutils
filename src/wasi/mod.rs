// This file is part of the uutils findutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Support for the Lodebear sandbox (WASI Preview 2).

mod process;

pub use process::{Command, ExitStatus, Stdio, MAX_COMMAND_LINE};

/// Go to the directory in which the command was started.
///
/// The host passes it in `PWD`, but the C library of the Rust toolchain starts
/// each program in `/`. Exit when that directory is not available: find must not
/// search (or delete) in another place.
pub fn enter_working_directory() {
    if let Some(dir) = std::env::var_os("PWD").filter(|dir| !dir.is_empty()) {
        if let Err(e) = std::env::set_current_dir(&dir) {
            eprintln!(
                "{}: cannot enter '{}': {}",
                uucore::util_name(),
                dir.to_string_lossy(),
                uucore::error::strip_errno(&e)
            );
            std::process::exit(1);
        }
    }
}
