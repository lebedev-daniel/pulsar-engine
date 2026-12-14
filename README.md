# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The Cargo workspace contains the Engine Host, Engine Runtime, and Rendering
Subsystem. The Host opens a window and the renderer draws a colored triangle
over a constant background through `wgpu`.

## Getting started

Use a current stable Rust toolchain. Run `cargo check --workspace` from the
project root to check all three crates.

## Documentation

- [System design](docs/architecture/system-design.md) covers the object model,
  subsystem boundaries, technology stack, and development tools.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
