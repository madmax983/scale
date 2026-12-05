//! Spec 460 — The Bureau of Redundancy.
//!
//! The "Double-Verification" edict: while [`Policy::DoubleVerification`]
//! stands, every *critical* job (surgery, advanced manufacturing, reactor
//! maintenance) needs two pops — a performer and a distinct verifier.
//! Verified critical work carries a 0% accident chance; unverified
//! critical work does not progress at all (it stalls, waiting for a
//! verifier). Verified work under the edict progresses at half rate:
//! two pops are doing one pop's job, which is exactly the point.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `ActiveEdicts(vec![EdictType::DoubleVerification])`
//!   does not exist as a tuple resource: the real 054 edict lane is
//!   [`ColonyPolicies`] with the [`Policy`] enum, already aliased as
//!   `ActiveEdicts` / `EdictType` in `administration::edicts` (spec 393).
//!   This spec adds the real variant `Policy::DoubleVerification` there,
//!   so the sketch's names resolve against the one true edict resource.
//! - No generic JobSystem entity exists for these trades, so this module
//!   defines the sketch's [`CriticalJob`] component as the wrapper the
//!   spec's §7 explicitly permits ("create a new `CriticalJob` wrapper").
//! - Accident prevention is separated from the edict override (spec §5):
//!   [`base_accident_chance`] is untouched on the job;
//!   [`effective_accident_chance`] is the pure derived value, and
//!   [`calculate_accident_risk_system`] only writes the derived field.
//!   The building-level accident lane (spec 387,
//!   `workplace_hazards::safety_risk_multiplier`) also honours the
//!   edict: its multiplier is 0.0 while Double-Verification stands.
//! - Utility-AI integration (spec §5): [`verify_job_utility`] scores
//!   "Verify Critical Job" as a high-priority action for an idle pop
//!   while the edict is active and a job lacks a verifier, and
//!   [`auto_assign_verifiers_system`] performs that assignment for
//!   `CriticalJob` entities from real `Pop` entities (a pop can never
//!   verify their own work).
//! - Self-verification never counts: performer == verifier is treated
//!   as unverified everywhere.

use crate::layer1::administration::edicts::{ColonyPolicies, Policy};
use crate::layer1::pop::Pop;
use bevy_ecs::prelude::*;

/// Progress a critical job gains per process tick with no edict.
pub const CRITICAL_JOB_PROGRESS_PER_TICK: f32 = 10.0;
/// Progress per tick for a verified job under Double-Verification:
/// half rate — two pops, one job (spec §1).
pub const VERIFIED_PROGRESS_PER_TICK: f32 = CRITICAL_JOB_PROGRESS_PER_TICK * 0.5;
/// Utility score for "Verify Critical Job" for an idle pop while the
/// edict is active and a critical job is waiting (spec §5: valid and
/// high-priority).
pub const VERIFY_JOB_UTILITY: f32 = 0.9;

/// Chronicle / UI text: a critical job waiting on its second pair of eyes.
pub const WAITING_FOR_VERIFIER_TEXT: &str = "Waiting for Verifier...";
/// Name of the edict, for panels and the IP guard.
pub const EDICT_NAME: &str = "Double-Verification";
/// Name of the office that administers the edict.
pub const BUREAU_NAME: &str = "Bureau of Redundancy";

/// Every public-facing string in this module, for the IP-guard test.
pub fn bureau_public_strings() -> Vec<String> {
    vec![
        WAITING_FOR_VERIFIER_TEXT.to_string(),
        EDICT_NAME.to_string(),
        BUREAU_NAME.to_string(),
        "The Bureau of Redundancy".to_string(),
    ]
}

/// What kind of critical job a [`CriticalJob`] is. Only critical kinds
/// are governed by Double-Verification (spec §7); `Routine` exists so
/// tests (and future callers) can prove ordinary work is untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CriticalJobKind {
    /// Medical surgery.
    Surgery,
    /// Advanced manufacturing.
    AdvancedManufacturing,
    /// Reactor maintenance.
    ReactorMaintenance,
    /// Ordinary, non-critical work — never governed by the edict.
    Routine,
}

impl CriticalJobKind {
    /// Whether this kind counts as critical under the edict (spec §7).
    #[must_use]
    pub const fn is_critical(self) -> bool {
        !matches!(self, Self::Routine)
    }

    /// Short label for panels/logs.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Surgery => "surgery",
            Self::AdvancedManufacturing => "advanced manufacturing",
            Self::ReactorMaintenance => "reactor maintenance",
            Self::Routine => "routine work",
        }
    }

    /// Parse a headless-console kind token.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            "surgery" | "medical" => Some(Self::Surgery),
            "manufacturing" | "factory" => Some(Self::AdvancedManufacturing),
            "reactor" => Some(Self::ReactorMaintenance),
            "routine" => Some(Self::Routine),
            _ => None,
        }
    }
}

/// A critical job (spec §3/§7 wrapper): one performer, optionally one
/// verifier, progress, and the accident-chance pair — the stored
/// `base_accident_chance` (never mutated by the edict) and the derived
/// `calculated_accident_chance` written by
/// [`calculate_accident_risk_system`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct CriticalJob {
    /// The pop performing the job, if assigned.
    pub assigned_pop: Option<Entity>,
    /// The pop verifying the job, if assigned. Must differ from
    /// `assigned_pop` to count.
    pub verifier_pop: Option<Entity>,
    /// Work completed so far (10.0 per unimpeded tick; job-specific
    /// completion thresholds live with callers).
    pub progress: f32,
    /// The job's inherent accident chance per tick, edict-free.
    pub base_accident_chance: f32,
    /// Derived accident chance after edict/safety overrides.
    pub calculated_accident_chance: f32,
    /// What kind of job this is.
    pub kind: CriticalJobKind,
}

impl Default for CriticalJob {
    fn default() -> Self {
        Self {
            assigned_pop: None,
            verifier_pop: None,
            progress: 0.0,
            base_accident_chance: 0.15,
            calculated_accident_chance: 0.15,
            kind: CriticalJobKind::Surgery,
        }
    }
}

impl CriticalJob {
    /// A job of `kind` performed by `performer`, with the spec's
    /// default 15% base accident chance.
    #[must_use]
    pub fn new(kind: CriticalJobKind, performer: Entity) -> Self {
        Self {
            assigned_pop: Some(performer),
            ..Self::default_for_kind(kind)
        }
    }

    fn default_for_kind(kind: CriticalJobKind) -> Self {
        Self { kind, ..Self::default() }
    }

    /// Whether a *distinct* verifier is assigned.
    #[must_use]
    pub fn has_verifier(&self) -> bool {
        match (self.assigned_pop, self.verifier_pop) {
            (Some(performer), Some(verifier)) => performer != verifier,
            (None, Some(_)) => true,
            _ => false,
        }
    }

    /// Whether this job is governed by the edict at all (critical kind).
    #[must_use]
    pub const fn is_critical(&self) -> bool {
        self.kind.is_critical()
    }
}

/// Whether Double-Verification currently stands.
#[must_use]
pub fn double_verification_active(policies: Option<&ColonyPolicies>) -> bool {
    policies.is_some_and(|p| p.is_active(Policy::DoubleVerification))
}

/// Whether `job` still needs a verifier under an active edict:
/// critical, edict on, and no distinct verifier assigned.
#[must_use]
pub fn needs_verifier(job: &CriticalJob, edict_active: bool) -> bool {
    edict_active && job.is_critical() && !job.has_verifier()
}

/// Pure derived accident chance (spec §5 separation): under an active
/// edict a *verified* critical job cannot have an accident (0.0), and a
/// stalled unverified one cannot either (it never runs). Non-critical
/// jobs and the no-edict case keep their base chance.
#[must_use]
pub fn effective_accident_chance(job: &CriticalJob, edict_active: bool) -> f32 {
    if edict_active && job.is_critical() {
        0.0
    } else {
        job.base_accident_chance.clamp(0.0, 1.0)
    }
}

/// Accident-risk multiplier for the building lane (spec 387 seam):
/// 0.0 while Double-Verification stands, otherwise 1.0.
#[must_use]
pub fn double_verification_risk_multiplier(policies: &ColonyPolicies) -> f32 {
    if policies.is_active(Policy::DoubleVerification) {
        0.0
    } else {
        1.0
    }
}

/// Utility score for an idle pop considering "Verify Critical Job"
/// (spec §5): high while the edict is active and any critical job is
/// unverified; zero otherwise, and zero for a pop who is the performer
/// (nobody verifies their own work).
#[must_use]
pub fn verify_job_utility(
    candidate: Entity,
    jobs: &[CriticalJob],
    edict_active: bool,
) -> f32 {
    if !edict_active {
        return 0.0;
    }
    let any_waiting = jobs.iter().any(|job| {
        needs_verifier(job, true) && job.assigned_pop != Some(candidate)
    });
    if any_waiting {
        VERIFY_JOB_UTILITY
    } else {
        0.0
    }
}

/// Colony ledger for the Bureau: how much critical work the edict has
/// stalled, verified, and made safe.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct BureauState {
    /// Critical jobs currently spawned (headless/debug lane census).
    pub jobs_spawned: u64,
    /// Process ticks on which a critical job stalled for want of a verifier.
    pub stall_ticks: u64,
    /// Process ticks on which a verified critical job progressed under the edict.
    pub verified_ticks: u64,
    /// Verifiers auto-assigned by [`auto_assign_verifiers_system`].
    pub verifiers_assigned: u64,
    /// Accident-risk calculations the edict forced to zero from a
    /// non-zero base.
    pub accidents_zeroed: u64,
}

/// Process critical jobs (spec §4, adapted): a critical job under an
/// active Double-Verification edict with no distinct verifier does not
/// progress — it stalls. A verified critical job progresses at half
/// rate. With no edict (or for routine work) jobs progress at full rate.
pub fn process_critical_jobs_system(
    mut jobs: Query<&mut CriticalJob>,
    edicts: Option<Res<ColonyPolicies>>,
    mut state: Option<ResMut<BureauState>>,
) {
    let edict_active = double_verification_active(edicts.as_deref());
    for mut job in &mut jobs {
        if needs_verifier(&job, edict_active) {
            if let Some(state) = state.as_deref_mut() {
                state.stall_ticks += 1;
            }
            continue;
        }
        if edict_active && job.is_critical() {
            job.progress += VERIFIED_PROGRESS_PER_TICK;
            if let Some(state) = state.as_deref_mut() {
                state.verified_ticks += 1;
            }
        } else {
            job.progress += CRITICAL_JOB_PROGRESS_PER_TICK;
        }
    }
}

/// Derive each job's accident chance (spec §3 test 3 / §5): the base
/// chance is never mutated; only `calculated_accident_chance` is written.
pub fn calculate_accident_risk_system(
    mut jobs: Query<&mut CriticalJob>,
    edicts: Option<Res<ColonyPolicies>>,
    mut state: Option<ResMut<BureauState>>,
) {
    let edict_active = double_verification_active(edicts.as_deref());
    for mut job in &mut jobs {
        let derived = effective_accident_chance(&job, edict_active);
        if derived == 0.0 && job.base_accident_chance > 0.0 && job.calculated_accident_chance != 0.0 {
            if let Some(state) = state.as_deref_mut() {
                state.accidents_zeroed += 1;
            }
        }
        job.calculated_accident_chance = derived;
    }
}

/// Utility-AI seam (spec §5): assign the first available pop who is not
/// the performer as verifier for each waiting critical job. Runs only
/// while the edict is active; deterministic (lowest entity first).
pub fn auto_assign_verifiers_system(
    mut jobs: Query<&mut CriticalJob>,
    pops: Query<Entity, With<Pop>>,
    edicts: Option<Res<ColonyPolicies>>,
    mut state: Option<ResMut<BureauState>>,
) {
    if !double_verification_active(edicts.as_deref()) {
        return;
    }
    let mut candidates: Vec<Entity> = pops.iter().collect();
    candidates.sort_unstable();
    for mut job in &mut jobs {
        if !needs_verifier(&job, true) {
            continue;
        }
        if let Some(verifier) = candidates
            .iter()
            .copied()
            .find(|c| Some(*c) != job.assigned_pop)
        {
            job.verifier_pop = Some(verifier);
            if let Some(state) = state.as_deref_mut() {
                state.verifiers_assigned += 1;
            }
        }
    }
}

/// Census for STATS/headless: (jobs live, jobs stalled right now,
/// jobs verified right now) given the current edict state.
#[must_use]
pub fn bureau_stats(world: &mut World) -> (usize, usize, usize) {
    let edict_active = world
        .get_resource::<ColonyPolicies>()
        .is_some_and(|p| p.is_active(Policy::DoubleVerification));
    let mut query = world.query::<&CriticalJob>();
    let mut live = 0usize;
    let mut stalled = 0usize;
    let mut verified = 0usize;
    for job in query.iter(world) {
        live += 1;
        if needs_verifier(job, edict_active) {
            stalled += 1;
        } else if job.has_verifier() {
            verified += 1;
        }
    }
    (live, stalled, verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::administration::edicts::{ActiveEdicts, EdictType};
    use bevy_ecs::system::RunSystemOnce;

    fn active_edicts() -> ActiveEdicts {
        let mut edicts = ActiveEdicts::default();
        edicts.enable(EdictType::DoubleVerification);
        edicts
    }

    fn run_process(world: &mut World) {
        world.run_system_once(process_critical_jobs_system).unwrap();
    }

    // --- Spec §3 RED tests, adapted to the real edict lane ---

    #[test]
    fn test_critical_job_fails_to_progress_without_verifier_under_redundancy() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        let pop = world.spawn_empty().id();
        let job = world
            .spawn(CriticalJob {
                assigned_pop: Some(pop),
                verifier_pop: None,
                progress: 0.0,
                ..CriticalJob::default()
            })
            .id();
        run_process(&mut world);
        assert_eq!(world.get::<CriticalJob>(job).unwrap().progress, 0.0);
    }

    #[test]
    fn test_critical_job_progresses_with_verifier_under_redundancy() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        let pop1 = world.spawn_empty().id();
        let pop2 = world.spawn_empty().id();
        let job = world
            .spawn(CriticalJob {
                assigned_pop: Some(pop1),
                verifier_pop: Some(pop2),
                progress: 0.0,
                ..CriticalJob::default()
            })
            .id();
        run_process(&mut world);
        let progress = world.get::<CriticalJob>(job).unwrap().progress;
        assert!(progress > 0.0, "verified job must progress");
        assert_eq!(progress, VERIFIED_PROGRESS_PER_TICK, "verified work is half-rate");
    }

    #[test]
    fn test_double_verification_reduces_accident_rate_to_zero() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        let pop1 = world.spawn_empty().id();
        let pop2 = world.spawn_empty().id();
        let job = world
            .spawn(CriticalJob {
                assigned_pop: Some(pop1),
                verifier_pop: Some(pop2),
                base_accident_chance: 0.15,
                progress: 0.0,
                ..CriticalJob::default()
            })
            .id();
        world.run_system_once(calculate_accident_risk_system).unwrap();
        let updated = world.get::<CriticalJob>(job).unwrap();
        assert_eq!(updated.calculated_accident_chance, 0.0);
        assert_eq!(updated.base_accident_chance, 0.15, "base chance is never mutated");
    }

    // --- Adaptation / edge tests ---

    #[test]
    fn test_no_edict_job_progresses_solo_at_full_rate() {
        let mut world = World::new();
        world.insert_resource(ActiveEdicts::default());
        let pop = world.spawn_empty().id();
        let job = world.spawn(CriticalJob::new(CriticalJobKind::ReactorMaintenance, pop)).id();
        run_process(&mut world);
        assert_eq!(
            world.get::<CriticalJob>(job).unwrap().progress,
            CRITICAL_JOB_PROGRESS_PER_TICK
        );
    }

    #[test]
    fn test_no_edict_accident_chance_stays_at_base() {
        let mut world = World::new();
        world.insert_resource(ActiveEdicts::default());
        let job = world.spawn(CriticalJob::default()).id();
        world.run_system_once(calculate_accident_risk_system).unwrap();
        assert_eq!(world.get::<CriticalJob>(job).unwrap().calculated_accident_chance, 0.15);
    }

    #[test]
    fn test_self_verification_does_not_count() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        let pop = world.spawn_empty().id();
        let job = world
            .spawn(CriticalJob {
                assigned_pop: Some(pop),
                verifier_pop: Some(pop),
                progress: 0.0,
                ..CriticalJob::default()
            })
            .id();
        run_process(&mut world);
        assert_eq!(world.get::<CriticalJob>(job).unwrap().progress, 0.0);
    }

    #[test]
    fn test_routine_job_ignores_edict() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        let pop = world.spawn_empty().id();
        let job = world.spawn(CriticalJob::new(CriticalJobKind::Routine, pop)).id();
        run_process(&mut world);
        assert_eq!(
            world.get::<CriticalJob>(job).unwrap().progress,
            CRITICAL_JOB_PROGRESS_PER_TICK
        );
        world.run_system_once(calculate_accident_risk_system).unwrap();
        assert_eq!(world.get::<CriticalJob>(job).unwrap().calculated_accident_chance, 0.15);
    }

    #[test]
    fn test_missing_edict_resource_means_no_verification() {
        let mut world = World::new();
        let pop = world.spawn_empty().id();
        let job = world.spawn(CriticalJob::new(CriticalJobKind::Surgery, pop)).id();
        run_process(&mut world);
        assert_eq!(
            world.get::<CriticalJob>(job).unwrap().progress,
            CRITICAL_JOB_PROGRESS_PER_TICK
        );
    }

    #[test]
    fn test_verify_utility_high_only_for_waiting_jobs_and_other_pops() {
        let performer = Entity::from_raw(1);
        let idle = Entity::from_raw(2);
        let waiting = CriticalJob::new(CriticalJobKind::Surgery, performer);
        assert_eq!(verify_job_utility(idle, &[waiting], true), VERIFY_JOB_UTILITY);
        assert_eq!(verify_job_utility(performer, &[waiting], true), 0.0);
        assert_eq!(verify_job_utility(idle, &[waiting], false), 0.0);
        let mut verified = waiting;
        verified.verifier_pop = Some(idle);
        assert_eq!(verify_job_utility(idle, &[verified], true), 0.0);
    }

    #[test]
    fn test_risk_multiplier_zero_only_under_edict() {
        let mut policies = ColonyPolicies::default();
        assert_eq!(double_verification_risk_multiplier(&policies), 1.0);
        policies.enable(Policy::DoubleVerification);
        assert_eq!(double_verification_risk_multiplier(&policies), 0.0);
    }

    #[test]
    fn test_bureau_state_counts_stalls_and_verified_ticks() {
        let mut world = World::new();
        world.insert_resource(active_edicts());
        world.init_resource::<BureauState>();
        let p1 = world.spawn_empty().id();
        let p2 = world.spawn_empty().id();
        world.spawn(CriticalJob::new(CriticalJobKind::Surgery, p1));
        let mut verified = CriticalJob::new(CriticalJobKind::ReactorMaintenance, p1);
        verified.verifier_pop = Some(p2);
        world.spawn(verified);
        run_process(&mut world);
        let state = world.resource::<BureauState>();
        assert_eq!(state.stall_ticks, 1);
        assert_eq!(state.verified_ticks, 1);
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = ["star trek", "warhammer", "dune", "foundation"];
        for text in bureau_public_strings() {
            let lower = text.to_ascii_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "{text} contains banned term {term}");
            }
        }
    }
}
