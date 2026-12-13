# Rust coding standards

Use idiomatic Rust and make ownership visible in types and function signatures.
A reader should be able to tell who owns a resource, who may mutate it, and
when it can be released.

## Ownership and access

- Give each resource a clear owner. Move a value when responsibility for it
  changes hands. Borrow it when the caller retains ownership.
- Use `&T` for temporary reads and `&mut T` for exclusive access. Keep borrows
  as short as the operation allows.
- Prefer `&str` for reading text and `&[T]` for reading a sequence. Accept
  `String` or `Vec<T>` by value when the receiver needs to keep the allocation.
- Use lightweight handles or identifiers for relationships that outlive a
  single operation. Resolve a scene entity's generational handle through its
  owner and handle a missing entity explicitly.

For example, a search by name can borrow the query as `&str`. An entity that
keeps its own name can take a `String` and move it into its state. Storing a
borrow of a temporary input buffer would tie the entity's lifetime to the
buffer. An owned name is appropriate in that case.

## Patterns that require justification

Treat the following as major design concerns. When the borrow checker exposes
conflicting access, first reconsider the owner, narrow the borrowed data, or
separate reads from writes.

| Pattern | What to consider |
| --- | --- |
| Unnecessary shared ownership | Identify the owner responsible for cleanup. Other users can borrow the resource or keep a handle. |
| Excessive `Arc` use | Check whether multiple owners actually need to keep the value alive across threads. Atomic reference counting has a cost. |
| Unnecessary interior mutability, including `RefCell` | Prefer explicit mutable access. Conflicting `RefCell` borrows can fail at runtime. |
| Excessive `Mutex` use | Check whether the state can have one writer or be partitioned. Contended locks can stall work. |
| Self-referential structures | Prefer indices, ranges, or handles for links into owned storage. Consider how moves and reallocations affect validity. |
| Repeated `.clone()` calls to resolve borrow conflicts | Check whether a move or shorter borrow would work. Copy data when an independent value is needed and the cost is understood. |

These patterns can be justified by concrete requirements. Explain why simpler
ownership would be insufficient and account for lifetime, allocation, and
synchronization costs. Avoid making lifetimes fragile just to save an allocation.

## Routine checks

Use `cargo fmt --check` to check formatting, `cargo check` to check compilation,
and `cargo clippy --all-targets` for static analysis. These checks do not run
tests and may be used without a testing request.

## Testing policy

Under the [project testing policy](../../AGENTS.md#testing-policy), all AI
coding agents must wait for an explicit request from the human developer to
write, generate, modify, or run tests, including with `cargo test`. Do not
automatically add unit, integration, or end-to-end tests as part of an
implementation task.

Testing frameworks, test-specific dependencies, fixtures, and mocks require
explicit human approval. Agents may recommend a testing strategy and explain
its benefits, but must wait for explicit approval before proceeding.
