# Pulsar Engine

Pulsar Engine is a Rust game engine built specifically for the RPG **Pulsar**.
The game's requirements guide the design of the runtime and its content creation
tools. The goal is to keep both efficient, maintainable, and easy to extend as
the game evolves.

The project currently contains a library skeleton and design documentation.
Engine subsystems and tools are still in the planning stage.

## Getting started

Use a Rust toolchain that supports the 2024 edition. Run `cargo check` from the
project root to verify the library builds.

## Documentation

- [System design](docs/architecture/system-design.md) covers the object model,
  subsystem boundaries, technology stack, and development tools.
- [Rust coding standards](docs/code-standards/rust.md) explain ownership,
  borrowing, and resource lifetimes.
- [AI agent instructions](AGENTS.md) define the human approval process for
  AI-assisted changes.
