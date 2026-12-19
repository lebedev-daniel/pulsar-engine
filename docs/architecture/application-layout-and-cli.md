# Pulsar CLI and application layout

The application layout is shared by manually deployed applications and
applications staged by the Pulsar CLI. The
[Launcher, Host, and Runtime](host-and-game-module.md#native-application-lifecycle)
operate from the supplied application root.

## Application layout

Development and deployment use the same tree. Each platform has one
Launcher and one deployed Game Module.

```text
application/
    launcher[.exe]
    bin/
        game.dll or game.so
    content/
```

The staged filenames are part of the application layout. For example, Cargo
currently builds the triangle example's `game` target as `libgame.so` on
Linux. The CLI copies a Linux Game Module artifact to `bin/game.so` and a
Windows module artifact to `bin/game.dll`. The standard Launcher derives
the application root from its own executable directory and passes it to the
native Host API. Applications using the native Host API can prepare the tree
independently and supply their own resolved root. CLI use is optional.

The `triangle-example` package is the default Cargo workspace member. The
workspace also includes `rotating-cube-example`. Select the application with
`--package` when invoking the Pulsar CLI from the workspace root. Both
packages point to the shared `content/` directory at the repository root.
The CLI stages that content with the Launcher and Game Module. Each
Launcher passes its executable directory as the application root, and
each Game Module exports the SDK's ABI entry point from a `cdylib`. The
cube package uses distinct Cargo target names to avoid artifact collisions.
See the [build and staging instructions](../../README.md#getting-started)
and the [Triangle gameplay example](gameplay-world.md#triangle-example).

## Standard developer workflow

The `pulsar-cli` package provides a `cargo-pulsar` executable. Cargo
invokes it as `cargo pulsar`. The CLI invokes Cargo as a separate process
and interacts with the application through staged files and the Launcher.
The standard project declares a `launcher` binary target and a `game`
`cdylib` target in one application package, with
loose assets in `content/` beside its manifest. This workflow requires only
ordinary Cargo target declarations, with no custom build scripts, mandatory
environment variables, project-specific Cargo configuration, or manual
artifact copying.
[Cargo external subcommands](https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands)

| Command | Behavior |
| --- | --- |
| `cargo pulsar run` | Build and stage the development application, run its Launcher, and propagate the exit status. |
| `cargo pulsar run --release` | Use Cargo's release profile for the development run. |
| `cargo pulsar build` | Build and stage the development application and print its application root. |
| `cargo pulsar build --release` | Build with Cargo's release profile, stage a deployment tree, and print its application root. |

Arguments after `run --` go directly to the Launcher. The Launcher runs
from the staged application root with the calling environment and terminal
streams. Use `--profile` for a named Cargo profile and Cargo's feature and
lockfile options to control the build.

## Application discovery

The CLI starts with the nearest Cargo manifest or an explicit
`--manifest-path`. It reads versioned Cargo metadata and selects the package
owning the manifest or the sole eligible package at a virtual workspace
root. Use `--package <NAME>` to choose a workspace member. At a virtual root
with several candidates, the CLI reports their package names.

The Launcher package declares a normal `pulsar-host` dependency. The Game
Module package declares a normal `pulsar-sdk` dependency. Projects with
nonstandard names, shared content, or separate packages can use the
Launcher package's Cargo metadata.

```toml
[package.metadata.pulsar]
launcher = "orbit-desktop"
game-package = "orbit-game-module"
content = "../shared-content"
```

Each key is optional. `launcher` names a binary target and defaults to
`launcher`. `game-package` names a member of the same workspace and defaults
to the Launcher package. With a Pulsar metadata table, the library in the
selected Game Module package must be a `cdylib`. The conventional layout
uses the name `game`. The two packages must give the Launcher binary a unique
name across the selected packages. `content` is relative to the Launcher
manifest and defaults to `content`.

## Cargo targets and artifacts

Cargo builds the selected binary and library in one invocation. The CLI
reads `compiler-artifact` messages for the selected package IDs and targets.
It uses the reported executable path for the Launcher and the reported
dynamic library with the matching platform extension for the Game Module.
The CLI stages after a successful Cargo exit and reports missing, shared, or
ambiguous artifacts. Cargo owns build profiles, features, incremental
compilation, and artifact paths.
[Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) ·
[Cargo JSON messages](https://doc.rust-lang.org/cargo/reference/external-tools.html#json-messages)

The CLI selects one built-in Windows or Linux target from `--target`,
`CARGO_BUILD_TARGET`, Cargo's hierarchical `build.target`, or the compiler
host. Pass an explicit `--target` when using configuration extensions beyond
the CLI resolver's coverage. Cargo receives the validated target explicitly
and uses its target-specific cache. `run` requires the compiler host triple.
`build` can stage a cross-target compilation with an existing toolchain and
linker. Linux staging requires a Linux host to preserve executable permissions
when the alternative host is Windows.

## Staging and retention

The default parent is `<cargo-target-dir>/pulsar/dev/` for development
and `<cargo-target-dir>/pulsar/dist/` for `build --release` or
`build --profile release`. The Cargo target directory comes from
`--target-dir` or Cargo workspace metadata. `build --out-dir` overrides the
staging parent. Relative command-line paths are based on the directory
where the command is invoked.

Every invocation gets a fresh directory. The CLI copies both binaries into
a pending tree and publishes the completed tree as `<id>/application/`.
`build` copies loose content, including empty directories, and reports
links and special entries in source content as errors. `run` links the
source content directory when links are available and copies on unsupported
filesystems or insufficient privilege. `run --copy-content` always copies.
A link-backed tree depends on its source directory, and writes through the
link affect source files. The Runtime mounts the resolved directory through the
[VFS](resources-and-vfs.md#virtual-file-system).

The CLI owns its lock file and the staging directories it creates. It
serializes Pulsar builds sharing the same Cargo target directory until
both binaries are copied, then completes content staging independently.
Concurrent plain Cargo commands can still replace the same build artifacts.
The CLI cleans up ordinary failures where possible. Process interruption
can leave a pending tree, and completed trees are retained for the caller.
Running Launchers keep their own copies of the executable and library.

## Implementation sequence

The original implementation sequence established the CLI's dependency on
the native application layout.

1. Record the architecture and migrate the engine packages to the
   product-oriented workspace layout.
2. Define the Game Module ABI, then implement the minimal SDK adapter and
   Host lifecycle against one small Game Module.
3. Implement the CLI after the Launcher and module can start from a manually
   prepared application tree.

## Decisions requiring human approval

Review changes to project discovery, staging, and retention under the
[project approval workflow](../../AGENTS.md#obtain-explicit-approval).
