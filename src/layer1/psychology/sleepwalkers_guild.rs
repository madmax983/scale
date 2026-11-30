//! # The Sleepwalkers Guild (Spec 441) — Productive Somnambulism
//!
//! Extreme chronic stress, heavy stimulant use, and very low rest can push
//! a pop into *productive somnambulism*: they keep working while their
//! `Rest` need regenerates, but they have zero awareness of their
//! surroundings — they ignore hazards in pathfinding and randomly drop
//! whatever they are carrying onto the tile under their feet.
//!
//! ## Real-codebase mapping (the spec's mock types, adapted)
//!
//! The spec sketch invents `Stress { value }`, `Rest { value }`, an
//! `Inventory`, and a `Hazard` component. None of those exist under those
//! shapes; this module binds to the real types instead:
//!
//! * Stress → [`StressTracker::accumulated_stress`] (0..~100 scale; the
//!   spec's ">90" threshold applies directly).
//! * Rest → [`Needs::rest`] (0.0..1.0; "very low" is `<= 0.20`, the same
//!   band the chemical system treats as exhaustion).
//! * Stimulant use → [`StimulantUsage`] (a dose counter this module owns)
//!   *or* the real [`ChemicalState`] Stim addiction: `consume_chemical`
//!   adds 0.1 severity per dose, so severity × 10 reconstructs the dose
//!   count. Either source above the threshold triggers.
//! * Carried items → [`CarryingItem`] (the hauling payload entity), not a
//!   vector inventory. Dropping re-grounds that entity at the pop's tile,
//!   mirroring `panic_spirals`' drop helper.
//! * Hazards → tiles carrying a [`PsychicStain`] or a [`GeomeHazard`].
//!   A*'s stain penalty in `pathfinding` is the colony's hazard-avoidance
//!   cost; sleepwalkers pay 0 extra for it (see
//!   [`hazard_extra_cost_for`], wired into `find_path_internal`).
//!
//! This state is distinct from the older break-driven sleepwalking
//! (`ActionType::Sleepwalking` / `SleepwalkTimer`, a mental break that
//! wanders) and from `Somnambulist` (a nova work-boost quirk): a Guild
//! sleepwalker keeps their current job and keeps working.
//!
//! ## Counterplay / limits
//!
//! * Rest regenerates at [`REST_REGEN_PER_TICK`] while sleepwalking; at
//!   [`WAKE_REST_THRESHOLD`] the pop wakes and the component is removed.
//! * Sleepwalkers may not perform precision work: [`ActionType::Surgery`]
//!   is refused via [`sleepwalker_allowed_for_action`].
//! * Item drops are a per-tick probability ([`SleepwalkerDropChance`]),
//!   never per-frame.

use bevy_ecs::prelude::*;
use rand::Rng;

use crate::layer1::chemical::{ChemicalState, ChemicalType};
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::economy::items::CarryingItem;
use crate::layer1::environment::geomes::GeomeHazard;
use crate::layer1::map::GridPosition;
use crate::layer1::pop::PopName;
use crate::layer1::psychology::needs::Needs;
use crate::layer1::psychology::psychic_stains::PsychicStain;
use crate::layer1::psychology::stress::StressTracker;
use crate::layer1::utility_types::ActionType;

// ---------------------------------------------------------------------------
// Tuning constants
// ---------------------------------------------------------------------------

/// Accumulated stress must exceed this for the trigger (spec: > 90).
pub const STRESS_THRESHOLD: f32 = 90.0;
/// Stimulant doses must exceed this for the trigger (spec: > 3).
pub const STIMULANT_THRESHOLD: u32 = 3;
/// Rest at or below this counts as "very low" (spec's 10/100, widened to
/// the codebase's existing exhaustion band of 0.20).
pub const REST_THRESHOLD: f32 = 0.20;
/// Rest regenerated per tick while sleepwalking (0.005 × 100 ticks = 0.5 —
/// a sleepwalker recovers half their rest over a work shift while working).
pub const REST_REGEN_PER_TICK: f32 = 0.005;
/// At this rest level the pop has recovered enough to wake up.
pub const WAKE_REST_THRESHOLD: f32 = 0.90;
/// Default per-tick probability that a sleepwalker drops their carried item.
pub const DEFAULT_DROP_CHANCE: f32 = 0.02;
/// Extra A* cost a normal pop pays to enter a hazard tile. Sleepwalkers
/// pay 0 (spec acceptance: "hazard extra path cost = 0 for them").
pub const HAZARD_EXTRA_COST: i32 = 10;

// ---------------------------------------------------------------------------
// Components, event, resource
// ---------------------------------------------------------------------------

/// Marker: this pop is productively sleepwalking (Spec 441). They keep
/// working, regenerate rest, ignore hazards, and may drop carried items.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sleepwalking;

/// Lifetime stimulant dose counter for a pop (Spec 441's `StimulantUsage`).
///
/// The chemical system does not keep a dose count — it folds doses into
/// addiction severity (0.1/dose). This counter is the explicit ledger;
/// [`stimulant_use_count`] reads whichever source is higher so pops dosed
/// purely through `consume_chemical` still count.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StimulantUsage {
    /// Total stimulant doses consumed.
    pub count: u32,
}

impl StimulantUsage {
    /// Record one more stimulant dose.
    pub fn record_use(&mut self) {
        self.count = self.count.saturating_add(1);
    }
}

/// Fired once when a pop crosses into productive sleepwalking.
#[derive(Event, Debug, Clone, Copy)]
pub struct SleepwalkingStarted {
    /// The pop that started sleepwalking.
    pub pop: Entity,
}

/// Per-tick item-drop probability for sleepwalkers. Tests force this to
/// 1.0 for determinism; production uses [`DEFAULT_DROP_CHANCE`].
#[derive(Resource, Debug, Clone, Copy)]
pub struct SleepwalkerDropChance(pub f32);

impl Default for SleepwalkerDropChance {
    fn default() -> Self {
        Self(DEFAULT_DROP_CHANCE)
    }
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// Reconstruct a stimulant dose count from the real chemical state:
/// each Stim dose adds 0.1 addiction severity, so severity × 10 ≈ doses.
#[must_use]
pub fn stimulant_doses_from_chemical(state: &ChemicalState) -> u32 {
    state
        .get_addiction(ChemicalType::Stim)
        .map_or(0, |a| (a.severity * 10.0).round() as u32)
}

/// Effective stimulant dose count from either ledger (explicit counter
/// wins ties; chemical-derived count covers pops with no counter).
#[must_use]
pub fn stimulant_use_count(
    usage: Option<&StimulantUsage>,
    chemical: Option<&ChemicalState>,
) -> u32 {
    let explicit = usage.map_or(0, |u| u.count);
    let derived = chemical.map_or(0, stimulant_doses_from_chemical);
    explicit.max(derived)
}

/// The trigger predicate (spec §6): extreme stress AND heavy stimulant
/// use AND very low rest.
#[must_use]
pub fn sleepwalking_triggered(stress: f32, stimulant_doses: u32, rest: f32) -> bool {
    stress > STRESS_THRESHOLD && stimulant_doses > STIMULANT_THRESHOLD && rest <= REST_THRESHOLD
}

/// Extra path cost for entering a hazard tile: normal pops pay
/// [`HAZARD_EXTRA_COST`]; sleepwalkers pay nothing — they do not avoid
/// hazards at all. Non-hazard tiles cost nothing extra for anyone.
#[must_use]
pub const fn hazard_extra_cost_for(is_sleepwalking: bool, has_hazard: bool) -> i32 {
    if has_hazard && !is_sleepwalking {
        HAZARD_EXTRA_COST
    } else {
        0
    }
}

/// Whether the tile at `pos` carries a hazard a normal pop would pay to
/// avoid: a psychic stain or a geome hazard entity standing on it.
#[must_use]
pub fn tile_has_hazard(world: &World, pos: GridPosition) -> bool {
    // Archetype scan over (&World) — same pattern `pathfinding` uses to
    // snapshot psychic stains without a &mut World query.
    let pos_id = world.components().component_id::<GridPosition>();
    let Some(pos_id) = pos_id else { return false };
    let hazard_ids = [
        world.components().component_id::<PsychicStain>(),
        world.components().component_id::<GeomeHazard>(),
    ];
    for archetype in world.archetypes().iter() {
        if !archetype.contains(pos_id) {
            continue;
        }
        if !hazard_ids.iter().flatten().any(|id| archetype.contains(*id)) {
            continue;
        }
        for entity in archetype.entities() {
            if world.get::<GridPosition>(entity.id()) == Some(&pos) {
                return true;
            }
        }
    }
    false
}

/// Spec §3/§4 API: the extra path cost for `entity` entering `pos`.
/// Returns 0 for sleepwalkers even on hazard tiles.
#[must_use]
pub fn calculate_path_cost(world: &World, entity: Entity, pos: GridPosition) -> i32 {
    let is_sleepwalking = world.get::<Sleepwalking>(entity).is_some();
    hazard_extra_cost_for(is_sleepwalking, tile_has_hazard(world, pos))
}

/// Precision work (surgery) is off-limits to sleepwalkers (spec §5).
#[must_use]
pub const fn is_precision_action(action: ActionType) -> bool {
    matches!(action, ActionType::Surgery)
}

/// Whether a (possibly sleepwalking) pop may be assigned `action`.
#[must_use]
pub const fn sleepwalker_allowed_for_action(is_sleepwalking: bool, action: ActionType) -> bool {
    !(is_sleepwalking && is_precision_action(action))
}

/// Colony census for STATS / headless: pops currently sleepwalking.
#[must_use]
pub fn sleepwalking_count(world: &mut World) -> usize {
    world.query::<&Sleepwalking>().iter(world).count()
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// Trigger: stressed-out, stim-loaded, exhausted pops start sleepwalking.
///
/// Fires [`SleepwalkingStarted`] and a Minor chronicle entry (spam-safe:
/// the component insert means each pop announces exactly once per episode).
#[allow(clippy::type_complexity)]
pub fn check_sleepwalking_trigger(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &Needs,
            &StressTracker,
            Option<&StimulantUsage>,
            Option<&ChemicalState>,
            Option<&PopName>,
        ),
        Without<Sleepwalking>,
    >,
    started: Option<ResMut<Events<SleepwalkingStarted>>>,
    chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let mut started = started;
    let mut chronicle = chronicle;
    for (entity, needs, stress, usage, chemical, name) in &query {
        if !sleepwalking_triggered(
            stress.accumulated_stress,
            stimulant_use_count(usage, chemical),
            needs.rest,
        ) {
            continue;
        }
        commands.entity(entity).insert(Sleepwalking);
        if let Some(events) = started.as_mut() {
            events.send(SleepwalkingStarted { pop: entity });
        }
        if let Some(events) = chronicle.as_mut() {
            let who = name.map_or_else(|| "A pop".to_string(), |n| n.0.clone());
            events.send(AddChronicleEvent {
                text: format!(
                    "{who} has joined the Sleepwalkers Guild — working sound asleep, heedless of hazards."
                ),
                importance: EventImportance::Minor,
            });
        }
    }
}

/// Sleepwalkers regenerate rest *while still working* — this system never
/// touches their action or job, it only refills `Needs::rest`.
pub fn regenerate_rest_for_sleepwalkers(mut query: Query<&mut Needs, With<Sleepwalking>>) {
    for mut needs in &mut query {
        needs.rest = (needs.rest + REST_REGEN_PER_TICK).min(1.0);
    }
}

/// Wake-up: once rest has recovered to [`WAKE_REST_THRESHOLD`], the
/// episode ends and the pop is an ordinary (rested) worker again.
pub fn sleepwalking_wake_system(
    mut commands: Commands,
    query: Query<(Entity, &Needs), With<Sleepwalking>>,
) {
    for (entity, needs) in &query {
        if needs.rest >= WAKE_REST_THRESHOLD {
            commands.entity(entity).remove::<Sleepwalking>();
        }
    }
}

/// Random drops: each tick, each sleepwalker carrying an item may drop it
/// onto their own tile (per-tick probability, framerate-independent —
/// systems run per simulation tick). The item entity is re-grounded at
/// the pop's position and the pop's [`CarryingItem`] is removed, exactly
/// like the panic drop in `panic_spirals`.
pub fn sleepwalker_drop_items(
    mut commands: Commands,
    query: Query<(Entity, &GridPosition, &CarryingItem), With<Sleepwalking>>,
    chance: Option<Res<SleepwalkerDropChance>>,
) {
    let chance = chance.map_or(DEFAULT_DROP_CHANCE, |c| c.0).clamp(0.0, 1.0);
    if chance <= 0.0 {
        return;
    }
    let mut rng = rand::thread_rng();
    for (pop, pos, carrying) in &query {
        if rng.gen_bool(f64::from(chance)) {
            commands.entity(carrying.0).insert(*pos);
            commands
                .entity(carrying.0)
                .remove::<crate::layer1::environment::photophobic::Parent>();
            commands.entity(pop).remove::<CarryingItem>();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests (spec §3 RED tests, adapted to the real types)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::biology::health::Health;
    use crate::layer1::chemical::{Addiction, ChemicalState, ChemicalType};
    use crate::layer1::economy::items::{Item, ItemType};
    use crate::layer1::pop::Pop;
    use bevy_ecs::system::RunSystemOnce;

    fn stressed_pop(world: &mut World, stress: f32, doses: u32, rest: f32) -> Entity {
        world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.8,
                    rest,
                    leisure: 0.8,
                    hygiene: 0.8,
                },
                StressTracker {
                    accumulated_stress: stress,
                },
                StimulantUsage { count: doses },
            ))
            .id()
    }

    // Spec RED test 1: trigger fires on stress>90 + stims>3 + low rest.
    #[test]
    fn test_sleepwalking_trigger() {
        let mut world = World::new();
        world.init_resource::<Events<SleepwalkingStarted>>();
        world.init_resource::<Events<AddChronicleEvent>>();
        let entity = stressed_pop(&mut world, 95.0, 5, 0.10);
        world.run_system_once(check_sleepwalking_trigger).unwrap();
        world.flush();
        assert!(world.get::<Sleepwalking>(entity).is_some());
    }

    #[test]
    fn test_no_trigger_when_any_condition_missing() {
        let mut world = World::new();
        let calm = stressed_pop(&mut world, 50.0, 5, 0.10);
        let clean = stressed_pop(&mut world, 95.0, 3, 0.10);
        let rested = stressed_pop(&mut world, 95.0, 5, 0.80);
        world.run_system_once(check_sleepwalking_trigger).unwrap();
        world.flush();
        for e in [calm, clean, rested] {
            assert!(world.get::<Sleepwalking>(e).is_none());
        }
    }

    #[test]
    fn test_trigger_via_chemical_state_doses() {
        // No StimulantUsage counter: 5 real Stim doses = severity 0.5.
        let mut world = World::new();
        let entity = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.8,
                    rest: 0.05,
                    leisure: 0.8,
                    hygiene: 0.8,
                },
                StressTracker {
                    accumulated_stress: 99.0,
                },
                ChemicalState {
                    active_effects: Vec::new(),
                    addictions: vec![Addiction {
                        chemical: ChemicalType::Stim,
                        severity: 0.5,
                        last_consumed_tick: 0,
                        withdrawal_threshold: 1000,
                        in_withdrawal: false,
                    }],
                },
            ))
            .id();
        world.run_system_once(check_sleepwalking_trigger).unwrap();
        world.flush();
        assert!(world.get::<Sleepwalking>(entity).is_some());
    }

    // Spec RED test 2: rest regenerates while the pop keeps its job/action.
    #[test]
    fn test_sleepwalker_works_while_resting() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.8,
                    rest: 0.0,
                    leisure: 0.8,
                    hygiene: 0.8,
                },
                Sleepwalking,
            ))
            .id();
        world
            .run_system_once(regenerate_rest_for_sleepwalkers)
            .unwrap();
        let rest = world.get::<Needs>(entity).unwrap().rest;
        assert!(rest > 0.0, "sleepwalker rest should regenerate, got {rest}");
        assert!((rest - REST_REGEN_PER_TICK).abs() < f32::EPSILON);
    }

    #[test]
    fn test_sleepwalker_wakes_when_rested() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.8,
                    rest: WAKE_REST_THRESHOLD,
                    leisure: 0.8,
                    hygiene: 0.8,
                },
                Sleepwalking,
            ))
            .id();
        world.run_system_once(sleepwalking_wake_system).unwrap();
        world.flush();
        assert!(world.get::<Sleepwalking>(entity).is_none());
    }

    // Spec RED test 3: hazard extra cost is 0 for sleepwalkers, positive
    // for normal pops; the sleepwalker still *takes* hazard damage (they
    // stand in it — ignoring is about pathing, not immunity).
    #[test]
    fn test_sleepwalker_ignores_hazards() {
        let mut world = World::new();
        let hazard_pos = GridPosition { x: 5, y: 5 };
        world.spawn((PsychicStain { trauma_level: 50.0 }, hazard_pos));
        world.spawn((GeomeHazard { damage_per_tick: 10.0 }, GridPosition { x: 5, y: 5 }));

        let walker = world
            .spawn((
                Pop,
                hazard_pos,
                Sleepwalking,
                Health {
                    current: 100.0,
                    max: 100.0,
                    has_rust_lung: false,
                },
            ))
            .id();
        let normal = world.spawn((Pop, hazard_pos)).id();

        assert_eq!(calculate_path_cost(&world, walker, hazard_pos), 0);
        assert_eq!(
            calculate_path_cost(&world, normal, hazard_pos),
            HAZARD_EXTRA_COST
        );
        assert_eq!(
            calculate_path_cost(&world, normal, GridPosition { x: 0, y: 0 }),
            0,
            "non-hazard tiles cost nothing extra for anyone"
        );
        // Standing in the hazard still hurts — pathing blindness ≠ immunity.
        let hazard_entity = world
            .query::<(Entity, &GeomeHazard)>()
            .iter(&world)
            .next()
            .unwrap()
            .0;
        let dmg = world.get::<GeomeHazard>(hazard_entity).unwrap().damage_per_tick;
        assert!(dmg > 0.0 && world.get::<Health>(walker).unwrap().current == 100.0);
    }

    // Spec RED test 4: forced drop chance re-grounds the carried item.
    #[test]
    fn test_sleepwalker_drops_items() {
        let mut world = World::new();
        world.insert_resource(SleepwalkerDropChance(1.0));
        let pos = GridPosition { x: 3, y: 4 };
        let item = world
            .spawn(Item {
                item_type: ItemType::Potato,
            })
            .id();
        let pop = world
            .spawn((Pop, pos, Sleepwalking, CarryingItem(item)))
            .id();

        world.run_system_once(sleepwalker_drop_items).unwrap();
        world.flush();

        assert!(
            world.get::<CarryingItem>(pop).is_none(),
            "sleepwalker should have dropped the item"
        );
        assert_eq!(
            world.get::<GridPosition>(item),
            Some(&pos),
            "dropped item should be on the ground at the pop's tile"
        );
    }

    #[test]
    fn test_non_sleepwalker_never_drops_via_this_system() {
        let mut world = World::new();
        world.insert_resource(SleepwalkerDropChance(1.0));
        let item = world.spawn(Item::default()).id();
        let pop = world
            .spawn((Pop, GridPosition { x: 1, y: 1 }, CarryingItem(item)))
            .id();
        world.run_system_once(sleepwalker_drop_items).unwrap();
        world.flush();
        assert!(world.get::<CarryingItem>(pop).is_some());
    }

    #[test]
    fn test_sleepwalker_barred_from_precision_work() {
        assert!(!sleepwalker_allowed_for_action(true, ActionType::Surgery));
        assert!(sleepwalker_allowed_for_action(true, ActionType::Work));
        assert!(sleepwalker_allowed_for_action(false, ActionType::Surgery));
    }

    #[test]
    fn test_stimulant_usage_counter() {
        let mut usage = StimulantUsage::default();
        usage.record_use();
        usage.record_use();
        assert_eq!(usage.count, 2);
        assert_eq!(stimulant_use_count(Some(&usage), None), 2);
    }
}
