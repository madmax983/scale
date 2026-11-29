//! Spec 439: The Subterranean Sea — mining deep enough breaches an
//! underground ocean.
//!
//! Grounding audit / adaptations from the spec's mock sketch:
//! - Spec mocks `TerrainGridTile { depth, mined }` as the mined tile and
//!   `AbyssalSeaTile` as a component inserted onto it — kept verbatim, so
//!   the RED tests adapt with minimal changes. Depth is a plain `i32`
//!   (the real [`TerrainGrid`] is a 2-D surface grid with no depth axis;
//!   depth lives on the mined tile, exactly as the sketch has it).
//! - Spec mocks `ColonyResources { water, food }` — the REAL
//!   [`crate::layer1::resources::ColonyResources`] already carries
//!   `water` / `max_water` and an `add_water` clamp helper; used directly.
//! - REFACTOR (miner skill): the sketch's free-floating
//!   `BreachedIncorrectly` marker is now *derived* — a [`BreachSkill`]
//!   component on the mined tile records the mining pop's
//!   [`SkillType::Mining`][crate::layer1::skills::SkillType] level
//!   (level = `floor(sqrt(xp/100))`, see [`crate::layer1::skills::Skills`]).
//!   Miners below [`SAFE_MINING_LEVEL`] breach incorrectly and flood.
//!   An explicitly spawned `BreachedIncorrectly` marker is still honored
//!   (the RED flooding test uses it directly).
//! - REFACTOR (WaterPump): passive seep is deliberately tiny
//!   ([`SEEP_PER_TICK`]); the bulk of the water comes from
//!   [`BuildingType::WaterPump`][crate::layer1::building::BuildingType]
//!   buildings (marker [`WaterPump`]) within [`PUMP_RANGE`] of a sea
//!   tile. Flooded sea tiles yield nothing — a flooded breach must be
//!   dealt with, not farmed. This deviates from the REFACTOR line
//!   "replacing the passive resource gain" only in keeping the RED
//!   test's small passive gain; pumps are the safe harness in practice.
//! - REFACTOR (predators): [`AbyssalPredator`] spawns carry a real
//!   [`crate::layer1::fauna::Fauna`] component (wolf chassis,
//!   longer detection range) plus real `Health`, so the existing
//!   `fauna_behavior_system` hunts nearby pops with no new AI.
//! - The sketch's predator system ticked `Time::delta_seconds`; the
//!   sim is tick-based everywhere else, so instability accrues
//!   [`INSTABILITY_PER_TICK`] per tick. At [`PREDATOR_INSTABILITY`]
//!   a predator emerges and instability resets — deterministic, as
//!   the RED test requires.
//! - Flooding writes through to the real [`TerrainGrid`]: the 3x3
//!   around a flooded breach (by [`GridPosition`]) becomes
//!   `TerrainType::Water` (unwalkable), so pathfinding and site
//!   selection respect the flood with no extra plumbing.
//!
//! All names and strings are original; concept only, no borrowed IP.

use crate::layer1::architecture::building::{Building, BuildingType};
use crate::layer1::biology::health::Health;
use crate::layer1::economy::resources::ColonyResources;
use crate::layer1::fauna::{Fauna, FaunaType};
use crate::layer1::map::GridPosition;
use crate::layer1::nature::terrain::{TerrainGrid, TerrainType};
use bevy_ecs::prelude::*;

/// Depth at (or past) which a mined tile breaches the sea.
pub const BREACH_DEPTH: i32 = 100;
/// Mining skill level at/above which a breach is controlled (no flood).
pub const SAFE_MINING_LEVEL: u32 = 3;
/// Passive water seep per sea tile per tick (pumps are the real source).
pub const SEEP_PER_TICK: f32 = 0.5;
/// Water per tick a pump draws from each in-range sea tile.
pub const PUMP_PER_TICK: f32 = 2.0;
/// Chebyshev range within which a pump can draw from a sea tile.
pub const PUMP_RANGE: i32 = 3;
/// Instability accrued per sea tile per tick.
pub const INSTABILITY_PER_TICK: f32 = 1.0;
/// Instability at which an abyssal predator emerges.
pub const PREDATOR_INSTABILITY: f32 = 100.0;
/// Chronicle text when the sea is first breached.
pub const SEA_BREACH_TEXT: &str =
    "The picks break through — and below the rock, an ocean moves in the dark.";
/// Chronicle text when a breach floods.
pub const SEA_FLOOD_TEXT: &str =
    "The breach was cut wrong. Black water takes the deep workings.";
/// Chronicle text when a predator emerges.
pub const SEA_PREDATOR_TEXT: &str =
    "Something vast and patient rises from the subterranean sea.";

/// A mined tile in the deep workings (spec sketch type, kept verbatim).
#[derive(Component, Debug, Clone, Copy)]
pub struct TerrainGridTile {
    /// How deep this tile was mined.
    pub depth: i32,
    /// Whether mining has been completed here.
    pub mined: bool,
}

/// The mining skill level of the pop who mined a tile. Drives whether
/// the breach is controlled (REFACTOR: skill-tied incorrect breaches).
#[derive(Component, Debug, Clone, Copy)]
pub struct BreachSkill {
    /// `Skills::get_level(SkillType::Mining)` of the miner.
    pub mining_level: u32,
}

/// Marker: this breach was cut incorrectly and will flood.
#[derive(Component, Debug, Clone, Copy)]
pub struct BreachedIncorrectly;

/// Marker: this tile is flooded by sea water.
#[derive(Component, Debug, Clone, Copy)]
pub struct FloodedTile;

/// A tile that has breached into the subterranean sea.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct AbyssalSeaTile {
    /// Builds toward a predator emergence at [`PREDATOR_INSTABILITY`].
    pub instability: f32,
}

/// Marker for an abyssal predator (also carries a real `Fauna`).
#[derive(Component, Debug, Clone, Copy)]
pub struct AbyssalPredator;

/// Marker for a water pump installation (synced from
/// `BuildingType::WaterPump` buildings, or spawned directly in tests).
#[derive(Component, Debug, Clone, Copy)]
pub struct WaterPump;

/// Bookkeeping ledger for the subterranean sea.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct SubterraneanSeaState {
    /// Total sea breaches discovered.
    pub breaches: u32,
    /// Total flooding events.
    pub floods: u32,
    /// Total predators spawned.
    pub predators_spawned: u32,
    /// Total water drawn by pumps.
    pub water_pumped: f32,
}

/// Whether a miner of this Mining level breaches in a controlled way.
#[must_use]
pub const fn is_safe_breach(mining_level: u32) -> bool {
    mining_level >= SAFE_MINING_LEVEL
}

/// Discovery: mined tiles at/past [`BREACH_DEPTH`] become sea tiles.
/// Low-skill miners (per [`BreachSkill`]) breach incorrectly.
#[allow(clippy::type_complexity)]
pub fn subterranean_sea_discovery_system(
    mut commands: Commands,
    tiles: Query<
        (Entity, &TerrainGridTile, Option<&BreachSkill>),
        (Without<AbyssalSeaTile>, Without<BreachedIncorrectly>),
    >,
    mut state: Option<ResMut<SubterraneanSeaState>>,
) {
    for (entity, tile, skill) in &tiles {
        if tile.mined && tile.depth >= BREACH_DEPTH {
            commands.entity(entity).insert(AbyssalSeaTile::default());
            if let Some(state) = state.as_deref_mut() {
                state.breaches += 1;
            }
            if let Some(skill) = skill {
                if !is_safe_breach(skill.mining_level) {
                    commands.entity(entity).insert(BreachedIncorrectly);
                }
            }
        }
    }
}

/// Flooding: incorrectly breached tiles flood themselves and, when a
/// real [`TerrainGrid`] + [`GridPosition`] are present, turn their
/// 3x3 neighborhood into (unwalkable) water terrain.
#[allow(clippy::type_complexity)]
pub fn subterranean_sea_flooding_system(
    mut commands: Commands,
    tiles: Query<(Entity, Option<&GridPosition>), (With<BreachedIncorrectly>, Without<FloodedTile>)>,
    mut grid: Option<ResMut<TerrainGrid>>,
    mut state: Option<ResMut<SubterraneanSeaState>>,
) {
    for (entity, pos) in &tiles {
        commands.entity(entity).insert(FloodedTile);
        if let Some(state) = state.as_deref_mut() {
            state.floods += 1;
        }
        if let (Some(grid), Some(pos)) = (grid.as_deref_mut(), pos) {
            for dy in -1..=1_i32 {
                for dx in -1..=1_i32 {
                    let x = pos.x + dx;
                    let y = pos.y + dy;
                    if x >= 0 && y >= 0 {
                        #[allow(clippy::cast_sign_loss)]
                        grid.set(x as usize, y as usize, TerrainType::Water);
                    }
                }
            }
        }
    }
}

/// Water seep: unflooded sea tiles passively provide a trickle of
/// water to the real colony ledger.
pub fn subterranean_sea_water_system(
    sea: Query<&AbyssalSeaTile, Without<FloodedTile>>,
    mut resources: Option<ResMut<ColonyResources>>,
) {
    if let Some(resources) = resources.as_deref_mut() {
        for _tile in &sea {
            resources.add_water(SEEP_PER_TICK);
        }
    }
}

/// Sync: `BuildingType::WaterPump` buildings gain the [`WaterPump`]
/// marker so the pump system (and tests) can query them uniformly.
pub fn subterranean_sea_pump_sync_system(
    mut commands: Commands,
    buildings: Query<(Entity, &Building), Without<WaterPump>>,
) {
    for (entity, building) in &buildings {
        if building.building_type == BuildingType::WaterPump {
            commands.entity(entity).insert(WaterPump);
        }
    }
}

/// Pumps: each pump draws [`PUMP_PER_TICK`] from every unflooded sea
/// tile within [`PUMP_RANGE`] — the safe way to harness the sea.
pub fn subterranean_sea_pump_system(
    pumps: Query<&GridPosition, With<WaterPump>>,
    sea: Query<&GridPosition, (With<AbyssalSeaTile>, Without<FloodedTile>)>,
    mut resources: Option<ResMut<ColonyResources>>,
    mut state: Option<ResMut<SubterraneanSeaState>>,
) {
    let mut drawn = 0.0_f32;
    for pump_pos in &pumps {
        for sea_pos in &sea {
            if pump_pos.distance_chebyshev(*sea_pos) <= PUMP_RANGE as u32 {
                drawn += PUMP_PER_TICK;
            }
        }
    }
    if drawn > 0.0 {
        if let Some(resources) = resources.as_deref_mut() {
            resources.add_water(drawn);
        }
        if let Some(state) = state.as_deref_mut() {
            state.water_pumped += drawn;
        }
    }
}

/// Predators: sea instability accrues per tick; at the threshold a
/// predator (real `Fauna`, hunted by the existing fauna AI) emerges.
pub fn subterranean_sea_predator_system(
    mut commands: Commands,
    mut sea: Query<(&mut AbyssalSeaTile, Option<&GridPosition>)>,
    mut state: Option<ResMut<SubterraneanSeaState>>,
) {
    for (mut tile, pos) in &mut sea {
        tile.instability += INSTABILITY_PER_TICK;
        if tile.instability >= PREDATOR_INSTABILITY {
            tile.instability = 0.0;
            let at = pos.copied().unwrap_or(GridPosition { x: 0, y: 0 });
            commands.spawn((
                AbyssalPredator,
                Fauna {
                    fauna_type: FaunaType::Wolf,
                    detection_range: 12.0,
                    ..Fauna::default()
                },
                at,
                Health {
                    current: 60.0,
                    max: 60.0,
                    has_rust_lung: false,
                },
            ));
            if let Some(state) = state.as_deref_mut() {
                state.predators_spawned += 1;
            }
        }
    }
}

/// Census for headless STATS / debug: (sea tiles, flooded, predators).
#[must_use]
pub fn subsea_census(world: &mut World) -> (usize, usize, usize) {
    let sea = world.query::<&AbyssalSeaTile>().iter(world).count();
    let flooded = world.query::<&FloodedTile>().iter(world).count();
    let predators = world.query::<&AbyssalPredator>().iter(world).count();
    (sea, flooded, predators)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    fn setup_test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_systems(
            Update,
            (
                subterranean_sea_discovery_system,
                subterranean_sea_flooding_system,
                subterranean_sea_water_system,
                subterranean_sea_pump_system,
                subterranean_sea_predator_system,
            )
                .chain(),
        );
        app
    }

    // --- Spec RED tests, adapted (see module docs) ---

    #[test]
    fn test_mining_breaches_sea() {
        let mut app = setup_test_app();
        let tile = app
            .world_mut()
            .spawn(TerrainGridTile { depth: 100, mined: true })
            .id();
        app.update();
        assert!(
            app.world().get::<AbyssalSeaTile>(tile).is_some(),
            "Mining past depth threshold should breach the sea"
        );
    }

    #[test]
    fn test_sea_provides_water() {
        let mut app = setup_test_app();
        app.world_mut().spawn(AbyssalSeaTile::default());
        app.world_mut().insert_resource(ColonyResources::default());
        app.update();
        let resources = app.world().resource::<ColonyResources>();
        assert!(resources.water > 0.0, "Sea tiles should passively provide water resources");
    }

    #[test]
    fn test_sea_spawns_predator() {
        let mut app = setup_test_app();
        app.world_mut().spawn((
            AbyssalSeaTile { instability: 100.0 },
            GridPosition { x: 0, y: 0 },
        ));
        app.update();
        let predators = app.world_mut().query::<&AbyssalPredator>().iter(app.world()).count();
        assert_eq!(predators, 1, "Abyssal Sea should spawn a predator when instability reaches threshold");
        // The predator is a real fauna the existing fauna AI can drive.
        let fauna = app.world_mut().query::<&Fauna>().iter(app.world()).count();
        assert_eq!(fauna, 1, "predator should carry a real Fauna component");
    }

    #[test]
    fn test_incorrect_breach_causes_flooding() {
        let mut app = setup_test_app();
        let tile = app
            .world_mut()
            .spawn((TerrainGridTile { depth: 100, mined: true }, BreachedIncorrectly))
            .id();
        app.update();
        assert!(
            app.world().get::<FloodedTile>(tile).is_some(),
            "Incorrect breach should flood the area"
        );
    }

    // --- Adaptation / REFACTOR tests ---

    #[test]
    fn test_shallow_mining_does_not_breach() {
        let mut app = setup_test_app();
        let tile = app
            .world_mut()
            .spawn(TerrainGridTile { depth: 99, mined: true })
            .id();
        app.update();
        assert!(app.world().get::<AbyssalSeaTile>(tile).is_none());
    }

    #[test]
    fn test_low_skill_miner_floods_and_skilled_miner_does_not() {
        let mut app = setup_test_app();
        let rookie = app
            .world_mut()
            .spawn((
                TerrainGridTile { depth: 120, mined: true },
                BreachSkill { mining_level: 0 },
            ))
            .id();
        let veteran = app
            .world_mut()
            .spawn((
                TerrainGridTile { depth: 120, mined: true },
                BreachSkill { mining_level: SAFE_MINING_LEVEL },
            ))
            .id();
        app.update();
        app.update();
        assert!(app.world().get::<FloodedTile>(rookie).is_some(), "low-skill breach should flood");
        assert!(app.world().get::<FloodedTile>(veteran).is_none(), "skilled breach should stay dry");
        assert!(app.world().get::<AbyssalSeaTile>(veteran).is_some());
    }

    #[test]
    fn test_flooding_writes_water_into_real_terrain_grid() {
        let mut app = setup_test_app();
        app.world_mut().insert_resource(TerrainGrid {
            width: 10,
            height: 10,
            tiles: vec![TerrainType::Grass; 100],
        });
        app.world_mut().spawn((
            TerrainGridTile { depth: 100, mined: true },
            BreachedIncorrectly,
            GridPosition { x: 5, y: 5 },
        ));
        app.update();
        let grid = app.world().resource::<TerrainGrid>();
        assert_eq!(grid.get(5, 5), Some(TerrainType::Water));
        assert_eq!(grid.get(4, 4), Some(TerrainType::Water));
        assert_eq!(grid.get(0, 0), Some(TerrainType::Grass));
        assert!(!TerrainType::Water.is_walkable());
    }

    #[test]
    fn test_pump_harvests_more_than_seep_and_needs_sea_in_range() {
        let mut app = setup_test_app();
        app.world_mut().insert_resource(ColonyResources::default());
        app.world_mut().spawn((AbyssalSeaTile::default(), GridPosition { x: 5, y: 5 }));
        app.world_mut().spawn((WaterPump, GridPosition { x: 6, y: 5 }));
        app.world_mut().spawn((WaterPump, GridPosition { x: 40, y: 40 }));
        app.update();
        let water = app.world().resource::<ColonyResources>().water;
        // Seep 0.5 + one in-range pump 2.0; the far pump draws nothing.
        assert!((water - (SEEP_PER_TICK + PUMP_PER_TICK)).abs() < f32::EPSILON, "water={water}");
    }

    #[test]
    fn test_flooded_sea_yields_no_water() {
        let mut app = setup_test_app();
        app.world_mut().insert_resource(ColonyResources::default());
        app.world_mut().spawn((AbyssalSeaTile::default(), FloodedTile));
        app.update();
        assert_eq!(app.world().resource::<ColonyResources>().water, 0.0);
    }

    #[test]
    fn test_water_pump_building_type() {
        assert_eq!(BuildingType::WaterPump.label(), "Water Pump");
        let cost = BuildingType::WaterPump.cost(crate::layer1::architecture::building::MaterialType::default());
        assert!(cost.metal > 0.0, "pump should cost metal: {cost:?}");
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let public_strings = [SEA_BREACH_TEXT, SEA_FLOOD_TEXT, SEA_PREDATOR_TEXT, BuildingType::WaterPump.label()];
        let banned = ["subnautica", "bioshock", "rapture", "cthulhu", "lovecraft", "atlantis"];
        for s in public_strings {
            let lower = s.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "public string {s:?} contains banned term {term}");
            }
        }
    }
}
