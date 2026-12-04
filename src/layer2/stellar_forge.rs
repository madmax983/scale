//! Spec 455 — The Stellar Forge.
//!
//! A specialized orbital forge in close orbit around the star. It
//! produces rare Stellar Alloys with no fuel at all — the star does the
//! heating — but it runs under massive thermal stress. Coolant shipped
//! from Layer 1 (the colony's water ledger, the coolant this codebase
//! actually stocks) must flow constantly: production burns coolant per
//! batch and merely staying cool burns more. Starve the forge of
//! coolant and stress climbs until it melts down, venting a solar flare
//! that strikes the Layer 1 colony below.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `layer2::orbital_stations::{OrbitalStation,
//!   OrbitalStationType}` and `layer1::items::{ItemType, Inventory}`
//!   paths/shapes do not exist. The real orbital-station type is
//!   [`crate::layer2::fleet::StationType`] (this spec adds its
//!   `StellarForge` variant, cost and label included), and the real
//!   per-entity `Inventory` is a Vec of distinct items with capacity 20 —
//!   it cannot hold the sketch's bulk counts (50 RawMass / 20 Coolant).
//! - The forge therefore trades against the colony's real ledger,
//!   [`ColonyResources`], exactly like the nanoforge (spec 453):
//!   "RawMass" is colony `metal`, "Coolant" is colony `water` (shipped
//!   up from Layer 1 — that shipment *is* the fragile logistical chain
//!   the spec's fantasy is about), and the output is the new ledger
//!   resource `ResourceType::StellarAlloy` (`stellar_alloys` field).
//!   The spec's RED tests are adapted to that ledger and pass with the
//!   same behaviour: cooled forge converts mass+coolant into alloy,
//!   uncooled forge accumulates stress, maxed forge melts down.
//! - Damage (spec §5): [`solar_flare_damage_system`] forwards each
//!   flare through the real explosion pipeline
//!   ([`crate::layer1::environment::volatile::ExplosionEvent`], handled
//!   by `handle_explosion_system`, which damages structures and pops)
//!   at the forge's surface anchor tile, and writes a Major chronicle
//!   entry for the meltdown.
//! - Recipe integration (spec §5): there is no generic refining-recipe
//!   registry the orbital layer consumes; the recipe constants below
//!   mirror the nanoforge's ledger-recipe pattern (spec 453).

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::economy::resources::ColonyResources;
use crate::layer1::environment::volatile::ExplosionEvent;
use crate::layer1::map::GridPosition;
use bevy_ecs::prelude::*;

/// Colony metal ("raw mass") consumed per alloy batch.
pub const RAW_MASS_COST: f32 = 10.0;
/// Coolant (colony water) consumed per alloy batch, on top of the
/// passive cooling drain below.
pub const PRODUCTION_COOLANT_COST: f32 = 1.0;
/// Coolant consumed per tick per active forge just to stay cool
/// (spec §5: passive coolant use is separate from production coolant).
pub const PASSIVE_COOLANT_PER_TICK: f32 = 1.0;
/// Stellar Alloys produced per batch.
pub const ALLOY_PER_BATCH: f32 = 1.0;
/// Default thermal-stress gain per uncooled tick.
pub const DEFAULT_STRESS_RATE: f32 = 5.0;
/// Default stress ceiling; reaching it melts the forge down.
pub const DEFAULT_MAX_STRESS: f32 = 100.0;
/// Stress shed per cooled tick (coolant flowing, forge holding).
pub const COOLING_RELIEF: f32 = 10.0;
/// Explosion damage a solar flare deals through the real pipeline.
pub const FLARE_DAMAGE: f32 = 100.0;
/// Explosion radius (Chebyshev tiles) of a solar flare.
pub const FLARE_RADIUS: u32 = 4;

/// Chronicle text prefix for a meltdown / solar flare. Public for IP guard.
pub const MELTDOWN_CHRONICLE_TEXT: &str = "Stellar Forge meltdown";
/// Chronicle text prefix for a forge coming online. Public for IP guard.
pub const FORGE_ONLINE_TEXT: &str = "A Stellar Forge kindles in close orbit";

/// Every public-facing string in this module, for the IP-guard test.
pub fn stellar_forge_public_strings() -> Vec<String> {
    vec![
        MELTDOWN_CHRONICLE_TEXT.to_string(),
        FORGE_ONLINE_TEXT.to_string(),
        "Stellar Forge".to_string(),
        "Stellar Alloy".to_string(),
        "Solar Flare".to_string(),
    ]
}

/// A Stellar Forge: an orbital forge that smelts with starlight.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct StellarForge {
    /// Batches attempted per tick (production is whole batches; the
    /// rate scales the batch count, kept integral for ledger clarity).
    pub production_rate: f32,
    /// Whether the forge is lit. Unlit forges neither produce nor heat.
    pub active: bool,
}

impl Default for StellarForge {
    fn default() -> Self {
        Self {
            production_rate: 1.0,
            active: true,
        }
    }
}

/// Thermal stress accumulated by a forge starved of coolant.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ThermalStress {
    /// Currently accumulated stress.
    pub current_stress: f32,
    /// Stress at which the forge melts down.
    pub max_stress: f32,
    /// Stress gained per uncooled tick.
    pub stress_rate: f32,
}

impl Default for ThermalStress {
    fn default() -> Self {
        Self {
            current_stress: 0.0,
            max_stress: DEFAULT_MAX_STRESS,
            stress_rate: DEFAULT_STRESS_RATE,
        }
    }
}

/// Fired when a forge's thermal stress reaches its maximum: the forge
/// melts down and vents a solar flare at the Layer 1 colony.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SolarFlareEvent {
    /// The forge that melted down.
    pub source_entity: Entity,
    /// Surface tile the flare strikes (the forge's anchor position).
    pub position: GridPosition,
    /// Severity of the flare (the stress that triggered it).
    pub severity: f32,
}

/// Colony-wide ledger for stellar forges, for STATS / headless.
#[derive(Resource, Default, Debug, Clone)]
pub struct StellarForgeTracker {
    /// Alloy batches produced across all forges.
    pub alloys_produced: u64,
    /// Meltdowns observed.
    pub meltdowns: u64,
    /// Solar flares vented at the colony.
    pub flares: u64,
}

/// Production (spec §3 test 1): every active forge with enough colony
/// metal (raw mass) and coolant converts one batch — metal and coolant
/// are consumed, one Stellar Alloy lands in the colony ledger. No fuel
/// is ever consumed: the star is the furnace.
pub fn stellar_forge_production_system(
    mut query: Query<&StellarForge>,
    mut resources: ResMut<ColonyResources>,
    mut tracker: Option<ResMut<StellarForgeTracker>>,
) {
    for forge in &mut query {
        if !forge.active || forge.production_rate < 1.0 {
            continue;
        }
        if resources.metal < RAW_MASS_COST || resources.water < PRODUCTION_COOLANT_COST {
            continue;
        }
        // Fail closed if the alloy ledger cannot hold the batch.
        if resources.room_for(&crate::layer1::economy::resources::ResourceType::StellarAlloy)
            < ALLOY_PER_BATCH
        {
            continue;
        }
        resources.metal -= RAW_MASS_COST;
        resources.water -= PRODUCTION_COOLANT_COST;
        resources.add_stellar_alloys(ALLOY_PER_BATCH);
        if let Some(t) = tracker.as_deref_mut() {
            t.alloys_produced += 1;
        }
    }
}

/// Thermal stress (spec §3 tests 2 and 3, spec §5 passive drain): an
/// active forge with coolant in the colony ledger burns
/// [`PASSIVE_COOLANT_PER_TICK`] coolant and sheds stress; an active
/// forge without coolant gains `stress_rate` stress. At maximum stress
/// the forge melts down: a [`SolarFlareEvent`] fires and the forge is
/// destroyed, so one meltdown vents exactly one flare.
pub fn thermal_stress_management_system(
    mut commands: Commands,
    mut query: Query<(Entity, &StellarForge, &mut ThermalStress, Option<&GridPosition>)>,
    mut resources: ResMut<ColonyResources>,
    mut flare_events: EventWriter<SolarFlareEvent>,
) {
    for (entity, forge, mut stress, pos) in &mut query {
        if !forge.active {
            continue;
        }
        if resources.water >= PASSIVE_COOLANT_PER_TICK {
            resources.water -= PASSIVE_COOLANT_PER_TICK;
            stress.current_stress = (stress.current_stress - COOLING_RELIEF).max(0.0);
        } else {
            stress.current_stress += stress.stress_rate;
        }
        if stress.current_stress >= stress.max_stress {
            flare_events.send(SolarFlareEvent {
                source_entity: entity,
                position: pos.copied().unwrap_or(GridPosition { x: 0, y: 0 }),
                severity: stress.current_stress,
            });
            commands.entity(entity).despawn();
        }
    }
}

/// REFACTOR (spec §5): process flares through the real damage pipeline.
/// Each flare becomes an [`ExplosionEvent`] at its surface anchor tile,
/// which `handle_explosion_system` applies to structures and pops, and
/// writes a Major chronicle entry recording the meltdown. Every flare
/// is counted in [`StellarForgeTracker`] when present.
pub fn solar_flare_damage_system(
    mut events: EventReader<SolarFlareEvent>,
    mut explosions: EventWriter<ExplosionEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    mut tracker: Option<ResMut<StellarForgeTracker>>,
) {
    for event in events.read() {
        if let Some(t) = tracker.as_deref_mut() {
            t.meltdowns += 1;
            t.flares += 1;
        }
        explosions.send(ExplosionEvent {
            center: event.position,
            damage: FLARE_DAMAGE,
            radius: FLARE_RADIUS,
        });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "{}: thermal stress {:.0} vented as a solar flare over ({}, {}). The forge is gone; the colony below takes the burn.",
                MELTDOWN_CHRONICLE_TEXT, event.severity, event.position.x, event.position.y
            ),
            importance: EventImportance::Major,
        });
    }
}

/// STATS helper: (forge count, alloys in ledger, highest current
/// stress, alloys produced, meltdowns, flares).
pub fn stellar_forge_stats(world: &mut World) -> (u32, f32, f32, u64, u64, u64) {
    let mut query = world.query::<&ThermalStress>();
    let (mut count, mut peak) = (0u32, 0.0f32);
    for stress in query.iter(world) {
        count += 1;
        peak = peak.max(stress.current_stress);
    }
    let alloys = world
        .get_resource::<ColonyResources>()
        .map_or(0.0, |r| r.stellar_alloys);
    let (produced, meltdowns, flares) = world.get_resource::<StellarForgeTracker>().map_or(
        (0, 0, 0),
        |t| (t.alloys_produced, t.meltdowns, t.flares),
    );
    (count, alloys, peak, produced, meltdowns, flares)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    fn stocked_resources() -> ColonyResources {
        ColonyResources {
            metal: 50.0,
            water: 20.0,
            max_metal: 1000.0,
            max_water: 1000.0,
            max_stellar_alloys: 1000.0,
            ..Default::default()
        }
    }

    fn spawn_forge(app: &mut App, stress: ThermalStress) -> Entity {
        app.world_mut()
            .spawn((
                StellarForge {
                    production_rate: 1.0,
                    active: true,
                },
                stress,
                GridPosition { x: 40, y: 25 },
            ))
            .id()
    }

    // Spec §3 RED test 1, adapted: bulk sketch Inventory -> real ledger.
    #[test]
    fn test_stellar_forge_produces_without_fuel_when_cooled() {
        let mut app = App::new();
        app.insert_resource(stocked_resources());
        app.insert_resource(StellarForgeTracker::default());
        app.add_systems(Update, stellar_forge_production_system);
        spawn_forge(
            &mut app,
            ThermalStress {
                current_stress: 0.0,
                max_stress: 100.0,
                stress_rate: 5.0,
            },
        );
        let fuel_before = app.world().resource::<ColonyResources>().fuel;
        app.update();
        let r = app.world().resource::<ColonyResources>();
        assert!(r.stellar_alloys >= 1.0, "alloy should be produced");
        assert!(r.water < 20.0, "coolant should be consumed");
        assert!(r.metal < 50.0, "raw mass should be consumed");
        assert_eq!(r.fuel, fuel_before, "the star is the furnace: no fuel");
        assert_eq!(
            app.world().resource::<StellarForgeTracker>().alloys_produced,
            1
        );
    }

    #[test]
    fn test_no_production_without_raw_mass() {
        let mut app = App::new();
        let mut r = stocked_resources();
        r.metal = 0.0;
        app.insert_resource(r);
        app.add_systems(Update, stellar_forge_production_system);
        spawn_forge(&mut app, ThermalStress::default());
        app.update();
        assert_eq!(
            app.world().resource::<ColonyResources>().stellar_alloys,
            0.0
        );
    }

    // Spec §3 RED test 2, adapted: empty sketch Inventory -> dry ledger.
    #[test]
    fn test_stellar_forge_accumulates_stress_without_coolant() {
        let mut app = App::new();
        let mut r = stocked_resources();
        r.water = 0.0;
        app.insert_resource(r);
        app.add_event::<SolarFlareEvent>();
        app.add_systems(Update, thermal_stress_management_system);
        let e = spawn_forge(
            &mut app,
            ThermalStress {
                current_stress: 0.0,
                max_stress: 100.0,
                stress_rate: 10.0,
            },
        );
        app.update();
        let stress = app.world().get::<ThermalStress>(e).unwrap();
        assert!(
            stress.current_stress > 0.0,
            "Thermal stress should increase when no coolant is available"
        );
        assert_eq!(stress.current_stress, 10.0);
    }

    #[test]
    fn test_coolant_sheds_stress_and_is_drained() {
        let mut app = App::new();
        app.insert_resource(stocked_resources());
        app.add_event::<SolarFlareEvent>();
        app.add_systems(Update, thermal_stress_management_system);
        let e = spawn_forge(
            &mut app,
            ThermalStress {
                current_stress: 50.0,
                max_stress: 100.0,
                stress_rate: 10.0,
            },
        );
        app.update();
        assert_eq!(
            app.world().get::<ThermalStress>(e).unwrap().current_stress,
            40.0
        );
        assert_eq!(app.world().resource::<ColonyResources>().water, 19.0);
    }

    // Spec §3 RED test 3.
    #[test]
    fn test_stellar_forge_meltdown_causes_solar_flare() {
        let mut app = App::new();
        app.insert_resource(stocked_resources());
        // Dry the ledger so stress cannot be shed on the way to the test.
        app.world_mut().resource_mut::<ColonyResources>().water = 0.0;
        app.add_event::<SolarFlareEvent>();
        app.add_systems(Update, thermal_stress_management_system);
        let forge_entity = spawn_forge(
            &mut app,
            ThermalStress {
                current_stress: 100.0,
                max_stress: 100.0,
                stress_rate: 10.0,
            },
        );
        app.update();
        let events = app.world().resource::<Events<SolarFlareEvent>>();
        let mut reader = events.get_cursor();
        let flare_events: Vec<_> = reader.read(events).collect();
        assert_eq!(flare_events.len(), 1, "SolarFlareEvent should trigger on meltdown");
        assert_eq!(flare_events[0].source_entity, forge_entity);
        // The forge is destroyed by its own meltdown.
        assert!(app.world().get::<StellarForge>(forge_entity).is_none());
    }

    #[test]
    fn test_flare_forwards_explosion_and_chronicles() {
        let mut app = App::new();
        app.add_event::<SolarFlareEvent>();
        app.add_event::<ExplosionEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(StellarForgeTracker::default());
        app.add_systems(Update, solar_flare_damage_system);
        let src = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<Events<SolarFlareEvent>>()
            .send(SolarFlareEvent {
                source_entity: src,
                position: GridPosition { x: 7, y: 9 },
                severity: 100.0,
            });
        app.update();
        let explosions = app.world().resource::<Events<ExplosionEvent>>();
        let mut r = explosions.get_cursor();
        let ex: Vec<_> = r.read(explosions).collect();
        assert_eq!(ex.len(), 1);
        assert_eq!(ex[0].damage, FLARE_DAMAGE);
        assert_eq!(ex[0].radius, FLARE_RADIUS);
        assert_eq!(ex[0].center, GridPosition { x: 7, y: 9 });
        let chron = app.world().resource::<Events<AddChronicleEvent>>();
        let mut r2 = chron.get_cursor();
        let ch: Vec<_> = r2.read(chron).collect();
        assert_eq!(ch.len(), 1);
        assert!(matches!(ch[0].importance, EventImportance::Major));
        assert!(ch[0].text.contains("(7, 9)"));
        let tracker = app.world().resource::<StellarForgeTracker>();
        assert_eq!(tracker.meltdowns, 1);
        assert_eq!(tracker.flares, 1);
    }

    #[test]
    fn test_inactive_forge_is_inert() {
        let mut app = App::new();
        let mut r = stocked_resources();
        r.water = 0.0;
        app.insert_resource(r);
        app.add_event::<SolarFlareEvent>();
        app.add_systems(
            Update,
            (stellar_forge_production_system, thermal_stress_management_system),
        );
        let e = app
            .world_mut()
            .spawn((
                StellarForge {
                    production_rate: 1.0,
                    active: false,
                },
                ThermalStress {
                    current_stress: 0.0,
                    max_stress: 100.0,
                    stress_rate: 10.0,
                },
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<ThermalStress>(e).unwrap().current_stress,
            0.0
        );
        assert_eq!(
            app.world().resource::<ColonyResources>().stellar_alloys,
            0.0
        );
    }

    #[test]
    fn test_ip_guard_public_strings() {
        let banned = [
            "Star Wars",
            "Star Trek",
            "Warhammer",
            "Dune",
            "Foundation",
            "Hitchhiker",
            "Ender",
            "Hyperion",
            "Southern Reach",
        ];
        for s in stellar_forge_public_strings() {
            for b in banned {
                assert!(
                    !s.contains(b),
                    "public string {s:?} contains banned term {b}"
                );
            }
        }
    }
}
