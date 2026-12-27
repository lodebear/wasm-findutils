// This file is part of the uutils findutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Start commands from find and xargs.
//!
//! `std::process::Command` always fails on WASI. The sandbox starts commands
//! through the host interface in `wasi/monocp.wit`. [`Command`] offers the part
//! of the standard API (and of `argmax`) that find and xargs use, so that their
//! code stays the same on every platform.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use uucore::display::Quotable;

#[allow(clippy::all, clippy::pedantic)] // generated code
mod bindings {
    wit_bindgen::generate!({ path: "wasi/monocp.wit", world: "monocp-world" });
}
use bindings::monocp::host::monocp as host;

/// The largest command line in bytes. The host has no limit of its own, so this
/// is the usual limit of a Linux system.
pub const MAX_COMMAND_LINE: usize = 2 * 1024 * 1024;

/// How much of [`MAX_COMMAND_LINE`] find and xargs fill, as GNU does.
const DEFAULT_COMMAND_LINE: usize = 128 * 1024;

/// The status that the host reports for a command that it does not have.
const STATUS_NOT_FOUND: i32 = 127;

/// Replaces [`std::process::Stdio`]. The other streams are always inherited.
pub struct Stdio(());

impl Stdio {
    pub fn null() -> Self {
        Self(())
    }
}

/// Replaces [`std::process::ExitStatus`].
#[derive(Clone, Copy, Debug)]
pub struct ExitStatus(i32);

impl ExitStatus {
    pub fn success(self) -> bool {
        self.0 == 0
    }

    pub fn code(self) -> Option<i32> {
        Some(self.0)
    }
}

/// Replaces [`std::process::Command`] and `argmax::Command`.
pub struct Command {
    argv: Vec<OsString>,
    env: Option<HashMap<OsString, OsString>>,
    length: usize,
    current_dir: Option<PathBuf>,
    empty_stdin: bool,
}

impl Command {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        let mut command = Self {
            argv: vec![],
            env: None,
            length: 0,
            current_dir: None,
            empty_stdin: false,
        };
        // The host knows a command only by its name. The shell of the sandbox
        // also ignores the directory, so /bin/echo works in both.
        let program = program.as_ref();
        command.arg(Path::new(program).file_name().unwrap_or(program));
        command
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        let arg = arg.as_ref();
        self.length += arg.len() + 1;
        self.argv.push(arg.to_owned());
        self
    }

    pub fn args(&mut self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> &mut Self {
        for arg in args {
            self.arg(arg);
        }
        self
    }

    /// Add an argument, or fail when the command line is full.
    pub fn try_arg(&mut self, arg: impl AsRef<OsStr>) -> io::Result<&mut Self> {
        if self.length + arg.as_ref().len() + 1 > DEFAULT_COMMAND_LINE {
            return Err(io::Error::other("argument list too long"));
        }
        Ok(self.arg(arg))
    }

    pub fn try_args(
        &mut self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> io::Result<&mut Self> {
        for arg in args {
            self.try_arg(arg)?;
        }
        Ok(self)
    }

    pub fn env_clear(&mut self) -> &mut Self {
        self.env = Some(HashMap::new());
        self
    }

    pub fn envs(&mut self, vars: &HashMap<OsString, OsString>) -> &mut Self {
        self.env
            .get_or_insert_with(|| std::env::vars_os().collect())
            .extend(vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        self
    }

    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Self {
        self.current_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Give the command an empty standard input instead of ours.
    pub fn stdin(&mut self, _: Stdio) -> &mut Self {
        self.empty_stdin = true;
        self
    }

    /// Run the command and wait for it.
    pub fn status(&mut self) -> io::Result<ExitStatus> {
        // The command writes to the same output, so our own text goes first.
        io::stdout().flush()?;

        // The host needs an absolute path.
        let mut dir = std::env::current_dir()?;
        if let Some(current_dir) = &self.current_dir {
            dir.push(current_dir);
        }
        let dir = to_utf8(dir.as_os_str())?;
        let argv = self
            .argv
            .iter()
            .map(|arg| to_utf8(arg))
            .collect::<io::Result<Vec<_>>>()?;
        let mut streams = vec![];
        if self.empty_stdin {
            streams.push(closed(0));
        }

        // find inherits our environment. xargs supplies its own snapshot.
        let env = match &self.env {
            Some(vars) => vars
                .iter()
                .map(|(name, value)| Ok((to_utf8(name)?, to_utf8(value)?)))
                .collect::<io::Result<Vec<_>>>()?,
            None => std::env::vars().collect(),
        };
        let status = run(&argv, &dir, &streams, &env)?;
        // A shell also returns this status when its script calls an unknown
        // command. Only the host can tell the two cases apart, so ask it again
        // with an argument that every command accepts without side effects.
        if status == STATUS_NOT_FOUND {
            let probe = [argv[0].clone(), "--version".to_owned()];
            if run(&probe, &dir, &[closed(0), closed(1), closed(2)], &env)? == STATUS_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(uucore::libc::ENOENT));
            }
        }
        Ok(ExitStatus(status))
    }
}

/// Show the command line as `xargs -t` prints it, quoted for a shell.
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, arg) in self.argv.iter().enumerate() {
            let separator = if i == 0 { "" } else { " " };
            write!(f, "{separator}{}", arg.maybe_quote())?;
        }
        Ok(())
    }
}

fn run(
    argv: &[String],
    dir: &str,
    streams: &[host::FdBinding],
    env: &[(String, String)],
) -> io::Result<i32> {
    let child = host::spawn_with_context(argv, dir, streams, env).map_err(io::Error::other)?;
    let status = host::wait_child(child).map_err(io::Error::other);
    host::close_child(child);
    status
}

fn closed(fd: u32) -> host::FdBinding {
    host::FdBinding {
        fd,
        target: host::FdTarget::Close,
    }
}

fn to_utf8(arg: &OsStr) -> io::Result<String> {
    arg.to_str().map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not valid UTF-8", arg.quote()),
        )
    })
}
