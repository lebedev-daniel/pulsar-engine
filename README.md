# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The [engine libraries](pulsar-engine/) in the Cargo workspace are
`pulsar-api`, `pulsar-host`, `pulsar-runtime`, and `pulsar-renderer`. The
workspace also includes the standalone [Pulsar SDK](pulsar-sdk/),
[Pulsar CLI](pulsar-cli/), and a triangle example. The SDK provides the Game
Module side of ABI 1.0 and 1.1.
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

## Building games with Pulsar CLI

Install the CLI from this checkout.

```bash
cargo install --path pulsar-cli --locked
```

In a game project, declare a `launcher` binary that uses `pulsar-host` and a
`game` library with `crate-type = ["cdylib"]` that uses `pulsar-sdk`. Put
loose assets in `content/` beside the application manifest. Resolve the
application root in the Launcher from the parent of `std::env::current_exe()`
and pass it to the Host as `StartupConfig::application_root`.

```bash
cargo pulsar run
cargo pulsar run --release -- --game-argument
cargo pulsar build
cargo pulsar build --release --out-dir dist
```

`run` launches a fresh development tree and uses the source content directory
through a link when the filesystem permits it. Use `run --copy-content` for
an independent copy. `build` always copies content and prints the absolute
application root. The staged Launcher is `launcher` on Linux or
`launcher.exe` on Windows. It starts directly from its staged directory and
the Host loads the module from `bin/game.so` or `bin/game.dll`.

Use `cargo pulsar --help` for command options and the
[CLI workflow](docs/architecture/system-design.md#pulsar-cli-and-application-layout)
for workspace discovery, split packages, and staging paths. Use the
[manual workflow](#getting-started) for the current Triangle example.

## Documentation

- [System design](docs/architecture/system-design.md) covers the engine, Game
  Module, SDK, CLI, and planned development tools.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
