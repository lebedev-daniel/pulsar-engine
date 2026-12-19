# Rendering

The Renderer owns culling, batching, render passes, and graphics device
state. Its scene representation is independent of the Gameplay World.
The Runtime and standalone tools supply frame data through native Rust
interfaces.

## Primary pipeline

The rendering subsystem must use Forward+ Rendering as its primary pipeline.
The current implementation uses conventional Forward Rendering as a
temporary step toward Forward+.

Deferred Rendering must not serve as the primary pipeline. Do not introduce
traditional deferred shading or require a full G-buffer. Auxiliary passes
and intermediate buffers are permitted when they have a technical
justification and remain compatible with Forward+.

## Views and scene draws

The Runtime supplies an optional `RenderView` and a borrowed slice of scene
draws to the Renderer. GameRules selects the game's view. Standalone tools
can supply views from their own viewports through the native Runtime
interface. The Renderer reuses the frame snapshot across passes and retries.
See [frame handoff](host-and-game-module.md#frame-handoff) for the Host's
ownership of gameplay frame data.

`RenderView` and `Projection` are shared native Rust values. The SDK and
Renderer use them through the optional `pulsar-api` `render-view` feature, which
depends only on `glam`. View data crossing the Game Module boundary uses
the [versioned C ABI](host-and-game-module.md#engine-api-and-module-compatibility).

A `RenderView` contains a world-space origin, quaternion orientation, and
perspective or orthographic projection. Perspective uses a
vertical field of view in radians. Orthographic uses a vertical extent in
world units. Both specify near and far planes. The engine uses right-handed
Z-up coordinates with +X forward, -Y right, and +Z up. Identity orientation
looks along +X with +Z up.

The Renderer validates the view, derives the aspect ratio from the actual
viewport, and converts the pose to view space and the projection to wgpu's
[0, 1] depth range. Each scene draw identifies an indexed mesh by its Renderer
handle and supplies a finite, column-major mesh-local-to-world model matrix.

The Renderer skips scene draws when the view is absent or invalid. Invalid
views produce a diagnostic. When presentation is available, the Renderer
still clears the surface and presents the frame.

## Current render path

The Renderer uses `wgpu` and `raw-window-handle`, accepts `glam` model
matrices, and uses `pollster` to wait for adapter and device requests during
native initialization.

The forward pass draws meshes from the Paged Mega Buffer in submission
order. It uses model matrices from an instance-rate vertex buffer and a
separate view-projection uniform. The mesh pipeline owns the uniform and
bind group and recreates them with its other device resources. The Renderer
creates meshes from borrowed positions, linear RGB colors, and mesh-local
indices.

When drawing meshes, the forward pass clears its `Depth32Float` attachment
to `1.0` and uses `LessEqual` depth testing with writes enabled. Nearer
fragments occlude farther ones, and later draws win at equal depth. The pass
discards the depth contents after use. The Renderer reuses the attachment
while the acquired surface texture dimensions and graphics device match.

At initialization the Renderer requests `shaders/triangle.wgsl`. The
Runtime loads it as a `ShaderSource` through the
[resource manager](resources-and-vfs.md#loaded-resources). The Renderer
retains the validated WGSL text for device recovery. The graphics pipeline
is reused while the device and surface format stay the same.

## Surface and device recovery

A size change invalidates the surface configuration. Zero-sized and occluded
windows skip drawing. Rendering reconfigures an outdated surface and recreates
a lost surface after releasing the old one. The Renderer passes an owned
window-handle reference to safe surface creation and keeps a provider for
recreation. It replaces the device and its resources when the device is
lost or its adapter cannot present to the new surface. The Renderer retains
one CPU copy of each live mesh and uploads those meshes to the candidate
device before switching their allocations to the replacement. The Renderer
handles remain valid throughout recovery.
See the [native application lifecycle](host-and-game-module.md#native-application-lifecycle)
for platform handles and release order.

## GPU geometry storage

The rendering subsystem must use a Paged Mega Buffer architecture as its
primary approach to GPU geometry storage and keep it compatible with Forward+.
The renderer manages expandable pools of independently allocated GPU buffer
pages. Each page supports suballocation and reuse of memory regions for
compatible geometry. The design may use independent vertex and index buffer
pages or paired geometry pages. Separate pools may serve different vertex
layouts, index formats, usage requirements, or update frequencies when
technically justified.

The renderer must be able to add pages while existing geometry retains its
physical location. It must support reclaiming unused pages once their
resources are no longer referenced and the GPU has finished using them. The
design must account for GPU buffer size limits, alignment, fragmentation,
oversized allocations, resource lifetimes, and GPU synchronization.

Meshes use stable generational handles independent of their physical GPU
memory locations. A Renderer handle identifies a live slot in its owning
Renderer. The slot resolves to a private allocation handle for the current
device. The Geometry Store tracks page identifiers, offsets, ranges, and
allocation sizes. Callers release meshes between frame calls. Release
invalidates the Renderer handle immediately and retires its GPU regions
after submitted work completes. The Renderer exclusively owns and manages
these allocations and keeps allocation details and `wgpu` types internal.

[Resource management](resources-and-vfs.md#mesh-assets-and-runtime-claims)
owns loaded asset lifetimes and provides asset handles.

GPU buffer pages are independent of spatial world partitions and streaming
chunks. Multiple world regions can reuse the same geometry allocations. The
renderer must support grouping draw commands by compatible buffer pages,
pipelines, and materials. The architecture must accommodate future resource
streaming, instancing, batching, indirect drawing, and GPU-driven rendering.

## Decisions requiring human approval

- **Rendering architecture** — Replacing or fundamentally changing the
  [Forward+ pipeline](#primary-pipeline) requires explicit human approval.
  The proposal must provide a detailed technical rationale, describe the
  alternatives, and compare their trade-offs.
- **GPU geometry allocation** — Review the
  [Paged Mega Buffer design](#gpu-geometry-storage), including page sizes,
  allocation algorithms, growth policies, reclamation strategies,
  defragmentation, and concrete memory layouts. These choices require
  explicit human approval before implementation.

Follow the [project approval workflow](../../AGENTS.md#obtain-explicit-approval).
