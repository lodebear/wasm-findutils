# WASI build

This branch builds `find` and `xargs` from uutils findutils as WebAssembly
components for WASI Preview 2 (`wasm32-wasip2`), for the Lodebear sandbox. It
is upstream findutils plus a small support module and a few guarded changes.
`locate` and `updatedb` are not built.

GNU findutils was not used because `find -exec` and `xargs` must start child
commands. The sandbox offers that through a component interface with Rust
bindings; there is no `fork()` or `exec()` for a C program.

## Toolchain

- Stable Rust with the `wasm32-wasip2` target. The port was built with Rust
  1.100.0. The C library in the Rust toolchain must return numeric exit
  statuses (`wasi:cli/exit.exit-with-code`). The build script stops when it
  does not.
- `WASI_SDK_PATH` set to wasi-sdk 35. Cargo compiles the Oniguruma C sources of
  the `-regex` tests with its clang.

```sh
rustup target add wasm32-wasip2
```

The components link the C library of the Rust toolchain. The shared
`lodebear/wasi-libc` sysroot is not used, so there is no `WASI_SYSROOT`
setting.

## Build

```sh
WASI_SDK_PATH=/path/to/wasi-sdk ./build-findutils-wasi.sh
```

The results are `build-wasip2/find.wasm` and `build-wasip2/xargs.wasm`. Other
settings:

| Variable | Default | Meaning |
| --- | --- | --- |
| `FINDUTILS_BUILD_DIR` | `build-wasip2` | Build directory (the cargo target directory) |
| `JOBS` | `8` | Parallel cargo jobs |
| `CFLAGS` | `-O2` | Flags for the Oniguruma C sources |

Cargo uses the versions in `Cargo.lock`. The script maps source, cargo and
rustup paths to fixed names, so the components contain no local paths.

## What is changed

- `wasi/monocp.wit`: the host interface that starts commands, copied from
  Lodebear. `wit-bindgen` generates the bindings.
- `src/wasi/process.rs`: a `Command` with the part of the standard API that
  find and xargs use. `std::process::Command` always fails on WASI.
- `src/wasi/mod.rs`: enters the directory in `PWD` at start (Rust programs
  start in `/`), ends quietly when the reader of the output is gone, and gives
  the file modes to show.
- `src/find/walk_wasi.rs`: the directory walk. It follows links for `-L` and
  accepts `-xdev`; walkdir reports an error for both on WASI.
- `-printf %m`, `-printf %M` and `-ls` show mode 0644 for files and 0755 for
  directories. `-executable` agrees with that and matches directories only.
- `-ctime`, `-cmin`, `-cnewer` and `-newerct` use the modification time.
- Messages start with `find:` or `xargs:`.
- `-regextype` also accepts `egrep` and `posix-egrep`.

`std::process::exit()` returns the full status with Rust 1.100.0, so the port
has no exit code of its own.

## Runtime contract

The components import standard WASI 0.2 interfaces (`wasi:cli`, `wasi:io`,
`wasi:clocks`, `wasi:filesystem`) and `monocp:host/monocp@0.2.0`. The host must
set `PWD` to the working directory.

Child commands:

- A command must be in the tool bundle of the sandbox. The directory part of a
  command is ignored: `/bin/grep` starts `grep`. Scripts are started with
  `bash FILE`.
- An unknown command gives status 127 from xargs, and `find: 'NAME': No such
  file or directory` from find. The host prints its own message first. On
  status 127 the port asks the host again with `NAME --version` to tell an
  unknown command from a script that returns 127.
- Children of `find -exec` read the standard input of find. Children of xargs
  get an empty input unless xargs reads its arguments with `-a FILE`.
- Children inherit the environment of find or xargs. The host applies its
  protected values and each command's locked settings.
- Children run one after another. `xargs -P N` is accepted.
- A command line holds 128 KiB of arguments by default, as in GNU find and
  xargs. `xargs -s` accepts up to 2 MiB.

Not available in this build:

- permissions and owners: `-perm`, `-user NAME` and `-group NAME` stop with a
  message and status 1; `-uid`, `-gid`, `-nouser` and `-nogroup` match nothing;
- `-inum` and `-links` (message and status 1), `-fstype` (matches nothing),
  and the values of `-printf` for owner, inode, link count and device (`0`);
- `-xdev` and `-mount` have no effect, because the host has no device numbers;
- file names that are not valid UTF-8 as arguments of a child command;
- upstream does not have `xargs -p`, `-o`, `--show-limits` and
  `--process-slot-var`.

Other differences from GNU: xargs starts no command for the arguments before
an unmatched quote, `-printf %y` shows `l` for a link that `-L` follows, and
some messages have other words.

## Test

`wasi/test-findutils-wasi.sh` runs both components under the wasmtime CLI. It
checks the tests, operators and output formats of find, a tree with 5000 files,
links and loops, `-delete`, and how xargs splits its input.

```sh
WASMTIME=/path/to/wasmtime ./wasi/test-findutils-wasi.sh
```

The wasmtime CLI cannot start child commands. Run these in the Lodebear
sandbox:

```sh
find . -name '*.txt' -exec grep -l needle {} \;
SAMPLE=found find . -maxdepth 0 -exec printenv SAMPLE \;
echo SAMPLE | SAMPLE=argument xargs printenv
find . -name '*.txt' -print0 | xargs -0 wc -c
printf 'a b\n' | xargs -n1 bash -c 'echo "$1"' _
printf 'a\n' | xargs false; echo $?          # 123
printf 'a\n' | xargs bash -c 'exit 255'; echo $?  # 124
printf 'a\n' | xargs nosuch; echo $?         # 127
```
