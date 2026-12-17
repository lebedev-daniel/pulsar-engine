# Resource management and the Virtual File System

## Virtual File System

Game content is data, separate from the Game Module's executable logic.
All game content access by the game, Runtime subsystems, and standalone tools
goes through the engine's Virtual File System (VFS). Resource management
uses the VFS to resolve a single logical asset namespace across storage
backends. The VFS knows where the bytes reside. Resource loaders know how
to interpret them.

| Backend | Storage | Intended use |
| --- | --- | --- |
| Loose assets | Individual files on the filesystem | Development, authoring, debugging, and rapid iteration |
| Asset packages | Archived collections of assets | Future distribution and production builds |

Both backends can coexist. For example, a map can refer to
`audio/doors/open.ogg` throughout development and distribution. Moving the
sound into a package leaves the map, game code, audio subsystem, and sound
loader unchanged. Additional backends should fit behind the same VFS interface.

The Runtime's resource manager owns a read-only VFS that starts with no
mounts. During startup, the Runtime mounts `content/` under the supplied
[application root](application-layout-and-cli.md#application-layout).
Standalone tools can create their own resource manager or VFS without
creating a Runtime. Each loose asset mount maps an existing directory to
the root of the same logical namespace. The VFS searches the most recently
mounted directory first and uses the first match. Only a filesystem
`NotFound` error allows the search to continue. Other errors, including a
match for a directory or a special file, stop the lookup.

Logical asset paths use `/` between nonempty relative components. Dot and
parent components, backslashes, colons, and null characters are invalid.
Filename matching follows the filesystem's case rules. The VFS checks that
the resolved file is inside its mount before reading it into an owned byte
buffer. Mounts are intended for trusted local content because resolution and
reading are separate filesystem operations.

## Loaded resources

The resource manager reads assets synchronously through the VFS. Each
resource type defines how to decode the owned byte buffer. Raw bytes can
also be loaded directly. The manager stores one loaded value per exact
logical path and resource type. A repeated load returns the same typed
handle while that value is loaded. A read or decode failure leaves the
cache unchanged and can be retried.

Callers resolve a handle through its manager to borrow the resource.
Handles can be copied without extending the resource's lifetime. Explicit
unload releases the resource and invalidates its handles. Dropping the
manager releases all of its resources. A new mount or file edit affects
the next cache miss. To reread a cached asset, unload it and load it again.

## Mesh assets and Runtime claims

The Runtime loads meshes synchronously by logical asset path. The initial
format is JSON with `schema_version` set to the integer `1`. A `vertices`
array contains vertex records with `position` and `color`, each an array of
three finite numbers represented as `f32`. Colors use linear RGB. An
`indices` array contains zero-based `u32` vertex indices in triangle-list
order. Each mesh contains at least one vertex and one complete triangle.
The decoder checks index bounds and enforces limits of 8 MiB of JSON,
65,536 vertices, and 196,608 indices per mesh. The byte limit applies to
the owned buffer returned by the VFS, before JSON decoding.

A successful `EngineRuntime::load_mesh` acquires one claim. Loads for the
same exact path share a cached resource and a Renderer mesh handle.
After the first upload the cache keeps the handle, and the Renderer keeps
the geometry for device recovery. A read, decode, or upload failure leaves
the path available for retry. The caller releases one claim for each
successful load. Copying a handle adds no claim. The last release unloads
the cached value and releases the Renderer mesh between frames.

The [Host](host-and-game-module.md#module-mesh-claims) manages the Game
Module's claims on top of the Runtime. The
[Renderer](rendering.md#gpu-geometry-storage) owns GPU allocations and
their retirement. The triangle example uses `Services::load_mesh` to load
`meshes/triangle.json` from staged content through the same resource path
as native callers.

## Decisions requiring human approval

Choose the package format, compression strategy, indexing mechanism, and
how package mounts interact with loose asset mounts, including precedence
across backends, under the
[project approval workflow](../../AGENTS.md#obtain-explicit-approval).
