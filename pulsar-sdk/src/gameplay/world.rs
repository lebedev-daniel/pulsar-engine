use std::any::{Any, TypeId};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use slotmap::{SlotMap, new_key_type};

use super::registry::{EntityRegistration, GameRulesInstance, Registry};
use super::{Entity, EntityBehavior, EntityTypeId, InitError, MapEntityId, MapId, Transform};
use crate::{DiagnosticLevel, Services};

new_key_type! {
    struct EntityKey;
}

static LAST_WORLD_ID: AtomicU64 = AtomicU64::new(0);

/// A generational handle for one live entity in one World.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EntityId {
    world: u64,
    key: EntityKey,
    serial: u64,
}

/// A structural command could not be queued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandError {
    InvalidEntity(EntityId),
    UnregisteredEntityType(EntityTypeId),
}

impl fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEntity(id) => write!(formatter, "invalid entity handle {id:?}"),
            Self::UnregisteredEntityType(id) => {
                write!(formatter, "unregistered entity type {:#018x}", id.0)
            }
        }
    }
}

impl std::error::Error for CommandError {}

struct NewEntity {
    value: Box<dyn Any>,
    registration: &'static EntityRegistration,
    transform: Transform,
}

struct EntityRecord {
    value: Option<Box<dyn Any>>,
    registration: &'static EntityRegistration,
    transform: Transform,
    active: bool,
    map_entity_id: Option<MapEntityId>,
    serial: u64,
}

enum Command {
    Create(NewEntity),
    Remove(EntityId),
    SetActive(EntityId, bool),
}

/// The live entity state of a Game Module session.
pub struct World {
    // Drop queued values before the live records at shutdown.
    commands: VecDeque<Command>,
    records: SlotMap<EntityKey, EntityRecord>,
    schedule: Vec<EntityId>,
    authored_entities: HashMap<MapEntityId, EntityId>,
    map_id: Option<MapId>,
    identity: u64,
    last_serial: u64,
    discarding_value: bool,
}

impl World {
    pub(crate) fn new() -> Option<Self> {
        let previous = LAST_WORLD_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .ok()?;
        Some(Self {
            commands: VecDeque::new(),
            records: SlotMap::with_key(),
            schedule: Vec::new(),
            authored_entities: HashMap::new(),
            map_id: None,
            identity: previous + 1,
            last_serial: 0,
            discarding_value: false,
        })
    }

    pub fn map_id(&self) -> Option<MapId> {
        self.map_id
    }

    pub fn resolve_map_entity(&self, id: MapEntityId) -> Option<EntityId> {
        self.authored_entities.get(&id).copied()
    }

    /// Iterates live handles, including inactive and checked-out entities.
    pub fn entities(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.records.iter().map(|(key, record)| EntityId {
            world: self.identity,
            key,
            serial: record.serial,
        })
    }

    pub fn entity_type(&self, id: EntityId) -> Option<EntityTypeId> {
        Some(self.record(id)?.registration.id)
    }

    pub fn is_active(&self, id: EntityId) -> Option<bool> {
        Some(self.record(id)?.active)
    }

    /// Returns `None` for a stale handle, another type, or a checked-out value.
    pub fn get<T: Entity>(&self, id: EntityId) -> Option<&T> {
        self.record(id)?.value.as_deref()?.downcast_ref()
    }

    /// Returns `None` for a stale handle, another type, or a checked-out value.
    pub fn get_mut<T: Entity>(&mut self, id: EntityId) -> Option<&mut T> {
        self.record_mut(id)?.value.as_deref_mut()?.downcast_mut()
    }

    pub fn transform(&self, id: EntityId) -> Option<&Transform> {
        Some(&self.record(id)?.transform)
    }

    pub fn transform_mut(&mut self, id: EntityId) -> Option<&mut Transform> {
        Some(&mut self.record_mut(id)?.transform)
    }

    fn record(&self, id: EntityId) -> Option<&EntityRecord> {
        if id.world != self.identity {
            return None;
        }
        self.records
            .get(id.key)
            .filter(|record| record.serial == id.serial)
    }

    fn record_mut(&mut self, id: EntityId) -> Option<&mut EntityRecord> {
        if id.world != self.identity {
            return None;
        }
        self.records
            .get_mut(id.key)
            .filter(|record| record.serial == id.serial)
    }

    pub(crate) fn initialize_game_rules(
        &mut self,
        game_rules: &mut GameRulesInstance,
        services: &mut Services<'_>,
    ) -> Result<(), InitError> {
        let mut context = InitContext {
            world: self,
            services: services.reborrow(),
            entity_id: None,
        };
        (game_rules.registration.init)(game_rules.value.as_mut(), &mut context)
    }

    pub(crate) fn step(
        &mut self,
        registry: &Registry,
        game_rules: Option<&mut GameRulesInstance>,
        tick_index: u64,
        delta: Duration,
        services: &mut Services<'_>,
    ) {
        if let Some(game_rules) = game_rules
            && let Some(tick) = game_rules.registration.tick
        {
            let mut context = TickContext {
                world: self,
                registry,
                services: services.reborrow(),
                entity_id: None,
                tick_index,
                delta,
            };
            tick(game_rules.value.as_mut(), &mut context);
        }

        for index in 0..self.schedule.len() {
            let id = self.schedule[index];
            let tick = self.records[id.key]
                .registration
                .tick
                .expect("scheduled entity ticks");
            let mut checkout = self.checkout(id);
            let mut context = TickContext {
                world: checkout.world,
                registry,
                services: services.reborrow(),
                entity_id: Some(id),
                tick_index,
                delta,
            };
            let value = checkout
                .value
                .as_deref_mut()
                .expect("checked-out entity value");
            tick(value, &mut context);
        }

        while let Some(command) = self.commands.pop_front() {
            match command {
                Command::Create(entity) => self.create(entity, services),
                Command::Remove(id) => self.remove(id),
                Command::SetActive(id, active) => self.set_active(id, active),
            }
        }
    }

    fn create(&mut self, entity: NewEntity, services: &mut Services<'_>) {
        // SlotMap uses a u32 slot index and reserves one slot for its sentinel.
        let Some(serial) = self
            .last_serial
            .checked_add(1)
            .filter(|_| self.records.len() < (u32::MAX - 1) as usize)
        else {
            self.discard(entity.value);
            let _ = services.report(
                DiagnosticLevel::Error,
                module_path!(),
                "entity storage exhausted",
            );
            return;
        };

        let key = self.records.insert(EntityRecord {
            value: Some(entity.value),
            registration: entity.registration,
            transform: entity.transform,
            active: true,
            map_entity_id: None,
            serial,
        });
        self.last_serial = serial;
        let id = EntityId {
            world: self.identity,
            key,
            serial,
        };
        match self.initialize(id, services) {
            Ok(()) => {
                if entity.registration.tick.is_some() {
                    self.schedule.push(id);
                }
            }
            Err(error) => {
                self.remove(id);
                let _ = services.report(
                    DiagnosticLevel::Error,
                    entity.registration.path,
                    &error.to_string(),
                );
            }
        }
    }

    fn initialize(&mut self, id: EntityId, services: &mut Services<'_>) -> Result<(), InitError> {
        let init = self.records[id.key].registration.init;
        let mut checkout = self.checkout(id);
        let mut context = InitContext {
            world: checkout.world,
            services: services.reborrow(),
            entity_id: Some(id),
        };
        let value = checkout
            .value
            .as_deref_mut()
            .expect("checked-out entity value");
        init(value, &mut context)
    }

    fn remove(&mut self, id: EntityId) {
        if self.record(id).is_none() {
            return;
        }
        let record = self
            .records
            .remove(id.key)
            .expect("validated entity handle");
        if let Some(authored_id) = record.map_entity_id {
            self.authored_entities.remove(&authored_id);
        }
        if record.active && record.registration.tick.is_some() {
            self.schedule.retain(|entry| *entry != id);
        }
        self.discard(record.value.expect("entity value restored before commit"));
    }

    fn set_active(&mut self, id: EntityId, active: bool) {
        let Some(record) = self.record_mut(id) else {
            return;
        };
        if record.active == active {
            return;
        }
        record.active = active;
        if record.registration.tick.is_some() {
            if active {
                self.schedule.push(id);
            } else {
                self.schedule.retain(|entry| *entry != id);
            }
        }
    }

    fn discard(&mut self, value: Box<dyn Any>) {
        self.discarding_value = true;
        drop(value);
        self.discarding_value = false;
    }

    pub(crate) fn cleanup_uncertain(&self) -> bool {
        self.discarding_value
    }

    fn checkout(&mut self, id: EntityId) -> Checkout<'_> {
        let value = self.records[id.key].value.take();
        Checkout {
            world: self,
            key: id.key,
            value,
        }
    }
}

struct Checkout<'world> {
    world: &'world mut World,
    key: EntityKey,
    value: Option<Box<dyn Any>>,
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        // Structural operations are deferred, so this record remains live.
        self.world.records[self.key].value = self.value.take();
    }
}

/// Scoped access during GameRules or entity initialization.
pub struct InitContext<'a> {
    world: &'a mut World,
    services: Services<'a>,
    entity_id: Option<EntityId>,
}

impl<'a> InitContext<'a> {
    /// Returns the initializing entity's handle, if this is an entity callback.
    pub fn entity_id(&self) -> Option<EntityId> {
        self.entity_id
    }

    pub fn map_id(&self) -> Option<MapId> {
        self.world.map_id()
    }

    pub fn resolve_map_entity(&self, id: MapEntityId) -> Option<EntityId> {
        self.world.resolve_map_entity(id)
    }

    /// Borrows the initializing entity's transform, if this is an entity callback.
    pub fn transform_mut(&mut self) -> Option<&mut Transform> {
        self.world.transform_mut(self.entity_id?)
    }

    pub fn services(&mut self) -> &mut Services<'a> {
        &mut self.services
    }
}

/// Scoped access during a simulation step.
pub struct TickContext<'a> {
    world: &'a mut World,
    registry: &'a Registry,
    services: Services<'a>,
    entity_id: Option<EntityId>,
    tick_index: u64,
    delta: Duration,
}

impl<'a> TickContext<'a> {
    /// Returns the ticking entity's handle, if this is an entity callback.
    pub fn entity_id(&self) -> Option<EntityId> {
        self.entity_id
    }

    pub fn tick_index(&self) -> u64 {
        self.tick_index
    }

    pub fn delta(&self) -> Duration {
        self.delta
    }

    pub fn world(&self) -> &World {
        self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        self.world
    }

    pub fn services(&mut self) -> &mut Services<'a> {
        &mut self.services
    }

    /// Queues a new entity. Its handle is assigned at commit and available in `init`.
    pub fn create<T: EntityBehavior>(
        &mut self,
        entity: T,
        transform: Transform,
    ) -> Result<(), CommandError> {
        let registration = self
            .registry
            .registration(T::TYPE_ID)
            .filter(|entry| (entry.concrete_type)() == TypeId::of::<T>())
            .ok_or(CommandError::UnregisteredEntityType(T::TYPE_ID))?;
        self.world.commands.push_back(Command::Create(NewEntity {
            value: Box::new(entity),
            registration,
            transform,
        }));
        Ok(())
    }

    /// Queues removal. The handle still resolves for the rest of the step.
    pub fn remove(&mut self, id: EntityId) -> Result<(), CommandError> {
        self.queue_for_live_entity(id, Command::Remove(id))
    }

    /// Queues a change to activation. Reactivation appends the entity to the tick schedule.
    pub fn set_active(&mut self, id: EntityId, active: bool) -> Result<(), CommandError> {
        self.queue_for_live_entity(id, Command::SetActive(id, active))
    }

    fn queue_for_live_entity(
        &mut self,
        id: EntityId,
        command: Command,
    ) -> Result<(), CommandError> {
        self.world
            .record(id)
            .ok_or(CommandError::InvalidEntity(id))?;
        self.world.commands.push_back(command);
        Ok(())
    }
}
