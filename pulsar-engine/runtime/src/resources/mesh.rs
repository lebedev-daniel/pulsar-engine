use std::error::Error;
use std::fmt;

use pulsar_renderer::{GeometryVertex, MeshHandle};
use serde::Deserialize;

use super::Resource;

const SCHEMA_VERSION: u32 = 1;
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_VERTICES: usize = 65_536;
const MAX_INDICES: usize = 196_608;

pub(crate) enum MeshResource {
    Decoded {
        vertices: Vec<GeometryVertex>,
        indices: Vec<u32>,
    },
    Resident(MeshHandle),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshFile {
    schema_version: u32,
    vertices: Vec<MeshVertex>,
    indices: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshVertex {
    position: [f32; 3],
    color: [f32; 3],
}

impl Resource for MeshResource {
    type Error = MeshDecodeError;

    fn from_bytes(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(MeshDecodeError::FileTooLarge(bytes.len()));
        }

        let file: MeshFile =
            serde_json::from_slice(&bytes).map_err(MeshDecodeError::InvalidJson)?;
        if file.schema_version != SCHEMA_VERSION {
            return Err(MeshDecodeError::UnsupportedVersion(file.schema_version));
        }
        let vertex_count = file.vertices.len();
        if vertex_count == 0 || vertex_count > MAX_VERTICES {
            return Err(MeshDecodeError::InvalidVertexCount(vertex_count));
        }
        let index_count = file.indices.len();
        if index_count == 0 || index_count > MAX_INDICES || !index_count.is_multiple_of(3) {
            return Err(MeshDecodeError::InvalidIndexCount(index_count));
        }

        for (index, vertex) in file.vertices.iter().enumerate() {
            if vertex
                .position
                .iter()
                .chain(&vertex.color)
                .any(|value| !value.is_finite())
            {
                return Err(MeshDecodeError::NonFiniteVertex(index));
            }
        }
        if let Some(&index) = file
            .indices
            .iter()
            .find(|&&index| index >= vertex_count as u32)
        {
            return Err(MeshDecodeError::IndexOutOfBounds {
                index,
                vertex_count,
            });
        }

        let vertices = file
            .vertices
            .into_iter()
            .map(|vertex| GeometryVertex {
                position: vertex.position,
                color: vertex.color,
            })
            .collect();
        Ok(Self::Decoded {
            vertices,
            indices: file.indices,
        })
    }
}

#[derive(Debug)]
pub(crate) enum MeshDecodeError {
    FileTooLarge(usize),
    InvalidJson(serde_json::Error),
    UnsupportedVersion(u32),
    InvalidVertexCount(usize),
    InvalidIndexCount(usize),
    NonFiniteVertex(usize),
    IndexOutOfBounds { index: u32, vertex_count: usize },
}

impl fmt::Display for MeshDecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileTooLarge(size) => write!(
                formatter,
                "Mesh file contains {size} bytes, exceeding the {MAX_FILE_BYTES}-byte limit"
            ),
            Self::InvalidJson(error) => write!(formatter, "Invalid mesh JSON ({error})"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "Unsupported mesh schema version {version}")
            }
            Self::InvalidVertexCount(count) => write!(
                formatter,
                "Mesh must contain 1 to {MAX_VERTICES} vertices (found {count})"
            ),
            Self::InvalidIndexCount(count) => write!(
                formatter,
                "Mesh must contain 3 to {MAX_INDICES} indices in complete triangles (found {count})"
            ),
            Self::NonFiniteVertex(index) => {
                write!(formatter, "Mesh vertex {index} contains a non-finite value")
            }
            Self::IndexOutOfBounds {
                index,
                vertex_count,
            } => write!(
                formatter,
                "Mesh index {index} is out of bounds for {vertex_count} vertices"
            ),
        }
    }
}

impl Error for MeshDecodeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidJson(error) => Some(error),
            _ => None,
        }
    }
}
