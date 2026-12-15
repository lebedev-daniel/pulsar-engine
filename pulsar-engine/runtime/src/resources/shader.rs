use std::error::Error;
use std::fmt;
use std::str::Utf8Error;

use naga::front::wgsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};

use super::Resource;

/// WGSL source that has passed parsing and device-independent validation.
///
/// Load it by logical path through [`super::ResourceManager::load`]. The
/// renderer checks device features and pipeline compatibility when it uses
/// the source.
#[derive(Debug)]
pub struct ShaderSource {
    source: String,
}

impl ShaderSource {
    /// Borrows the original WGSL text for as long as the resource is borrowed.
    pub fn as_str(&self) -> &str {
        &self.source
    }
}

impl Resource for ShaderSource {
    type Error = ShaderDecodeError;

    fn from_bytes(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        let source = String::from_utf8(bytes)
            .map_err(|error| ShaderDecodeError::InvalidUtf8(error.utf8_error()))?;
        let module = wgsl::parse_str(&source)
            .map_err(|error| ShaderDecodeError::Parse(error.emit_to_string(&source)))?;

        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|error| ShaderDecodeError::Validation(error.emit_to_string(&source)))?;

        Ok(Self { source })
    }
}

/// A failure to decode or validate a WGSL shader asset.
#[derive(Debug)]
pub enum ShaderDecodeError {
    /// The source bytes are not valid UTF-8.
    InvalidUtf8(Utf8Error),
    /// The WGSL parser rejected the source and produced a diagnostic.
    Parse(String),
    /// Semantic validation failed and produced a diagnostic.
    Validation(String),
}

impl fmt::Display for ShaderDecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(error) => write!(formatter, "Invalid WGSL encoding ({error})"),
            Self::Parse(diagnostic) => {
                write!(formatter, "Could not parse WGSL\n{}", diagnostic.trim_end())
            }
            Self::Validation(diagnostic) => {
                write!(formatter, "Invalid WGSL module\n{}", diagnostic.trim_end())
            }
        }
    }
}

impl Error for ShaderDecodeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidUtf8(error) => Some(error),
            _ => None,
        }
    }
}
