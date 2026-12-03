//! Light Pollution (Spec 450).
//!
//! Outdoor artificial lights throw sky glow into the night: observatories
//! under a bright sky gather less (Spec 449's Observe action and the
//! Observatory worker lane both scale with the local glow), and nocturnal
//! fauna living under that glow grow agitated. Indoor lights never
//! pollute — they are shielded by the roof over them.
//!
//! Adaptations from the spec's mock types to the real codebase:
//! - Mock `Observatory` / `LightSource` / `NocturnalFauna` / `GridPos` ->
//!   the real components in `observatory`, `lighting` (spec 053),
//!   `fauna`, and `map::GridPosition`. The pre-existing global-only
//!   transcription of the spec's GREEN sketch already lived here; this
//!   pass completes the spec instead of duplicating it.
//! - Spec section 5 REFACTOR (the headline change): sky glow is LOCAL.
//!   [`SkyGlowGrid`] stores glow per tile, splatted from each outdoor
//!   light with inverse-square-style attenuation
//!   `base / (1 + (d / radius)^2)`, cut off at three radii. An observatory
//!   or animal far from lit areas keeps its dark sky. [`SkyGlow`] keeps
//!   the colony-wide total for the inspector / STATS headline number.
//! - Spec section 5 occlusion (walls/mountains blocking glow) is NOT
//!   implemented: the grid has no line-of-sight raycast lane to reuse,
//!   and inventing one for this pass would dwarf the feature. The
//!   distance cutoff already keeps remote dark zones dark.
//! - Spec section 7: the penalty reaches Spec 449's Observe action —
//!   `overview_effect_system` scales its Science XP by [`sky_clarity`]
//!   at the observing pop's tile (see `psychology::overview_effect`).

use bevy_ecs::prelude::*;

use crate::layer1::energy::PowerConsumer;
use crate::layer1::fauna::NocturnalFauna;
use crate::layer1::lighting::{LightMap, LightSource};
use crate::layer1::map::GridPosition;
use crate::layer1::observatory::Observatory;

/// Label used when describing fauna agitated by sky glow.
pub const AGITATED_LABEL: &str = "Agitated by Light";

/// Local glow below this is a dark sky: fauna stay calm under it.
pub const AGITATION_THRESHOLD: f32 = 0.5;

/// How far (in multiples of a light's radius) its glow reaches.
pub const GLOW_RANGE_FACTOR: f32 = 3.0;

/// Colony-wide sky glow: the sum of every outdoor light's base glow.
/// Kept for the inspector and the STATS headline; per-tile decisions use
/// [`SkyGlowGrid`].
#[derive(Resource, Default)]
pub struct SkyGlow {
    pub global_level: f32,
}

/// The base glow one light contributes before distance attenuation —
/// the same scale the original global model used.
#[must_use]
pub fn base_glow(light: &LightSource) -> f32 {
    light.intensity * (light.radius * 0.1)
}

/// Localized sky glow, one value per tile (row-major, like `LightMap`).
#[derive(Resource)]
pub struct SkyGlowGrid {
    /// Width of the grid in tiles.
    pub width: u32,
    /// Height of the grid in tiles.
    pub height: u32,
    /// Per-tile glow values.
    pub tiles: Vec<f32>,
}

impl Default for SkyGlowGrid {
    fn default() -> Self {
        // Matches the real colony map (see `setup` / `LightMap::new(80, 50)`).
        Self::new(80, 50)
    }
}

impl SkyGlowGrid {
    /// Create an empty glow grid.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let size = width
            .checked_mul(height)
            .expect("Grid size overflow or too large");
        assert!(size <= 10_000_000, "Grid size overflow or too large");
        Self {
            width,
            height,
            tiles: vec![0.0; size as usize],
        }
    }

    /// Glow at (x, y); 0.0 out of bounds (off the map the sky is dark).
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 0.0;
        }
        self.tiles
            .get((y as usize) * (self.width as usize) + (x as usize))
            .copied()
            .unwrap_or(0.0)
    }

    /// Set glow at (x, y); ignored out of bounds.
    pub fn set(&mut self, x: i32, y: i32, val: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        if let Some(tile) = self.tiles.get_mut(idx) {
            *tile = val.max(0.0);
        }
    }

    /// Add glow at (x, y); ignored out of bounds.
    pub fn add(&mut self, x: i32, y: i32, val: f32) {
        let next = self.get(x, y) + val;
        self.set(x, y, next);
    }

    /// Zero the whole grid.
    pub fn clear(&mut self) {
        self.tiles.fill(0.0);
    }

    /// The brightest tile on the grid.
    #[must_use]
    pub fn peak(&self) -> f32 {
        self.tiles.iter().copied().fold(0.0_f32, f32::max)
    }
}

/// Sky clarity at a glow level: 1.0 under a perfectly dark sky, 0.0 when
/// glow reaches (or exceeds) the observatory's full 100-point scale.
#[must_use]
pub fn sky_clarity(local_glow: f32) -> f32 {
    (1.0 - local_glow / 100.0).clamp(0.0, 1.0)
}

/// The glow that applies at one position: the localized grid value when
/// both a grid and a position are available, otherwise the global total.
#[must_use]
pub fn local_sky_glow(
    grid: Option<&SkyGlowGrid>,
    global_level: f32,
    pos: Option<&GridPosition>,
) -> f32 {
    match (grid, pos) {
        (Some(grid), Some(pos)) => grid.get(pos.x, pos.y),
        _ => global_level,
    }
}

/// Rebuilds the global total and the localized grid from live lights.
/// Unpowered lights emit nothing; indoor lights never pollute.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn calculate_sky_glow_system(
    lights: Query<(&LightSource, Option<&GridPosition>, Option<&PowerConsumer>)>,
    mut sky_glow: ResMut<SkyGlow>,
    grid: Option<ResMut<SkyGlowGrid>>,
    light_map: Option<Res<LightMap>>,
) {
    let mut grid = grid;
    if let (Some(grid), Some(light_map)) = (&mut grid, &light_map) {
        if grid.width != light_map.width || grid.height != light_map.height {
            **grid = SkyGlowGrid::new(light_map.width, light_map.height);
        }
    }
    if let Some(grid) = &mut grid {
        grid.clear();
    }
    let mut total_glow = 0.0;
    for (light, pos, power) in lights.iter() {
        if power.is_some_and(|p| !p.active) {
            continue;
        }
        if !light.is_outdoor {
            continue;
        }
        let base = base_glow(light);
        total_glow += base;
        let (Some(grid), Some(pos)) = (&mut grid, pos) else {
            continue;
        };
        // Splat with attenuation over the light's glow footprint.
        let reach = (light.radius * GLOW_RANGE_FACTOR).ceil() as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist > light.radius * GLOW_RANGE_FACTOR {
                    continue;
                }
                let ratio = if light.radius > 0.0 {
                    dist / light.radius
                } else {
                    0.0
                };
                grid.add(pos.x + dx, pos.y + dy, base / (1.0 + ratio * ratio));
            }
        }
    }
    sky_glow.global_level = total_glow;
}

/// Applies localized sky glow: observatory efficiency is set from the
/// glow above THAT observatory, and nocturnal fauna are agitated by the
/// glow above THEM (rising toward a cap, never past it).
pub fn apply_light_pollution_system(
    sky_glow: Res<SkyGlow>,
    grid: Option<Res<SkyGlowGrid>>,
    mut observatories: Query<(&mut Observatory, Option<&GridPosition>)>,
    mut fauna: Query<(&mut NocturnalFauna, Option<&GridPosition>)>,
) {
    for (mut obs, pos) in observatories.iter_mut() {
        let local = local_sky_glow(grid.as_deref(), sky_glow.global_level, pos);
        obs.efficiency = (100.0 - local).clamp(0.0, 100.0);
    }
    for (mut animal, pos) in fauna.iter_mut() {
        let local = local_sky_glow(grid.as_deref(), sky_glow.global_level, pos);
        if local <= AGITATION_THRESHOLD {
            continue;
        }
        let cap = local * 0.25;
        if animal.aggression < cap {
            animal.aggression = (animal.aggression + local * 0.01).min(cap);
        }
    }
}

/// Census helper for headless STATS / the `glow` panel:
/// (global glow, peak local glow, observatory count, worst (lowest)
/// observatory efficiency, agitated fauna count).
#[must_use]
pub fn light_pollution_census(world: &mut World) -> (f32, f32, usize, f32, usize) {
    let global = world
        .get_resource::<SkyGlow>()
        .map_or(0.0, |g| g.global_level);
    let peak = world
        .get_resource::<SkyGlowGrid>()
        .map_or(global, SkyGlowGrid::peak);
    let efficiencies: Vec<f32> = {
        let mut q = world.query::<&Observatory>();
        q.iter(world).map(|o| o.efficiency).collect()
    };
    let worst = efficiencies.iter().copied().fold(100.0_f32, f32::min);
    let agitated = {
        let mut q = world.query::<&NocturnalFauna>();
        q.iter(world).filter(|f| f.aggression > 0.0).count()
    };
    (global, peak, efficiencies.len(), worst, agitated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::fauna::NocturnalFauna;
    use crate::layer1::lighting::LightSource;
    use crate::layer1::map::GridPosition as GridPos;
    use crate::layer1::observatory::Observatory;
    use bevy::prelude::*;

    // Define mock plugin for the test
    pub struct LightPollutionPlugin;
    impl Plugin for LightPollutionPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<SkyGlow>();
            app.init_resource::<SkyGlowGrid>();
            app.add_systems(
                Update,
                (
                    calculate_sky_glow_system,
                    apply_light_pollution_system.after(calculate_sky_glow_system),
                ),
            );
        }
    }

    #[test]
    fn test_light_pollution_calculation() {
        // Arrange
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);

        // Spawn an Observatory
        let obs_pos = GridPos { x: 10, y: 10 };
        let obs_entity = app
            .world_mut()
            .spawn((Observatory { efficiency: 100.0 }, obs_pos))
            .id();

        // Spawn a powerful outdoor light source nearby
        let light_pos = GridPos { x: 10, y: 12 };
        app.world_mut().spawn((
            LightSource {
                radius: 5.0,
                intensity: 10.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            light_pos,
        ));

        // Act: Evaluate pollution
        app.update();

        // Assert: Observatory efficiency is reduced
        let obs = app.world().get::<Observatory>(obs_entity).unwrap();
        assert!(
            obs.efficiency < 100.0,
            "Outdoor lights must reduce observatory efficiency"
        );
    }

    #[test]
    fn test_indoor_lights_do_not_pollute() {
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);

        let obs_pos = GridPos { x: 5, y: 5 };
        let obs_entity = app
            .world_mut()
            .spawn((Observatory { efficiency: 100.0 }, obs_pos))
            .id();

        // Spawn a powerful INDOOR light source nearby
        let light_pos = GridPos { x: 5, y: 6 };
        app.world_mut().spawn((
            LightSource {
                radius: 5.0,
                intensity: 10.0,
                is_outdoor: false,
                color: (255, 255, 255),
            },
            light_pos,
        ));

        app.update();

        // Assert: Observatory efficiency is unaffected
        let obs = app.world().get::<Observatory>(obs_entity).unwrap();
        assert_eq!(
            obs.efficiency, 100.0,
            "Indoor lights should not cause sky glow"
        );
    }

    #[test]
    fn test_nocturnal_fauna_aggression() {
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);

        let fauna_pos = GridPos { x: 8, y: 8 };
        let fauna_entity = app
            .world_mut()
            .spawn((NocturnalFauna { aggression: 0.0 }, fauna_pos))
            .id();

        // Spawn outdoor light
        app.world_mut().spawn((
            LightSource {
                radius: 10.0,
                intensity: 5.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            GridPos { x: 5, y: 5 },
        ));

        app.update();

        // Assert: Fauna aggression increases due to light pollution
        let fauna = app.world().get::<NocturnalFauna>(fauna_entity).unwrap();
        assert!(
            fauna.aggression > 0.0,
            "Nocturnal fauna must become aggressive in light pollution"
        );
    }

    // --- Spec 450 REFACTOR (section 5): localized sky glow ---

    #[test]
    fn test_far_observatory_keeps_efficiency() {
        // An observatory far from lit areas keeps its dark sky: the same
        // powerful light that dims a nearby observatory (spec RED test 1)
        // must leave a distant one essentially untouched.
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);
        let obs_entity = app
            .world_mut()
            .spawn((
                Observatory { efficiency: 100.0 },
                GridPos { x: 2, y: 2 },
            ))
            .id();
        app.world_mut().spawn((
            LightSource {
                radius: 5.0,
                intensity: 10.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            GridPos { x: 38, y: 24 },
        ));
        app.update();
        let obs = app.world().get::<Observatory>(obs_entity).unwrap();
        assert!(
            obs.efficiency > 99.0,
            "Distant observatory must keep its dark sky, got {}",
            obs.efficiency
        );
    }

    #[test]
    fn test_sky_glow_grid_is_localized() {
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);
        app.world_mut().spawn((
            LightSource {
                radius: 5.0,
                intensity: 10.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            GridPos { x: 10, y: 12 },
        ));
        app.update();
        let grid = app.world().resource::<SkyGlowGrid>();
        let near = grid.get(10, 12);
        let far = grid.get(0, 0);
        assert!(near > 1.0, "glow at the light must be strong, got {near}");
        assert!(
            far < near * 0.1,
            "glow must attenuate with distance: near {near}, far {far}"
        );
        assert!(grid.peak() >= near);
    }

    #[test]
    fn test_far_fauna_not_agitated() {
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);
        let fauna_entity = app
            .world_mut()
            .spawn((
                NocturnalFauna { aggression: 0.0 },
                GridPos { x: 70, y: 45 },
            ))
            .id();
        app.world_mut().spawn((
            LightSource {
                radius: 10.0,
                intensity: 5.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            GridPos { x: 5, y: 5 },
        ));
        app.update();
        let fauna = app.world().get::<NocturnalFauna>(fauna_entity).unwrap();
        assert_eq!(
            fauna.aggression, 0.0,
            "Fauna under a dark sky must stay calm"
        );
    }

    #[test]
    fn test_unpowered_outdoor_light_does_not_pollute() {
        let mut app = App::new();
        app.add_plugins(LightPollutionPlugin);
        let obs_entity = app
            .world_mut()
            .spawn((
                Observatory { efficiency: 100.0 },
                GridPos { x: 10, y: 10 },
            ))
            .id();
        app.world_mut().spawn((
            LightSource {
                radius: 5.0,
                intensity: 10.0,
                is_outdoor: true,
                color: (255, 255, 255),
            },
            GridPos { x: 10, y: 12 },
            crate::layer1::energy::PowerConsumer {
                demand: 1.0,
                active: false,
            },
        ));
        app.update();
        let obs = app.world().get::<Observatory>(obs_entity).unwrap();
        assert_eq!(obs.efficiency, 100.0, "An unpowered light emits nothing");
    }

    #[test]
    fn test_sky_clarity_helper() {
        assert_eq!(sky_clarity(0.0), 1.0);
        assert!((sky_clarity(50.0) - 0.5).abs() < f32::EPSILON);
        assert_eq!(sky_clarity(250.0), 0.0);
    }

    #[test]
    fn test_ip_guard_no_lifted_names() {
        // Concept-only: no real-world programme / franchise names in the
        // feature's public labels.
        let banned = ["nasa", "hubble", "star trek", "star wars", "bortle"];
        for term in banned {
            assert!(
                !AGITATED_LABEL.to_lowercase().contains(term),
                "label lifts {term:?}"
            );
        }
    }
}
