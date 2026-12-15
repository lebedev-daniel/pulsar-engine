# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The Cargo workspace contains the Engine Host, Engine Runtime, and Rendering
Subsystem libraries, along with a triangle example. A consuming executable
supplies its application root and window settings to the Engine Host.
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
The planned Host uses the deployed module filename `libgame.so` on Linux or
`game.dll` on Windows. The current Triangle Launcher renders through the
Host and Runtime directly.

Run `cargo check --workspace --examples --lib` to check the engine libraries
and both Triangle targets.

## Documentation

- [System design](docs/architecture/system-design.md) covers the object model,
  subsystem boundaries, technology stack, and development tools.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
