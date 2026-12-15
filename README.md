# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The [engine libraries](pulsar-engine/) in the Cargo workspace are
`pulsar-api`, `pulsar-host`, `pulsar-runtime`, and `pulsar-renderer`. The
workspace also includes the standalone [Pulsar SDK](pulsar-sdk/) and a
triangle example. The SDK provides the Game Module side of ABI 1.0 and 1.1.
A consuming executable supplies its application root and window settings to
the Engine Host. The Host loads the deployed Game Module and calls it before
rendering each frame. The example uses a minimal SDK module while the
Renderer draws a colored triangle through `wgpu`.

## Getting started

Use a current stable Rust toolchain on Linux or Windows. The Triangle
Launcher uses the checkout as its application root and mounts the shared
`content/` directory. From the repository root, build and stage the Game
Module before running the Launcher.

On Linux, Cargo builds `libgame.so` and the Host expects `bin/game.so`.

```bash
cargo build -p triangle-example --lib
mkdir -p bin
cp target/debug/libgame.so bin/game.so
cargo run --example triangle
```

On Windows, run these commands in PowerShell.

```powershell
cargo build -p triangle-example --lib
New-Item -ItemType Directory -Force bin | Out-Null
Copy-Item target/debug/game.dll bin/game.dll
cargo run --example triangle
```

Run `cargo check --workspace --examples --lib` to check the engine libraries
and both Triangle targets.

## Planned game workflow

The Pulsar CLI will be available as `cargo pulsar`. `cargo pulsar run` will
build, stage, and launch the development application. `cargo pulsar build`
will stage the development application, and `cargo pulsar build --release`
will stage a release build.

The staged application will have a `launcher` (`launcher.exe` on Windows)
and a `content/` directory. The Host loads the deployed Game Module from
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
