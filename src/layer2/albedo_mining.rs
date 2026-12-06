//! Spec 464: Albedo Mining.
//!
//! The colony planet wears a ring of ice. Mining it is the easiest
//! water in the system — and the ring is also the planet's shade:
//! a full ring reflects sunlight (albedo 0.8), a stripped ring
//! reflects almost nothing (albedo 0.2), and the Layer 1 colony
//! lives under the difference as a permanent, slowly rising global
//! temperature.
//!
//! ## Grounding audit (adapted to the real codebase)
//!
//! * **No `IceRing` / `Albedo` / planet entity existed in the spec's
//!   shape.** Layer 2 planets are real entities (`SystemBody` +
//!   `OrbitalBody`, the colony planet marked with
//!   [`ColonyLocation`][crate::layer2::generation::ColonyLocation]),
//!   so `IceRing` and `Albedo` are components on that planet entity —
//!   the same pattern spec 407's `PlanetaryRing` uses. The debris
//!   ring of spec 407 and this ice ring are different rings with
//!   different jobs (hazard/shadow band vs. water/climate); neither
//!   duplicates the other.
//! * **No `GlobalTemperature` resource exists.** The real global
//!   temperature is the Layer 1
//!   [`TemperatureGrid`][crate::layer1::temperature::TemperatureGrid]
//!   `ambient`, recomputed every tick by `update_temperature_system`
//!   from the season. Following the spec 403 dysonian / spec 407
//!   ring-shadow precedent, this module mirrors the colony ring into
//!   the [`AlbedoState`] ledger and `update_temperature_system` adds
//!   the ledger's `temp_offset` to the ambient it computes. With no
//!   ice ring the ledger is inactive and the term is an exact no-op.
//!   [`global_temperature`] keeps the spec sketch's pure formula as a
//!   testable function over that real seam.
//! * **Balance (§7).** The spec sketch's `(1.0 - albedo) * 50.0`
//!   would swing the planet +30 C between a full and a stripped ring
//!   — an instant catastrophe, not a slow theft of shade. The real
//!   scale is damped: the offset is measured from the pristine ring
//!   (`(0.8 - albedo) * 20.0`), so a full ring contributes +0 C, a
//!   stripped ring +12 C, and a standard 100-mass mining run (10% of
//!   the ring) raises the planet by only +1.2 C.
//! * **Resource output (§5).** Mined ice pays into the real
//!   [`ColonyResources`] water stockpile via its `add_water` clamp
//!   (the subterranean-sea precedent) at [`WATER_PER_MASS`] water per
//!   mass — no parallel ledger is invented. There is no separate
//!   `Ice` resource type in the real ledger; water is what ice is for.
//! * All names are original and generic ("ice ring" and "albedo" are
//!   ordinary scientific terms). See the IP-guard test.

use bevy_ecs::prelude::*;

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::resources::ColonyResources;
use crate::layer2::generation::ColonyLocation;
use crate::layer2::system::SystemBody;

/// Albedo of a pristine, unmined ice ring.
pub const FULL_ALBEDO: f32 = 0.8;
/// Albedo of a fully stripped ring (bare rock and dust).
pub const EMPTY_ALBEDO: f32 = 0.2;
/// Mass of a freshly spawned ice ring.
pub const DEFAULT_ICE_RING_MASS: f32 = 1000.0;
/// Celsius of global warming per point of albedo lost, measured from
/// the pristine ring: full depletion is +12 C, never a spike.
pub const TEMP_PER_ALBEDO_LOSS: f32 = 20.0;
/// Water paid into the colony stockpile per unit of ring mass mined.
pub const WATER_PER_MASS: f32 = 0.1;

/// Albedo for a ring at `current / total` mass ratio (spec §4
/// formula, verbatim): 0.8 full, 0.2 empty, linear between.
#[must_use]
pub fn albedo_for_ratio(ratio: f32) -> f32 {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    EMPTY_ALBEDO + (FULL_ALBEDO - EMPTY_ALBEDO) * ratio
}

/// Global temperature offset (Celsius) for an albedo value: how much
/// warmer the planet runs than it did under a pristine ring.
#[must_use]
pub fn temp_offset_for_albedo(albedo: f32) -> f32 {
    let lost = (FULL_ALBEDO - albedo).clamp(0.0, FULL_ALBEDO - EMPTY_ALBEDO);
    lost * TEMP_PER_ALBEDO_LOSS
}

/// The spec sketch's global-temperature formula over the real seam:
/// a base temperature plus the albedo offset.
#[must_use]
pub fn global_temperature(base: f32, albedo: f32) -> f32 {
    base + temp_offset_for_albedo(albedo)
}

/// An ice ring around a planet: mineable mass that is also shade.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct IceRing {
    /// Mass the ring spawned with.
    pub total_mass: f32,
    /// Mass remaining.
    pub current_mass: f32,
}

impl IceRing {
    /// A pristine ring of the given total mass.
    #[must_use]
    pub fn new(total_mass: f32) -> Self {
        let total_mass = total_mass.max(0.0);
        Self {
            total_mass,
            current_mass: total_mass,
        }
    }

    /// Fraction of the ring remaining (1.0 pristine, 0.0 stripped).
    #[must_use]
    pub fn ratio(&self) -> f32 {
        if self.total_mass <= 0.0 {
            0.0
        } else {
            (self.current_mass / self.total_mass).clamp(0.0, 1.0)
        }
    }

    /// Albedo this ring currently gives its planet.
    #[must_use]
    pub fn albedo(&self) -> f32 {
        albedo_for_ratio(self.ratio())
    }
}

impl Default for IceRing {
    fn default() -> Self {
        Self::new(DEFAULT_ICE_RING_MASS)
    }
}

/// A planet's reflectivity. Kept in sync with its [`IceRing`] by
/// [`mine_ice_ring_system`]; a standalone `Albedo` (no ring) is left
/// alone.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Albedo {
    /// Reflectivity, 0.2 (stripped) to 0.8 (pristine ring).
    pub value: f32,
}

impl Default for Albedo {
    fn default() -> Self {
        Self { value: FULL_ALBEDO }
    }
}

/// Mine `amount` of mass from the ice ring of `planet`.
#[derive(Event, Debug, Clone, Copy)]
pub struct MineIceRingEvent {
    /// The ringed planet entity.
    pub planet: Entity,
    /// Mass to extract (clamped to what remains).
    pub amount: f32,
}

/// Layer 1 climate ledger for the colony planet's ice ring: the
/// mirror the real temperature system reads (the spec 403 / 407
/// ledger pattern). Inactive (all-zero offset) when the colony
/// planet has no ice ring.
#[derive(Resource, Debug, Clone)]
pub struct AlbedoState {
    /// Whether the colony planet currently wears an ice ring.
    pub has_ring: bool,
    /// The colony planet's current albedo.
    pub albedo: f32,
    /// Ring mass remaining on the colony planet.
    pub current_mass: f32,
    /// Ring mass the colony planet spawned with.
    pub total_mass: f32,
    /// Celsius added to the Layer 1 ambient by albedo loss.
    pub temp_offset: f32,
    /// Total mass mined over the run.
    pub total_mined: f32,
    /// Total water yielded over the run (before stockpile clamping).
    pub water_yielded: f32,
    /// Highest chronicle threshold level already written (0..=3).
    pub chronicled_level: u8,
}

impl Default for AlbedoState {
    fn default() -> Self {
        Self {
            has_ring: false,
            albedo: FULL_ALBEDO,
            current_mass: 0.0,
            total_mass: 0.0,
            temp_offset: 0.0,
            total_mined: 0.0,
            water_yielded: 0.0,
            chronicled_level: 0,
        }
    }
}

/// Chronicle threshold level for an albedo: 1 below 0.6 (the ring is
/// visibly thinning), 2 below 0.4 (the shade is failing), 3 at a
/// stripped ring.
#[must_use]
pub fn albedo_chronicle_level(albedo: f32, current_mass: f32) -> u8 {
    if current_mass <= 0.0 || albedo <= EMPTY_ALBEDO + 0.01 {
        3
    } else if albedo < 0.4 {
        2
    } else if albedo < 0.6 {
        1
    } else {
        0
    }
}

/// Mining system (spec §4, adapted): each event strips mass from the
/// target planet's ring, recomputes its albedo from the remaining
/// ratio, and pays the mined ice into the real colony water
/// stockpile.
pub fn mine_ice_ring_system(
    mut events: EventReader<MineIceRingEvent>,
    mut query: Query<(&mut IceRing, &mut Albedo)>,
    resources: Option<ResMut<ColonyResources>>,
    state: Option<ResMut<AlbedoState>>,
) {
    let mut resources = resources;
    let mut state = state;
    for event in events.read() {
        if !event.amount.is_finite() || event.amount <= 0.0 {
            continue;
        }
        let Ok((mut ring, mut albedo)) = query.get_mut(event.planet) else {
            continue;
        };
        let mined = event.amount.min(ring.current_mass).max(0.0);
        if mined <= 0.0 {
            continue;
        }
        ring.current_mass -= mined;
        albedo.value = ring.albedo();
        let water = mined * WATER_PER_MASS;
        if let Some(res) = resources.as_mut() {
            res.add_water(water);
        }
        if let Some(state) = state.as_mut() {
            state.total_mined += mined;
            state.water_yielded += water;
        }
    }
}

/// Mirror the colony planet's ice ring into the [`AlbedoState`]
/// ledger (preferring the [`ColonyLocation`] planet when several
/// planets are ringed) and chronicle the major albedo thresholds
/// the first time each is crossed.
pub fn update_albedo_state_system(
    rings: Query<(&IceRing, &Albedo, Option<&ColonyLocation>)>,
    state: Option<ResMut<AlbedoState>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let mut colony: Option<(&IceRing, &Albedo)> = None;
    let mut first: Option<(&IceRing, &Albedo)> = None;
    for (ring, albedo, location) in &rings {
        if first.is_none() {
            first = Some((ring, albedo));
        }
        if location.is_some() {
            colony = Some((ring, albedo));
            break;
        }
    }
    let Some(mut state) = state else { return };
    let Some((ring, albedo)) = colony.or(first) else {
        state.has_ring = false;
        state.temp_offset = 0.0;
        return;
    };
    state.has_ring = true;
    state.albedo = albedo.value;
    state.current_mass = ring.current_mass;
    state.total_mass = ring.total_mass;
    state.temp_offset = temp_offset_for_albedo(albedo.value);
    let level = albedo_chronicle_level(albedo.value, ring.current_mass);
    if level > state.chronicled_level {
        state.chronicled_level = level;
        let text = match level {
            1 => "THE THINNING RING: the colony planet's ice ring has been mined past the point where its loss shows in the sky — the shade is thinning, and the world below is beginning to warm.",
            2 => "THE FAILING SHADE: the ice ring is less than half what it was. Its water fills the colony's tanks; its absence fills the colony's summers.",
            _ => "THE STOLEN SHADE: the ice ring is gone — mined to the last glittering shard. The planet turns under a bare, bright sky, permanently warmer for what was taken.",
        };
        chronicle.send(AddChronicleEvent {
            text: text.to_string(),
            importance: EventImportance::Major,
        });
    }
}

// ---------------------------------------------------------------------------
// World helpers (headless / census)
// ---------------------------------------------------------------------------

/// Census of the albedo layer for STATS / panels.
#[derive(Debug, Clone, Copy, Default)]
pub struct AlbedoCensus {
    /// Ice-ringed planets in the system.
    pub rings: usize,
    /// Whether the colony planet wears an ice ring.
    pub has_ring: bool,
    /// Colony planet albedo (pristine when no ring).
    pub albedo: f32,
    /// Colony ring mass remaining.
    pub current_mass: f32,
    /// Colony ring mass at spawn.
    pub total_mass: f32,
    /// Celsius of warming from albedo loss.
    pub temp_offset: f32,
    /// Total water yielded by ring mining.
    pub water_yielded: f32,
}

/// Census of the ice-ring layer, preferring the live ledger (it is
/// what temperature actually applies).
#[must_use]
pub fn albedo_census(world: &mut World) -> AlbedoCensus {
    let rings = {
        let mut q = world.query::<&IceRing>();
        q.iter(world).count()
    };
    if let Some(state) = world.get_resource::<AlbedoState>() {
        if state.has_ring || rings > 0 {
            return AlbedoCensus {
                rings,
                has_ring: state.has_ring,
                albedo: state.albedo,
                current_mass: state.current_mass,
                total_mass: state.total_mass,
                temp_offset: state.temp_offset,
                water_yielded: state.water_yielded,
            };
        }
    }
    // No live ledger: derive from the colony ring directly.
    let colony = {
        let mut q = world.query_filtered::<(&IceRing, &Albedo), With<ColonyLocation>>();
        q.iter(world).next().map(|(r, a)| (*r, *a))
    }
    .or_else(|| {
        let mut q = world.query::<(&IceRing, &Albedo)>();
        q.iter(world).next().map(|(r, a)| (*r, *a))
    });
    match colony {
        Some((ring, albedo)) => AlbedoCensus {
            rings,
            has_ring: true,
            albedo: albedo.value,
            current_mass: ring.current_mass,
            total_mass: ring.total_mass,
            temp_offset: temp_offset_for_albedo(albedo.value),
            water_yielded: 0.0,
        },
        None => AlbedoCensus {
            rings,
            ..AlbedoCensus::default()
        },
    }
}

/// Compact STATS label, e.g. `0.80alb/1000mass/+0.0C` (no spaces), or
/// `none` when the colony planet has no ice ring.
#[must_use]
pub fn albedo_stats_label(world: &mut World) -> String {
    let census = albedo_census(world);
    if !census.has_ring {
        return "none".to_string();
    }
    format!(
        "{:.2}alb/{:.0}mass/+{:.1}C",
        census.albedo, census.current_mass, census.temp_offset
    )
}

/// Give the colony planet an ice ring (the headless `ice_ring` leg):
/// finds the [`ColonyLocation`] planet (falling back to any
/// `SystemBody`, then to a freshly spawned colony planet), attaches
/// a pristine ring of `total_mass` if it has none, refreshes the
/// ledger, and returns the planet entity.
pub fn ensure_ice_ring(world: &mut World, total_mass: f32) -> Entity {
    let existing = {
        let mut q = world.query_filtered::<Entity, With<ColonyLocation>>();
        q.iter(world).next()
    }
    .or_else(|| {
        let mut q = world.query_filtered::<Entity, With<SystemBody>>();
        q.iter(world).next()
    });
    let planet = match existing {
        Some(planet) => planet,
        None => world.spawn((SystemBody, ColonyLocation)).id(),
    };
    if world.get::<IceRing>(planet).is_none() {
        world
            .entity_mut(planet)
            .insert((IceRing::new(total_mass), Albedo { value: FULL_ALBEDO }));
    }
    world.init_resource::<AlbedoState>();
    world.init_resource::<Events<AddChronicleEvent>>();
    let mut schedule = Schedule::default();
    schedule.add_systems(update_albedo_state_system);
    schedule.run(world);
    planet
}

/// Mine the colony planet's ice ring directly (the headless
/// `mine_ring` leg) and return the mass actually mined.
///
/// This deliberately does NOT route through the world's
/// `Events<MineIceRingEvent>` buffer: the simulation schedule's
/// reader would read the same buffered event again on the next
/// tick and mine twice (caught in the first live playtest — the
/// ring lost a second 100 mass during `tick 100`). It applies the
/// same clamped math as [`mine_ice_ring_system`] directly, pays
/// the same water, then refreshes the ledger through the real
/// sync system.
pub fn mine_colony_ice_ring(world: &mut World, amount: f32) -> f32 {
    let planet = ensure_ice_ring(world, DEFAULT_ICE_RING_MASS);
    if !amount.is_finite() || amount <= 0.0 {
        return 0.0;
    }
    let mined = {
        let Some((mut ring, mut albedo)) = world
            .query::<(&mut IceRing, &mut Albedo)>()
            .get_mut(world, planet)
            .ok()
        else {
            return 0.0;
        };
        let mined = amount.min(ring.current_mass).max(0.0);
        ring.current_mass -= mined;
        albedo.value = ring.albedo();
        mined
    };
    if mined > 0.0 {
        let water = mined * WATER_PER_MASS;
        world.init_resource::<ColonyResources>();
        world.resource_mut::<ColonyResources>().add_water(water);
        world.init_resource::<AlbedoState>();
        let mut state = world.resource_mut::<AlbedoState>();
        state.total_mined += mined;
        state.water_yielded += water;
    }
    world.init_resource::<Events<AddChronicleEvent>>();
    let mut schedule = Schedule::default();
    schedule.add_systems(update_albedo_state_system);
    schedule.run(world);
    mined
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn ring_world() -> (World, Entity) {
        let mut world = World::new();
        world.init_resource::<Events<MineIceRingEvent>>();
        world.insert_resource(ColonyResources::default());
        world.insert_resource(AlbedoState::default());
        world.init_resource::<Events<AddChronicleEvent>>();
        let planet = world
            .spawn((
                ColonyLocation,
                IceRing::new(1000.0),
                Albedo { value: FULL_ALBEDO },
            ))
            .id();
        (world, planet)
    }

    fn run_mining(world: &mut World) {
        let mut schedule = Schedule::default();
        schedule.add_systems((mine_ice_ring_system, update_albedo_state_system).chain());
        schedule.run(world);
    }

    // -- Spec §3 RED tests, adapted to real types (see the audit:
    //    `GlobalTemperature` -> the real TemperatureGrid seam via
    //    `global_temperature` / `AlbedoState`, planet = a real
    //    ColonyLocation entity). --

    #[test]
    fn test_ice_ring_mining_reduces_albedo() {
        let (mut world, planet) = ring_world();
        world.send_event(MineIceRingEvent {
            planet,
            amount: 100.0,
        });
        run_mining(&mut world);
        let albedo = world.get::<Albedo>(planet).unwrap();
        assert!(albedo.value < 0.8, "albedo was {}", albedo.value);
        assert!((albedo.value - 0.74).abs() < 0.001);
        let ring = world.get::<IceRing>(planet).unwrap();
        assert!((ring.current_mass - 900.0).abs() < 0.001);
    }

    #[test]
    fn test_reduced_albedo_increases_global_temperature() {
        let initial = global_temperature(20.0, FULL_ALBEDO);
        let warmed = global_temperature(20.0, EMPTY_ALBEDO);
        assert!(warmed > initial);
        assert!((initial - 20.0).abs() < 0.001, "pristine ring adds no heat");
        assert!((warmed - 32.0).abs() < 0.001, "stripped ring caps at +12C");
    }

    #[test]
    fn test_albedo_formula_endpoints() {
        assert!((albedo_for_ratio(1.0) - 0.8).abs() < 0.001);
        assert!((albedo_for_ratio(0.0) - 0.2).abs() < 0.001);
        assert!((albedo_for_ratio(0.5) - 0.5).abs() < 0.001);
        assert!((albedo_for_ratio(2.0) - 0.8).abs() < 0.001, "ratio clamps");
    }

    #[test]
    fn test_mining_yields_water_to_real_stockpile() {
        let (mut world, planet) = ring_world();
        let before = world.resource::<ColonyResources>().water;
        world.send_event(MineIceRingEvent {
            planet,
            amount: 100.0,
        });
        run_mining(&mut world);
        let after = world.resource::<ColonyResources>().water;
        assert!(
            (after - before - 10.0).abs() < 0.001,
            "100 mass at {WATER_PER_MASS} water/mass should pay 10 water, got {}",
            after - before
        );
        let state = world.resource::<AlbedoState>();
        assert!((state.total_mined - 100.0).abs() < 0.001);
        assert!((state.water_yielded - 10.0).abs() < 0.001);
    }

    #[test]
    fn test_mining_clamps_at_empty_and_never_spikes() {
        let (mut world, planet) = ring_world();
        // One standard run: 10% of the ring, at most +1.2C (§7 balance).
        world.send_event(MineIceRingEvent {
            planet,
            amount: 100.0,
        });
        run_mining(&mut world);
        let offset = world.resource::<AlbedoState>().temp_offset;
        assert!(offset <= 1.21, "single run spiked temperature: +{offset}C");
        // Over-mining clamps at zero mass / empty albedo, never below.
        world.send_event(MineIceRingEvent {
            planet,
            amount: 999_999.0,
        });
        run_mining(&mut world);
        let ring = world.get::<IceRing>(planet).unwrap();
        assert_eq!(ring.current_mass, 0.0);
        let albedo = world.get::<Albedo>(planet).unwrap();
        assert!((albedo.value - EMPTY_ALBEDO).abs() < 0.001);
        // Mining an empty ring is a no-op.
        world.send_event(MineIceRingEvent {
            planet,
            amount: 100.0,
        });
        run_mining(&mut world);
        assert_eq!(world.get::<IceRing>(planet).unwrap().current_mass, 0.0);
    }

    #[test]
    fn test_ledger_sync_and_chronicle_threshold() {
        let (mut world, planet) = ring_world();
        world.send_event(MineIceRingEvent {
            planet,
            amount: 500.0,
        });
        run_mining(&mut world);
        let state = world.resource::<AlbedoState>();
        assert!(state.has_ring);
        assert!((state.albedo - 0.5).abs() < 0.001);
        assert!((state.temp_offset - 6.0).abs() < 0.001);
        assert_eq!(state.chronicled_level, 1, "crossing 0.6 chronicles once");
        // Syncing again at the same albedo does not re-chronicle.
        // (Only the ledger system re-runs here: a fresh Schedule has
        // a fresh EventReader, which would re-read the still-buffered
        // mining event — a test-harness artifact, not production
        // behaviour, since the real schedule reuses system state.)
        let mut schedule = Schedule::default();
        schedule.add_systems(update_albedo_state_system);
        schedule.run(&mut world);
        assert_eq!(world.resource::<AlbedoState>().chronicled_level, 1);
    }

    #[test]
    fn test_albedo_offset_reaches_temperature_grid_ambient() {
        use crate::layer1::seasons::SeasonState;
        use crate::layer1::temperature::{update_temperature_system, TemperatureGrid};
        use crate::layer1::terrain::{TerrainGrid, TerrainType};
        let mut world = World::new();
        world.insert_resource(TemperatureGrid::new(10, 10, 15.0));
        world.insert_resource(SeasonState::default()); // Spring: 15C base
        world.insert_resource(TerrainGrid {
            width: 10,
            height: 10,
            tiles: vec![TerrainType::Grass; 100],
        });
        world.insert_resource(AlbedoState {
            has_ring: true,
            albedo: EMPTY_ALBEDO,
            temp_offset: temp_offset_for_albedo(EMPTY_ALBEDO),
            ..AlbedoState::default()
        });
        world.run_system_once(update_temperature_system).unwrap();
        let grid = world.resource::<TemperatureGrid>();
        assert!(
            (grid.ambient - 27.0).abs() < 0.001,
            "ambient should be 15 base + 12 albedo = 27, was {}",
            grid.ambient
        );
    }

    #[test]
    fn test_no_ring_is_exact_noop_for_temperature() {
        use crate::layer1::seasons::SeasonState;
        use crate::layer1::temperature::{update_temperature_system, TemperatureGrid};
        use crate::layer1::terrain::{TerrainGrid, TerrainType};
        let mut world = World::new();
        world.insert_resource(TemperatureGrid::new(10, 10, 15.0));
        world.insert_resource(SeasonState::default());
        world.insert_resource(TerrainGrid {
            width: 10,
            height: 10,
            tiles: vec![TerrainType::Grass; 100],
        });
        world.insert_resource(AlbedoState::default());
        world.run_system_once(update_temperature_system).unwrap();
        assert!((world.resource::<TemperatureGrid>().ambient - 15.0).abs() < 0.001);
    }

    #[test]
    fn test_ensure_and_mine_helpers() {
        let mut world = World::new();
        world.insert_resource(ColonyResources::default());
        let planet = ensure_ice_ring(&mut world, DEFAULT_ICE_RING_MASS);
        assert!(world.get::<IceRing>(planet).is_some());
        let mined = mine_colony_ice_ring(&mut world, 250.0);
        assert!((mined - 250.0).abs() < 0.001);
        let census = albedo_census(&mut world);
        assert!(census.has_ring);
        assert!((census.current_mass - 750.0).abs() < 0.001);
        assert!(albedo_stats_label(&mut world).contains("alb/"));
    }

    #[test]
    fn test_ip_guard_albedo_mining() {
        let src = include_str!("albedo_mining.rs");
        // concat! keeps the full terms out of this file's own text.
        for banned in [
            concat!("Ho", "th"),
            concat!("Arra", "kis"),
            concat!("Du", "ne"),
            concat!("Star ", "Wars"),
            concat!("Hitch", "hiker"),
        ] {
            assert!(
                !src.contains(banned),
                "banned franchise term {banned:?} in albedo_mining.rs"
            );
        }
    }
}
