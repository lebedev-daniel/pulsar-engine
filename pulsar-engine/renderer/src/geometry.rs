//! Owns the GPU pages for indexed geometry and reclaims regions after GPU use.

use std::mem;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

use crate::RenderError;

// Store IDs keep handles from resolving against a replacement graphics device.
static NEXT_STORE_ID: AtomicU64 = AtomicU64::new(0);

const REGULAR_VERTEX_BYTES: u64 = 16 * 1024 * 1024;
const REGULAR_INDEX_BYTES: u64 = 8 * 1024 * 1024;

/// A clip-space position and a linear RGB color.
pub(super) type GeometryVertex = [f32; 5];

/// Identifies a mesh in its owning store without extending its lifetime.
#[derive(Clone, Copy)]
pub(super) struct MeshHandle {
    store: u64,
    slot: usize,
    generation: u64,
}

pub(super) struct MeshBuffers<'a> {
    pub(super) vertices: wgpu::BufferSlice<'a>,
    pub(super) indices: wgpu::BufferSlice<'a>,
    pub(super) index_format: wgpu::IndexFormat,
    pub(super) index_count: u32,
}

/// Stores meshes with the current vertex layout and mesh-local `u32` indices.
/// All geometry work uses the renderer's device and queue. Recorded draws
/// must be submitted or discarded before releasing a mesh they reference.
pub(super) struct GeometryStore {
    id: u64,
    max_buffer_size: u64,
    regular_sizes: BufferSizes,
    pages: Vec<Option<GeometryPage>>,
    slots: Vec<MeshSlot>,
    free_slots: Vec<usize>,
    pending_retirements: Vec<MeshAllocation>,
    report_completed: mpsc::Sender<Vec<MeshAllocation>>,
    completed: mpsc::Receiver<Vec<MeshAllocation>>,
}

impl GeometryStore {
    pub(super) fn new(device: &wgpu::Device) -> Result<Self, RenderError> {
        let limits = device.limits();
        if size_of::<GeometryVertex>() > limits.max_vertex_buffer_array_stride as usize {
            return Err("The graphics device cannot support the geometry vertex stride".into());
        }
        let max_buffer_size =
            limits.max_buffer_size - limits.max_buffer_size % wgpu::COPY_BUFFER_ALIGNMENT;
        let id = NEXT_STORE_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| "Geometry store identifiers exhausted")?;
        let (report_completed, completed) = mpsc::channel();

        Ok(Self {
            id,
            max_buffer_size,
            regular_sizes: BufferSizes {
                vertices: REGULAR_VERTEX_BYTES.min(max_buffer_size),
                indices: REGULAR_INDEX_BYTES.min(max_buffer_size),
            },
            pages: Vec::new(),
            slots: Vec::new(),
            free_slots: Vec::new(),
            pending_retirements: Vec::new(),
            report_completed,
            completed,
        })
    }

    /// Reserves and uploads both streams before returning a live mesh handle.
    pub(super) fn allocate_and_upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[GeometryVertex],
        indices: &[u32],
    ) -> Result<MeshHandle, RenderError> {
        if vertices.is_empty() || indices.is_empty() {
            return Err("Indexed geometry requires vertices and indices".into());
        }
        let vertex_count = u32::try_from(vertices.len())?;
        let index_count = u32::try_from(indices.len())?;
        if let Some(&index) = indices.iter().find(|&&index| index >= vertex_count) {
            return Err(format!(
                "Geometry index {index} is out of bounds for {vertex_count} vertices"
            )
            .into());
        }

        // Both element sizes are multiples of the four-byte copy alignment.
        let sizes = BufferSizes {
            vertices: u64::try_from(size_of_val(vertices))?,
            indices: u64::try_from(size_of_val(indices))?,
        };
        if sizes.vertices > self.max_buffer_size || sizes.indices > self.max_buffer_size {
            return Err(format!(
                "Geometry needs {} vertex bytes and {} index bytes, exceeding the device buffer limit of {} bytes",
                sizes.vertices, sizes.indices, self.max_buffer_size,
            )
            .into());
        }

        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size_of_val(vertices).max(size_of_val(indices)))?;
        device.poll(wgpu::PollType::Poll)?;
        self.collect_completed();
        let allocation = self.allocate(device, sizes, index_count)?;
        let handle = self.insert(allocation);
        let allocation = self
            .allocation(handle)
            .expect("A newly inserted mesh handle must resolve");
        let page = self.pages[allocation.page]
            .as_ref()
            .expect("A live mesh has a geometry page");

        let uploaded = geometry_operation(device, || {
            bytes.extend(
                vertices
                    .as_flattened()
                    .iter()
                    .flat_map(|value| value.to_ne_bytes()),
            );
            queue.write_buffer(&page.vertices.buffer, allocation.vertices.start, &bytes);

            bytes.clear();
            bytes.extend(indices.iter().flat_map(|index| index.to_ne_bytes()));
            queue.write_buffer(&page.indices.buffer, allocation.indices.start, &bytes);
        });
        if let Err(error) = uploaded {
            self.release(queue, handle);
            return Err(error);
        }
        Ok(handle)
    }

    pub(super) fn resolve(&self, handle: MeshHandle) -> Option<MeshBuffers<'_>> {
        let allocation = self.allocation(handle)?;
        let page = self.pages[allocation.page].as_ref()?;
        Some(MeshBuffers {
            vertices: page.vertices.buffer.slice(allocation.vertices.clone()),
            indices: page.indices.buffer.slice(allocation.indices.clone()),
            index_format: wgpu::IndexFormat::Uint32,
            index_count: allocation.index_count,
        })
    }

    /// Invalidates the handle and queues its regions for reclamation.
    /// Returns whether the handle identified a live mesh in this store.
    pub(super) fn release(&mut self, queue: &wgpu::Queue, handle: MeshHandle) -> bool {
        if self.allocation(handle).is_none() {
            return false;
        }
        let slot = &mut self.slots[handle.slot];
        let allocation = slot
            .allocation
            .take()
            .expect("A live mesh has an allocation");
        if let Some(next_generation) = slot.generation.checked_add(1) {
            slot.generation = next_generation;
            self.free_slots.push(handle.slot);
        }
        self.pending_retirements.push(allocation);

        // Include pending uploads even if the mesh was released before its first draw.
        if queue.submit([]).is_some() {
            self.on_submitted(queue);
        }
        true
    }

    /// Call after a successful submission so all pending writes are covered.
    pub(super) fn on_submitted(&mut self, queue: &wgpu::Queue) {
        if self.pending_retirements.is_empty() {
            return;
        }
        let retired = mem::take(&mut self.pending_retirements);
        let report_completed = self.report_completed.clone();
        queue.on_submitted_work_done(move || {
            let _ = report_completed.send(retired);
        });
    }

    pub(super) fn collect_completed(&mut self) {
        while let Ok(retired) = self.completed.try_recv() {
            for allocation in retired {
                let page_slot = &mut self.pages[allocation.page];
                let page = page_slot
                    .as_mut()
                    .expect("A retiring mesh has a geometry page");
                page.allocations -= 1;
                if page.allocations == 0 {
                    *page_slot = None;
                } else {
                    page.vertices.release(allocation.vertices);
                    page.indices.release(allocation.indices);
                }
            }
        }
    }

    fn allocate(
        &mut self,
        device: &wgpu::Device,
        sizes: BufferSizes,
        index_count: u32,
    ) -> Result<MeshAllocation, RenderError> {
        let dedicated = sizes.vertices > self.regular_sizes.vertices
            || sizes.indices > self.regular_sizes.indices;
        if !dedicated {
            for (id, page) in self.pages.iter_mut().enumerate() {
                if let Some(page) = page.as_mut().filter(|page| !page.dedicated)
                    && let Some(allocation) = page.allocate(id, sizes, index_count)
                {
                    return Ok(allocation);
                }
            }
        }

        let page_sizes = if dedicated { sizes } else { self.regular_sizes };
        let mut page =
            geometry_operation(device, || GeometryPage::new(device, page_sizes, dedicated))?;
        let id = self
            .pages
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.pages.len());
        let allocation = page
            .allocate(id, sizes, index_count)
            .expect("A new geometry page fits its first allocation");
        if id == self.pages.len() {
            self.pages.push(Some(page));
        } else {
            self.pages[id] = Some(page);
        }
        Ok(allocation)
    }

    fn allocation(&self, handle: MeshHandle) -> Option<&MeshAllocation> {
        if handle.store != self.id {
            return None;
        }
        let slot = self.slots.get(handle.slot)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.allocation.as_ref()
    }

    fn insert(&mut self, allocation: MeshAllocation) -> MeshHandle {
        let slot = if let Some(slot) = self.free_slots.pop() {
            self.slots[slot].allocation = Some(allocation);
            slot
        } else {
            let slot = self.slots.len();
            self.slots.push(MeshSlot {
                generation: 0,
                allocation: Some(allocation),
            });
            slot
        };
        MeshHandle {
            store: self.id,
            slot,
            generation: self.slots[slot].generation,
        }
    }
}

#[derive(Clone, Copy)]
struct BufferSizes {
    vertices: u64,
    indices: u64,
}

struct MeshSlot {
    generation: u64,
    allocation: Option<MeshAllocation>,
}

struct MeshAllocation {
    page: usize,
    vertices: Range<u64>,
    indices: Range<u64>,
    index_count: u32,
}

struct GeometryPage {
    vertices: PageBuffer,
    indices: PageBuffer,
    // Both live meshes and regions awaiting GPU completion keep the page occupied.
    allocations: usize,
    dedicated: bool,
}

impl GeometryPage {
    fn new(device: &wgpu::Device, sizes: BufferSizes, dedicated: bool) -> Self {
        Self {
            vertices: PageBuffer::new(
                device,
                "Geometry vertex page",
                sizes.vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: PageBuffer::new(
                device,
                "Geometry index page",
                sizes.indices,
                wgpu::BufferUsages::INDEX,
            ),
            allocations: 0,
            dedicated,
        }
    }

    fn allocate(
        &mut self,
        id: usize,
        sizes: BufferSizes,
        index_count: u32,
    ) -> Option<MeshAllocation> {
        let vertex_slot = self.vertices.find_space(sizes.vertices)?;
        let index_slot = self.indices.find_space(sizes.indices)?;

        self.allocations += 1;
        Some(MeshAllocation {
            page: id,
            vertices: self.vertices.allocate(vertex_slot, sizes.vertices),
            indices: self.indices.allocate(index_slot, sizes.indices),
            index_count,
        })
    }
}

struct PageBuffer {
    buffer: wgpu::Buffer,
    free: Vec<Range<u64>>,
}

impl PageBuffer {
    fn new(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            free: std::iter::once(0..size).collect(),
        }
    }

    fn find_space(&self, size: u64) -> Option<usize> {
        self.free
            .iter()
            .position(|range| range.end - range.start >= size)
    }

    fn allocate(&mut self, slot: usize, size: u64) -> Range<u64> {
        let free = &mut self.free[slot];
        let range = free.start..free.start + size;
        if range.end == free.end {
            self.free.remove(slot);
        } else {
            free.start = range.end;
        }
        range
    }

    fn release(&mut self, mut range: Range<u64>) {
        let mut slot = self.free.partition_point(|free| free.start < range.start);
        if slot > 0 && self.free[slot - 1].end == range.start {
            slot -= 1;
            range.start = self.free.remove(slot).start;
        }
        if self
            .free
            .get(slot)
            .is_some_and(|free| free.start == range.end)
        {
            range.end = self.free.remove(slot).end;
        }
        self.free.insert(slot, range);
    }
}

fn geometry_operation<T>(
    device: &wgpu::Device,
    operation: impl FnOnce() -> T,
) -> Result<T, RenderError> {
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let out_of_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = operation();
    let validation_error = pollster::block_on(validation.pop());
    let allocation_error = pollster::block_on(out_of_memory.pop());
    let internal_error = pollster::block_on(internal.pop());
    match validation_error.or(allocation_error).or(internal_error) {
        Some(error) => Err(error.into()),
        None => Ok(result),
    }
}
