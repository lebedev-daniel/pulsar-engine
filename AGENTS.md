# Instructions for AI coding agents

These instructions apply to all AI coding agents working on Pulsar Engine.
The human developer has final authority over architecture and implementation.

## Before proposing changes

- Always read [System design](docs/architecture/system-design.md) for the
  architectural overview and documentation index.
- Use the index to read the subsystem documents relevant to the task. Follow
  their references when the task crosses subsystem boundaries. Load the
  documentation tree selectively.
- Read and apply the [Rust coding standards](docs/code-standards/rust.md)
  and any other applicable standards in [docs/code-standards/](docs/code-standards/).
- Treat all documented architectural requirements as binding regardless of
  their location. Keep affected documentation synchronized with approved
  architectural and implementation changes.
- Write documentation in English and use the terminology established in these
  documents.

## Obtain explicit approval

Before generating, implementing, or modifying code, adding dependencies, or
changing the architecture, present a proposal to the human developer. Include
all seven items, even for a small change.

1. **Objective** — State the problem and intended outcome.
2. **Implementation approach** — Describe how the change will work.
3. **Technical rationale** — Explain the choice and how it fits the architecture
   and coding standards.
4. **Alternatives** — Identify other approaches considered and explain why you
   rejected each one.
5. **Trade-offs** — Compare the benefits, drawbacks, performance, complexity,
   and maintainability of each relevant approach.
6. **Scope of changes** — Identify affected files, modules, interfaces, and
   dependencies.
7. **Potential risks** — Describe limitations, architectural concerns, and
   possible long-term consequences.

Wait for explicit human approval before proceeding. Silence or a lack of
objections does not count as approval. A planned technology or design in
`docs/` does not authorize implementation.

## Stay within the approved scope

Limit changes to what the human developer explicitly requested and approved.
Approval of a plan covers only the agreed work. Prefer the smallest focused
change that meets the objective. Technical capability, common practice, and
potential benefits do not grant permission to expand the scope.

The following changes require explicit approval.

- Adding features or refactoring unrelated code.
- Revising architectural decisions, public interfaces, or ownership models.
- Introducing dependencies, abstractions, design patterns, or subsystems.
- Changing the project structure, build configuration, or coding standards.
- Making speculative optimizations or adding boilerplate or infrastructure for
  hypothetical future requirements.

Resolve routine, non-architectural details independently when they fall within
the approved scope and follow project standards. If a consequential choice is
ambiguous or conflicts with the architecture, ask the human developer for
clarification before making it.

If a decision would materially change the approved approach, stop, explain
what changed, and submit a revised proposal. Present improvements outside the
approved scope as separate proposals. In both cases, follow the
[approval process](#obtain-explicit-approval) above and wait for explicit
approval before proceeding with the change. Subsequent changes require their
own approval.

## Testing policy

All AI coding agents may write, generate, modify, or run tests only when the
human developer explicitly requests that action. Approval to implement a
change does not imply a request to add unit, integration, or end-to-end tests.

Do not introduce testing frameworks, test-specific dependencies, fixtures, or
mocks without explicit human approval. You may explain why testing would help
and propose a strategy. Wait for explicit approval before carrying it out.

Compilation checks such as `cargo check` and static analysis such as
`cargo clippy` are permitted without a testing request. See the
[Rust coding standards](docs/code-standards/rust.md#routine-checks).
