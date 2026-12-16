//! Owns loaded resources and resolves typed handles to temporary borrows.

mod mesh;
mod shader;

use std::any::{Any, TypeId};
use std::collections::{HashMap, hash_map::Entry};
use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) use self::mesh::MeshResource;
pub use self::shader::{ShaderDecodeError, ShaderSource};
use crate::vfs::Vfs;

// Unique across managers so a handle from a dropped manager stays invalid.
static NEXT_RESOURCE_ID: AtomicU64 = AtomicU64::new(0);

/// A resource that can be decoded from bytes read through the VFS.
pub trait Resource: Send + Sync + Sized + 'static {
    type Error: Error + Send + Sync + 'static;

    /// Decodes an owned asset buffer into the value the manager will store.
    fn from_bytes(bytes: Vec<u8>) -> Result<Self, Self::Error>;
}

impl Resource for Vec<u8> {
    type Error = std::convert::Infallible;

    fn from_bytes(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        Ok(bytes)
    }
}

/// Identifies a loaded resource in the manager that loaded it.
///
/// Copying a handle does not extend the resource's lifetime. Unloading the
/// resource or dropping the manager invalidates every copy of its handle.
pub struct ResourceHandle<T: Resource> {
    id: u64,
    // Keep the handle tied to the exact type used to index the cache.
    resource_type: PhantomData<fn(T) -> T>,
}

impl<T: Resource> Copy for ResourceHandle<T> {}

impl<T: Resource> Clone for ResourceHandle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Resource> fmt::Debug for ResourceHandle<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ResourceHandle")
            .field(&self.id)
            .finish()
    }
}

impl<T: Resource> PartialEq for ResourceHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: Resource> Eq for ResourceHandle<T> {}

impl<T: Resource> Hash for ResourceHandle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// A failure to read, decode, or assign a handle to an asset.
#[derive(Debug)]
pub enum ResourceLoadError<E> {
    Read { path: String, source: io::Error },
    Decode { path: String, source: E },
    HandleIdsExhausted,
}

impl<E: fmt::Display> fmt::Display for ResourceLoadError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(formatter, "Could not read asset {path:?}: {source}")
            }
            Self::Decode { path, source } => {
                write!(formatter, "Could not decode asset {path:?}: {source}")
            }
            Self::HandleIdsExhausted => {
                formatter.write_str("Resource handle identifiers exhausted")
            }
        }
    }
}

impl<E: Error + 'static> Error for ResourceLoadError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Decode { source, .. } => Some(source),
            Self::HandleIdsExhausted => None,
        }
    }
}

/// Owns the VFS and keeps resources loaded until explicit unload or drop.
#[derive(Default)]
pub struct ResourceManager {
    vfs: Vfs,
    paths: HashMap<TypeId, HashMap<String, u64>>,
    loaded: HashMap<u64, LoadedResource>,
}

struct LoadedResource {
    path: String,
    value: Box<dyn Any + Send + Sync>,
}

impl ResourceManager {
    /// Creates a manager with an empty asset namespace and cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides read access to the asset namespace.
    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Provides exclusive access to configure asset mounts.
    ///
    /// Mount changes affect subsequent cache misses. Loaded resources retain
    /// their values until unloaded.
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        &mut self.vfs
    }

    /// Loads a resource synchronously, reusing a handle for the same type and
    /// exact logical path when already loaded.
    ///
    /// Read and decode errors leave the cache untouched. Load `Vec<u8>` to
    /// keep the raw bytes as the resource.
    pub fn load<T: Resource>(
        &mut self,
        path: &str,
    ) -> Result<ResourceHandle<T>, ResourceLoadError<T::Error>> {
        let resource_type = TypeId::of::<T>();
        if let Some(&id) = self
            .paths
            .get(&resource_type)
            .and_then(|paths| paths.get(path))
        {
            return Ok(ResourceHandle {
                id,
                resource_type: PhantomData,
            });
        }

        let bytes = self
            .vfs
            .read(path)
            .map_err(|source| ResourceLoadError::Read {
                path: path.to_owned(),
                source,
            })?;
        let value = T::from_bytes(bytes).map_err(|source| ResourceLoadError::Decode {
            path: path.to_owned(),
            source,
        })?;
        let id = NEXT_RESOURCE_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| ResourceLoadError::HandleIdsExhausted)?;

        self.paths
            .entry(resource_type)
            .or_default()
            .insert(path.to_owned(), id);
        self.loaded.insert(
            id,
            LoadedResource {
                path: path.to_owned(),
                value: Box::new(value),
            },
        );

        Ok(ResourceHandle {
            id,
            resource_type: PhantomData,
        })
    }

    /// Borrows a loaded resource. Returns `None` for an invalid handle or a
    /// handle from another manager.
    pub fn get<T: Resource>(&self, handle: ResourceHandle<T>) -> Option<&T> {
        self.loaded.get(&handle.id)?.value.downcast_ref()
    }

    pub(crate) fn get_mut<T: Resource>(&mut self, handle: ResourceHandle<T>) -> Option<&mut T> {
        self.loaded.get_mut(&handle.id)?.value.downcast_mut()
    }

    /// Releases the resource and invalidates its handle. Returns `false` if
    /// the handle is invalid or belongs to another manager.
    pub fn unload<T: Resource>(&mut self, handle: ResourceHandle<T>) -> bool {
        let Some(resource) = self.loaded.remove(&handle.id) else {
            return false;
        };

        if let Entry::Occupied(mut paths) = self.paths.entry(TypeId::of::<T>()) {
            paths.get_mut().remove(&resource.path);
            if paths.get().is_empty() {
                paths.remove();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;
    use std::string::FromUtf8Error;

    use super::{Resource, ResourceLoadError, ResourceManager};
    use crate::test_support::TestDirectory;

    struct TextResource(String);

    impl Resource for TextResource {
        type Error = FromUtf8Error;

        fn from_bytes(bytes: Vec<u8>) -> Result<Self, Self::Error> {
            String::from_utf8(bytes).map(Self)
        }
    }

    #[test]
    fn caches_each_resource_type_for_the_same_logical_path() {
        let directory = TestDirectory::new();
        let path = "asset.txt";
        let file = directory.path().join(path);
        let mut manager = ResourceManager::new();
        manager.vfs_mut().mount_directory(directory.path()).unwrap();

        fs::write(&file, b"original").unwrap();
        let raw = manager.load::<Vec<u8>>(path).unwrap();

        fs::write(&file, b"updated").unwrap();
        let text = manager.load::<TextResource>(path).unwrap();

        assert_eq!(manager.load::<Vec<u8>>(path).unwrap(), raw);
        assert_eq!(manager.load::<TextResource>(path).unwrap(), text);
        assert_eq!(manager.get(raw).unwrap().as_slice(), b"original");
        assert_eq!(manager.get(text).unwrap().0, "updated");
    }

    #[test]
    fn unload_invalidates_the_handle_and_reload_reads_updated_bytes() {
        let directory = TestDirectory::new();
        let path = "asset.txt";
        let file = directory.path().join(path);
        let mut manager = ResourceManager::new();
        manager.vfs_mut().mount_directory(directory.path()).unwrap();

        fs::write(&file, b"original").unwrap();
        let original = manager.load::<Vec<u8>>(path).unwrap();
        assert!(manager.unload(original));
        assert!(manager.get(original).is_none());

        fs::write(&file, b"updated").unwrap();
        let updated = manager.load::<Vec<u8>>(path).unwrap();
        assert_ne!(original, updated);
        assert!(manager.get(original).is_none());
        assert_eq!(manager.get(updated).unwrap().as_slice(), b"updated");
    }

    #[test]
    fn retries_the_same_path_after_read_and_decode_failures() {
        let directory = TestDirectory::new();
        let path = "asset.txt";
        let file = directory.path().join(path);
        let mut manager = ResourceManager::new();
        manager.vfs_mut().mount_directory(directory.path()).unwrap();

        let read_error = manager.load::<TextResource>(path).unwrap_err();
        assert!(
            matches!(
                &read_error,
                ResourceLoadError::Read { path: failed_path, source }
                    if failed_path == path && source.kind() == ErrorKind::NotFound
            ),
            "{read_error:?}"
        );

        fs::write(&file, [0xff]).unwrap();
        let decode_error = manager.load::<TextResource>(path).unwrap_err();
        assert!(
            matches!(
                &decode_error,
                ResourceLoadError::Decode { path: failed_path, .. } if failed_path == path
            ),
            "{decode_error:?}"
        );

        fs::write(&file, b"valid text").unwrap();
        let handle = manager.load::<TextResource>(path).unwrap();
        assert_eq!(manager.get(handle).unwrap().0, "valid text");
    }
}
