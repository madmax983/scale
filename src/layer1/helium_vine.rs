//! Spec 456 — Gravity-Defying Flora (Helium-Vines).
//!
//! Helium-Vines are buoyant alien flora: anchored to a building, each
//! vine pulls *up* against gravity ([`UpwardPull`]). The building sums
//! the pull of every anchored vine ([`AccumulatedLift`]); when the lift
//! exceeds the roof's effective structural integrity, the roof tears
//! away ([`HasRoof`] flips to `false`, a [`RoofDetachedEvent`] fires,
//! and the vines — suddenly unanchored — drift off as [`FloatingAway`]
//! and are lost). Storm weather multiplies structural stress
//! ([`WeatherStress`]), halving effective integrity and making
//! detachment far more likely. The tension is deliberate: dense,
//! high-yield vine farming on a weak roof is a roof waiting to leave.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `layer1::building::StructuralIntegrity` does not
//!   exist: the real `layer1::physics::structural_integrity` module is a
//!   mining `RoofGrid` (support distance / cave-ins), and the only
//!   component named `StructuralIntegrity` is an unrelated tuple in
//!   `layer1::sub_glacial_oceans`. This module therefore defines the
//!   sketch's [`StructuralIntegrity`] component itself, per §4.
//! - The sketch's `layer1::weather::{Weather, WeatherType}` does not
//!   exist. The real types are
//!   `layer1::nature::weather::{WeatherState, WeatherType}` (resource
//!   field `current_weather`), so [`apply_weather_stress_system`] reads
//!   `WeatherState`.
//! - The real [`crate::layer1::flora::Flora`] has growth/attack fields
//!   beyond `flora_type`; tests construct it with `..Default::default()`.
//!   [`crate::layer1::flora::FloraType::HeliumVine`] is a real new
//!   variant added by this spec.
//! - The spec's float-away RED test decrements the timer by hand *and*
//!   runs the system (which also decrements); adapted to tolerate the
//!   entity despawning mid-loop (`if let Some`) instead of `unwrap`.
//! - System ordering follows spec §7 explicitly with `.chain()` in the
//!   production schedule: weather stress → lift → detachment.

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::nature::weather::{WeatherState, WeatherType};
use bevy_ecs::prelude::*;

/// Upward force (arbitrary lift units) of one default Helium-Vine.
pub const DEFAULT_VINE_LIFT: f32 = 5.0;
/// Ticks a detached vine drifts before it is lost (despawned).
pub const FLOAT_AWAY_TICKS: f32 = 10.0;
/// Weather-stress multiplier during a storm (spec §3/§4: 2.0).
pub const STORM_STRESS_MULTIPLIER: f32 = 2.0;

/// Chronicle text prefix for a roof detachment. Public for IP guard.
pub const ROOF_DETACHED_TEXT: &str = "The roof tore free";

/// Every public-facing string in this module, for the IP-guard test.
pub fn helium_vine_public_strings() -> Vec<String> {
    vec![
        ROOF_DETACHED_TEXT.to_string(),
        "Helium-Vine".to_string(),
        "Gravity-Defying Flora".to_string(),
    ]
}

/// Per-building structural integrity against upward lift (spec §4).
///
/// Defined locally — see the module docs for why this is not the
/// mining `RoofGrid` system. `base_integrity` is the lift the roof can
/// hold in calm weather; weather stress divides it (see
/// [`effective_integrity`]).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct StructuralIntegrity {
    /// Maximum downward load the structure was designed for (unused by
    /// the lift check for now, per spec §7 "keep it simple").
    pub max_load: f32,
    /// Current downward load (unused by the lift check for now).
    pub current_load: f32,
    /// Upward lift the roof can resist in calm weather.
    pub base_integrity: f32,
}

impl Default for StructuralIntegrity {
    fn default() -> Self {
        Self {
            max_load: 100.0,
            current_load: 0.0,
            base_integrity: 50.0,
        }
    }
}

/// Upward pull exerted by one Helium-Vine (spec §4).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct UpwardPull {
    /// Lift force this vine exerts on its anchor.
    pub force: f32,
}

impl Default for UpwardPull {
    fn default() -> Self {
        Self {
            force: DEFAULT_VINE_LIFT,
        }
    }
}

/// Anchor relation: this vine is rooted to `target` (a building).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchoredTo {
    /// The building entity the vine is anchored to.
    pub target: Entity,
}

/// Sum of [`UpwardPull`] from every vine anchored to this building,
/// recomputed each tick by [`calculate_upward_pull_system`].
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct AccumulatedLift {
    /// Total upward force currently on the building.
    pub total_force: f32,
}

/// Whether the building still has its roof (spec §4).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HasRoof(pub bool);

/// Marker/state for a vine that lost its anchor and is drifting away;
/// despawned when `timer` reaches zero (spec §4).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct FloatingAway {
    /// Ticks remaining before the vine is lost.
    pub timer: f32,
}

impl Default for FloatingAway {
    fn default() -> Self {
        Self {
            timer: FLOAT_AWAY_TICKS,
        }
    }
}

/// Weather stress on a building (spec §4): `multiplier > 1.0` divides
/// effective integrity in [`roof_detachment_system`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct WeatherStress {
    /// Stress multiplier (1.0 = calm).
    pub multiplier: f32,
}

impl Default for WeatherStress {
    fn default() -> Self {
        Self { multiplier: 1.0 }
    }
}

/// Fired when accumulated lift tears a building's roof off (spec §5
/// REFACTOR: events).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct RoofDetachedEvent {
    /// The building that lost its roof.
    pub building: Entity,
    /// Where the building stands (0,0 when it has no grid position).
    pub position: GridPosition,
    /// Total lift that tore the roof free.
    pub total_lift: f32,
}

/// Colony-wide ledger of helium-vine losses, for STATS / headless.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct HeliumVineTracker {
    /// Roofs torn off by vine lift.
    pub roofs_detached: u64,
    /// Vines lost after floating away.
    pub vines_lost: u64,
}

/// Effective integrity under weather stress: calm integrity divided by
/// the stress multiplier (never below a zero-stress floor of 1.0×).
#[must_use]
pub fn effective_integrity(integrity: &StructuralIntegrity, stress: Option<&WeatherStress>) -> f32 {
    let mult = stress.map_or(1.0, |s| s.multiplier).max(1.0);
    integrity.base_integrity / mult
}

/// Apply the current weather to every building's [`WeatherStress`]
/// (spec §3 test 3): a storm doubles stress; anything else is calm.
pub fn apply_weather_stress_system(
    weather: Option<Res<WeatherState>>,
    mut stress_query: Query<&mut WeatherStress>,
) {
    let Some(weather) = weather else {
        return;
    };
    let mult = match weather.current_weather {
        WeatherType::Storm => STORM_STRESS_MULTIPLIER,
        _ => 1.0,
    };
    for mut stress in &mut stress_query {
        stress.multiplier = mult;
    }
}

/// Recompute each building's [`AccumulatedLift`] from the vines
/// anchored to it (spec §3 test 1).
pub fn calculate_upward_pull_system(
    vines_query: Query<(&UpwardPull, &AnchoredTo)>,
    mut building_query: Query<&mut AccumulatedLift>,
) {
    for mut lift in &mut building_query {
        lift.total_force = 0.0;
    }
    for (pull, anchored) in &vines_query {
        if let Ok(mut lift) = building_query.get_mut(anchored.target) {
            lift.total_force += pull.force;
        }
    }
}

/// Tear the roof off any building whose accumulated lift exceeds its
/// effective integrity (spec §3 test 2): the roof is lost, every
/// anchored vine detaches and starts [`FloatingAway`], and a
/// [`RoofDetachedEvent`] fires for chronicle/UI bridges.
/// Query item for a building that can lose its roof.
type RoofBuilding<'a> = (
    Entity,
    &'a AccumulatedLift,
    &'a StructuralIntegrity,
    &'a mut HasRoof,
    Option<&'a WeatherStress>,
    Option<&'a GridPosition>,
);

pub fn roof_detachment_system(
    mut commands: Commands,
    mut building_query: Query<RoofBuilding<'_>>,
    vines_query: Query<(Entity, &AnchoredTo)>,
    mut events: EventWriter<RoofDetachedEvent>,
) {
    for (building_entity, lift, integrity, mut has_roof, stress, pos) in &mut building_query {
        if !has_roof.0 {
            continue;
        }
        if lift.total_force > effective_integrity(integrity, stress) {
            has_roof.0 = false;
            events.send(RoofDetachedEvent {
                building: building_entity,
                position: pos.copied().unwrap_or(GridPosition { x: 0, y: 0 }),
                total_lift: lift.total_force,
            });
            for (vine_entity, anchored) in &vines_query {
                if anchored.target == building_entity {
                    commands
                        .entity(vine_entity)
                        .remove::<AnchoredTo>()
                        .insert(FloatingAway::default());
                }
            }
        }
    }
}

/// REFACTOR (spec §5): chronicle bridge for [`RoofDetachedEvent`] —
/// every detachment is a Major chronicle entry and is counted in
/// [`HeliumVineTracker`] when present.
pub fn roof_detached_chronicle_system(
    mut events: EventReader<RoofDetachedEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    tracker: Option<ResMut<HeliumVineTracker>>,
) {
    let mut tracker = tracker;
    for event in events.read() {
        if let Some(tracker) = tracker.as_mut() {
            tracker.roofs_detached += 1;
        }
        chronicle.send(AddChronicleEvent {
            text: format!(
                "{}: {:.0} units of helium-vine lift ripped the roof off the building at ({}, {}), and the vines drifted skyward.",
                ROOF_DETACHED_TEXT, event.total_lift, event.position.x, event.position.y
            ),
            importance: EventImportance::Major,
        });
    }
}

/// Drift detached vines away; a vine whose timer expires is lost
/// (despawned) (spec §3 test 4).
pub fn float_away_system(
    mut commands: Commands,
    mut floating_query: Query<(Entity, &mut FloatingAway)>,
    tracker: Option<ResMut<HeliumVineTracker>>,
) {
    let mut tracker = tracker;
    for (entity, mut floating) in &mut floating_query {
        floating.timer -= 1.0;
        if floating.timer <= 0.0 {
            if let Some(tracker) = tracker.as_mut() {
                tracker.vines_lost += 1;
            }
            commands.entity(entity).despawn();
        }
    }
}

/// STATS helper: (anchored vine count, total lift on buildings,
/// roofless buildings, floating vines, roofs detached, vines lost).
pub fn helium_vine_stats(world: &mut World) -> (u32, f32, u32, u32, u64, u64) {
    let vines = {
        let mut q = world.query::<&AnchoredTo>();
        q.iter(world).count() as u32
    };
    let (mut total_lift, mut roofless) = (0.0f32, 0u32);
    {
        let mut q = world.query::<(&AccumulatedLift, Option<&HasRoof>)>();
        for (lift, roof) in q.iter(world) {
            total_lift += lift.total_force;
            if roof.is_some_and(|r| !r.0) {
                roofless += 1;
            }
        }
    }
    let floating = {
        let mut q = world.query::<&FloatingAway>();
        q.iter(world).count() as u32
    };
    let (detached, lost) = world
        .get_resource::<HeliumVineTracker>()
        .map_or((0, 0), |t| (t.roofs_detached, t.vines_lost));
    (vines, total_lift, roofless, floating, detached, lost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::building::{Building, BuildingType};
    use crate::layer1::flora::{Flora, FloraType};
    use bevy::prelude::*;

    fn setup_app() -> App {
        let mut app = App::new();
        app.add_event::<RoofDetachedEvent>();
        // Spec §7 ordering, made explicit with .chain().
        app.add_systems(
            Update,
            (
                apply_weather_stress_system,
                calculate_upward_pull_system,
                roof_detachment_system,
                float_away_system,
            )
                .chain(),
        );
        app
    }

    fn spawn_building(app: &mut App, base_integrity: f32) -> Entity {
        app.world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Housing,
                },
                StructuralIntegrity {
                    max_load: 100.0,
                    current_load: 0.0,
                    base_integrity,
                },
                AccumulatedLift { total_force: 0.0 },
                HasRoof(true),
                WeatherStress { multiplier: 1.0 },
            ))
            .id()
    }

    fn spawn_vine(app: &mut App, target: Entity, force: f32) -> Entity {
        app.world_mut()
            .spawn((
                Flora {
                    flora_type: FloraType::HeliumVine,
                    ..Default::default()
                },
                UpwardPull { force },
                AnchoredTo { target },
            ))
            .id()
    }

    // Spec §3 RED test 1, adapted: real Flora needs its other fields
    // (filled via Default) and Building is a struct, not a marker.
    #[test]
    fn test_helium_vine_exerts_upward_pull() {
        let mut app = setup_app();
        let building_entity = spawn_building(&mut app, 50.0);
        let _vine = spawn_vine(&mut app, building_entity, 5.0);

        app.update();

        let building_lift = app.world().get::<AccumulatedLift>(building_entity).unwrap();
        assert_eq!(
            building_lift.total_force, 5.0,
            "Building should accumulate 5.0 upward lift from the anchored vine."
        );
    }

    #[test]
    fn test_multiple_vines_sum_lift() {
        let mut app = setup_app();
        let building_entity = spawn_building(&mut app, 50.0);
        let _a = spawn_vine(&mut app, building_entity, 5.0);
        let _b = spawn_vine(&mut app, building_entity, 7.5);
        app.update();
        assert_eq!(
            app.world()
                .get::<AccumulatedLift>(building_entity)
                .unwrap()
                .total_force,
            12.5
        );
    }

    // Spec §3 RED test 2.
    #[test]
    fn test_roof_detaches_when_lift_exceeds_integrity() {
        let mut app = setup_app();
        let building_entity = spawn_building(&mut app, 10.0); // Weak integrity
                                                              // Preset lift, as in the spec sketch; the pull system recomputes
                                                              // it from the vine below to the same 15.0.
        app.world_mut()
            .entity_mut(building_entity)
            .insert(AccumulatedLift { total_force: 15.0 });
        let vine_entity = spawn_vine(&mut app, building_entity, 15.0);

        app.update();

        let has_roof = app.world().get::<HasRoof>(building_entity).unwrap();
        assert!(
            !has_roof.0,
            "Roof should be detached when lift exceeds structural integrity."
        );
        assert!(
            app.world().get::<AnchoredTo>(vine_entity).is_none(),
            "Vine should no longer be anchored after roof detachment."
        );
        assert!(
            app.world().get::<FloatingAway>(vine_entity).is_some(),
            "Vine should be marked as floating away."
        );
        // The detachment fired exactly one RoofDetachedEvent.
        let events = app.world().resource::<Events<RoofDetachedEvent>>();
        let mut reader = events.get_cursor();
        let fired: Vec<_> = reader.read(events).collect();
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].building, building_entity);
    }

    #[test]
    fn test_roof_holds_when_lift_within_integrity() {
        let mut app = setup_app();
        let building_entity = spawn_building(&mut app, 50.0);
        let _vine = spawn_vine(&mut app, building_entity, 5.0);
        app.update();
        assert!(app.world().get::<HasRoof>(building_entity).unwrap().0);
    }

    // Spec §3 RED test 3, adapted: the real weather resource is
    // WeatherState { current_weather, .. }, not Weather { current }.
    #[test]
    fn test_storm_weakens_structural_integrity() {
        let mut app = App::new();
        app.add_systems(Update, apply_weather_stress_system);
        app.world_mut().insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 100,
        });
        let building_entity = spawn_building(&mut app, 20.0);

        app.update();

        let stress = app.world().get::<WeatherStress>(building_entity).unwrap();
        assert!(
            stress.multiplier > 1.0,
            "Storm should increase weather stress on the building."
        );
        // And the stressed building's effective integrity is halved.
        let integrity = app
            .world()
            .get::<StructuralIntegrity>(building_entity)
            .unwrap();
        assert_eq!(effective_integrity(integrity, Some(stress)), 10.0);
    }

    #[test]
    fn test_storm_makes_marginal_roof_detach() {
        // Lift 15 vs integrity 20 holds in calm weather; in a storm the
        // effective integrity drops to 10 and the same roof tears off.
        let mut app = setup_app();
        app.world_mut().insert_resource(WeatherState {
            current_weather: WeatherType::Storm,
            duration_remaining: 100,
        });
        let building_entity = spawn_building(&mut app, 20.0);
        let _vine = spawn_vine(&mut app, building_entity, 15.0);
        app.update();
        assert!(!app.world().get::<HasRoof>(building_entity).unwrap().0);
    }

    // Spec §3 RED test 4, adapted: tolerate mid-loop despawn (the spec
    // sketch's unwrap would panic once the system despawns the vine).
    #[test]
    fn test_unanchored_vines_float_away_and_despawn() {
        let mut app = setup_app();
        let vine_entity = app
            .world_mut()
            .spawn((
                Flora {
                    flora_type: FloraType::HeliumVine,
                    ..Default::default()
                },
                UpwardPull { force: 5.0 },
                FloatingAway { timer: 10.0 },
            ))
            .id();

        for _ in 0..12 {
            if let Some(mut floating) = app.world_mut().get_mut::<FloatingAway>(vine_entity) {
                floating.timer -= 1.0;
            }
            app.update();
        }

        assert!(
            app.world().get_entity(vine_entity).is_err(),
            "Floating vine should despawn after timer expires."
        );
    }

    #[test]
    fn test_detached_vines_are_lost_and_chronicled() {
        let mut app = setup_app();
        app.add_event::<AddChronicleEvent>();
        app.init_resource::<HeliumVineTracker>();
        app.add_systems(
            Update,
            roof_detached_chronicle_system.after(roof_detachment_system),
        );
        let building_entity = spawn_building(&mut app, 10.0);
        let _vine = spawn_vine(&mut app, building_entity, 15.0);

        app.update(); // detachment + chronicle bridge
        app.update(); // event buffer settles

        let tracker = app.world().resource::<HeliumVineTracker>();
        assert_eq!(tracker.roofs_detached, 1);
        let chron = app.world().resource::<Events<AddChronicleEvent>>();
        let mut reader = chron.get_cursor();
        let entries: Vec<_> = reader.read(chron).collect();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].text.contains(ROOF_DETACHED_TEXT));
        assert!(matches!(entries[0].importance, EventImportance::Major));
    }

    #[test]
    fn test_ip_guard_no_lifted_terms() {
        let banned = ["little shop", "audrey", "seymour", "feed me"];
        for s in helium_vine_public_strings() {
            let lower = s.to_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "public string {s:?} contains {term:?}"
                );
            }
        }
    }
}
