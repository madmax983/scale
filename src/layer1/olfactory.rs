//! Spec 446 — The Olfactory Map.
//!
//! Tiles emit and track scent (Foul / Pleasant) that diffuses and mixes
//! over time. Industrial sources (landfills, waste, smelters, refineries)
//! foul the air; amenities and flora (flower beds, gardens, greenhouses,
//! calming pheromone flora) sweeten it. Foul air drags mood and — when
//! strong — health; pleasant air lifts mood. Placement becomes a planning
//! tension: industry downwind of housing, gardens near the mess.
//!
//! Adaptations from the spec's mock types to the real codebase:
//! - Mock `GridPos`/`GridMap`/`Mood` → real [`GridPosition`],
//!   [`TerrainGrid`] and [`Morale`] (label-keyed [`MoodModifier`]s).
//! - Mock `ScentType` enum on the emitter → kept as a public enum with
//!   constructors, but the stored field remains the pre-existing
//!   `is_pleasant: bool` used by the waste/flora bridges and the TUI
//!   inspector (no churn at those call sites).
//! - Spec §5 REFACTOR applied: [`ScentMap`] is a flat `Vec<TileScent>`
//!   aligned row-major with [`TerrainGrid`] (was a `HashMap`), diffusion
//!   is iterative over time (scent travels one ring per tick and mixes),
//!   scent decays once its emitter is gone, and values clamp at
//!   [`MAX_SCENT`] so confined spaces cannot accumulate without bound.
//! - Wall occlusion (§5) is deliberately NOT implemented: the pressure
//!   grid already models sealed-volume air; scent is the outdoor /
//!   ambient layer. Noted as a future refinement in the spec report.

use crate::layer1::building::{Building, BuildingType};
use crate::layer1::health::Health;
use crate::layer1::map::GridPosition;
use crate::layer1::morale::{MoodModifier, Morale};
use crate::layer1::nature::terrain::TerrainGrid;
use crate::layer1::pop::Pop;
use bevy_ecs::prelude::*;

/// Hard cap on either scent channel per tile (spec §7: clamp maximum
/// scent values to prevent ridiculous accumulation).
pub const MAX_SCENT: f32 = 20.0;

/// Fraction of a tile's scent handed to each orthogonal neighbor per
/// diffusion step. A tile keeps `1 - 4 * DIFFUSION_RATE` of its scent;
/// shares that fall off the map edge are lost (scent escapes outdoors).
pub const DIFFUSION_RATE: f32 = 0.1;

/// Per-tick decay applied after diffusion; scent from a removed emitter
/// fades instead of lingering forever (spec §5).
pub const SCENT_DECAY: f32 = 0.95;

/// Foul scent at or above this level (and dominant over pleasant) starts
/// costing pops health — the air is genuinely bad to breathe.
pub const FOUL_HEALTH_THRESHOLD: f32 = 6.0;

/// Health lost per tick while breathing dominant foul scent at or above
/// [`FOUL_HEALTH_THRESHOLD`]. Small per tick, serious over a season.
pub const FOUL_HEALTH_DAMAGE: f32 = 0.05;

/// The two scent channels tracked per tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScentType {
    /// Fragrant / fresh air.
    Pleasant,
    /// Stench / pollution.
    Foul,
}

/// A source of scent attached to an entity at a [`GridPosition`].
#[derive(Clone, Copy, Debug, PartialEq, Component)]
pub struct ScentEmitter {
    /// True for pleasant scent, false for foul.
    pub is_pleasant: bool,
    /// Emission strength added to the emitter's tile each tick.
    pub strength: f32,
}

impl ScentEmitter {
    /// Build an emitter from a spec-style [`ScentType`].
    #[must_use]
    pub const fn new(scent_type: ScentType, strength: f32) -> Self {
        Self {
            is_pleasant: matches!(scent_type, ScentType::Pleasant),
            strength,
        }
    }

    /// The emitter's scent channel.
    #[must_use]
    pub const fn scent_type(&self) -> ScentType {
        if self.is_pleasant {
            ScentType::Pleasant
        } else {
            ScentType::Foul
        }
    }
}

/// Scent levels on one tile. Channels mix independently; whichever is
/// stronger dominates a pop's experience of the tile.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct TileScent {
    /// Pleasant (fragrant) intensity.
    pub pleasant: f32,
    /// Foul (stench) intensity.
    pub foul: f32,
}

impl TileScent {
    /// The dominant channel, if any scent is present and not tied.
    #[must_use]
    pub fn dominant(&self) -> Option<ScentType> {
        if self.pleasant > self.foul && self.pleasant > 0.0 {
            Some(ScentType::Pleasant)
        } else if self.foul > self.pleasant && self.foul > 0.0 {
            Some(ScentType::Foul)
        } else {
            None
        }
    }
}

/// Colony-wide scent field: a flat `Vec<TileScent>` aligned row-major
/// with [`TerrainGrid`] (`index = y * width + x`), per spec §5.
#[derive(Resource, Default, Debug, Clone)]
pub struct ScentMap {
    /// Map width in tiles.
    pub width: usize,
    /// Map height in tiles.
    pub height: usize,
    /// Row-major per-tile scent.
    pub tiles: Vec<TileScent>,
}

impl ScentMap {
    /// An empty scent field of the given size.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            tiles: vec![TileScent::default(); width * height],
        }
    }

    fn index(&self, pos: GridPosition) -> Option<usize> {
        if pos.x < 0 || pos.y < 0 {
            return None;
        }
        let (x, y) = (pos.x as usize, pos.y as usize);
        if x < self.width && y < self.height {
            Some(y * self.width + x)
        } else {
            None
        }
    }

    /// Resize to `width`×`height`, preserving overlapping tiles.
    pub fn ensure_size(&mut self, width: usize, height: usize) {
        if self.width == width && self.height == height && self.tiles.len() == width * height {
            return;
        }
        let mut tiles = vec![TileScent::default(); width * height];
        let copy_w = self.width.min(width);
        let copy_h = self.height.min(height);
        for y in 0..copy_h {
            for x in 0..copy_w {
                tiles[y * width + x] = self.tiles[y * self.width + x];
            }
        }
        self.width = width;
        self.height = height;
        self.tiles = tiles;
    }

    /// Grow (never shrink) so `pos` is inside the field.
    fn grow_to_fit(&mut self, pos: GridPosition) {
        if pos.x < 0 || pos.y < 0 || self.index(pos).is_some() {
            return;
        }
        let width = self.width.max(pos.x as usize + 1);
        let height = self.height.max(pos.y as usize + 1);
        self.ensure_size(width, height);
    }

    /// Scent at a tile; out-of-bounds reads as clean air.
    #[must_use]
    pub fn get_scent(&self, pos: GridPosition) -> TileScent {
        self.index(pos)
            .map(|i| self.tiles[i])
            .unwrap_or_default()
    }

    /// Add scent to a tile (growing the field if needed), clamped.
    pub fn add_scent(&mut self, pos: GridPosition, pleasant: f32, foul: f32) {
        self.grow_to_fit(pos);
        if let Some(i) = self.index(pos) {
            self.tiles[i].pleasant = (self.tiles[i].pleasant + pleasant).clamp(0.0, MAX_SCENT);
            self.tiles[i].foul = (self.tiles[i].foul + foul).clamp(0.0, MAX_SCENT);
        }
    }

    /// Strongest foul scent anywhere on the map.
    #[must_use]
    pub fn peak_foul(&self) -> f32 {
        self.tiles.iter().map(|t| t.foul).fold(0.0, f32::max)
    }

    /// Strongest pleasant scent anywhere on the map.
    #[must_use]
    pub fn peak_pleasant(&self) -> f32 {
        self.tiles.iter().map(|t| t.pleasant).fold(0.0, f32::max)
    }

    /// Tiles carrying any noticeable scent (> 0.05 on either channel).
    #[must_use]
    pub fn scented_tiles(&self) -> usize {
        self.tiles
            .iter()
            .filter(|t| t.pleasant > 0.05 || t.foul > 0.05)
            .count()
    }
}

/// Bridges scent-producing buildings to [`ScentEmitter`]s — the
/// industrial-vs-amenity placement tension of spec 446. Landfills and
/// waste are handled by `waste_scent_bridge`; this covers the rest.
pub fn building_scent_bridge(
    mut commands: Commands,
    buildings: Query<(Entity, &Building), Without<ScentEmitter>>,
) {
    for (entity, building) in buildings.iter() {
        let emitter = match building.building_type {
            // Industry fouls the air.
            BuildingType::Smelter => ScentEmitter::new(ScentType::Foul, 6.0),
            BuildingType::Refinery => ScentEmitter::new(ScentType::Foul, 7.0),
            BuildingType::Smokehouse => ScentEmitter::new(ScentType::Foul, 2.0),
            // Amenities sweeten it.
            BuildingType::FlowerBed => ScentEmitter::new(ScentType::Pleasant, 4.0),
            BuildingType::PersonalGarden => ScentEmitter::new(ScentType::Pleasant, 3.0),
            BuildingType::Greenhouse => ScentEmitter::new(ScentType::Pleasant, 3.0),
            _ => continue,
        };
        commands.entity(entity).insert(emitter);
    }
}

/// Emissions + iterative diffusion + decay. Scent persists between ticks
/// (unlike the original clear-and-rebuild pass), so it spreads one ring
/// per tick, mixes where plumes meet, and fades when a source is removed.
pub fn scent_diffusion_system(
    mut scent_map: ResMut<ScentMap>,
    terrain: Option<Res<TerrainGrid>>,
    emitters: Query<(&ScentEmitter, &GridPosition)>,
) {
    if let Some(terrain) = terrain {
        scent_map.ensure_size(terrain.width, terrain.height);
    }
    for (_, pos) in emitters.iter() {
        scent_map.grow_to_fit(*pos);
    }
    if scent_map.tiles.is_empty() {
        return;
    }

    // 1. Emissions accumulate onto the live field.
    for (emitter, pos) in emitters.iter() {
        if emitter.is_pleasant {
            scent_map.add_scent(*pos, emitter.strength, 0.0);
        } else {
            scent_map.add_scent(*pos, 0.0, emitter.strength);
        }
    }

    // 2. Diffusion: two-buffer spread to orthogonal neighbors.
    let (width, height) = (scent_map.width, scent_map.height);
    let src = scent_map.tiles.clone();
    let keep = 1.0 - 4.0 * DIFFUSION_RATE;
    let mut next = vec![TileScent::default(); src.len()];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let tile = src[i];
            if tile.pleasant <= 0.0 && tile.foul <= 0.0 {
                continue;
            }
            next[i].pleasant += tile.pleasant * keep;
            next[i].foul += tile.foul * keep;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < width && ny < height {
                    let ni = ny * width + nx;
                    next[ni].pleasant += tile.pleasant * DIFFUSION_RATE;
                    next[ni].foul += tile.foul * DIFFUSION_RATE;
                }
            }
        }
    }

    // 3. Decay + clamp.
    for tile in next.iter_mut() {
        tile.pleasant = (tile.pleasant * SCENT_DECAY).clamp(0.0, MAX_SCENT);
        tile.foul = (tile.foul * SCENT_DECAY).clamp(0.0, MAX_SCENT);
    }
    scent_map.tiles = next;
}

/// Applies the dominant scent at each pop's tile as a discrete,
/// non-stacking mood modifier (spec §7): "Pleasant Scent" +0.1 or
/// "Foul Scent" −0.1, refreshed while the pop stays in the plume.
pub fn scent_mood_system(
    scent_map: Res<ScentMap>,
    mut pops: Query<(&GridPosition, &mut Morale), With<Pop>>,
) {
    for (pos, mut morale) in pops.iter_mut() {
        let scent = scent_map.get_scent(*pos);
        match scent.dominant() {
            Some(ScentType::Pleasant)
                if !morale
                    .modifiers
                    .iter()
                    .any(|m| m.label == "Pleasant Scent") =>
            {
                morale.add_modifier(MoodModifier {
                    label: "Pleasant Scent".to_string(),
                    value: 0.1,
                    duration: 10,
                });
            }
            Some(ScentType::Foul)
                if !morale.modifiers.iter().any(|m| m.label == "Foul Scent") =>
            {
                morale.add_modifier(MoodModifier {
                    label: "Foul Scent".to_string(),
                    value: -0.1,
                    duration: 10,
                });
            }
            _ => {}
        }
    }
}

/// Strong dominant foul scent is a health hazard, not just a mood one:
/// pops breathing air at or above [`FOUL_HEALTH_THRESHOLD`] foul lose a
/// little health each tick. Weak smells never harm (mood only).
pub fn scent_health_system(
    scent_map: Res<ScentMap>,
    mut pops: Query<(&GridPosition, &mut Health), With<Pop>>,
) {
    for (pos, mut health) in pops.iter_mut() {
        let scent = scent_map.get_scent(*pos);
        if scent.foul >= FOUL_HEALTH_THRESHOLD && scent.foul > scent.pleasant {
            health.current = (health.current - FOUL_HEALTH_DAMAGE).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::terrain::generate_terrain;
    use bevy_app::App;

    #[test]
    fn test_scent_emission_and_diffusion() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();

        let grid = generate_terrain(10, 10);
        app.world_mut().insert_resource(grid);

        let source_pos = GridPosition { x: 5, y: 5 };
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 10.0,
            },
            source_pos,
        ));

        app.add_systems(bevy_app::Update, scent_diffusion_system);
        app.update();

        let scent_map = app.world().resource::<ScentMap>();
        let center_scent = scent_map.get_scent(source_pos);
        assert!(
            center_scent.foul > 5.0,
            "Center should have high foul scent"
        );

        let adjacent_pos = GridPosition { x: 5, y: 6 };
        let adjacent_scent = scent_map.get_scent(adjacent_pos);
        assert!(
            adjacent_scent.foul > 0.0 && adjacent_scent.foul < center_scent.foul,
            "Scent should diffuse outward"
        );
    }

    #[test]
    fn test_pleasant_scent_mood_buff() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();

        let pop_pos = GridPosition { x: 2, y: 2 };
        let pop_entity = app
            .world_mut()
            .spawn((Morale::default(), pop_pos, Pop))
            .id();

        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: true,
                strength: 5.0,
            },
            pop_pos,
        ));

        app.add_systems(
            bevy_app::Update,
            (scent_diffusion_system, scent_mood_system).chain(),
        );
        app.update();

        let morale = app.world().get::<Morale>(pop_entity).unwrap();
        assert!(
            morale.modifiers.iter().any(|m| m.label == "Pleasant Scent"),
            "Pop should receive pleasant scent buff"
        );
    }

    #[test]
    fn test_foul_scent_mood_debuff() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();

        let pop_pos = GridPosition { x: 3, y: 3 };
        let pop_entity = app
            .world_mut()
            .spawn((Morale::default(), pop_pos, Pop))
            .id();

        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 8.0,
            },
            pop_pos,
        ));

        app.add_systems(
            bevy_app::Update,
            (scent_diffusion_system, scent_mood_system).chain(),
        );
        app.update();

        let morale = app.world().get::<Morale>(pop_entity).unwrap();
        assert!(
            morale.modifiers.iter().any(|m| m.label == "Foul Scent"),
            "Pop should receive foul scent debuff"
        );
    }

    #[test]
    fn test_scent_mixing_and_overpowering() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));

        let pos = GridPosition { x: 4, y: 4 };

        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 10.0,
            },
            pos,
        ));
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: true,
                strength: 2.0,
            },
            pos,
        ));

        app.add_systems(bevy_app::Update, scent_diffusion_system);
        app.update();

        let scent_map = app.world().resource::<ScentMap>();
        let tile_scent = scent_map.get_scent(pos);

        assert!(
            tile_scent.foul > tile_scent.pleasant,
            "Foul scent should overpower pleasant"
        );
    }

    #[test]
    fn test_scent_spreads_beyond_first_ring_over_time() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 10.0,
            },
            GridPosition { x: 5, y: 5 },
        ));
        app.add_systems(bevy_app::Update, scent_diffusion_system);
        for _ in 0..3 {
            app.update();
        }
        let scent_map = app.world().resource::<ScentMap>();
        let ring2 = scent_map.get_scent(GridPosition { x: 5, y: 7 });
        let center = scent_map.get_scent(GridPosition { x: 5, y: 5 });
        assert!(
            ring2.foul > 0.0,
            "Scent should reach the second ring over time, got {}",
            ring2.foul
        );
        assert!(ring2.foul < center.foul, "Second ring should be weaker than center");
    }

    #[test]
    fn test_scent_decays_after_emitter_removed() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));
        let emitter = app
            .world_mut()
            .spawn((
                ScentEmitter {
                    is_pleasant: false,
                    strength: 10.0,
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        app.add_systems(bevy_app::Update, scent_diffusion_system);
        app.update();
        let before = app
            .world()
            .resource::<ScentMap>()
            .get_scent(GridPosition { x: 5, y: 5 })
            .foul;
        assert!(before > 0.0);
        app.world_mut().despawn(emitter);
        for _ in 0..10 {
            app.update();
        }
        let after = app
            .world()
            .resource::<ScentMap>()
            .get_scent(GridPosition { x: 5, y: 5 })
            .foul;
        assert!(
            after < before * 0.5,
            "Scent should decay without an emitter: {before} -> {after}"
        );
    }

    #[test]
    fn test_scent_clamped_at_max() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 100.0,
            },
            GridPosition { x: 5, y: 5 },
        ));
        app.add_systems(bevy_app::Update, scent_diffusion_system);
        for _ in 0..3 {
            app.update();
        }
        let scent_map = app.world().resource::<ScentMap>();
        assert!(
            scent_map.peak_foul() <= MAX_SCENT,
            "Scent must clamp at MAX_SCENT"
        );
    }

    #[test]
    fn test_strong_foul_scent_harms_health() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));
        let pop_pos = GridPosition { x: 5, y: 5 };
        let pop_entity = app
            .world_mut()
            .spawn((Health::default(), pop_pos, Pop))
            .id();
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 10.0,
            },
            pop_pos,
        ));
        app.add_systems(
            bevy_app::Update,
            (scent_diffusion_system, scent_health_system).chain(),
        );
        for _ in 0..3 {
            app.update();
        }
        let health = app.world().get::<Health>(pop_entity).unwrap();
        assert!(
            health.current < 100.0,
            "Strong foul scent should harm health, got {}",
            health.current
        );
    }

    #[test]
    fn test_weak_foul_scent_does_not_harm_health() {
        let mut app = App::new();
        app.init_resource::<ScentMap>();
        app.world_mut().insert_resource(generate_terrain(10, 10));
        let pop_pos = GridPosition { x: 5, y: 5 };
        let pop_entity = app
            .world_mut()
            .spawn((Health::default(), pop_pos, Pop))
            .id();
        app.world_mut().spawn((
            ScentEmitter {
                is_pleasant: false,
                strength: 2.0,
            },
            pop_pos,
        ));
        app.add_systems(
            bevy_app::Update,
            (scent_diffusion_system, scent_health_system).chain(),
        );
        for _ in 0..3 {
            app.update();
        }
        let health = app.world().get::<Health>(pop_entity).unwrap();
        assert!(
            (health.current - 100.0).abs() < f32::EPSILON,
            "Weak foul scent should not harm health"
        );
    }

    #[test]
    fn test_olfactory_ip_guard() {
        // Concept-only: public scent labels must be original generic terms.
        for label in ["Pleasant Scent", "Foul Scent"] {
            for banned in ["perfume", "cologne", "febreze", "glade", "anosmia"] {
                assert!(
                    !label.to_lowercase().contains(banned),
                    "label {label} contains banned term {banned}"
                );
            }
        }
    }
}
