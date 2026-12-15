# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The [engine libraries](pulsar-engine/) in the Cargo workspace are
`pulsar-api`, `pulsar-host`, `pulsar-runtime`, and `pulsar-renderer`. The
workspace also includes the standalone [Pulsar SDK](pulsar-sdk/) and a
triangle example. The SDK provides the Game Module side of ABI 1.0 and
scoped diagnostic reporting. A consuming executable supplies its
application root and window settings to the Engine Host.
For the example, the Host opens a window and the renderer draws a colored
triangle over a constant background through `wgpu`.

## Getting started

Use a current stable Rust toolchain. From the repository root, run the
Triangle Launcher with Cargo.

```bash
cargo run --example triangle
```

The `triangle-example` package in `examples/triangle` is the default member
of the root workspace. Its Launcher uses the checkout's shared `content/`
directory. The same package contains the separate `game` dynamic library
target, which is a placeholder for the future Game Module. Build it explicitly
with Cargo.

```bash
cargo build -p triangle-example --lib
```

On Linux, the default development builds produce the Launcher at
`target/debug/examples/triangle` and the library at `target/debug/libgame.so`.
The current Triangle Launcher renders through the Host and Runtime directly.

Run `cargo check --workspace --examples --lib` to check the engine libraries
and both Triangle targets.

## Planned game workflow

The Pulsar CLI will be available as `cargo pulsar`. `cargo pulsar run` will
build, stage, and launch the development application. `cargo pulsar build`
will stage the development application, and `cargo pulsar build --release`
will stage a release build.

The staged application will have a `launcher` (`launcher.exe` on Windows)
and a `content/` directory. The Host will load the deployed Game Module from
`bin/game.so` on Linux or `bin/game.dll` on Windows. On Linux, staging gives
the Cargo artifact `libgame.so` its deployed name `game.so`. Native Launchers
can prepare the same layout independently and pass the application root to
the Host explicitly.

## Documentation

- [System design](docs/architecture/system-design.md) covers the current engine
  and the planned workspace, Game Module, SDK, CLI, and development tools.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
