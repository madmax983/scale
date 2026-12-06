//! Spec 461 — The Panopticon Morale.
//!
//! The "Overseer Cameras" building (`BuildingType::OverseerCamera`)
//! creates a panopticon effect: pops inside the radius of a *powered*
//! camera work at 120% speed, but their Liberty and Leisure drain
//! twice as fast while under surveillance, and a hidden
//! [`SurveillanceStress`] ledger accumulates. When camera power is
//! lost, the hidden stress converts instantly into real stress —
//! feeding the Spec 127 stress-breakdown machinery
//! (`check_stress_breakdown_system`, whose breakdowns include the
//! vandalism lane) — creating a fragile, high-strung workforce.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `Needs { liberty, leisure }` (0..100) does not exist:
//!   the real [`Needs`] is 0..1 with a `leisure` field and no liberty
//!   field. Liberty is the real per-pop [`Liberty`] component
//!   (Spec 393, 0..100, `base`/`current`) in
//!   `administration::edicts`. The drain system therefore drains
//!   `Needs.leisure` by one extra base leisure-decay unit per tick
//!   (so total leisure drain under surveillance is 2x the base rate)
//!   and drains `Liberty.current` (clamped at 0, never touching
//!   `base`, so the derived-liberty lane can still restore it).
//! - The sketch's `Mood { stress }` does not exist: the real stress
//!   lane is [`StressTracker`] (`accumulated_stress`, Spec 127), which
//!   `check_stress_breakdown_system` consumes. Hidden stress converts
//!   into `StressTracker.accumulated_stress` on power loss.
//! - The sketch's `WorkSpeed` component does not exist either (real
//!   work speed is a pull-based policy modifier). Per the spec's own
//!   §7 wrapper permission this module defines [`WorkSpeed`] as the
//!   panopticon lane's component, inserted dynamically by
//!   [`ensure_panopticon_components_system`] (the spec §7 alternative
//!   to a `PopBundle` field), alongside [`SurveillanceStress`].
//! - The sketch's `PowerConsumer { draw }` is the real
//!   `PowerConsumer { demand, active }`.
//! - Power-loss detection does not rely on `Changed<PowerConsumer>`
//!   (the power grid rewrites `active` and change ticks are fragile):
//!   [`PanopticonState`] remembers each camera's previous `active`
//!   flag and only a true->false transition (or a camera first
//!   observed unpowered, which can only dump stress once, after which
//!   its hidden ledger is empty) converts stress.
//! - Overlapping cameras never double-count: every system first
//!   computes a single boolean "surveilled" per pop (break on first
//!   powered camera in radius), exactly as the spec §5 requires.

use crate::layer1::administration::edicts::Liberty;
use crate::layer1::energy::PowerConsumer;
use crate::layer1::map::GridPosition;
use crate::layer1::needs::Needs;
use crate::layer1::pop::Pop;
use crate::layer1::stress::StressTracker;
use bevy_ecs::prelude::*;
use std::collections::HashMap;

/// Default surveillance radius of an Overseer Camera (spec §3).
pub const DEFAULT_CAMERA_RADIUS: i32 = 5;
/// Power demand of an Overseer Camera (spec §3 sketch: draw 10.0).
pub const CAMERA_POWER_DEMAND: f32 = 10.0;
/// Work-speed multiplier for a surveilled pop (spec §1: 120%).
pub const PANOPTICON_WORK_SPEED: f32 = 1.2;
/// Extra leisure drain per surveilled tick, in `Needs` 0..1 units.
/// Equal to the base leisure decay in `needs.rs`
/// (`LEISURE_DECAY_PER_TICK` = 0.0015), so a surveilled pop's leisure
/// drains at twice the base rate (spec §1).
pub const SURVEILLANCE_LEISURE_DRAIN: f32 = 0.0015;
/// Liberty drain per surveilled tick, in `Liberty` 0..100 units.
/// One extra unit against the sketch's 1.0-on-0..100 liberty drain,
/// halved because liberty is a slower civic gauge than a need.
pub const SURVEILLANCE_LIBERTY_DRAIN: f32 = 0.5;
/// Hidden stress accumulated per surveilled tick (spec §4 sketch).
pub const SURVEILLANCE_HIDDEN_STRESS_PER_TICK: f32 = 0.5;

/// Building / system name, for panels and the IP guard.
pub const CAMERA_NAME: &str = "Overseer Camera";
/// Chronicle / UI text for the power-loss conversion.
pub const POWER_LOSS_TEXT: &str = "The cameras went dark — and the colony exhaled all at once.";

/// Every public-facing string in this module, for the IP-guard test.
pub fn panopticon_public_strings() -> Vec<String> {
    vec![
        CAMERA_NAME.to_string(),
        "Overseer Cameras".to_string(),
        POWER_LOSS_TEXT.to_string(),
    ]
}

/// An Overseer Camera (spec §4): a powered surveillance node.
/// Spawned on `BuildingType::OverseerCamera` buildings by the
/// building configuration lane, and directly in tests/debug.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverseerCamera {
    /// Surveillance radius in tiles (Chebyshev).
    pub radius: i32,
}

impl Default for OverseerCamera {
    fn default() -> Self {
        Self {
            radius: DEFAULT_CAMERA_RADIUS,
        }
    }
}

/// Hidden stress accumulated under surveillance (spec §4). Invisible
/// to the pop's ordinary stress lane until camera power is lost, at
/// which point it converts instantly (see
/// [`camera_power_loss_system`]).
#[derive(Component, Default, Debug, Clone, Copy, PartialEq)]
pub struct SurveillanceStress {
    /// Accumulated hidden stress (same units as
    /// `StressTracker.accumulated_stress` ticks).
    pub hidden_stress: f32,
}

/// Work-speed lane for the panopticon (spec §7 wrapper; see module
/// docs). `multiplier` is 1.2 while surveilled and returns to 1.0
/// when surveillance ends; other values are left untouched.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct WorkSpeed {
    /// Current work-speed multiplier.
    pub multiplier: f32,
}

impl Default for WorkSpeed {
    fn default() -> Self {
        Self { multiplier: 1.0 }
    }
}

/// Colony ledger for the panopticon: power-loss conversions and the
/// per-camera previous-power memory used for transition detection.
#[derive(Resource, Default, Debug, Clone)]
pub struct PanopticonState {
    /// Camera entity -> last observed `PowerConsumer.active`.
    pub prev_powered: HashMap<Entity, bool>,
    /// Number of camera power-loss conversions fired.
    pub power_loss_events: u64,
    /// Total hidden stress converted into real stress.
    pub stress_converted: f32,
    /// Pops whose hidden stress was converted.
    pub pops_relieved: u64,
}

/// Whether `pop_pos` is inside any *powered* camera's radius.
/// Overlapping cameras count once (spec §5).
fn is_surveilled(
    pop_pos: &GridPosition,
    cameras: &[(GridPosition, OverseerCamera, bool)],
) -> bool {
    cameras.iter().any(|(cam_pos, camera, powered)| {
        *powered && (pop_pos.distance_chebyshev(*cam_pos) as i32) <= camera.radius
    })
}

fn camera_snapshot(
    cameras: &Query<(&GridPosition, &OverseerCamera, &PowerConsumer)>,
) -> Vec<(GridPosition, OverseerCamera, bool)> {
    cameras
        .iter()
        .map(|(pos, cam, power)| (*pos, *cam, power.active))
        .collect()
}

/// Insert [`SurveillanceStress`] and [`WorkSpeed`] on any pop missing
/// them (spec §7 dynamic-insertion lane; same total-coverage ensure
/// pattern as `ensure_liberty_system`).
pub fn ensure_panopticon_components_system(
    mut commands: Commands,
    missing_stress: Query<Entity, (With<Pop>, Without<SurveillanceStress>)>,
    missing_speed: Query<Entity, (With<Pop>, Without<WorkSpeed>)>,
) {
    for entity in missing_stress.iter() {
        commands.entity(entity).insert(SurveillanceStress::default());
    }
    for entity in missing_speed.iter() {
        commands.entity(entity).insert(WorkSpeed::default());
    }
}

/// Spec §4: pops in a powered camera's radius work at 120% speed;
/// when surveillance ends the panopticon boost (and only the boost)
/// is withdrawn.
pub fn apply_panopticon_effect_system(
    cameras: Query<(&GridPosition, &OverseerCamera, &PowerConsumer)>,
    mut pops: Query<(&GridPosition, &mut WorkSpeed), With<Pop>>,
) {
    let snapshot = camera_snapshot(&cameras);
    for (pop_pos, mut work_speed) in pops.iter_mut() {
        if is_surveilled(pop_pos, &snapshot) {
            work_speed.multiplier = work_speed.multiplier.max(PANOPTICON_WORK_SPEED);
        } else if (work_speed.multiplier - PANOPTICON_WORK_SPEED).abs() < f32::EPSILON {
            work_speed.multiplier = 1.0;
        }
    }
}

/// Spec §4: while surveilled, leisure drains at twice the base rate
/// (one extra base unit here), liberty drains, and hidden stress
/// accumulates — once per pop per tick regardless of how many
/// cameras overlap (spec §5).
#[allow(clippy::type_complexity)]
pub fn drain_surveilled_needs_system(
    cameras: Query<(&GridPosition, &OverseerCamera, &PowerConsumer)>,
    mut pops: Query<
        (
            &GridPosition,
            &mut Needs,
            Option<&mut Liberty>,
            Option<&mut SurveillanceStress>,
        ),
        With<Pop>,
    >,
) {
    let snapshot = camera_snapshot(&cameras);
    for (pop_pos, mut needs, liberty, stress) in pops.iter_mut() {
        if !is_surveilled(pop_pos, &snapshot) {
            continue;
        }
        needs.leisure = (needs.leisure - SURVEILLANCE_LEISURE_DRAIN).max(0.0);
        if let Some(mut liberty) = liberty {
            liberty.current = (liberty.current - SURVEILLANCE_LIBERTY_DRAIN)
                .clamp(0.0, liberty.base);
        }
        if let Some(mut stress) = stress {
            stress.hidden_stress += SURVEILLANCE_HIDDEN_STRESS_PER_TICK;
        }
    }
}

/// Spec §4: on a camera's power-loss transition, every pop in that
/// camera's radius instantly converts hidden stress into real stress
/// (`StressTracker.accumulated_stress`, the Spec 127 lane — a large
/// enough dump crosses `BREAKDOWN_TICKS_REQUIRED` and triggers a
/// breakdown, vandalism included, on the next breakdown check).
/// Pops covered by two cameras that both lose power convert once.
#[allow(clippy::type_complexity)]
pub fn camera_power_loss_system(
    cameras: Query<(Entity, &GridPosition, &OverseerCamera, &PowerConsumer)>,
    mut pops: Query<
        (
            &GridPosition,
            &mut StressTracker,
            &mut SurveillanceStress,
        ),
        With<Pop>,
    >,
    mut state: Option<ResMut<PanopticonState>>,
) {
    // Detect transitions first (previous-state memory).
    let mut lost: Vec<(GridPosition, OverseerCamera)> = Vec::new();
    let mut current: HashMap<Entity, bool> = HashMap::new();
    for (entity, cam_pos, camera, power) in cameras.iter() {
        current.insert(entity, power.active);
        let was_powered = state
            .as_deref()
            .and_then(|s| s.prev_powered.get(&entity).copied());
        let is_loss = match was_powered {
            Some(true) => !power.active,
            // First observation: an unpowered camera dumps once (its
            // pops' ledgers are empty thereafter, so this cannot loop).
            None => !power.active,
            Some(false) => false,
        };
        if is_loss {
            lost.push((*cam_pos, *camera));
        }
    }
    if let Some(state) = state.as_deref_mut() {
        state.prev_powered = current;
    }
    if lost.is_empty() {
        return;
    }
    let mut converted_total = 0.0f32;
    let mut relieved = 0u64;
    for (pop_pos, mut tracker, mut stress) in pops.iter_mut() {
        let in_lost_radius = lost
            .iter()
            .any(|(cam_pos, camera)| (pop_pos.distance_chebyshev(*cam_pos) as i32) <= camera.radius);
        if in_lost_radius && stress.hidden_stress > 0.0 {
            tracker.accumulated_stress += stress.hidden_stress;
            converted_total += stress.hidden_stress;
            relieved += 1;
            stress.hidden_stress = 0.0;
        } else if in_lost_radius {
            stress.hidden_stress = 0.0;
        }
    }
    if let Some(state) = state.as_deref_mut() {
        state.power_loss_events += 1;
        state.stress_converted += converted_total;
        state.pops_relieved += relieved;
    }
}

/// Census for STATS/headless: (cameras live, cameras powered,
/// surveilled pops right now, total hidden stress outstanding).
#[must_use]
pub fn panopticon_stats(world: &mut World) -> (usize, usize, usize, f32) {
    let snapshot: Vec<(GridPosition, OverseerCamera, bool)> = {
        let mut query = world.query::<(&GridPosition, &OverseerCamera, &PowerConsumer)>();
        query
            .iter(world)
            .map(|(pos, cam, power)| (*pos, *cam, power.active))
            .collect()
    };
    let cameras = snapshot.len();
    let powered = snapshot.iter().filter(|(_, _, p)| *p).count();
    let mut surveilled = 0usize;
    let mut hidden = 0.0f32;
    let mut query = world
        .query_filtered::<(&GridPosition, Option<&SurveillanceStress>), With<Pop>>();
    for (pos, stress) in query.iter(world) {
        if is_surveilled(pos, &snapshot) {
            surveilled += 1;
        }
        if let Some(stress) = stress {
            hidden += stress.hidden_stress;
        }
    }
    (cameras, powered, surveilled, hidden)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn camera(world: &mut World, active: bool) -> Entity {
        world
            .spawn((
                OverseerCamera { radius: 5 },
                PowerConsumer {
                    demand: CAMERA_POWER_DEMAND,
                    active,
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id()
    }

    // --- Spec §3 RED tests, adapted to real types ---

    #[test]
    fn test_overseer_cameras_increase_work_speed() {
        let mut world = World::new();
        camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                WorkSpeed { multiplier: 1.0 },
            ))
            .id();
        world
            .run_system_once(apply_panopticon_effect_system)
            .unwrap();
        assert_eq!(world.get::<WorkSpeed>(pop).unwrap().multiplier, 1.2);
    }

    #[test]
    fn test_overseer_cameras_drain_needs_faster() {
        let mut world = World::new();
        camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                Needs {
                    leisure: 0.5,
                    ..Default::default()
                },
                Liberty::default(),
                SurveillanceStress::default(),
            ))
            .id();
        world
            .run_system_once(drain_surveilled_needs_system)
            .unwrap();
        let needs = world.get::<Needs>(pop).unwrap();
        assert!(needs.leisure < 0.5, "leisure should drain under surveillance");
        let liberty = world.get::<Liberty>(pop).unwrap();
        assert!(liberty.current < 100.0, "liberty should drain under surveillance");
        assert_eq!(liberty.base, 100.0, "base liberty is never touched");
        let stress = world.get::<SurveillanceStress>(pop).unwrap();
        assert_eq!(stress.hidden_stress, SURVEILLANCE_HIDDEN_STRESS_PER_TICK);
    }

    #[test]
    fn test_camera_power_loss_triggers_stress_spike() {
        let mut world = World::new();
        world.init_resource::<PanopticonState>();
        let cam = camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                SurveillanceStress {
                    hidden_stress: 20.0,
                },
                StressTracker {
                    accumulated_stress: 10.0,
                },
            ))
            .id();
        // Prime the previous-state memory with the camera powered.
        world
            .run_system_once(camera_power_loss_system)
            .unwrap();
        assert_eq!(
            world.get::<StressTracker>(pop).unwrap().accumulated_stress,
            10.0,
            "no conversion while powered"
        );
        // Simulate power loss.
        world
            .get_mut::<PowerConsumer>(cam)
            .unwrap()
            .active = false;
        world
            .run_system_once(camera_power_loss_system)
            .unwrap();
        assert_eq!(
            world.get::<StressTracker>(pop).unwrap().accumulated_stress,
            30.0,
            "hidden stress should convert to actual stress on power loss"
        );
        assert_eq!(
            world.get::<SurveillanceStress>(pop).unwrap().hidden_stress,
            0.0,
            "hidden stress should be cleared"
        );
        let state = world.resource::<PanopticonState>();
        assert_eq!(state.power_loss_events, 1);
        assert_eq!(state.stress_converted, 20.0);
    }

    // --- Adaptation / edge tests ---

    #[test]
    fn test_unpowered_camera_has_no_effect() {
        let mut world = World::new();
        camera(&mut world, false);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                WorkSpeed { multiplier: 1.0 },
                Needs {
                    leisure: 0.5,
                    ..Default::default()
                },
                SurveillanceStress::default(),
            ))
            .id();
        world
            .run_system_once(apply_panopticon_effect_system)
            .unwrap();
        world
            .run_system_once(drain_surveilled_needs_system)
            .unwrap();
        assert_eq!(world.get::<WorkSpeed>(pop).unwrap().multiplier, 1.0);
        assert_eq!(world.get::<Needs>(pop).unwrap().leisure, 0.5);
        assert_eq!(
            world.get::<SurveillanceStress>(pop).unwrap().hidden_stress,
            0.0
        );
    }

    #[test]
    fn test_pop_outside_radius_unaffected_and_boost_withdrawn() {
        let mut world = World::new();
        camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 20, y: 20 },
                WorkSpeed {
                    multiplier: PANOPTICON_WORK_SPEED,
                },
            ))
            .id();
        world
            .run_system_once(apply_panopticon_effect_system)
            .unwrap();
        assert_eq!(
            world.get::<WorkSpeed>(pop).unwrap().multiplier,
            1.0,
            "boost is withdrawn outside the radius"
        );
    }

    #[test]
    fn test_overlapping_cameras_do_not_double_count() {
        let mut world = World::new();
        camera(&mut world, true);
        camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                Needs {
                    leisure: 0.5,
                    ..Default::default()
                },
                SurveillanceStress::default(),
            ))
            .id();
        world
            .run_system_once(drain_surveilled_needs_system)
            .unwrap();
        assert_eq!(
            world.get::<SurveillanceStress>(pop).unwrap().hidden_stress,
            SURVEILLANCE_HIDDEN_STRESS_PER_TICK,
            "two cameras must not double-accumulate"
        );
        assert!(
            (world.get::<Needs>(pop).unwrap().leisure
                - (0.5 - SURVEILLANCE_LEISURE_DRAIN))
                .abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn test_power_loss_is_a_transition_not_a_state() {
        let mut world = World::new();
        world.init_resource::<PanopticonState>();
        let cam = camera(&mut world, true);
        let pop = world
            .spawn((
                Pop,
                GridPosition { x: 5, y: 5 },
                SurveillanceStress {
                    hidden_stress: 5.0,
                },
                StressTracker::default(),
            ))
            .id();
        world.run_system_once(camera_power_loss_system).unwrap();
        world.get_mut::<PowerConsumer>(cam).unwrap().active = false;
        world.run_system_once(camera_power_loss_system).unwrap();
        assert_eq!(
            world.get::<StressTracker>(pop).unwrap().accumulated_stress,
            5.0
        );
        // New hidden stress while the camera stays dark must NOT
        // convert again — only the restoration-and-loss cycle can.
        world
            .get_mut::<SurveillanceStress>(pop)
            .unwrap()
            .hidden_stress = 7.0;
        world.run_system_once(camera_power_loss_system).unwrap();
        assert_eq!(
            world.get::<StressTracker>(pop).unwrap().accumulated_stress,
            5.0
        );
        assert_eq!(world.resource::<PanopticonState>().power_loss_events, 1);
    }

    #[test]
    fn test_ensure_system_covers_bare_pops() {
        let mut world = World::new();
        let pop = world.spawn((Pop, GridPosition { x: 0, y: 0 })).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(ensure_panopticon_components_system);
        schedule.run(&mut world);
        assert!(world.get::<SurveillanceStress>(pop).is_some());
        assert!(world.get::<WorkSpeed>(pop).is_some());
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = [
            "big brother",
            "orwell",
            "1984",
            "bentham",
            "foucault",
            "star trek",
            "warhammer",
            "dune",
        ];
        for text in panopticon_public_strings() {
            let lower = text.to_ascii_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "{text} contains banned term {term}"
                );
            }
        }
    }
}
