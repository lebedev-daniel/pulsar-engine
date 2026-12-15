use std::collections::BTreeMap;
use std::fmt;

use super::EntityId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PropertyKind {
    Bool,
    I32,
    F32,
    String,
    EntityReference,
}

#[derive(Clone, Copy)]
pub enum PropertyDefault {
    Bool(bool),
    I32(i32),
    F32(f32),
    String(&'static str),
    EmptyEntityReference,
}

impl PropertyDefault {
    const fn kind(self) -> PropertyKind {
        match self {
            Self::Bool(_) => PropertyKind::Bool,
            Self::I32(_) => PropertyKind::I32,
            Self::F32(_) => PropertyKind::F32,
            Self::String(_) => PropertyKind::String,
            Self::EmptyEntityReference => PropertyKind::EntityReference,
        }
    }
}

impl From<PropertyDefault> for PropertyValue {
    fn from(default: PropertyDefault) -> Self {
        match default {
            PropertyDefault::Bool(value) => Self::Bool(value),
            PropertyDefault::I32(value) => Self::I32(value),
            PropertyDefault::F32(value) => Self::F32(value),
            PropertyDefault::String(value) => Self::String(value.to_owned()),
            PropertyDefault::EmptyEntityReference => Self::EntityReference(None),
        }
    }
}

/// A decoded property value with any authored reference resolved in its World.
pub enum PropertyValue {
    Bool(bool),
    I32(i32),
    F32(f32),
    String(String),
    EntityReference(Option<EntityId>),
}

pub type PropertyValues = BTreeMap<String, PropertyValue>;

pub struct PropertyDescriptor {
    pub key: &'static str,
    pub kind: PropertyKind,
    pub default: Option<PropertyDefault>,
}

impl PropertyDescriptor {
    pub const fn of<T: PropertyField>(key: &'static str, default: Option<PropertyDefault>) -> Self {
        let default = match default {
            Some(value) => {
                assert!(
                    value.kind() as u8 == T::KIND as u8,
                    "property default literal does not match the field type"
                );
                assert!(
                    !matches!(value, PropertyDefault::F32(value) if !value.is_finite()),
                    "f32 property defaults must be finite"
                );
                Some(value)
            }
            None => T::DEFAULT,
        };
        Self {
            key,
            kind: T::KIND,
            default,
        }
    }

    pub fn take<T: PropertyField>(&self, values: &mut PropertyValues) -> Result<T, PropertyError> {
        let value = match values.remove(self.key) {
            Some(value) => value,
            None => self.default.ok_or(PropertyError::Missing(self.key))?.into(),
        };
        if matches!(value, PropertyValue::F32(value) if !value.is_finite()) {
            return Err(PropertyError::NonFinite(self.key));
        }
        T::decode(value).ok_or(PropertyError::WrongKind(self.key))
    }
}

#[derive(Debug)]
pub enum PropertyError {
    Missing(&'static str),
    WrongKind(&'static str),
    NonFinite(&'static str),
    Unknown(String),
}

impl fmt::Display for PropertyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(key) => write!(formatter, "missing required property `{key}`"),
            Self::WrongKind(key) => write!(formatter, "invalid value kind for property `{key}`"),
            Self::NonFinite(key) => write!(formatter, "property `{key}` must be finite"),
            Self::Unknown(key) => write!(formatter, "unknown property `{key}`"),
        }
    }
}

impl std::error::Error for PropertyError {}

pub fn finish_properties(values: PropertyValues) -> Result<(), PropertyError> {
    match values.into_keys().next() {
        Some(key) => Err(PropertyError::Unknown(key)),
        None => Ok(()),
    }
}

pub trait PropertyField: sealed::Sealed + Sized {
    const KIND: PropertyKind;
    const DEFAULT: Option<PropertyDefault> = None;

    fn decode(value: PropertyValue) -> Option<Self>;
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! impl_property_field {
    ($ty:ty, $kind:ident $(, $default:expr)?) => {
        impl sealed::Sealed for $ty {}

        impl PropertyField for $ty {
            const KIND: PropertyKind = PropertyKind::$kind;
            $(const DEFAULT: Option<PropertyDefault> = Some($default);)?

            fn decode(value: PropertyValue) -> Option<Self> {
                match value {
                    PropertyValue::$kind(value) => Some(value),
                    _ => None,
                }
            }
        }
    };
}

impl_property_field!(bool, Bool);
impl_property_field!(i32, I32);
impl_property_field!(f32, F32);
impl_property_field!(String, String);
impl_property_field!(
    Option<EntityId>,
    EntityReference,
    PropertyDefault::EmptyEntityReference
);
