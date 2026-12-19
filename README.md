# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The [engine libraries](pulsar-engine/) in the Cargo workspace are
`pulsar-api`, `pulsar-host`, `pulsar-runtime`, and `pulsar-renderer`. The
workspace also includes the standalone [Pulsar SDK](pulsar-sdk/),
[Pulsar CLI](pulsar-cli/), and two rendering examples. The SDK provides the
Game Module side of ABI 3.0.
A consuming executable supplies its application root and window settings to
the Engine Host. The Host loads the deployed Game Module and calls it before
rendering each frame. Both examples load their colored meshes from
`content/meshes/`.

## Getting started

Use a current stable Rust toolchain on Linux or Windows. From the repository
root, install the CLI and select an example by package name.

```bash
cargo install --path pulsar-cli --locked
cargo pulsar run --package rotating-cube-example
cargo pulsar run --package triangle-example
```

The cube rotates around a diagonal axis in a fixed view. The triangle rotates
around its vertical axis in a Player camera view selected by GameRules.
The CLI stages the selected Launcher, Game Module, and shared `content/`
directory. Use `cargo pulsar build --package rotating-cube-example` to stage
the cube and print its application path without opening a window. Rebuild
and stage the Launcher and Game Module together when updating the ABI.

Run `cargo check --workspace` to check the workspace, including both examples.

## Building games with Pulsar CLI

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
[CLI workflow](docs/architecture/application-layout-and-cli.md#standard-developer-workflow)
for workspace discovery, split packages, and staging paths.

## Documentation

- [System design](docs/architecture/system-design.md) describes the engine
  boundaries and points to the contracts for each area of work.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
