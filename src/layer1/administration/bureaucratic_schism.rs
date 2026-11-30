//! Spec 443: The Bureaucratic Schism — contradictory galactic edicts.
//!
//! The central galactic government issues random decrees. Sometimes two
//! of them cannot both be obeyed: work without ceasing, leisure without
//! exception. Loyal pops try to follow both and freeze —
//! [`BureaucraticParalysis`] — standing still while stress mounts.
//! Rebellious pops shrug and keep working.
//!
//! Grounding audit: the spec's sketch types are mocks, and one of its
//! names is already taken. What the sketch calls `EdictManager` /
//! `Edict` is the REAL [`ColonyPolicies`] / [`Policy`] lane (Specs
//! 054/393, aliases `ActiveEdicts` / `EdictType`); the bare name
//! `Edict` already belongs to an unrelated sector-AI component in
//! `malicious_compliance`. What already existed and is reused
//! unchanged: the whole 393 edict machinery (enable/disable, the
//! `TogglePolicyEvent` lane, the headless `edict` command, derived
//! non-accumulating modifiers); [`StressTracker`] (the real stress
//! component — the sketch's `Stress { value }` — whose
//! `accumulated_stress` feeds the real breakdown system at 100.0); the
//! utility AI's early-return override lane in `evaluate_single_pop`
//! (the `evaluate_memetic_obsession` pattern, utility 10.0). What was
//! MISSING — and is supplied here:
//! 1. The contradictory edicts themselves: [`Policy::MandatoryWork`]
//!    and [`Policy::MandatoryLeisure`], plus the data-driven tag table
//!    the spec's §7 demands (any work mandate against any leisure
//!    mandate — the existing Double Shifts / Night Shifts edicts are
//!    tagged as work mandates too, so the conflict is never a
//!    hardcoded pair).
//! 2. A per-pop [`Loyalty`] disposition (no such component existed;
//!    `GovernorStats::loyalty` covers governors only). Assigned
//!    deterministically per pop by the total-coverage ensure system,
//!    the Spec 393 `Liberty` pattern.
//! 3. The galactic issuer: every [`GALACTIC_EDICT_INTERVAL_TICKS`]
//!    the government decrees one of the two mandates; galactic decrees
//!    lapse after [`GALACTIC_EDICT_DURATION_TICKS`] (longer than the
//!    interval, so overlaps — and contradictions — recur). The player
//!    keeps agency through the ordinary edict lane: repeal either
//!    decree and the frozen thaw. (One wart, honestly noted: a decree
//!    the player enacted personally still lapses on the galactic
//!    schedule if the government later issues the same mandate — the
//!    active set does not record who enacted it.)
//! 4. The paralysis chain itself: apply (loyal + contradiction),
//!    per-tick stress, the utility override that makes paralyzed pops
//!    stand still, and the episode chronicle + ledger.
//!
//! The spec §1's loyalty-for-trade-bonus leg is NOT implemented: no
//! acceptance criterion covers it and the merchant lane has no
//! loyalty-priced seam; it is a documented follow-up, not a stub.

use crate::layer1::administration::edicts::{ColonyPolicies, Policy};
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::pop::Pop;
use crate::layer1::psychology::stress::StressTracker;
use crate::layer1::utility_eval_types::{PopEvalData, UtilityAIBuffer};
use crate::layer1::utility_types::ActionType;
use crate::shared::time::SimulationTime;
use bevy_ecs::prelude::*;

/// Loyalty above this value (0..100) makes a pop obey contradictory
/// decrees into paralysis (the spec's `> 80.0`).
pub const LOYALTY_THRESHOLD: f32 = 80.0;
/// Stress gained per tick while paralyzed — the same rate the real
/// stress system accrues under low morale, so a pop frozen for ~100
/// ticks reaches the real breakdown threshold.
pub const PARALYSIS_STRESS_PER_TICK: f32 = 1.0;
/// Utility returned by the paralysis override (the memetic-obsession
/// lane's 10.0: above every ordinary consideration).
pub const PARALYSIS_UTILITY: f32 = 10.0;
/// Ticks between galactic decrees.
pub const GALACTIC_EDICT_INTERVAL_TICKS: u64 = 300;
/// Ticks a galactic decree stays in force. Longer than the issuance
/// interval, so successive decrees overlap — and can contradict.
pub const GALACTIC_EDICT_DURATION_TICKS: u64 = 500;
/// Chronicle text when a contradiction forms.
pub const CONTRADICTION_TEXT: &str = "The galactic government's decrees contradict each other: work without ceasing, leisure without exception. The loyal freeze between the two orders.";
/// Chronicle text when a contradiction resolves.
pub const RESOLVED_TEXT: &str =
    "One of the contradictory decrees has lapsed. The frozen loyalists blink, and return to their lives.";
/// Chronicle text when the work mandate is decreed.
pub const ISSUED_WORK_TEXT: &str =
    "A decree arrives from the galactic government: work without ceasing.";
/// Chronicle text when the leisure mandate is decreed.
pub const ISSUED_LEISURE_TEXT: &str =
    "A decree arrives from the galactic government: leisure is mandatory.";

// ---------------------------------------------------------------------------
// Edict tags (Spec 443 §7: data-driven contradiction detection)
// ---------------------------------------------------------------------------

/// What an edict demands of a pop's time. Contradiction detection is
/// driven by these tags, never by naming a specific pair of edicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdictTag {
    /// The edict mandates work.
    MandatesWork,
    /// The edict mandates leisure.
    MandatesLeisure,
}

/// The tags an edict carries. The tag table is the data: adding a
/// future work or leisure mandate means tagging it here, and every
/// conflict check below picks it up.
#[must_use]
pub fn edict_tags(policy: Policy) -> &'static [EdictTag] {
    match policy {
        Policy::MandatoryWork | Policy::DoubleShifts | Policy::NightShifts => {
            &[EdictTag::MandatesWork]
        }
        Policy::MandatoryLeisure => &[EdictTag::MandatesLeisure],
        _ => &[],
    }
}

/// Whether two tags cannot be obeyed at once.
#[must_use]
pub fn tags_conflict(a: EdictTag, b: EdictTag) -> bool {
    matches!(
        (a, b),
        (EdictTag::MandatesWork, EdictTag::MandatesLeisure)
            | (EdictTag::MandatesLeisure, EdictTag::MandatesWork)
    )
}

/// All pairs of active edicts whose tags contradict each other.
#[must_use]
pub fn find_contradictions(policies: &ColonyPolicies) -> Vec<(Policy, Policy)> {
    let active: Vec<Policy> = policies.active_policies.iter().copied().collect();
    let mut pairs = Vec::new();
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            let (a, b) = (active[i], active[j]);
            let clash = edict_tags(a)
                .iter()
                .any(|ta| edict_tags(b).iter().any(|tb| tags_conflict(*ta, *tb)));
            if clash {
                pairs.push((a, b));
            }
        }
    }
    pairs
}

/// Whether any contradictory pair of edicts is currently active.
#[must_use]
pub fn has_contradiction(policies: &ColonyPolicies) -> bool {
    !find_contradictions(policies).is_empty()
}

// ---------------------------------------------------------------------------
// Components and state
// ---------------------------------------------------------------------------

/// A pop's disposition toward the galactic government (0..100).
/// High-loyalty pops obey decrees — including impossible ones.
/// Assigned deterministically by [`ensure_loyalty_system`]; nothing
/// else writes it (loyalty drift is future work, not a stub).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Loyalty {
    /// Loyalty value, 0..100.
    pub value: f32,
}

/// Marker: this pop is frozen between contradictory decrees. The
/// utility AI's override lane makes them stand still (see
/// [`evaluate_bureaucratic_paralysis`]); the stress system makes the
/// freeze hurt.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BureaucraticParalysis;

/// Bookkeeping for the schism.
#[derive(Resource, Debug, Default)]
pub struct BureaucraticSchismState {
    /// Galactic decrees issued over the run.
    pub total_issued: u32,
    /// Contradiction episodes noticed.
    pub total_contradiction_episodes: u32,
    /// Most pops paralyzed at once.
    pub peak_paralyzed: u32,
    /// Latched while a contradiction episode is ongoing (chronicle
    /// once per episode).
    pub contradiction_chronicled: bool,
    /// Galactic decrees in force and the tick each lapses.
    pub galactic_expiries: Vec<(Policy, u64)>,
}

/// Census of currently paralyzed pops.
#[must_use]
pub fn paralyzed_census(world: &mut World) -> usize {
    let mut q = world.query::<&BureaucraticParalysis>();
    q.iter(world).count()
}

/// splitmix64 — the deterministic hash the codebase's seeded rolls
/// use (Spec 435 pattern). No RNG state, fully reproducible.
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// The loyalty a pop is assigned: a deterministic hash of its entity
/// index, spread over 0..100. Stable per pop, no stored seed.
#[must_use]
pub fn loyalty_value_for(entity: Entity) -> f32 {
    let h = splitmix64(u64::from(entity.index()));
    (h % 10_000) as f32 / 100.0
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// Inserts a [`Loyalty`] disposition on any pop missing one (the
/// total-coverage ensure pattern of Spec 393's `ensure_liberty_system`),
/// so the paralysis lane covers pops spawned by any path.
pub fn ensure_loyalty_system(
    mut commands: Commands,
    query: Query<Entity, (With<Pop>, Without<Loyalty>)>,
) {
    for entity in query.iter() {
        commands.entity(entity).insert(Loyalty {
            value: loyalty_value_for(entity),
        });
    }
}

/// Enact a galactic decree now and schedule its lapse. Shared by the
/// issuer system and the headless seam, so both exercise the same
/// path (issuance, expiry, ledger).
pub fn issue_galactic_edict(
    policies: &mut ColonyPolicies,
    state: &mut BureaucraticSchismState,
    policy: Policy,
    tick: u64,
) {
    policies.enable(policy);
    state.galactic_expiries.retain(|(p, _)| *p != policy);
    state
        .galactic_expiries
        .push((policy, tick + GALACTIC_EDICT_DURATION_TICKS));
    state.total_issued += 1;
}

/// The galactic government speaks: decrees lapse on schedule, and
/// every [`GALACTIC_EDICT_INTERVAL_TICKS`] a new decree — work or
/// leisure, chosen deterministically from the tick — is issued. The
/// Minor chronicle per issuance is the telegraph: a second, clashing
/// decree is visible before the freeze lands.
pub fn galactic_edict_issuer_system(
    time: Option<Res<SimulationTime>>,
    mut policies: Option<ResMut<ColonyPolicies>>,
    mut state: Option<ResMut<BureaucraticSchismState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let Some(time) = time.as_deref() else {
        return;
    };
    let (Some(policies), Some(state)) = (policies.as_mut(), state.as_mut()) else {
        return;
    };
    let tick = time.tick;
    // Lapsed decrees are repealed first.
    let mut i = 0;
    while i < state.galactic_expiries.len() {
        if tick >= state.galactic_expiries[i].1 {
            let (policy, _) = state.galactic_expiries.remove(i);
            policies.disable(policy);
        } else {
            i += 1;
        }
    }
    if tick == 0 || tick % GALACTIC_EDICT_INTERVAL_TICKS != 0 {
        return;
    }
    let deck = [Policy::MandatoryWork, Policy::MandatoryLeisure];
    let pick = deck[(splitmix64(tick) % 2) as usize];
    issue_galactic_edict(policies, state, pick, tick);
    if let Some(events) = chronicle.as_mut() {
        events.send(AddChronicleEvent {
            text: match pick {
                Policy::MandatoryWork => ISSUED_WORK_TEXT.to_string(),
                _ => ISSUED_LEISURE_TEXT.to_string(),
            },
            importance: EventImportance::Minor,
        });
    }
}

/// The freeze itself: while a contradiction stands, loyal pops gain
/// [`BureaucraticParalysis`] (and a [`StressTracker`] if they somehow
/// lack one, so the stress lane always applies); when the
/// contradiction resolves, every marker is removed the same tick.
pub fn apply_bureaucratic_paralysis_system(
    mut commands: Commands,
    policies: Option<Res<ColonyPolicies>>,
    loyal: Query<
        (Entity, &Loyalty, Option<&StressTracker>),
        (With<Pop>, Without<BureaucraticParalysis>),
    >,
    paralyzed: Query<Entity, (With<Pop>, With<BureaucraticParalysis>)>,
) {
    let contradiction = policies.as_deref().is_some_and(has_contradiction);
    if contradiction {
        for (entity, loyalty, stress) in loyal.iter() {
            if loyalty.value > LOYALTY_THRESHOLD {
                commands.entity(entity).insert(BureaucraticParalysis);
                if stress.is_none() {
                    commands.entity(entity).insert(StressTracker::default());
                }
            }
        }
    } else {
        for entity in paralyzed.iter() {
            commands.entity(entity).remove::<BureaucraticParalysis>();
        }
    }
}

/// Paralyzed pops gain stress every tick — the freeze hurts, and the
/// accumulated stress feeds the real breakdown system.
pub fn bureaucratic_paralysis_stress_system(
    mut query: Query<&mut StressTracker, With<BureaucraticParalysis>>,
) {
    for mut stress in query.iter_mut() {
        stress.accumulated_stress += PARALYSIS_STRESS_PER_TICK;
    }
}

/// Episode watch: chronicle a forming contradiction once (Major) and
/// its resolution once (Standard); keep the ledger's peak census.
pub fn bureaucratic_schism_watch_system(
    policies: Option<Res<ColonyPolicies>>,
    mut state: Option<ResMut<BureaucraticSchismState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    paralyzed: Query<(), (With<BureaucraticParalysis>, With<Pop>)>,
) {
    let Some(state) = state.as_mut() else {
        return;
    };
    let count = paralyzed.iter().count() as u32;
    if count > state.peak_paralyzed {
        state.peak_paralyzed = count;
    }
    let contradiction = policies.as_deref().is_some_and(has_contradiction);
    if contradiction && !state.contradiction_chronicled {
        state.contradiction_chronicled = true;
        state.total_contradiction_episodes += 1;
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: CONTRADICTION_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    } else if !contradiction && state.contradiction_chronicled {
        state.contradiction_chronicled = false;
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: RESOLVED_TEXT.to_string(),
                importance: EventImportance::Standard,
            });
        }
    }
}

/// Utility override (the Spec 443 §5 hook): a paralyzed pop's only
/// action is to stand still and panic. Called from
/// `evaluate_single_pop`'s early-return lane, mirroring
/// `evaluate_memetic_obsession`.
pub fn evaluate_bureaucratic_paralysis(
    data: &PopEvalData,
    _buffer: &UtilityAIBuffer,
) -> Option<(ActionType, f32, Option<Entity>)> {
    if data.bureaucratic_paralysis {
        return Some((ActionType::BureaucraticParalysis, PARALYSIS_UTILITY, None));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn schism_world() -> World {
        let mut w = World::new();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.insert_resource(ColonyPolicies::default());
        w.insert_resource(BureaucraticSchismState::default());
        w
    }

    fn enact(w: &mut World, policy: Policy) {
        w.resource_mut::<ColonyPolicies>().enable(policy);
    }

    fn repeal(w: &mut World, policy: Policy) {
        w.resource_mut::<ColonyPolicies>().disable(policy);
    }

    fn loyal_pop(w: &mut World, loyalty: f32) -> Entity {
        w.spawn((Pop, Loyalty { value: loyalty }, StressTracker::default()))
            .id()
    }

    fn apply_schedule() -> Schedule {
        let mut s = Schedule::default();
        s.add_systems((
            apply_bureaucratic_paralysis_system,
            bureaucratic_paralysis_stress_system,
        ));
        s
    }

    // The spec's RED test, adapted to real types: EdictManager/Edict ->
    // ColonyPolicies/Policy, Stress { value } -> StressTracker.
    #[test]
    fn test_contradictory_edicts_cause_paralysis() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 90.0);
        enact(&mut world, Policy::MandatoryWork);
        enact(&mut world, Policy::MandatoryLeisure);
        let mut schedule = apply_schedule();
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert!(
            world.get::<BureaucraticParalysis>(pop).is_some(),
            "loyal pop must freeze between contradictory decrees"
        );
        let stress = world.get::<StressTracker>(pop).unwrap();
        assert!(
            stress.accumulated_stress > 0.0,
            "paralyzed pops gain stress"
        );
    }

    // The spec's second RED test, adapted the same way.
    #[test]
    fn test_disloyal_pops_ignore_paralysis() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 10.0);
        enact(&mut world, Policy::MandatoryWork);
        enact(&mut world, Policy::MandatoryLeisure);
        let mut schedule = apply_schedule();
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert!(
            world.get::<BureaucraticParalysis>(pop).is_none(),
            "rebellious pops ignore the contradiction"
        );
        let stress = world.get::<StressTracker>(pop).unwrap();
        assert_eq!(stress.accumulated_stress, 0.0);
    }

    #[test]
    fn test_single_mandate_no_paralysis() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 95.0);
        enact(&mut world, Policy::MandatoryWork);
        let mut schedule = apply_schedule();
        schedule.run(&mut world);
        assert!(world.get::<BureaucraticParalysis>(pop).is_none());
        assert!(!has_contradiction(world.resource::<ColonyPolicies>()));
    }

    #[test]
    fn test_paralysis_clears_when_contradiction_resolves() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 90.0);
        enact(&mut world, Policy::MandatoryWork);
        enact(&mut world, Policy::MandatoryLeisure);
        let mut schedule = apply_schedule();
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert!(world.get::<BureaucraticParalysis>(pop).is_some());
        repeal(&mut world, Policy::MandatoryLeisure);
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert!(
            world.get::<BureaucraticParalysis>(pop).is_none(),
            "repealing one decree thaws the frozen"
        );
    }

    #[test]
    fn test_contradiction_detection_is_tag_driven() {
        // Double Shifts is a pre-existing colony edict tagged
        // MandatesWork — it contradicts Mandatory Leisure without any
        // hardcoded MandatoryWork/MandatoryLeisure pair.
        let mut policies = ColonyPolicies::default();
        policies.enable(Policy::DoubleShifts);
        assert!(!has_contradiction(&policies));
        policies.enable(Policy::MandatoryLeisure);
        assert!(has_contradiction(&policies));
        let pairs = find_contradictions(&policies);
        assert_eq!(pairs.len(), 1);
        assert!(
            pairs.contains(&(Policy::DoubleShifts, Policy::MandatoryLeisure))
                || pairs.contains(&(Policy::MandatoryLeisure, Policy::DoubleShifts))
        );
        // Two work mandates never contradict each other.
        let mut work_only = ColonyPolicies::default();
        work_only.enable(Policy::MandatoryWork);
        work_only.enable(Policy::NightShifts);
        assert!(!has_contradiction(&work_only));
    }

    #[test]
    fn test_paralyzed_pop_gains_stress_over_time() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 90.0);
        world.entity_mut(pop).insert(BureaucraticParalysis);
        for _ in 0..10 {
            world
                .run_system_once(bureaucratic_paralysis_stress_system)
                .unwrap();
        }
        let stress = world.get::<StressTracker>(pop).unwrap();
        assert_eq!(stress.accumulated_stress, 10.0 * PARALYSIS_STRESS_PER_TICK);
    }

    #[test]
    fn test_evaluate_bureaucratic_paralysis_override() {
        let mut data = PopEvalData::test_instance();
        data.bureaucratic_paralysis = true;
        let buffer = UtilityAIBuffer::default();
        let result = evaluate_bureaucratic_paralysis(&data, &buffer);
        assert_eq!(
            result,
            Some((ActionType::BureaucraticParalysis, PARALYSIS_UTILITY, None))
        );
        data.bureaucratic_paralysis = false;
        assert!(evaluate_bureaucratic_paralysis(&data, &buffer).is_none());
    }

    #[test]
    fn test_loyalty_assignment_deterministic_and_ranged() {
        let mut world = World::new();
        let a = world.spawn_empty().id();
        let b = world.spawn_empty().id();
        assert_eq!(loyalty_value_for(a), loyalty_value_for(a));
        for e in [a, b] {
            let v = loyalty_value_for(e);
            assert!((0.0..100.0).contains(&v), "loyalty {v} out of range");
        }
    }

    #[test]
    fn test_ensure_loyalty_covers_pops() {
        let mut world = World::new();
        let pop = world.spawn(Pop).id();
        world.run_system_once(ensure_loyalty_system).unwrap();
        world.run_system_once(ensure_loyalty_system).unwrap();
        let loyalty = world.get::<Loyalty>(pop).expect("ensure inserts Loyalty");
        assert_eq!(loyalty.value, loyalty_value_for(pop));
    }

    #[test]
    fn test_galactic_issuer_issues_then_lapses() {
        let mut world = schism_world();
        world.insert_resource(SimulationTime::default());
        // Nothing before the first interval tick.
        world.run_system_once(galactic_edict_issuer_system).unwrap();
        assert_eq!(world.resource::<BureaucraticSchismState>().total_issued, 0);
        // At the interval tick a decree lands and is scheduled to lapse.
        world.resource_mut::<SimulationTime>().tick = GALACTIC_EDICT_INTERVAL_TICKS;
        world.run_system_once(galactic_edict_issuer_system).unwrap();
        let state = world.resource::<BureaucraticSchismState>();
        assert_eq!(state.total_issued, 1);
        assert_eq!(state.galactic_expiries.len(), 1);
        let (policy, expiry) = state.galactic_expiries[0];
        assert_eq!(
            expiry,
            GALACTIC_EDICT_INTERVAL_TICKS + GALACTIC_EDICT_DURATION_TICKS
        );
        assert!(world.resource::<ColonyPolicies>().is_active(policy));
        // At the expiry tick the decree lapses.
        world.resource_mut::<SimulationTime>().tick = expiry;
        world.run_system_once(galactic_edict_issuer_system).unwrap();
        assert!(!world.resource::<ColonyPolicies>().is_active(policy));
        assert!(world
            .resource::<BureaucraticSchismState>()
            .galactic_expiries
            .is_empty());
    }

    #[test]
    fn test_watch_chronicles_episode_once_and_counts_peak() {
        let mut world = schism_world();
        let pop = loyal_pop(&mut world, 90.0);
        enact(&mut world, Policy::MandatoryWork);
        enact(&mut world, Policy::MandatoryLeisure);
        world.entity_mut(pop).insert(BureaucraticParalysis);
        // One persistent cursor: a fresh get_cursor() re-reads the
        // whole buffer, so per-phase cursors would double-count.
        let mut cursor = world.resource::<Events<AddChronicleEvent>>().get_cursor();
        world
            .run_system_once(bureaucratic_schism_watch_system)
            .unwrap();
        world
            .run_system_once(bureaucratic_schism_watch_system)
            .unwrap();
        let state = world.resource::<BureaucraticSchismState>();
        assert_eq!(state.total_contradiction_episodes, 1);
        assert_eq!(state.peak_paralyzed, 1);
        let events = world.resource::<Events<AddChronicleEvent>>();
        let sent: Vec<&AddChronicleEvent> = cursor.read(events).collect();
        assert_eq!(sent.len(), 1, "one Major chronicle per episode");
        assert_eq!(sent[0].importance, EventImportance::Major);
        // Resolution chronicles once and resets the latch.
        repeal(&mut world, Policy::MandatoryLeisure);
        world
            .run_system_once(bureaucratic_schism_watch_system)
            .unwrap();
        let events = world.resource::<Events<AddChronicleEvent>>();
        assert_eq!(cursor.read(events).count(), 1);
        assert!(
            !world
                .resource::<BureaucraticSchismState>()
                .contradiction_chronicled
        );
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for text in [
            CONTRADICTION_TEXT,
            RESOLVED_TEXT,
            ISSUED_WORK_TEXT,
            ISSUED_LEISURE_TEXT,
        ] {
            for banned in [
                "Imperium",
                "Administratum",
                "Adeptus",
                "God-Emperor",
                "Warhammer",
            ] {
                assert!(
                    !text.contains(banned),
                    "banned term {banned} in schism text"
                );
            }
        }
    }
}
