// This file is part of the uutils findutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Support for the Lodebear sandbox (WASI Preview 2).

mod process;

use std::io::{self, Write};

use uucore::fs::mode::{S_IFDIR, S_IFLNK, S_IFREG};

use crate::find::matchers::FileType;

pub use process::{Command, ExitStatus, Stdio, MAX_COMMAND_LINE};

/// The status of a program that wrote to a pipe without a reader.
const STATUS_CLOSED_PIPE: i32 = 141;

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

/// End quietly after a failed write when nobody reads our output any more, for
/// example in `find . | head`.
///
/// There is no SIGPIPE. The host stops such a program with status 141, but a
/// write can fail before that. The error is then EIO and not EPIPE. A full disk
/// and other faults of a file have their own error numbers.
pub fn exit_if_output_closed(error: &io::Error) {
    use uucore::libc::{EIO, EPIPE};
    if matches!(error.raw_os_error(), Some(EIO | EPIPE)) {
        std::process::exit(STATUS_CLOSED_PIPE);
    }
}

/// Print a line. `println!` panics when nobody reads the output any more.
pub fn print_line(line: &str) -> io::Result<()> {
    writeln!(io::stdout(), "{line}").inspect_err(exit_if_output_closed)
}

/// The mode to show for a file. The sandbox has no permission bits.
pub fn mode(file_type: FileType) -> u32 {
    match file_type {
        FileType::Directory => S_IFDIR | 0o755,
        FileType::Symlink => S_IFLNK | 0o777,
        _ => S_IFREG | 0o644,
    }
}
