//! Spec 475: Epidemic Denial — during an outbreak, some pops decide the
//! sickness is a story the administration invented.
//!
//! # Grounding audit (spec §8 adaptation pattern)
//!
//! The spec's sketch types were audited against the real codebase first:
//!
//! * `Trait::Rebellious` / `Trait::Paranoid` — **MOCK, did not exist.**
//!   The nearest real traits were `Distrustful` (Spec 256) and
//!   `Dissident` (Spec 985). This spec adds both named traits to
//!   `psychology::traits` (variants + labels + random pool), so the
//!   denial-prone population the spec describes actually exists.
//! * `Infection { severity }` — **MOCK as a generic component.** The
//!   real disease lanes are specific (`DreamingSickness`,
//!   `MindSporeInfection`, `RadiationSickness`, `MemeticInfection`);
//!   there is no generic outbreak carrier. This module defines the
//!   generic [`Infection`] (severity 0–100, the spec's scale) plus an
//!   [`OutbreakState`] resource: an outbreak is "active" only once
//!   declared (headless `outbreak` / `infect`, or [`start_outbreak`]).
//! * `Condition::Denial` — the real `flora::Condition` is plant growth
//!   stages, unrelated. Denial is a marker component,
//!   [`DenialCondition`], following the `DreamingSickness` pattern.
//! * `SeekTreatmentAction` / `Need::Medical` — **MOCK.** The real
//!   treatment seam is utility AI: `ActionType::SeekMedicalCare`,
//!   scored in `mind::utility_ai` from `Health`. Deniers are gated
//!   there through a new `PopEvalData::is_denier` field (gathered from
//!   the real component in `PopEvaluationQuery`), and the pure gate
//!   [`denial_blocks_medical_care`] is what that call site consults.
//! * `PathingIntention` / quarantine collision checks — **MOCK.** The
//!   real quarantine seam is Spec 406: `quarantine::
//!   is_quarantine_edge_blocked` consulted by A* in `pathfinding`.
//!   `find_path_for_pop` carries the pop entity, so the severance is
//!   skipped for deniers on exactly that seam (documented in
//!   `pathfinding.rs`); the greedy movement seam has no pop identity
//!   in scope and is left alone (see report).
//! * Unrest — **REAL** via `social::unrest::{Unrest, UnrestModifier}`,
//!   the pattern martyrdom / pirates use.
//! * Lore (spec §5): the chronicle texts use the original in-world
//!   rumor names "the Hoax" and "false-plague" — original strings,
//!   concept-only, no borrowed IP (guard test below).

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::mind::utility_eval_types::PopEvalData;
use crate::layer1::pop::Pop;
use crate::layer1::quarantine::in_quarantine;
use crate::layer1::traits::{Trait, Traits};
use crate::layer1::unrest::{Unrest, UnrestModifier};
use crate::layer1::zone::ZoneGrid;
use bevy_ecs::prelude::*;
use rand::Rng;

/// Generic outbreak infection carried by a pop (severity 0–100).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Infection {
    /// Severity on the spec's 0–100 scale.
    pub severity: f32,
}

/// Marker: this pop denies the outbreak is real. They refuse medical
/// treatment, ignore quarantine boundaries, and keep spreading the
/// infection they insist does not exist.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct DenialCondition;

/// Minimum infection severity before denial can take hold.
pub const DENIAL_MIN_SEVERITY: f32 = 10.0;
/// Chebyshev radius inside which a denier spreads infection.
pub const DENIAL_SPREAD_RADIUS: i32 = 2;
/// Severity given to a pop infected by a denier.
pub const DENIAL_SPREAD_SEVERITY: f32 = 25.0;
/// Unrest added per forced-quarantine event.
pub const FORCED_QUARANTINE_UNREST: f32 = 0.15;
/// Duration (ticks) of the forced-quarantine unrest modifier.
pub const FORCED_QUARANTINE_UNREST_DURATION: u32 = 600;
/// Cooldown (ticks) between forced-quarantine unrest events.
pub const FORCED_QUARANTINE_COOLDOWN: u32 = 600;
/// Player-facing label of the forced-quarantine unrest modifier.
pub const FORCED_QUARANTINE_LABEL: &str = "Forced Quarantine Unrest";
/// Chronicle text when a pop first falls into denial.
pub const DENIAL_ONSET_TEXT: &str =
    "A sick pop is calling the sickness 'the Hoax' and refusing the infirmary.";
/// Chronicle text when deniers are held inside a quarantine zone.
pub const DENIAL_QUARANTINE_TEXT: &str =
    "Deniers held in quarantine are spreading word of a 'false-plague' — unrest is rising.";

/// Tuning for denial onset and denier spread.
#[derive(Resource, Debug, Clone, Copy)]
pub struct EpidemicDenialConfig {
    /// Base probability (at severity 50) that a prone infected pop
    /// gains denial on a given tick.
    pub denial_chance: f64,
    /// Probability per tick that a healthy pop within a denier's
    /// radius catches the infection.
    pub spread_chance: f64,
}

impl Default for EpidemicDenialConfig {
    fn default() -> Self {
        Self {
            denial_chance: 0.02,
            spread_chance: 0.05,
        }
    }
}

/// Bookkeeping for the current outbreak. Initialized in
/// `simulation.rs` (first-tick pattern).
#[derive(Resource, Debug, Default)]
pub struct OutbreakState {
    /// Whether an outbreak has been declared.
    pub active: bool,
    /// Total pops that have ever gained denial this run.
    pub deniers_total: u32,
    /// Total forced-quarantine unrest events this run.
    pub forced_quarantine_events: u32,
    /// Ticks until another forced-quarantine event may fire.
    pub unrest_cooldown: u32,
}

/// Is this trait set denial-prone? (Spec §1: Rebellious or Paranoid.)
#[must_use]
pub fn is_denial_prone(traits: &Traits) -> bool {
    traits.has(Trait::Paranoid) || traits.has(Trait::Rebellious)
}

/// Per-tick denial probability for an infection of this severity:
/// scales linearly, reaching the config base chance at severity 50
/// and double at severity 100. Below [`DENIAL_MIN_SEVERITY`], zero.
#[must_use]
pub fn denial_chance_for(severity: f32, config: &EpidemicDenialConfig) -> f64 {
    if severity < DENIAL_MIN_SEVERITY {
        return 0.0;
    }
    (config.denial_chance * f64::from(severity / 50.0)).clamp(0.0, 1.0)
}

/// The utility-AI gate (spec RED test 3, adapted): a pop in denial
/// never scores `SeekMedicalCare`, however low its health falls.
/// Consulted by `mind::utility_ai` at the real scoring site.
#[must_use]
pub fn denial_blocks_medical_care(data: &PopEvalData) -> bool {
    data.is_denier
}

/// Does this pop refuse treatment right now?
#[must_use]
pub fn pop_refuses_treatment(world: &World, pop: Entity) -> bool {
    world.get::<DenialCondition>(pop).is_some()
}

/// Does this pop ignore quarantine boundaries? (Spec RED test 2,
/// adapted: same predicate the A* severance consults.)
#[must_use]
pub fn denier_ignores_quarantine(world: &World, pop: Entity) -> bool {
    world.get::<DenialCondition>(pop).is_some()
}

/// Declare an outbreak and infect one pop. Returns false if the pop
/// does not exist.
pub fn start_outbreak(world: &mut World, pop: Entity, severity: f32) -> bool {
    if world.get::<Pop>(pop).is_none() {
        return false;
    }
    world.entity_mut(pop).insert(Infection { severity });
    // The headless console can declare an outbreak before the first
    // tick initializes resources — insert the ledger if absent rather
    // than silently losing the declaration.
    world.init_resource::<OutbreakState>();
    if let Some(mut state) = world.get_resource_mut::<OutbreakState>() {
        state.active = true;
    }
    true
}

/// Denial onset: during an active outbreak, infected pops with a
/// denial-prone trait may gain [`DenialCondition`] (spec §5
/// probabilistic refactor of the sketch's guaranteed insert).
#[allow(clippy::type_complexity)]
pub fn epidemic_denial_system(
    mut commands: Commands,
    config: Option<Res<EpidemicDenialConfig>>,
    mut ledger: Option<ResMut<OutbreakState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    query: Query<(Entity, &Traits, &Infection), (With<Pop>, Without<DenialCondition>)>,
) {
    if !ledger.as_deref().is_some_and(|s| s.active) {
        return;
    }
    let cfg = config.map_or_else(EpidemicDenialConfig::default, |c| *c);
    let mut rng = rand::thread_rng();
    let mut new_deniers = 0_u32;
    for (entity, traits, infection) in &query {
        if !is_denial_prone(traits) {
            continue;
        }
        if rng.gen_bool(denial_chance_for(infection.severity, &cfg)) {
            commands.entity(entity).insert(DenialCondition);
            new_deniers += 1;
        }
    }
    if new_deniers > 0 {
        if let Some(state) = ledger.as_deref_mut() {
            state.deniers_total += new_deniers;
        }
        if let Some(events) = chronicle.as_deref_mut() {
            events.send(AddChronicleEvent {
                text: DENIAL_ONSET_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// Deniers spread the infection they deny: healthy pops within
/// [`DENIAL_SPREAD_RADIUS`] of a denier may catch [`Infection`].
/// Mirrors the `dreaming_sickness` spread shape.
#[allow(clippy::type_complexity)]
pub fn denial_spread_system(
    mut commands: Commands,
    config: Option<Res<EpidemicDenialConfig>>,
    deniers: Query<&GridPosition, (With<DenialCondition>, With<Infection>)>,
    healthy: Query<(Entity, &GridPosition), (With<Pop>, Without<Infection>)>,
) {
    let chance = config.map_or(0.05, |c| c.spread_chance);
    let sources: Vec<GridPosition> = deniers.iter().copied().collect();
    if sources.is_empty() {
        return;
    }
    let mut rng = rand::thread_rng();
    for (entity, pos) in &healthy {
        let exposed = sources
            .iter()
            .any(|s| s.x.abs_diff(pos.x).max(s.y.abs_diff(pos.y)) <= DENIAL_SPREAD_RADIUS as u32);
        if exposed && rng.gen_bool(chance) {
            commands.entity(entity).insert(Infection {
                severity: DENIAL_SPREAD_SEVERITY,
            });
        }
    }
}

/// Recovery: a pop whose infection is gone is no longer in denial.
pub fn denial_recovery_system(
    mut commands: Commands,
    query: Query<Entity, (With<DenialCondition>, Without<Infection>)>,
) {
    for entity in &query {
        commands.entity(entity).remove::<DenialCondition>();
    }
}

/// Forced quarantine (spec §5 Unrest Mechanic): deniers held inside a
/// quarantine zone generate colony unrest, rate-limited by
/// [`FORCED_QUARANTINE_COOLDOWN`].
pub fn forced_quarantine_unrest_system(
    zone_grid: Option<Res<ZoneGrid>>,
    state: Option<ResMut<OutbreakState>>,
    unrest: Option<ResMut<Unrest>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    deniers: Query<&GridPosition, With<DenialCondition>>,
) {
    let (Some(zone_grid), Some(mut state)) = (zone_grid, state) else {
        return;
    };
    if state.unrest_cooldown > 0 {
        state.unrest_cooldown -= 1;
        return;
    }
    let held = deniers
        .iter()
        .any(|pos| in_quarantine(&zone_grid, pos.x, pos.y));
    if !held {
        return;
    }
    if let Some(mut unrest) = unrest {
        unrest.modifiers.push(UnrestModifier {
            value: FORCED_QUARANTINE_UNREST,
            duration: FORCED_QUARANTINE_UNREST_DURATION,
            label: FORCED_QUARANTINE_LABEL.to_string(),
        });
    }
    state.forced_quarantine_events += 1;
    state.unrest_cooldown = FORCED_QUARANTINE_COOLDOWN;
    if let Some(events) = chronicle.as_deref_mut() {
        events.send(AddChronicleEvent {
            text: DENIAL_QUARANTINE_TEXT.to_string(),
            importance: EventImportance::Major,
        });
    }
}

/// Census of the live denial state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DenialCensus {
    /// Whether an outbreak is active.
    pub outbreak: bool,
    /// Pops currently carrying an infection.
    pub infected: usize,
    /// Pops currently in denial.
    pub deniers: usize,
    /// Total deniers this run.
    pub deniers_total: u32,
    /// Forced-quarantine unrest events this run.
    pub forced_events: u32,
}

/// Read the live census from a world.
pub fn denial_census(world: &mut World) -> DenialCensus {
    let infected = {
        let mut q = world.query::<&Infection>();
        q.iter(world).count()
    };
    let deniers = {
        let mut q = world.query::<&DenialCondition>();
        q.iter(world).count()
    };
    let (outbreak, deniers_total, forced_events) = world
        .get_resource::<OutbreakState>()
        .map_or((false, 0, 0), |s| {
            (s.active, s.deniers_total, s.forced_quarantine_events)
        });
    DenialCensus {
        outbreak,
        infected,
        deniers,
        deniers_total,
        forced_events,
    }
}

/// Compact STATS label, following the `quarantine_stats_label` pattern.
pub fn denial_stats_label(world: &mut World) -> String {
    let c = denial_census(world);
    format!(
        "{}out/{}inf/{}deny/{}fq",
        u8::from(c.outbreak),
        c.infected,
        c.deniers,
        c.forced_events
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::building::{BuildingMap, OccupiedTiles};
    use crate::layer1::pathfinding::find_path_for_pop;
    use crate::layer1::terrain::{TerrainGrid, TerrainType};
    use crate::layer1::zone::ZoneType;
    use bevy_ecs::system::RunSystemOnce;

    fn prone(t: Trait) -> Traits {
        let mut traits = Traits::default();
        traits.add(t);
        traits
    }

    fn outbreak_world() -> World {
        let mut world = World::new();
        world.insert_resource(OutbreakState {
            active: true,
            ..Default::default()
        });
        world.insert_resource(EpidemicDenialConfig {
            denial_chance: 1.0,
            spread_chance: 1.0,
        });
        world.init_resource::<Events<AddChronicleEvent>>();
        world
    }

    /// Spec RED test 1, adapted: sketch `PopBundle::default()` /
    /// `Traits(vec![...])` become the real `Pop` + `Traits` set type;
    /// the sketch's guaranteed insert becomes chance 1.0 via config
    /// (the §5 probabilistic refactor), severity on the real 0–100
    /// scale.
    #[test]
    fn test_epidemic_denial_affects_paranoid_and_rebellious_pops() {
        let mut world = outbreak_world();
        let paranoid = world
            .spawn((Pop, prone(Trait::Paranoid), Infection { severity: 50.0 }))
            .id();
        let rebellious = world
            .spawn((Pop, prone(Trait::Rebellious), Infection { severity: 50.0 }))
            .id();
        let obedient = world
            .spawn((Pop, prone(Trait::HardWorker), Infection { severity: 50.0 }))
            .id();
        // Prone but barely sick: below the severity floor.
        let mild = world
            .spawn((Pop, prone(Trait::Paranoid), Infection { severity: 5.0 }))
            .id();

        world.run_system_once(epidemic_denial_system).unwrap();

        assert!(world.get::<DenialCondition>(paranoid).is_some());
        assert!(world.get::<DenialCondition>(rebellious).is_some());
        assert!(world.get::<DenialCondition>(obedient).is_none());
        assert!(world.get::<DenialCondition>(mild).is_none());
        assert_eq!(world.resource::<OutbreakState>().deniers_total, 2);
    }

    /// No declared outbreak, no denial — however prone and sick.
    #[test]
    fn test_no_denial_without_active_outbreak() {
        let mut world = World::new();
        world.init_resource::<OutbreakState>();
        world.insert_resource(EpidemicDenialConfig {
            denial_chance: 1.0,
            spread_chance: 1.0,
        });
        let pop = world
            .spawn((Pop, prone(Trait::Paranoid), Infection { severity: 90.0 }))
            .id();
        world.run_system_once(epidemic_denial_system).unwrap();
        assert!(world.get::<DenialCondition>(pop).is_none());
    }

    /// Spec RED test 2, adapted: the sketch's `PathingIntention`
    /// becomes the real A* seam — a quarantine wall severs crossing
    /// paths for ordinary pops (Spec 406) but NOT for a denier.
    #[test]
    fn test_denial_pops_ignore_quarantine_zones() {
        let mut world = World::new();
        world.insert_resource(TerrainGrid {
            width: 10,
            height: 10,
            tiles: vec![TerrainType::Grass; 100],
        });
        world.insert_resource(OccupiedTiles::default());
        world.insert_resource(BuildingMap::default());
        let mut zones = ZoneGrid::new(10, 10);
        for y in 0..10 {
            zones.set(5, y, ZoneType::Quarantine);
        }
        world.insert_resource(zones);

        let obedient = world.spawn(Pop).id();
        let denier = world.spawn((Pop, DenialCondition)).id();

        assert!(
            find_path_for_pop(&world, (0, 5), (9, 5), obedient).is_none(),
            "ordinary pops must be severed by the quarantine wall"
        );
        assert!(
            find_path_for_pop(&world, (0, 5), (9, 5), denier).is_some(),
            "deniers ignore the quarantine boundary"
        );
        assert!(denier_ignores_quarantine(&world, denier));
        assert!(!denier_ignores_quarantine(&world, obedient));
    }

    /// Spec RED test 3, adapted: the sketch's `SeekTreatmentAction`
    /// component becomes the real utility gate — a denier's eval data
    /// blocks `SeekMedicalCare` outright.
    #[test]
    fn test_denial_pops_refuse_medical_treatment() {
        let mut data = PopEvalData::test_instance();
        assert!(!denial_blocks_medical_care(&data));
        data.is_denier = true;
        assert!(denial_blocks_medical_care(&data));

        let mut world = World::new();
        let denier = world.spawn((Pop, DenialCondition)).id();
        let patient = world.spawn(Pop).id();
        assert!(pop_refuses_treatment(&world, denier));
        assert!(!pop_refuses_treatment(&world, patient));
    }

    /// Deniers spread the infection they deny (spec §5 contagion).
    #[test]
    fn test_deniers_spread_infection() {
        let mut world = World::new();
        world.insert_resource(EpidemicDenialConfig {
            denial_chance: 1.0,
            spread_chance: 1.0,
        });
        world.spawn((
            Pop,
            GridPosition { x: 5, y: 5 },
            Infection { severity: 50.0 },
            DenialCondition,
        ));
        let near = world.spawn((Pop, GridPosition { x: 6, y: 5 })).id();
        let far = world.spawn((Pop, GridPosition { x: 20, y: 20 })).id();

        world.run_system_once(denial_spread_system).unwrap();

        assert_eq!(
            world.get::<Infection>(near).map(|i| i.severity),
            Some(DENIAL_SPREAD_SEVERITY)
        );
        assert!(world.get::<Infection>(far).is_none());
    }

    /// Forced quarantine of a denier generates unrest, once per
    /// cooldown window (spec §5 Unrest Mechanic).
    #[test]
    fn test_forced_quarantine_generates_unrest() {
        let mut world = World::new();
        let mut zones = ZoneGrid::new(10, 10);
        zones.set(5, 5, ZoneType::Quarantine);
        world.insert_resource(zones);
        world.init_resource::<OutbreakState>();
        world.init_resource::<Unrest>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.spawn((Pop, GridPosition { x: 5, y: 5 }, DenialCondition));

        world
            .run_system_once(forced_quarantine_unrest_system)
            .unwrap();
        assert_eq!(
            world.resource::<OutbreakState>().forced_quarantine_events,
            1
        );
        let unrest = world.resource::<Unrest>();
        assert_eq!(unrest.modifiers.len(), 1);
        assert_eq!(unrest.modifiers[0].label, FORCED_QUARANTINE_LABEL);

        // Cooldown: an immediate second run adds nothing.
        world
            .run_system_once(forced_quarantine_unrest_system)
            .unwrap();
        assert_eq!(world.resource::<Unrest>().modifiers.len(), 1);
    }

    /// A denier outside any quarantine zone generates no unrest.
    #[test]
    fn test_free_denier_generates_no_unrest() {
        let mut world = World::new();
        world.insert_resource(ZoneGrid::new(10, 10));
        world.init_resource::<OutbreakState>();
        world.init_resource::<Unrest>();
        world.spawn((Pop, GridPosition { x: 5, y: 5 }, DenialCondition));
        world
            .run_system_once(forced_quarantine_unrest_system)
            .unwrap();
        assert!(world.resource::<Unrest>().modifiers.is_empty());
    }

    /// Cured pops lose their denial with their infection.
    #[test]
    fn test_recovery_clears_denial() {
        let mut world = World::new();
        let pop = world.spawn((Pop, DenialCondition)).id();
        world.run_system_once(denial_recovery_system).unwrap();
        assert!(world.get::<DenialCondition>(pop).is_none());
    }

    /// Regression: `start_outbreak` in a bare world (no resource yet,
    /// the headless pre-tick case) must still record the declaration.
    #[test]
    fn test_start_outbreak_initializes_state() {
        let mut world = World::new();
        let pop = world.spawn(Pop).id();
        assert!(start_outbreak(&mut world, pop, 50.0));
        assert!(world.resource::<OutbreakState>().active);
        assert_eq!(world.get::<Infection>(pop).map(|i| i.severity), Some(50.0));
        assert!(!start_outbreak(&mut world, Entity::PLACEHOLDER, 50.0));
    }

    /// Census + STATS label reflect outbreak/infected/deniers.
    #[test]
    fn test_denial_census_and_label() {
        let mut world = outbreak_world();
        world.spawn((Pop, Infection { severity: 50.0 }, DenialCondition));
        world.spawn((Pop, Infection { severity: 20.0 }));
        let c = denial_census(&mut world);
        assert!(c.outbreak);
        assert_eq!(c.infected, 2);
        assert_eq!(c.deniers, 1);
        assert_eq!(denial_stats_label(&mut world), "1out/2inf/1deny/0fq");
    }

    /// IP guard: every new player-facing string is original/generic.
    #[test]
    fn test_ip_guard_denial_strings() {
        let banned = [
            "covid",
            "coronavirus",
            "wuhan",
            "umbrella",
            "raccoon city",
            "t-virus",
            "plague inc",
            "world war z",
            "28 days",
            "fauci",
            "ivermectin",
            "anti-vax",
            "plandemic",
        ];
        let strings = [
            FORCED_QUARANTINE_LABEL,
            DENIAL_ONSET_TEXT,
            DENIAL_QUARANTINE_TEXT,
        ];
        for s in strings {
            let lower = s.to_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "string {s:?} contains banned term {term:?}"
                );
            }
        }
    }
}
