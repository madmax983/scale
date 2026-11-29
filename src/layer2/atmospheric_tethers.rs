//! Spec 438: Atmospheric Harvesting Tethers — Layer 1 anchors siphon
//! rare gases from the upper atmosphere; storms can snap them, and a
//! falling cable is a kinetic disaster for whatever stands below.
//!
//! Grounding audit (spec sketch types are mocks until proven):
//! * Spec mocks `ColonyResources { rare_gases }` — the REAL
//!   [`crate::layer1::resources::ColonyResources`] had no such field;
//!   `rare_gases`/`max_rare_gases` were added following the CoreGem
//!   precedent (Spec 422: field + `ResourceType` + persistence mirror
//!   with serde defaults for old saves).
//! * Spec mocks `WeatherEvent { type_: Hurricane, severity }` — no
//!   such event or variant exists. The REAL weather seam is the
//!   [`WeatherState`] resource ([`crate::layer1::weather`], Spec 079
//!   lane, driven seasonally and by Layer 2 fronts per Spec 395).
//!   `WeatherType` has no Hurricane; [`WeatherType::Storm`] is the
//!   severe variant (speed modifier 0.5) and
//!   [`WeatherType::MagneticStorm`] the secondary one. Tether damage
//!   is per-tick while severe weather is active — the sim is
//!   tick-based, so the sketch's `Time` delta becomes per-tick rates
//!   (the Spec 437 pattern).
//! * Yield couples to the REAL [`PlanetaryAtmosphere`]: rare gases
//!   are trace components of a hostile sky, so a tether harvests
//!   faster the more toxic the atmosphere — an emergent tension with
//!   Atmospheric Processors (Spec 207, a named dependency), which
//!   clean the air and thereby thin the harvest.
//! * `KineticDamageEvent` is new here, but it carries the tether
//!   base's real [`GridPosition`] (the spec's Technical Guidance) and
//!   its consumer applies REAL damage: pops take [`Health`] damage
//!   and buildings take [`Structure`] damage with the fire/quake
//!   Fragile multiplier; a building reduced to zero goes through the
//!   ruin pipeline (despawn + [`Ruin`]/[`RuinHistory`] +
//!   `BuildingRemovedEvent`), mirroring the geology quake system.
//! * Layer 2 obstruction (REFACTOR leg): tethers listen to the REAL
//!   [`TradeShipArrivalEvent`] (Layer 2 trade lane, Spec 436). Each
//!   arrival rolls a deterministic splitmix roll (the Spec 435
//!   pattern — no RNG resource); a strike emits the REAL
//!   [`DiplomaticIncidentEvent`] (Spec embassy lane). Adaptation:
//!   `FactionId` has no trader variant, so incidents are filed under
//!   [`FactionId::Unaligned`] with the reason naming the tether.
//! * Player agency (REFACTOR leg): a one-time chronicle warning when
//!   a tether's integrity crosses the low threshold, plus headless
//!   `atmtether reinforce` (spends real metal, fail-closed) and
//!   `atmtether retract` (safe despawn, no kinetic event).
//! * Name collision avoided: STATS already has `tethers=` (Spec 277
//!   deorbit tether arrays), so this spec's keys are `atmtethers=`,
//!   `atmgas=`, `atmsnaps=`, `atmcollisions=`.
//! * ZERO balance retunes: no existing constant is touched; every
//!   constant below is new to this spec.
use crate::layer1::building::{Building, Material, MaterialType};
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::core::events::BuildingRemovedEvent;
use crate::layer1::environment::terraforming::PlanetaryAtmosphere;
use crate::layer1::health::Health;
use crate::layer1::law::embassy::DiplomaticIncidentEvent;
use crate::layer1::map::GridPosition;
use crate::layer1::resources::ColonyResources;
use crate::layer1::ruins::{Ruin, RuinHistory};
use crate::layer1::social::factions::FactionId;
use crate::layer1::structure::{Fragile, Structure, FRAGILITY_DAMAGE_MULTIPLIER};
use crate::layer1::weather::{WeatherState, WeatherType};
use crate::layer2::trade::blockade::TradeShipArrivalEvent;
use crate::shared::time::SimulationTime;
use bevy_ecs::prelude::*;

/// Integrity a fresh tether starts (and caps) at.
pub const TETHER_MAX_INTEGRITY: f32 = 100.0;
/// Efficiency of a standard tether (headless default).
pub const TETHER_DEFAULT_EFFICIENCY: f32 = 10.0;
/// Rare gas per tick per point of efficiency, before the atmosphere
/// yield factor. New constant, Spec 438.
pub const HARVEST_PER_EFFICIENCY: f32 = 0.002;
/// Baseline yield factor: even a fully terraformed sky yields this
/// fraction; toxicity adds up to +1.0 on top. New constant, Spec 438.
pub const ATMOSPHERE_YIELD_BASE: f32 = 0.25;
/// Integrity lost per tick under [`WeatherType::Storm`].
pub const STORM_DAMAGE_PER_TICK: f32 = 5.0;
/// Integrity lost per tick under [`WeatherType::MagneticStorm`].
pub const MAGNETIC_STORM_DAMAGE_PER_TICK: f32 = 2.0;
/// Kinetic magnitude of a snapped tether (the spec's sketch value).
pub const KINETIC_MAGNITUDE: f32 = 100.0;
/// Radius (tiles, Euclidean) of a snapped tether's kinetic damage.
pub const KINETIC_RADIUS: f32 = 3.0;
/// Integrity fraction at/below which the low-integrity warning fires.
pub const LOW_INTEGRITY_FRACTION: f32 = 0.5;
/// Trade-ship strike chance per standing tether, per arrival.
pub const COLLISION_CHANCE_PER_TETHER: f32 = 0.02;
/// Cap on the per-arrival strike chance.
pub const COLLISION_CHANCE_CAP: f32 = 0.25;
/// Integrity restored by one reinforcement.
pub const REINFORCE_INTEGRITY: f32 = 25.0;
/// Metal cost of one reinforcement (real `ColonyResources::metal`).
pub const REINFORCE_METAL_COST: f32 = 5.0;

/// Chronicle text when a tether snaps.
pub const TETHER_SNAP_TEXT: &str =
    "An atmospheric harvesting tether snaps. The cable falls across the colony like a scythe.";
/// Chronicle text for the one-time low-integrity warning.
pub const TETHER_LOW_TEXT: &str =
    "An atmospheric harvesting tether groans under the strain — its integrity is failing.";
/// Chronicle text when a trade ship strikes a tether.
pub const TETHER_COLLISION_TEXT: &str =
    "A trade ship clips an atmospheric harvesting tether. Angry signals fill the channel.";
/// Reason carried by the diplomatic incident a strike produces.
pub const TETHER_COLLISION_REASON: &str = "Trade ship struck an atmospheric harvesting tether";

/// An atmospheric harvesting tether anchored at its entity's
/// [`GridPosition`], reaching from Layer 1 into the upper atmosphere.
#[derive(Component, Debug, Clone, Copy)]
pub struct AtmosphericTether {
    /// Harvest rate multiplier (gas per tick scales with this).
    pub efficiency: f32,
    /// Structural integrity, 0.0..=[`TETHER_MAX_INTEGRITY`].
    pub integrity: f32,
    /// Latch: the low-integrity warning has fired for this tether.
    pub low_warned: bool,
}

impl Default for AtmosphericTether {
    fn default() -> Self {
        Self {
            efficiency: TETHER_DEFAULT_EFFICIENCY,
            integrity: TETHER_MAX_INTEGRITY,
            low_warned: false,
        }
    }
}

impl AtmosphericTether {
    /// A fresh tether at full integrity with the given efficiency.
    #[must_use]
    pub fn new(efficiency: f32) -> Self {
        Self {
            efficiency,
            ..Self::default()
        }
    }
}

/// Emitted when a tether snaps: kinetic damage falls on the colony
/// around the tether's base position (spec Technical Guidance).
#[derive(Event, Debug, Clone, Copy)]
pub struct KineticDamageEvent {
    /// Damage at ground zero, before distance falloff.
    pub magnitude: f32,
    /// The tether's Layer 1 base position.
    pub position: GridPosition,
}

/// Bookkeeping for the tether fleet.
#[derive(Resource, Debug, Default)]
pub struct TetherState {
    /// Total rare gas ever harvested (including amounts later spent).
    pub total_gas_harvested: f32,
    /// Total tethers snapped by weather.
    pub total_snaps: u32,
    /// Total trade-ship strikes on tethers.
    pub total_collisions: u32,
    /// Total trade-ship arrivals observed (the collision roll index).
    pub arrivals_seen: u64,
}

/// Per-tick integrity damage for a weather type (0.0 = harmless).
#[must_use]
pub fn weather_damage_per_tick(weather: WeatherType) -> f32 {
    match weather {
        WeatherType::Storm => STORM_DAMAGE_PER_TICK,
        WeatherType::MagneticStorm => MAGNETIC_STORM_DAMAGE_PER_TICK,
        _ => 0.0,
    }
}

/// Yield factor for the current atmosphere: a hostile sky is rich in
/// trace gases; a cleaned one is thin pickings.
#[must_use]
pub fn atmosphere_yield_factor(toxicity: f32) -> f32 {
    ATMOSPHERE_YIELD_BASE + toxicity.clamp(0.0, 1.0)
}

/// Kinetic damage at `distance` from a snap of `magnitude`: linear
/// falloff to zero at [`KINETIC_RADIUS`].
#[must_use]
pub fn kinetic_damage_at(magnitude: f32, distance: f32) -> f32 {
    if magnitude <= 0.0 || distance < 0.0 || distance > KINETIC_RADIUS {
        return 0.0;
    }
    magnitude * (1.0 - distance / (KINETIC_RADIUS + 1.0))
}

/// Per-arrival strike chance for `tether_count` standing tethers.
#[must_use]
pub fn collision_chance(tether_count: usize) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let raw = tether_count as f32 * COLLISION_CHANCE_PER_TETHER;
    raw.min(COLLISION_CHANCE_CAP)
}

/// Deterministic splitmix roll for the `index`-th arrival (the Spec
/// 435 pattern: no RNG resource, fully reproducible). Returns a
/// value in `[0.0, 1.0)`.
#[must_use]
pub fn collision_roll(index: u64) -> f32 {
    let mut h = index.wrapping_add(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    #[allow(clippy::cast_precision_loss)]
    let v = (h % 10_000) as f32 / 10_000.0;
    v
}

fn euclidean(a: GridPosition, b: GridPosition) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let dx = (a.x - b.x) as f32;
    #[allow(clippy::cast_precision_loss)]
    let dy = (a.y - b.y) as f32;
    (dx * dx + dy * dy).sqrt()
}

/// Census of standing tethers.
#[must_use]
pub fn tether_census(world: &mut World) -> usize {
    let mut q = world.query::<&AtmosphericTether>();
    q.iter(world).count()
}

/// Live tether stats for STATS/headless: (standing, rare-gas
/// stockpile, snaps, collisions). Query/resource-based, accurate
/// even before the first tick.
#[must_use]
pub fn tether_stats(world: &mut World) -> (usize, f32, u32, u32) {
    let standing = tether_census(world);
    let gas = world
        .get_resource::<ColonyResources>()
        .map_or(0.0, |r| r.rare_gases);
    let (snaps, collisions) = world.get_resource::<TetherState>().map_or((0, 0), |s| {
        (s.total_snaps, s.total_collisions)
    });
    (standing, gas, snaps, collisions)
}

/// Harvest: each standing tether siphons rare gas into the real
/// colony stockpile, scaled by the atmosphere's toxicity.
pub fn tether_harvest_system(
    mut resources: Option<ResMut<ColonyResources>>,
    atmosphere: Option<Res<PlanetaryAtmosphere>>,
    mut state: Option<ResMut<TetherState>>,
    tethers: Query<&AtmosphericTether>,
) {
    let Some(resources) = resources.as_mut() else {
        return;
    };
    let factor = atmosphere.map_or(ATMOSPHERE_YIELD_BASE, |a| {
        atmosphere_yield_factor(a.toxicity)
    });
    for tether in tethers.iter() {
        if tether.integrity <= 0.0 {
            continue;
        }
        let before = resources.rare_gases;
        resources.add_rare_gases(tether.efficiency * HARVEST_PER_EFFICIENCY * factor);
        if let Some(s) = state.as_mut() {
            s.total_gas_harvested += resources.rare_gases - before;
        }
    }
}

/// Weather damage: severe weather erodes tether integrity; a tether
/// at zero snaps — despawn, [`KineticDamageEvent`] at its base, and
/// a Major chronicle line. Crossing the low threshold warns once.
pub fn tether_weather_damage_system(
    mut commands: Commands,
    weather: Option<Res<WeatherState>>,
    mut state: Option<ResMut<TetherState>>,
    mut kinetic: Option<ResMut<Events<KineticDamageEvent>>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut tethers: Query<(Entity, &mut AtmosphericTether, Option<&GridPosition>)>,
) {
    let Some(weather) = weather else {
        return;
    };
    let damage = weather_damage_per_tick(weather.current_weather);
    if damage <= 0.0 {
        return;
    }
    for (entity, mut tether, pos) in tethers.iter_mut() {
        tether.integrity -= damage;
        if tether.integrity <= 0.0 {
            if let Some(events) = kinetic.as_mut() {
                events.send(KineticDamageEvent {
                    magnitude: KINETIC_MAGNITUDE,
                    position: pos.copied().unwrap_or_default(),
                });
            }
            if let Some(s) = state.as_mut() {
                s.total_snaps += 1;
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: TETHER_SNAP_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !tether.low_warned
            && tether.integrity <= TETHER_MAX_INTEGRITY * LOW_INTEGRITY_FRACTION
        {
            tether.low_warned = true;
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: TETHER_LOW_TEXT.to_string(),
                    importance: EventImportance::Minor,
                });
            }
        }
    }
}

/// Kinetic damage consumer: a snapped tether's fall damages pops
/// ([`Health`]) and buildings ([`Structure`]) around its base;
/// buildings reduced to zero collapse through the ruin pipeline.
#[allow(clippy::type_complexity)]
pub fn kinetic_damage_system(
    mut commands: Commands,
    mut events: EventReader<KineticDamageEvent>,
    time: Option<Res<SimulationTime>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut removed: Option<ResMut<Events<BuildingRemovedEvent>>>,
    mut pops: Query<(&GridPosition, &mut Health), Without<Structure>>,
    mut structures: Query<(
        Entity,
        &GridPosition,
        &mut Structure,
        Option<&Building>,
        Option<&Material>,
        Option<&Fragile>,
    )>,
) {
    let tick = time.map_or(0, |t| t.tick);
    for event in events.read() {
        for (pos, mut health) in pops.iter_mut() {
            let damage = kinetic_damage_at(event.magnitude, euclidean(*pos, event.position));
            if damage > 0.0 {
                health.current -= damage;
            }
        }
        let mut destroyed: Vec<(Entity, GridPosition, crate::layer1::building::BuildingType, MaterialType)> =
            Vec::new();
        for (entity, pos, mut structure, building, material, fragile) in structures.iter_mut() {
            let mut damage =
                kinetic_damage_at(event.magnitude, euclidean(*pos, event.position));
            if damage <= 0.0 {
                continue;
            }
            if let Some(f) = fragile {
                #[allow(clippy::cast_precision_loss)]
                let multiplier = (f.stacks as f32).mul_add(FRAGILITY_DAMAGE_MULTIPLIER, 1.0);
                damage *= multiplier;
            }
            structure.current_hp -= damage;
            if structure.current_hp <= 0.0 {
                destroyed.push((
                    entity,
                    *pos,
                    building.map_or_else(Default::default, |b| b.building_type),
                    material.map_or_else(Default::default, |m| m.0),
                ));
            }
        }
        for (entity, pos, building_type, material) in destroyed {
            commands.entity(entity).despawn();
            commands.spawn((
                Ruin {
                    original_type: building_type,
                    material,
                },
                RuinHistory {
                    destruction_tick: tick,
                    reason: "Kinetic impact".to_string(),
                },
                pos,
            ));
            if let Some(events) = removed.as_mut() {
                events.send(BuildingRemovedEvent {
                    entity,
                    position: pos,
                    building_type,
                });
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: "A falling tether cable crushes a building where it lands.".to_string(),
                    importance: EventImportance::Major,
                });
            }
        }
    }
}

/// Obstruction: every trade-ship arrival rolls against the standing
/// tethers; a strike files a real diplomatic incident and a Major
/// chronicle line. Deterministic (splitmix over the arrival index).
pub fn tether_collision_system(
    mut arrivals: EventReader<TradeShipArrivalEvent>,
    mut state: Option<ResMut<TetherState>>,
    mut incidents: Option<ResMut<Events<DiplomaticIncidentEvent>>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    tethers: Query<&AtmosphericTether>,
) {
    let count = tethers.iter().count();
    if count == 0 {
        for _ in arrivals.read() {}
        return;
    }
    let chance = collision_chance(count);
    for _arrival in arrivals.read() {
        let index = {
            let Some(s) = state.as_mut() else {
                continue;
            };
            s.arrivals_seen += 1;
            s.arrivals_seen
        };
        if collision_roll(index) < chance {
            if let Some(s) = state.as_mut() {
                s.total_collisions += 1;
            }
            if let Some(events) = incidents.as_mut() {
                events.send(DiplomaticIncidentEvent {
                    faction_id: FactionId::Unaligned,
                    reason: TETHER_COLLISION_REASON.to_string(),
                });
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: TETHER_COLLISION_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
        }
    }
}

/// Reinforce every damaged tether, spending real metal per tether;
/// stops (fail-closed) when the stockpile cannot pay. Returns the
/// number of tethers reinforced. Headless/debug seam.
pub fn reinforce_tethers(world: &mut World) -> usize {
    world.init_resource::<ColonyResources>();
    let mut targets: Vec<Entity> = Vec::new();
    {
        let mut q = world.query::<(Entity, &AtmosphericTether)>();
        for (entity, tether) in q.iter(world) {
            if tether.integrity < TETHER_MAX_INTEGRITY {
                targets.push(entity);
            }
        }
    }
    let mut repaired = 0usize;
    for entity in targets {
        let paid = {
            let mut resources = world.resource_mut::<ColonyResources>();
            if resources.metal >= REINFORCE_METAL_COST {
                resources.metal -= REINFORCE_METAL_COST;
                true
            } else {
                false
            }
        };
        if !paid {
            break;
        }
        if let Some(mut tether) = world.get_mut::<AtmosphericTether>(entity) {
            tether.integrity = (tether.integrity + REINFORCE_INTEGRITY).min(TETHER_MAX_INTEGRITY);
            if tether.integrity > TETHER_MAX_INTEGRITY * LOW_INTEGRITY_FRACTION {
                tether.low_warned = false;
            }
            repaired += 1;
        }
    }
    repaired
}

/// Retract (safely despawn) every tether — no kinetic event, no
/// snap. Returns how many were retracted. Headless/debug seam.
pub fn retract_tethers(world: &mut World) -> usize {
    let entities: Vec<Entity> = {
        let mut q = world.query::<(Entity, &AtmosphericTether)>();
        q.iter(world).map(|(e, _)| e).collect()
    };
    let count = entities.len();
    for entity in entities {
        world.despawn(entity);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn base_world() -> World {
        let mut w = World::new();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.init_resource::<Events<KineticDamageEvent>>();
        w.init_resource::<Events<DiplomaticIncidentEvent>>();
        w.init_resource::<Events<BuildingRemovedEvent>>();
        w.init_resource::<Events<TradeShipArrivalEvent>>();
        w.insert_resource(TetherState::default());
        w.insert_resource(ColonyResources::default());
        w.insert_resource(PlanetaryAtmosphere::default());
        w.insert_resource(WeatherState::default());
        w
    }

    fn count_events<T: Event>(world: &World) -> usize {
        // Read via a fresh reader over the Events resource.
        let events = world.resource::<Events<T>>();
        let mut reader = events.get_cursor();
        reader.read(events).count()
    }

    #[test]
    fn test_tether_harvests_gases() {
        // Spec RED test, adapted: real ColonyResources + real
        // PlanetaryAtmosphere (default toxicity 0.8).
        let mut world = base_world();
        world.spawn(AtmosphericTether {
            efficiency: 10.0,
            integrity: 100.0,
            low_warned: false,
        });
        world.run_system_once(tether_harvest_system).unwrap();
        let resources = world.resource::<ColonyResources>();
        assert!(
            resources.rare_gases > 0.0,
            "Tether should harvest rare gases over time"
        );
    }

    #[test]
    fn test_harvest_scales_with_toxicity() {
        let mut rich = base_world();
        rich.spawn(AtmosphericTether::new(10.0));
        rich.run_system_once(tether_harvest_system).unwrap();
        let rich_gas = rich.resource::<ColonyResources>().rare_gases;

        let mut clean = base_world();
        clean.insert_resource(PlanetaryAtmosphere {
            toxicity: 0.0,
            temperature: 15.0,
        });
        clean.spawn(AtmosphericTether::new(10.0));
        clean.run_system_once(tether_harvest_system).unwrap();
        let clean_gas = clean.resource::<ColonyResources>().rare_gases;
        assert!(rich_gas > clean_gas, "hostile sky yields more: {rich_gas} vs {clean_gas}");
        assert!(clean_gas > 0.0, "baseline yield still positive");
    }

    #[test]
    fn test_harvest_caps_at_storage() {
        let mut world = base_world();
        world.spawn(AtmosphericTether::new(100_000.0));
        world.run_system_once(tether_harvest_system).unwrap();
        let resources = world.resource::<ColonyResources>();
        assert_eq!(resources.rare_gases, resources.max_rare_gases);
    }

    #[test]
    fn test_storm_damages_tether() {
        let mut world = base_world();
        world.insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 50,
        });
        let tether = world.spawn(AtmosphericTether::new(10.0)).id();
        world.run_system_once(tether_weather_damage_system).unwrap();
        assert_eq!(world.get::<AtmosphericTether>(tether).unwrap().integrity, 95.0);
    }

    #[test]
    fn test_clear_weather_no_damage() {
        let mut world = base_world();
        let tether = world.spawn(AtmosphericTether::new(10.0)).id();
        world.run_system_once(tether_weather_damage_system).unwrap();
        assert_eq!(world.get::<AtmosphericTether>(tether).unwrap().integrity, 100.0);
    }

    #[test]
    fn test_hurricane_snaps_tether() {
        // Spec RED test, adapted: the real severe weather is
        // WeatherType::Storm; a 10-integrity tether takes 5/tick.
        let mut world = base_world();
        world.insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 50,
        });
        let tether = world
            .spawn((
                AtmosphericTether {
                    efficiency: 10.0,
                    integrity: 10.0,
                    low_warned: false,
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        world.run_system_once(tether_weather_damage_system).unwrap();
        // Commands (despawn) flush when the system runs again / world
        // applies deferred — run once more and check.
        world.run_system_once(tether_weather_damage_system).unwrap();
        assert!(
            world.get::<AtmosphericTether>(tether).is_none(),
            "Tether should be destroyed by extreme weather"
        );
        assert_eq!(world.resource::<TetherState>().total_snaps, 1);
    }

    #[test]
    fn test_snapped_tether_causes_kinetic_damage() {
        // Spec RED test, adapted: the snap emits a KineticDamageEvent
        // carrying the tether base position.
        let mut world = base_world();
        world.insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 50,
        });
        world.spawn((
            AtmosphericTether {
                efficiency: 10.0,
                integrity: 5.0,
                low_warned: false,
            },
            GridPosition { x: 7, y: 9 },
        ));
        world.run_system_once(tether_weather_damage_system).unwrap();
        let events = world.resource::<Events<KineticDamageEvent>>();
        let mut reader = events.get_cursor();
        let fired: Vec<_> = reader.read(events).collect();
        assert_eq!(fired.len(), 1, "A snapped tether should emit a KineticDamageEvent");
        assert_eq!(fired[0].magnitude, KINETIC_MAGNITUDE);
        assert_eq!(fired[0].position, GridPosition { x: 7, y: 9 });
    }

    #[test]
    fn test_low_integrity_warns_once() {
        let mut world = base_world();
        world.insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 50,
        });
        world.spawn(AtmosphericTether {
            efficiency: 10.0,
            integrity: 54.0,
            low_warned: false,
        });
        // 54 -> 49 crosses the 50 threshold (warn), -> 44 (no re-warn).
        world.run_system_once(tether_weather_damage_system).unwrap();
        world.run_system_once(tether_weather_damage_system).unwrap();
        assert_eq!(count_events::<AddChronicleEvent>(&world), 1);
    }

    #[test]
    fn test_kinetic_damage_hurts_pops_and_buildings() {
        let mut world = base_world();
        let pop = world
            .spawn((
                GridPosition { x: 0, y: 0 },
                Health {
                    current: 100.0,
                    max: 100.0,
                    has_rust_lung: false,
                },
            ))
            .id();
        let far_pop = world
            .spawn((
                GridPosition { x: 40, y: 40 },
                Health {
                    current: 100.0,
                    max: 100.0,
                    has_rust_lung: false,
                },
            ))
            .id();
        let building = world
            .spawn((
                GridPosition { x: 1, y: 0 },
                Structure {
                    current_hp: 100.0,
                    max_hp: 100.0,
                },
                Building {
                    building_type: crate::layer1::building::BuildingType::Wall,
                },
            ))
            .id();
        world
            .resource_mut::<Events<KineticDamageEvent>>()
            .send(KineticDamageEvent {
                magnitude: KINETIC_MAGNITUDE,
                position: GridPosition { x: 0, y: 0 },
            });
        world.run_system_once(kinetic_damage_system).unwrap();
        assert!(world.get::<Health>(pop).unwrap().current < 100.0, "pop at ground zero is hurt");
        assert_eq!(world.get::<Health>(far_pop).unwrap().current, 100.0, "far pop untouched");
        assert!(
            world.get::<Structure>(building).unwrap().current_hp < 100.0,
            "nearby building is damaged"
        );
    }

    #[test]
    fn test_kinetic_damage_collapses_weak_building_to_ruin() {
        let mut world = base_world();
        let building = world
            .spawn((
                GridPosition { x: 0, y: 0 },
                Structure {
                    current_hp: 10.0,
                    max_hp: 100.0,
                },
                Building {
                    building_type: crate::layer1::building::BuildingType::Wall,
                },
            ))
            .id();
        world
            .resource_mut::<Events<KineticDamageEvent>>()
            .send(KineticDamageEvent {
                magnitude: KINETIC_MAGNITUDE,
                position: GridPosition { x: 0, y: 0 },
            });
        world.run_system_once(kinetic_damage_system).unwrap();
        // Despawn is deferred via Commands; run an empty pass to flush.
        world.run_system_once(kinetic_damage_system).unwrap();
        assert!(world.get::<Structure>(building).is_none(), "building destroyed");
        let mut q = world.query::<&Ruin>();
        assert_eq!(q.iter(&world).count(), 1, "a ruin remains");
        assert_eq!(count_events::<BuildingRemovedEvent>(&world), 1);
    }

    #[test]
    fn test_collision_chance_and_roll_bounds() {
        assert_eq!(collision_chance(0), 0.0);
        assert!((collision_chance(1) - 0.02).abs() < f32::EPSILON);
        assert_eq!(collision_chance(100), COLLISION_CHANCE_CAP);
        for i in 0..1000u64 {
            let r = collision_roll(i);
            assert!((0.0..1.0).contains(&r), "roll {r} out of range");
        }
    }

    #[test]
    fn test_trade_ship_collision_files_incident() {
        // 13 tethers hit the 0.25 cap; the deterministic roll
        // sequence must strike within 100 arrivals.
        let mut world = base_world();
        for _ in 0..13 {
            world.spawn(AtmosphericTether::new(10.0));
        }
        // Send all arrivals, then run once: a fresh EventReader per
        // run_system_once would otherwise re-read the buffered
        // history (the live schedule ages buffers via
        // update_event_buffer; a bare World does not).
        for _ in 0..100 {
            world
                .resource_mut::<Events<TradeShipArrivalEvent>>()
                .send(TradeShipArrivalEvent {
                    cargo_value: 100.0,
                    faction: "Test Traders".to_string(),
                });
        }
        world.run_system_once(tether_collision_system).unwrap();
        assert_eq!(world.resource::<TetherState>().arrivals_seen, 100);
        assert!(
            world.resource::<TetherState>().total_collisions >= 1,
            "expected at least one strike in 100 arrivals at cap chance"
        );
        assert!(count_events::<DiplomaticIncidentEvent>(&world) >= 1);
    }

    #[test]
    fn test_no_tethers_no_collisions() {
        let mut world = base_world();
        for _ in 0..10 {
            world
                .resource_mut::<Events<TradeShipArrivalEvent>>()
                .send(TradeShipArrivalEvent {
                    cargo_value: 100.0,
                    faction: "Test Traders".to_string(),
                });
            world.run_system_once(tether_collision_system).unwrap();
        }
        assert_eq!(world.resource::<TetherState>().total_collisions, 0);
    }

    #[test]
    fn test_reinforce_spends_metal_fail_closed() {
        let mut world = base_world();
        // No metal: nothing repaired.
        let tether = world
            .spawn(AtmosphericTether {
                efficiency: 10.0,
                integrity: 50.0,
                low_warned: true,
            })
            .id();
        assert_eq!(reinforce_tethers(&mut world), 0);
        assert_eq!(world.get::<AtmosphericTether>(tether).unwrap().integrity, 50.0);
        // With metal: +25 integrity, cost deducted, warning latch reset.
        world.resource_mut::<ColonyResources>().metal = 20.0;
        assert_eq!(reinforce_tethers(&mut world), 1);
        let t = world.get::<AtmosphericTether>(tether).unwrap();
        assert_eq!(t.integrity, 75.0);
        assert!(!t.low_warned);
        assert_eq!(world.resource::<ColonyResources>().metal, 15.0);
    }

    #[test]
    fn test_retract_is_safe() {
        let mut world = base_world();
        world.spawn(AtmosphericTether::new(10.0));
        world.spawn(AtmosphericTether::new(10.0));
        assert_eq!(retract_tethers(&mut world), 2);
        assert_eq!(tether_census(&mut world), 0);
        assert_eq!(count_events::<KineticDamageEvent>(&world), 0, "retraction never snaps");
        assert_eq!(world.resource::<TetherState>().total_snaps, 0);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for text in [
            TETHER_SNAP_TEXT,
            TETHER_LOW_TEXT,
            TETHER_COLLISION_TEXT,
            TETHER_COLLISION_REASON,
        ] {
            for banned in ["Skyhook", "Beanstalk", "Jack", "Rung", "Clarke", "Tsiolkovsky"] {
                assert!(!text.contains(banned), "banned term {banned} in tether text");
            }
        }
    }
}
