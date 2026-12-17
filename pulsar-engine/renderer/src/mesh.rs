use std::sync::atomic::{AtomicU64, Ordering};

use glam::Mat4;

use crate::geometry::AllocationHandle;
use crate::{Gpu, RenderError};

static NEXT_RENDERER_ID: AtomicU64 = AtomicU64::new(0);

/// A mesh-local position and a linear RGB color.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GeometryVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

/// Identifies a live mesh in its Renderer across graphics device replacements.
///
/// Copying the handle does not extend the mesh's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshHandle {
    renderer: u64,
    slot: usize,
    generation: u64,
}

/// Draws an indexed mesh with a mesh-local-to-world model transform.
#[derive(Clone, Copy, Debug)]
pub struct DrawCommand {
    pub mesh: MeshHandle,
    /// Finite matrix mapping mesh-local positions to world space.
    pub model: Mat4,
}

pub(super) struct Meshes {
    renderer: u64,
    slots: Vec<MeshSlot>,
    free_slots: Vec<usize>,
}

struct MeshSlot {
    generation: u64,
    mesh: Option<Mesh>,
}

struct Mesh {
    // Keep source geometry available independently of the current device.
    vertices: Vec<GeometryVertex>,
    indices: Vec<u32>,
    allocation: AllocationHandle,
}

impl Meshes {
    pub(super) fn new() -> Result<Self, RenderError> {
        let renderer = NEXT_RENDERER_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| "Renderer identifiers exhausted")?;
        Ok(Self {
            renderer,
            slots: Vec::new(),
            free_slots: Vec::new(),
        })
    }

    pub(super) fn create(
        &mut self,
        gpu: &mut Gpu,
        vertices: &[GeometryVertex],
        indices: &[u32],
    ) -> Result<MeshHandle, RenderError> {
        if !indices.len().is_multiple_of(3) {
            return Err("Triangle meshes require an index count divisible by three".into());
        }
        if vertices
            .iter()
            .flat_map(|vertex| vertex.position.iter().chain(&vertex.color))
            .any(|value| !value.is_finite())
        {
            return Err("Mesh positions and colors must be finite".into());
        }

        if self.free_slots.is_empty() {
            self.slots.try_reserve(1)?;
        }
        let allocation =
            gpu.geometry
                .allocate_and_upload(&gpu.device, &gpu.queue, vertices, indices)?;

        let mut stored_vertices = Vec::new();
        let mut stored_indices = Vec::new();
        if let Err(error) = stored_vertices
            .try_reserve_exact(vertices.len())
            .and_then(|()| stored_indices.try_reserve_exact(indices.len()))
        {
            gpu.geometry.release(&gpu.queue, allocation);
            return Err(error.into());
        }
        stored_vertices.extend_from_slice(vertices);
        stored_indices.extend_from_slice(indices);
        let mesh = Mesh {
            vertices: stored_vertices,
            indices: stored_indices,
            allocation,
        };
        let slot = if let Some(slot) = self.free_slots.pop() {
            self.slots[slot].mesh = Some(mesh);
            slot
        } else {
            let slot = self.slots.len();
            self.slots.push(MeshSlot {
                generation: 0,
                mesh: Some(mesh),
            });
            slot
        };
        Ok(MeshHandle {
            renderer: self.renderer,
            slot,
            generation: self.slots[slot].generation,
        })
    }

    pub(super) fn allocation(&self, handle: MeshHandle) -> Option<AllocationHandle> {
        let slot = self.slots.get(handle.slot)?;
        if handle.renderer != self.renderer || handle.generation != slot.generation {
            return None;
        }
        Some(slot.mesh.as_ref()?.allocation)
    }

    pub(super) fn release(&mut self, gpu: &mut Gpu, handle: MeshHandle) -> bool {
        let Some(allocation) = self.allocation(handle) else {
            return false;
        };
        gpu.geometry.release(&gpu.queue, allocation);
        let slot = &mut self.slots[handle.slot];
        slot.mesh = None;
        if let Some(next_generation) = slot.generation.checked_add(1) {
            slot.generation = next_generation;
            self.free_slots.push(handle.slot);
        }
        true
    }

    /// Uploads into a candidate device and commits only after every upload succeeds.
    pub(super) fn restore(&mut self, gpu: &mut Gpu) -> Result<(), RenderError> {
        let mut allocations = Vec::new();
        for mesh in self.slots.iter().filter_map(|slot| slot.mesh.as_ref()) {
            allocations.try_reserve(1)?;
            allocations.push(gpu.geometry.allocate_and_upload(
                &gpu.device,
                &gpu.queue,
                &mesh.vertices,
                &mesh.indices,
            )?);
        }
        if !allocations.is_empty() {
            gpu.queue
                .submit([])
                .ok_or("Could not submit restored mesh uploads")?;
        }
        gpu.check_error()?;
        let live_meshes = self.slots.iter_mut().filter_map(|slot| slot.mesh.as_mut());
        for (mesh, allocation) in live_meshes.zip(allocations) {
            mesh.allocation = allocation;
        }
        Ok(())
    }
}
