//! Spec 464 (alternate): The Bureaucratic Language — "High Speech".
//!
//! As the colony's administration level rises, the administration
//! develops a constructed formal register — High Speech — for official
//! edicts and technical documentation. It is precise, prestigious, and
//! nearly incomprehensible to anyone who has not been trained in it.
//! Pops without sufficient education, and without the training the
//! `Bureaucrat` trait represents, literally cannot parse the orders
//! they are given: their work slows ([`WorkDelay`]) and their error
//! rate climbs. The colony gains an elite operational language nobody
//! can eavesdrop on by accident — and pays for it in the productivity
//! of everyone outside the elite.
//!
//! Grounding audit (spec sketch vs. the real codebase):
//! * The sketch's `scale_core::layer1::bureaucracy` module does not
//!   exist; the real home for edict-adjacent mechanics is
//!   `crate::layer1::administration` (Spec 054's [`ColonyPolicies`] /
//!   [`Policy`] lane lives here), so this module lives there too.
//! * The sketch's `EducationLevel` and `Traits`/`Trait::Bureaucrat`
//!   are REAL: [`EducationLevel`] is a `PopBundle` component (random
//!   pops roll 1..=3) and `Trait::Bureaucrat` already existed in the
//!   trait table, annotated for this very spec. No new trait was
//!   needed. The sketch's `Traits::default()` + `add` calls map onto
//!   the real tuple-struct `Traits` unchanged.
//! * The sketch's `AdministrationLevel` / `HighSpeechEnabled` did NOT
//!   exist and are supplied here. The level is a real resource that
//!   also *grows on its own*: it never falls below the number of
//!   simultaneously active edicts (Spec 054's `ColonyPolicies`), so a
//!   colony that keeps legislating drifts into High Speech whether
//!   anyone planned it or not.
//! * The sketch's hardcoded `education < 4` threshold becomes the
//!   data-driven [`required_education`]: the comprehension bar rises
//!   with the administration level (the spec's REFACTOR note asked
//!   for exactly this). At the spec's test level (10) the bar is 4,
//!   so both RED tests behave exactly as written.
//! * Spec 051's real skill lane is honoured as a second fluency path:
//!   a pop with Science level >= [`SCIENCE_FLUENCY_LEVEL`] has read
//!   enough technical documentation to follow High Speech orders.
//! * `WorkDelay` is consumed by the REAL work lane, per the spec's
//!   Technical Guidance: `work_execution_system`'s worker query reads
//!   it through [`work_delay_multiplier`], in the same seam as the
//!   cryo-shock (413) and time-dilation (452) multipliers.
//! * The REFACTOR phase's "gradual learning curve" is implemented:
//!   delayed pops accrue exposure and eventually learn the register
//!   ([`HighSpeechLiterate`]), so the inefficiency is a transition
//!   cost, not a permanent caste — unless new pops keep arriving
//!   untrained.
//!
//! [`ColonyPolicies`]: crate::layer1::administration::edicts::ColonyPolicies
//! [`Policy`]: crate::layer1::administration::edicts::Policy

use crate::layer1::administration::edicts::ColonyPolicies;
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::pop::{EducationLevel, Pop};
use crate::layer1::skills::{SkillType, Skills};
use crate::layer1::traits::{Trait, Traits};
use bevy_ecs::prelude::*;

/// Administration level at which High Speech is adopted. Below this,
/// official documents are still written in the common register.
pub const HIGH_SPEECH_ADMIN_THRESHOLD: u32 = 3;
/// Administration level set by the headless `highspeech on` command —
/// a mature, deeply formal administration (the spec's test level).
pub const HIGH_SPEECH_MATURE_LEVEL: u32 = 10;
/// Science skill level at which a pop can follow technical High
/// Speech documentation without formal education (Spec 051 lane).
pub const SCIENCE_FLUENCY_LEVEL: u32 = 2;
/// Work-speed lost per point of comprehension gap.
pub const DELAY_PER_GAP: f32 = 0.15;
/// Slowest a High Speech delay can make a pop (floor multiplier).
pub const MIN_WORK_MULTIPLIER: f32 = 0.25;
/// Error rate gained per point of comprehension gap.
pub const ERROR_PER_GAP: f32 = 0.05;
/// Highest error rate a comprehension gap can produce.
pub const MAX_ERROR_RATE: f32 = 0.30;
/// Ticks of exposure to High Speech orders after which a delayed pop
/// has picked the register up (the REFACTOR learning curve).
pub const LEARNING_EXPOSURE_TICKS: u32 = 300;

/// Chronicle text when High Speech is adopted.
pub const ADOPTION_TEXT: &str = "The administration adopts High Speech for all official edicts and technical documents. The orders are now impeccable, prestigious, and unreadable to most of the colony.";
/// Chronicle text when High Speech is abandoned.
pub const REPEAL_TEXT: &str = "High Speech is struck from the official register. Orders are once again written to be understood.";
/// Chronicle text when confusion becomes the colony's majority
/// experience (the spec's suggested "Confusion over new mandate").
pub const CONFUSION_TEXT: &str = "Confusion over the new mandate: most of the colony cannot read the orders it is meant to obey. Work slows to the speed of translation.";

/// How developed the colony's administration is. Supplied by this
/// spec; grows with the number of simultaneously active edicts and
/// can be set directly (headless `highspeech level <n>`).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdministrationLevel(pub u32);

/// Whether official edicts and documents are currently issued in
/// High Speech. Derived every tick from [`AdministrationLevel`] by
/// [`high_speech_activation_system`]; not set directly.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighSpeechEnabled(pub bool);

/// A pop who cannot parse High Speech orders. Inserted by
/// [`translate_instruction_system`], consumed by the real work lane
/// via [`work_delay_multiplier`], and removed either when High Speech
/// is repealed or when the pop learns the register.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct WorkDelay {
    /// Fraction of normal work progress made per tick (0.25..=1.0).
    pub multiplier: f32,
    /// Probability-weighted error propensity while following orders
    /// the pop cannot fully parse (0.0..=0.30). Surfaced in the
    /// headless panel; the speed multiplier is the mechanical bite.
    pub error_rate: f32,
    /// How far the pop's comprehension falls short of the bar.
    pub comprehension_gap: u32,
    /// Ticks spent working under orders the pop cannot parse. At
    /// [`LEARNING_EXPOSURE_TICKS`] the pop learns the register.
    pub exposure_ticks: u32,
}

/// Marker: this pop has learned High Speech by exposure. Fluent pops
/// are never delayed again, even though their formal education is
/// unchanged — comprehension, not credentials.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HighSpeechLiterate;

/// Ledger for the High Speech regime (first-tick init pattern).
#[derive(Resource, Default, Debug, Clone)]
pub struct BureaucraticLanguageState {
    /// Times High Speech has been adopted.
    pub activations: u32,
    /// Times the confusion chronicle has fired.
    pub confusion_chronicles: u32,
    /// Pops who learned the register by exposure.
    pub pops_learned: u32,
    /// Most pops delayed at once.
    pub peak_delayed: usize,
    /// Whether the confusion chronicle already fired this activation.
    pub confusion_chronicled: bool,
}

/// The education a pop needs to follow High Speech at a given
/// administration level. Data-driven per the spec's REFACTOR note:
/// the bar rises as the administration formalises, capped at 4 (the
/// spec's sketch threshold, reached at level 9+).
#[must_use]
pub fn required_education(level: u32) -> u32 {
    (1 + level / 3).min(4)
}

/// Whether High Speech is in force at a given administration level.
#[must_use]
pub fn high_speech_active(level: u32) -> bool {
    level >= HIGH_SPEECH_ADMIN_THRESHOLD
}

/// Whether a pop can follow High Speech orders: enough formal
/// education, the Bureaucrat trait (trained in the register), real
/// technical literacy (Science skill), or learned-by-exposure
/// fluency (checked by the caller via [`HighSpeechLiterate`]).
#[must_use]
pub fn comprehends_high_speech(
    education: u32,
    traits: Option<&Traits>,
    skills: Option<&Skills>,
    required: u32,
) -> bool {
    if education >= required {
        return true;
    }
    if traits.is_some_and(|t| t.has(Trait::Bureaucrat)) {
        return true;
    }
    skills.is_some_and(|s| s.get_level(SkillType::Science) >= SCIENCE_FLUENCY_LEVEL)
}

/// The [`WorkDelay`] a comprehension gap produces. A wider gap means
/// slower, more error-prone work — never a full stop.
#[must_use]
pub fn work_delay_for_gap(gap: u32) -> WorkDelay {
    WorkDelay {
        multiplier: (1.0 - DELAY_PER_GAP * gap as f32).max(MIN_WORK_MULTIPLIER),
        error_rate: (ERROR_PER_GAP * gap as f32).min(MAX_ERROR_RATE),
        comprehension_gap: gap,
        exposure_ticks: 0,
    }
}

/// The work-speed multiplier the real work lane applies for a pop:
/// the delay's multiplier, or 1.0 for a pop under no delay. This is
/// the seam `work_execution_system` consumes.
#[must_use]
pub fn work_delay_multiplier(delay: Option<&WorkDelay>) -> f32 {
    delay.map_or(1.0, |d| d.multiplier)
}

/// The administration grows with legislation: the level never falls
/// below the number of simultaneously active edicts (Spec 054), so
/// an ever-legislating colony drifts into formality on its own.
pub fn administration_growth_system(
    policies: Option<Res<ColonyPolicies>>,
    mut level: ResMut<AdministrationLevel>,
) {
    if let Some(policies) = policies {
        let enacted = policies.active_policies.len() as u32;
        if enacted > level.0 {
            level.0 = enacted;
        }
    }
}

/// Derives [`HighSpeechEnabled`] from the administration level and
/// chronicles the regime changes (adoption / repeal).
pub fn high_speech_activation_system(
    level: Res<AdministrationLevel>,
    mut enabled: ResMut<HighSpeechEnabled>,
    mut state: ResMut<BureaucraticLanguageState>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let active = high_speech_active(level.0);
    if active == enabled.0 {
        return;
    }
    enabled.0 = active;
    if active {
        state.activations += 1;
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: ADOPTION_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    } else {
        state.confusion_chronicled = false;
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: REPEAL_TEXT.to_string(),
                importance: EventImportance::Standard,
            });
        }
    }
}

/// The spec's core system: when High Speech is in force, every pop
/// who cannot comprehend it receives a [`WorkDelay`]; when it is not,
/// every outstanding delay is cleared (the orders are readable
/// again). Runs against real `Pop` entities carrying the real
/// [`EducationLevel`], [`Traits`], and [`Skills`] components.
#[allow(clippy::type_complexity)]
pub fn translate_instruction_system(
    mut commands: Commands,
    level: Res<AdministrationLevel>,
    enabled: Res<HighSpeechEnabled>,
    incomprehending: Query<
        (Entity, &EducationLevel, Option<&Traits>, Option<&Skills>),
        (With<Pop>, Without<WorkDelay>, Without<HighSpeechLiterate>),
    >,
    delayed: Query<Entity, (With<Pop>, With<WorkDelay>)>,
) {
    if !enabled.0 {
        for entity in delayed.iter() {
            commands.entity(entity).remove::<WorkDelay>();
        }
        return;
    }
    let required = required_education(level.0);
    for (entity, education, traits, skills) in incomprehending.iter() {
        if comprehends_high_speech(education.0, traits, skills, required) {
            continue;
        }
        let gap = required.saturating_sub(education.0);
        commands.entity(entity).insert(work_delay_for_gap(gap));
    }
}

/// The learning curve: delayed pops accrue exposure, and a pop who
/// has worked under unparseable orders long enough picks the
/// register up — delay removed, fluency marked, ledger credited.
pub fn work_delay_learning_system(
    mut commands: Commands,
    mut state: ResMut<BureaucraticLanguageState>,
    mut delayed: Query<(Entity, &mut WorkDelay), With<Pop>>,
) {
    for (entity, mut delay) in delayed.iter_mut() {
        delay.exposure_ticks += 1;
        if delay.exposure_ticks >= LEARNING_EXPOSURE_TICKS {
            commands
                .entity(entity)
                .remove::<WorkDelay>()
                .insert(HighSpeechLiterate);
            state.pops_learned += 1;
        }
    }
}

/// Watches the delayed share of the colony: when most pops cannot
/// read their orders, the confusion is chronicled — once per
/// activation, re-armed when the share falls back below half.
pub fn high_speech_watch_system(
    enabled: Res<HighSpeechEnabled>,
    mut state: ResMut<BureaucraticLanguageState>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    delayed: Query<(), (With<Pop>, With<WorkDelay>)>,
    pops: Query<(), With<Pop>>,
) {
    let delayed_count = delayed.iter().count();
    if delayed_count > state.peak_delayed {
        state.peak_delayed = delayed_count;
    }
    let total = pops.iter().count();
    let majority_confused = enabled.0 && total > 0 && delayed_count * 2 > total;
    if majority_confused && !state.confusion_chronicled {
        state.confusion_chronicled = true;
        state.confusion_chronicles += 1;
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: CONFUSION_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    } else if !majority_confused && state.confusion_chronicled && !enabled.0 {
        state.confusion_chronicled = false;
    }
}

/// Census for STATS / the headless panel: (enabled, level, delayed,
/// literate, bureaucrats).
#[must_use]
pub fn high_speech_census(world: &mut World) -> (bool, u32, usize, usize, usize) {
    let enabled = world
        .get_resource::<HighSpeechEnabled>()
        .is_some_and(|e| e.0);
    let level = world
        .get_resource::<AdministrationLevel>()
        .map_or(0, |l| l.0);
    let delayed = {
        let mut q = world.query_filtered::<(), (With<Pop>, With<WorkDelay>)>();
        q.iter(world).count()
    };
    let literate = {
        let mut q = world.query_filtered::<(), (With<Pop>, With<HighSpeechLiterate>)>();
        q.iter(world).count()
    };
    let bureaucrats = {
        let mut q = world.query_filtered::<&Traits, With<Pop>>();
        q.iter(world).filter(|t| t.has(Trait::Bureaucrat)).count()
    };
    (enabled, level, delayed, literate, bureaucrats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn speech_world(level: u32) -> World {
        let mut w = World::new();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.insert_resource(AdministrationLevel(level));
        w.insert_resource(HighSpeechEnabled(high_speech_active(level)));
        w.insert_resource(BureaucraticLanguageState::default());
        w
    }

    fn pop(w: &mut World, education: u32, bureaucrat: bool) -> Entity {
        let mut traits = Traits::default();
        if bureaucrat {
            traits.add(Trait::Bureaucrat);
        }
        w.spawn((Pop, EducationLevel(education), traits, Skills::default()))
            .id()
    }

    // The spec's RED test 1, adapted to real types: the sketch's
    // bevy `App` + `scale_core` paths become the house World +
    // Schedule pattern; PopBundle::default() becomes the minimal
    // real component set (PopBundle carries its own EducationLevel,
    // so spawning it alongside a second one is not meaningful).
    #[test]
    fn test_high_speech_causes_delay_for_uneducated_pops() {
        let mut world = speech_world(10);
        let uneducated = pop(&mut world, 1, false);
        world.run_system_once(translate_instruction_system).unwrap();
        let delay = world.get::<WorkDelay>(uneducated).expect("delayed");
        assert_eq!(delay.comprehension_gap, 3);
        assert!(delay.multiplier < 1.0);
        assert!(delay.error_rate > 0.0);
    }

    // The spec's RED test 2, adapted the same way.
    #[test]
    fn test_high_speech_no_delay_for_bureaucrats() {
        let mut world = speech_world(10);
        let bureaucrat = pop(&mut world, 5, true);
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(bureaucrat).is_none());
    }

    #[test]
    fn test_bureaucrat_trait_alone_grants_comprehension() {
        // Even an uneducated bureaucrat follows the register: the
        // trait IS the training.
        let mut world = speech_world(10);
        let clerk = pop(&mut world, 1, true);
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(clerk).is_none());
    }

    #[test]
    fn test_educated_pop_not_delayed() {
        let mut world = speech_world(10);
        let scholar = pop(&mut world, 4, false);
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(scholar).is_none());
    }

    #[test]
    fn test_science_skill_grants_comprehension() {
        let mut world = speech_world(10);
        let mut skills = Skills::default();
        skills.add_xp(SkillType::Science, 500.0); // level 2
        let researcher = world
            .spawn((Pop, EducationLevel(1), Traits::default(), skills))
            .id();
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(researcher).is_none());
    }

    #[test]
    fn test_no_delay_when_high_speech_disabled() {
        let mut world = speech_world(1);
        let pop_e = pop(&mut world, 1, false);
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(pop_e).is_none());
    }

    #[test]
    fn test_delay_cleared_when_high_speech_repealed() {
        let mut world = speech_world(10);
        let pop_e = pop(&mut world, 1, false);
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(pop_e).is_some());
        // Repeal: level collapses, activation derives disabled, the
        // translate system clears outstanding delays.
        world.insert_resource(AdministrationLevel(0));
        world
            .run_system_once(high_speech_activation_system)
            .unwrap();
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(pop_e).is_none());
    }

    #[test]
    fn test_required_education_scales_with_level() {
        assert_eq!(required_education(3), 2);
        assert_eq!(required_education(6), 3);
        assert_eq!(required_education(9), 4);
        assert_eq!(required_education(10), 4);
        assert_eq!(required_education(99), 4);
    }

    #[test]
    fn test_delay_worsens_with_gap_and_floors() {
        let small = work_delay_for_gap(1);
        let large = work_delay_for_gap(3);
        assert!(large.multiplier < small.multiplier);
        assert!(large.error_rate > small.error_rate);
        let huge = work_delay_for_gap(50);
        assert_eq!(huge.multiplier, MIN_WORK_MULTIPLIER);
        assert_eq!(huge.error_rate, MAX_ERROR_RATE);
    }

    #[test]
    fn test_work_delay_multiplier_seam() {
        assert_eq!(work_delay_multiplier(None), 1.0);
        let delay = work_delay_for_gap(2);
        assert_eq!(work_delay_multiplier(Some(&delay)), delay.multiplier);
    }

    #[test]
    fn test_learning_curve_grants_fluency() {
        let mut world = speech_world(10);
        let pop_e = pop(&mut world, 1, false);
        world.run_system_once(translate_instruction_system).unwrap();
        let mut schedule = Schedule::default();
        schedule.add_systems(work_delay_learning_system);
        for _ in 0..LEARNING_EXPOSURE_TICKS {
            schedule.run(&mut world);
        }
        assert!(world.get::<WorkDelay>(pop_e).is_none());
        assert!(world.get::<HighSpeechLiterate>(pop_e).is_some());
        assert_eq!(
            world.resource::<BureaucraticLanguageState>().pops_learned,
            1
        );
        // And fluency sticks: translate never re-delays the literate.
        world.run_system_once(translate_instruction_system).unwrap();
        assert!(world.get::<WorkDelay>(pop_e).is_none());
    }

    #[test]
    fn test_activation_chronicles_adoption() {
        let mut world = speech_world(0);
        world.insert_resource(HighSpeechEnabled(false));
        world.insert_resource(AdministrationLevel(10));
        world
            .run_system_once(high_speech_activation_system)
            .unwrap();
        assert!(world.resource::<HighSpeechEnabled>().0);
        assert_eq!(world.resource::<BureaucraticLanguageState>().activations, 1);
        let events = world.resource::<Events<AddChronicleEvent>>();
        let mut reader = events.get_cursor();
        let texts: Vec<String> = reader.read(events).map(|e| e.text.clone()).collect();
        assert!(texts.iter().any(|t| t == ADOPTION_TEXT));
    }

    #[test]
    fn test_administration_grows_with_active_edicts() {
        let mut world = World::new();
        world.insert_resource(AdministrationLevel(0));
        let mut policies = ColonyPolicies::default();
        policies.enable(crate::layer1::administration::edicts::Policy::Rationing);
        policies.enable(crate::layer1::administration::edicts::Policy::PestControl);
        policies.enable(crate::layer1::administration::edicts::Policy::DoubleShifts);
        world.insert_resource(policies);
        world.run_system_once(administration_growth_system).unwrap();
        assert_eq!(world.resource::<AdministrationLevel>().0, 3);
        assert!(high_speech_active(
            world.resource::<AdministrationLevel>().0
        ));
    }

    #[test]
    fn test_confusion_chronicled_once_for_majority() {
        let mut world = speech_world(10);
        for _ in 0..3 {
            pop(&mut world, 1, false);
        }
        world.run_system_once(translate_instruction_system).unwrap();
        world.run_system_once(high_speech_watch_system).unwrap();
        world.run_system_once(high_speech_watch_system).unwrap();
        let state = world.resource::<BureaucraticLanguageState>();
        assert_eq!(state.confusion_chronicles, 1);
        assert_eq!(state.peak_delayed, 3);
    }

    #[test]
    fn test_census_counts() {
        let mut world = speech_world(10);
        pop(&mut world, 1, false);
        pop(&mut world, 5, true);
        world.run_system_once(translate_instruction_system).unwrap();
        let (enabled, level, delayed, literate, bureaucrats) = high_speech_census(&mut world);
        assert!(enabled);
        assert_eq!(level, 10);
        assert_eq!(delayed, 1);
        assert_eq!(literate, 0);
        assert_eq!(bureaucrats, 1);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for text in [ADOPTION_TEXT, REPEAL_TEXT, CONFUSION_TEXT] {
            for banned in [
                "High Gothic",
                "Low Gothic",
                "Administratum",
                "Adeptus",
                "Imperium",
                "God-Emperor",
                "Warhammer",
                "Newspeak",
                "Orwell",
                "Esperanto",
            ] {
                assert!(
                    !text.contains(banned),
                    "banned term {banned} in language text"
                );
            }
        }
    }
}
