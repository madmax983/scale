//! The Overview Effect (Spec 449).
//!
//! Bridges Layer 1 and Layer 2/3: a pop who looks at the sky through an
//! Observatory comes away changed. Observing grants Science XP
//! ([`Skills`]), and the emotional fallout depends on the pop and on
//! what is up there:
//!
//! - An Anxious pop feels Existential Dread.
//! - Any pop who sees a hostile fleet in orbit feels Existential Dread,
//!   traits or no traits — and a stronger dose of it.
//! - An Optimist or Curious pop under a calm sky feels Cosmic Inspiration.
//! - A passing wonder (a supernova) grants a large one-time XP bonus and
//!   inspires everyone who sees it, unless a hostile fleet overrides it.
//!
//! Adaptations from the spec's mock types to the real codebase:
//! - Mock `SkillSet { science_xp }` -> real [`Skills`] with
//!   `SkillType::Science` XP (level = floor(sqrt(xp / 100))).
//! - Mock `Vec<Trait>` + `Mood { modifiers: Vec<MoodModifier-enum> }` ->
//!   real [`Traits`] component and [`Morale`] with label-keyed
//!   [`MoodModifier`]s. The labels reuse the existing Observatory lane's
//!   "Cosmic Inspiration" (+0.15) and "Existential Dread" (-0.10), so the
//!   modifiers are already summed into morale by
//!   `update_morale_cache_system` (spec section 7 — no new mood plumbing).
//! - Mock `Layer2State { hostile_fleets_in_orbit }` -> [`Layer2State`],
//!   the bridge resource of spec section 5: it is the seam where orbital
//!   state is published for Layer 1, extended with the visible wonder.
//!   The headless `sky` command drives it in playtests; a future fleet
//!   bridge can write the same fields from live Layer 2 fleet entities
//!   without touching this system.
//! - The pre-existing `process_observe_system` (Observatory workers
//!   generating colony Knowledge with a 1% random mood roll) is left
//!   alone: this spec is the deliberate, event-driven observe action —
//!   deterministic reactions, per-pop XP, and a cooldown — not a
//!   replacement for the worker lane. (The earlier transcription of the
//!   spec's GREEN sketch in this file granted Crafting XP and used a
//!   divergent "Inspired" label; both are corrected here.)
//!
//! Spec section 5 REFACTOR applied:
//! - Cooldown: a successful observation inserts [`ObservedRecently`]
//!   (200 ticks); further `ObserveEvent`s for that pop are ignored until
//!   [`observed_cooldown_system`] counts it down and removes it.
//! - Knowledge scaling: XP scales with the sky — base 10, +50 for a
//!   supernova — instead of a flat grant for every sky.
//! - Light pollution (spec 450, section 7): XP is further scaled by the
//!   sky clarity at the observing pop's tile — outdoor lights near the
//!   observatory wash out the sky and shrink the grant; a dark site
//!   observes at full value.

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::morale::{MoodModifier, Morale};
use crate::layer1::skills::{SkillType, Skills};
use crate::layer1::traits::{Trait, Traits};
use bevy_ecs::prelude::*;

/// Science XP granted by one observation under an ordinary sky.
pub const OBSERVE_SCIENCE_XP: f32 = 10.0;

/// Extra Science XP when the observation catches a supernova.
pub const SUPERNOVA_SCIENCE_XP: f32 = 50.0;

/// Ticks a pop must wait between observations (spec section 5 cooldown).
pub const OBSERVE_COOLDOWN_TICKS: u32 = 200;

/// Duration of the mood modifiers an observation applies.
pub const OVERVIEW_MODIFIER_DURATION: u32 = 500;

/// Mood label for the inspiration reaction (shared with the Observatory
/// worker lane, so both feed the same morale calculation).
pub const INSPIRATION_LABEL: &str = "Cosmic Inspiration";

/// Mood label for the dread reaction (shared with the Observatory lane).
pub const DREAD_LABEL: &str = "Existential Dread";

/// Mood value of inspiration.
pub const INSPIRATION_VALUE: f32 = 0.15;

/// Mood value of ordinary dread (Anxious pop, calm sky).
pub const DREAD_VALUE: f32 = -0.10;

/// Mood value of dread at the sight of a hostile fleet — worse, because
/// the threat is real and overhead.
pub const HOSTILE_DREAD_VALUE: f32 = -0.20;

/// A wonder currently visible in the sky, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkyWonder {
    /// An ordinary sky.
    #[default]
    None,
    /// A distant star dying brightly: huge XP, inspires everyone.
    Supernova,
}

impl SkyWonder {
    /// Extra Science XP this wonder grants an observer.
    #[must_use]
    pub const fn xp_bonus(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Supernova => SUPERNOVA_SCIENCE_XP,
        }
    }
}

/// Bridge resource: what is currently happening in orbit, as Layer 1
/// needs to know it (spec section 5 — the seam a live Layer 2 fleet
/// bridge writes through). This is the spec's `Layer2State`, extended
/// with the visible wonder; existing call sites that construct it with
/// only `hostile_fleets_in_orbit` keep working via `..Default::default()`.
#[derive(Resource, Default, Clone, Debug)]
pub struct Layer2State {
    /// A hostile fleet is in orbit overhead.
    pub hostile_fleets_in_orbit: bool,
    /// A wonder currently visible, if any.
    pub wonder: SkyWonder,
}

/// Descriptive alias for the bridge resource.
pub type OverviewSky = Layer2State;

/// Event: a pop uses an Observatory and looks at the sky.
#[derive(Event, Debug, Clone, Copy)]
pub struct ObserveEvent {
    /// The observing pop.
    pub pop: Entity,
}

/// Cooldown marker inserted by a successful observation.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedRecently {
    /// Ticks until the pop may observe again.
    pub remaining: u32,
}

/// Colony ledger of overview observations, for STATS / the `overview`
/// headless panel.
#[derive(Resource, Default, Clone, Debug)]
pub struct OverviewLedger {
    /// Successful observations (cooldown-blocked ones do not count).
    pub observations: u32,
    /// Observations that ended in Existential Dread.
    pub dread: u32,
    /// Observations that ended in Cosmic Inspiration.
    pub inspired: u32,
    /// Total Science XP granted by observations.
    pub science_xp_granted: f32,
}

/// The emotional outcome of one observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewReaction {
    /// Existential Dread (anxious pop, or a hostile fleet overhead).
    Dread,
    /// Cosmic Inspiration (optimist/curious pop, or a wonder in the sky).
    Inspired,
    /// Knowledge only; the pop took the sky in stride.
    Unmoved,
}

/// Pure reaction rule, split out so the trait/sky matrix is testable
/// without an ECS world: hostile sky beats everything, anxiety beats
/// optimism, a wonder inspires anyone not already dreading.
#[must_use]
pub fn overview_reaction(traits: Option<&Traits>, sky: &Layer2State) -> OverviewReaction {
    if sky.hostile_fleets_in_orbit {
        return OverviewReaction::Dread;
    }
    if traits.is_some_and(|t| t.has(Trait::Anxious)) {
        return OverviewReaction::Dread;
    }
    if sky.wonder != SkyWonder::None
        || traits.is_some_and(|t| t.has(Trait::Optimist) || t.has(Trait::Curious))
    {
        return OverviewReaction::Inspired;
    }
    OverviewReaction::Unmoved
}

/// Core system: pops observe, gain Science XP, and react.
///
/// Pops on cooldown ([`ObservedRecently`]) are skipped entirely — no XP,
/// no mood, no ledger entry — so the telescope cannot be spammed.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn overview_effect_system(
    mut events: EventReader<ObserveEvent>,
    mut query: Query<
        (
            Option<&mut Skills>,
            Option<&Traits>,
            Option<&mut Morale>,
            Option<&crate::layer1::map::GridPosition>,
        ),
        Without<ObservedRecently>,
    >,
    sky: Option<Res<Layer2State>>,
    glow_grid: Option<Res<crate::layer1::environment::light_pollution::SkyGlowGrid>>,
    sky_glow: Option<Res<crate::layer1::environment::light_pollution::SkyGlow>>,
    mut ledger: Option<ResMut<OverviewLedger>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    mut commands: Commands,
) {
    let sky = sky.map_or_else(Layer2State::default, |s| s.clone());
    for ev in events.read() {
        let Ok((skills, traits, morale, pos)) = query.get_mut(ev.pop) else {
            continue;
        };
        let reaction = overview_reaction(traits, &sky);
        // Spec 450 section 7: sky glow above the observer limits the
        // Observe action's output. Clarity is 1.0 under a dark sky (and
        // whenever no glow state exists, e.g. in unit worlds), so dark
        // colonies observe exactly as before.
        let global_glow = sky_glow.as_deref().map_or(0.0, |g| g.global_level);
        let local_glow = crate::layer1::environment::light_pollution::local_sky_glow(
            glow_grid.as_deref(),
            global_glow,
            pos,
        );
        let clarity =
            crate::layer1::environment::light_pollution::sky_clarity(local_glow);
        let xp = (OBSERVE_SCIENCE_XP + sky.wonder.xp_bonus()) * clarity;
        if let Some(mut skills) = skills {
            skills.add_xp(SkillType::Science, xp);
        }
        if let Some(mut morale) = morale {
            match reaction {
                OverviewReaction::Dread => {
                    let value = if sky.hostile_fleets_in_orbit {
                        HOSTILE_DREAD_VALUE
                    } else {
                        DREAD_VALUE
                    };
                    morale.add_modifier(MoodModifier {
                        label: DREAD_LABEL.to_string(),
                        value,
                        duration: OVERVIEW_MODIFIER_DURATION,
                    });
                }
                OverviewReaction::Inspired => {
                    morale.add_modifier(MoodModifier {
                        label: INSPIRATION_LABEL.to_string(),
                        value: INSPIRATION_VALUE,
                        duration: OVERVIEW_MODIFIER_DURATION,
                    });
                }
                OverviewReaction::Unmoved => {}
            }
        }
        if let Some(ledger) = &mut ledger {
            ledger.observations += 1;
            ledger.science_xp_granted += xp;
            match reaction {
                OverviewReaction::Dread => ledger.dread += 1,
                OverviewReaction::Inspired => ledger.inspired += 1,
                OverviewReaction::Unmoved => {}
            }
        }
        if sky.hostile_fleets_in_orbit {
            chronicle.send(AddChronicleEvent {
                text: "A colonist looked up through the Observatory and saw the hostile fleet hanging overhead. The dread is spreading.".to_string(),
                importance: EventImportance::Standard,
            });
        } else if sky.wonder == SkyWonder::Supernova {
            chronicle.send(AddChronicleEvent {
                text: "A colonist watched a distant star die through the Observatory, and came back down talking about it for days.".to_string(),
                importance: EventImportance::Standard,
            });
        }
        commands.entity(ev.pop).insert(ObservedRecently {
            remaining: OBSERVE_COOLDOWN_TICKS,
        });
    }
}

/// Counts [`ObservedRecently`] down; removes it at zero so the pop may
/// observe again.
pub fn observed_cooldown_system(
    mut query: Query<(Entity, &mut ObservedRecently)>,
    mut commands: Commands,
) {
    for (entity, mut cooldown) in &mut query {
        cooldown.remaining = cooldown.remaining.saturating_sub(1);
        if cooldown.remaining == 0 {
            commands.entity(entity).remove::<ObservedRecently>();
        }
    }
}

/// Census helper for headless STATS: (observations, dread, inspired).
#[must_use]
pub fn overview_census(world: &World) -> (u32, u32, u32) {
    world
        .get_resource::<OverviewLedger>()
        .map_or((0, 0, 0), |l| (l.observations, l.dread, l.inspired))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::pop::Pop;

    fn run_world() -> (World, Schedule) {
        let mut world = World::new();
        world.init_resource::<Events<ObserveEvent>>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(Layer2State::default());
        world.insert_resource(OverviewLedger::default());
        let mut schedule = Schedule::default();
        schedule.add_systems((overview_effect_system, observed_cooldown_system));
        (world, schedule)
    }

    fn traits_with(t: Trait) -> Traits {
        let mut traits = Traits::default();
        traits.add(t);
        traits
    }

    fn observe(world: &mut World, pop: Entity) {
        world
            .resource_mut::<Events<ObserveEvent>>()
            .send(ObserveEvent { pop });
    }

    #[test]
    fn test_observatory_grants_knowledge() {
        let (mut world, mut schedule) = run_world();
        let pop = world.spawn((Pop, Skills::default(), Morale::default())).id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        let skills = world.get::<Skills>(pop).unwrap();
        assert!(
            skills.get_xp(SkillType::Science) > 0.0,
            "Observing must grant Science XP"
        );
        assert_eq!(skills.get_xp(SkillType::Science), OBSERVE_SCIENCE_XP);
    }

    #[test]
    fn test_existential_dread_trait_reaction() {
        let (mut world, mut schedule) = run_world();
        let pop = world
            .spawn((
                Pop,
                Skills::default(),
                Morale::default(),
                traits_with(Trait::Anxious),
            ))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        let morale = world.get::<Morale>(pop).unwrap();
        assert!(
            morale.modifiers.iter().any(|m| m.label == DREAD_LABEL),
            "Anxious pop should feel Dread when looking at the stars"
        );
    }

    #[test]
    fn test_orbital_fleet_reaction() {
        let (mut world, mut schedule) = run_world();
        world.insert_resource(Layer2State {
            hostile_fleets_in_orbit: true,
            wonder: SkyWonder::None,
        });
        let pop = world
            .spawn((Pop, Skills::default(), Morale::default(), Traits::default()))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        let morale = world.get::<Morale>(pop).unwrap();
        let dread = morale
            .modifiers
            .iter()
            .find(|m| m.label == DREAD_LABEL)
            .expect("Seeing a hostile fleet must cause Dread");
        assert_eq!(dread.value, HOSTILE_DREAD_VALUE);
        assert_eq!(world.resource::<OverviewLedger>().dread, 1);
    }

    #[test]
    fn test_optimist_is_inspired_under_calm_sky() {
        let (mut world, mut schedule) = run_world();
        let pop = world
            .spawn((
                Pop,
                Skills::default(),
                Morale::default(),
                traits_with(Trait::Optimist),
            ))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        let morale = world.get::<Morale>(pop).unwrap();
        assert!(morale.modifiers.iter().any(|m| m.label == INSPIRATION_LABEL));
        assert!(!morale.modifiers.iter().any(|m| m.label == DREAD_LABEL));
    }

    #[test]
    fn test_hostile_sky_overrides_optimism() {
        let (mut world, mut schedule) = run_world();
        world.insert_resource(Layer2State {
            hostile_fleets_in_orbit: true,
            wonder: SkyWonder::None,
        });
        let pop = world
            .spawn((
                Pop,
                Skills::default(),
                Morale::default(),
                traits_with(Trait::Optimist),
            ))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        let morale = world.get::<Morale>(pop).unwrap();
        assert!(morale.modifiers.iter().any(|m| m.label == DREAD_LABEL));
        assert!(!morale.modifiers.iter().any(|m| m.label == INSPIRATION_LABEL));
    }

    #[test]
    fn test_cooldown_blocks_spam_and_expires() {
        let (mut world, mut schedule) = run_world();
        let pop = world.spawn((Pop, Skills::default(), Morale::default())).id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        // Immediate second observation is blocked by the cooldown.
        observe(&mut world, pop);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science),
            OBSERVE_SCIENCE_XP,
            "cooldown must block a second XP grant"
        );
        assert_eq!(world.resource::<OverviewLedger>().observations, 1);
        // After the cooldown fully elapses, observing works again.
        for _ in 0..OBSERVE_COOLDOWN_TICKS {
            schedule.run(&mut world);
        }
        assert!(world.get::<ObservedRecently>(pop).is_none());
        observe(&mut world, pop);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science),
            OBSERVE_SCIENCE_XP * 2.0
        );
    }

    #[test]
    fn test_supernova_grants_bonus_xp_and_inspires() {
        let (mut world, mut schedule) = run_world();
        world.insert_resource(Layer2State {
            hostile_fleets_in_orbit: false,
            wonder: SkyWonder::Supernova,
        });
        let pop = world
            .spawn((Pop, Skills::default(), Morale::default(), Traits::default()))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science),
            OBSERVE_SCIENCE_XP + SUPERNOVA_SCIENCE_XP
        );
        let morale = world.get::<Morale>(pop).unwrap();
        assert!(morale.modifiers.iter().any(|m| m.label == INSPIRATION_LABEL));
    }

    #[test]
    fn test_unmoved_pop_gains_xp_without_mood() {
        let (mut world, mut schedule) = run_world();
        let pop = world
            .spawn((Pop, Skills::default(), Morale::default(), Traits::default()))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        assert!(world.get::<Morale>(pop).unwrap().modifiers.is_empty());
        assert_eq!(world.resource::<OverviewLedger>().observations, 1);
    }

    #[test]
    fn test_light_pollution_scales_observe_xp() {
        // Spec 450 section 7: sky glow above the observer limits the
        // Observe action's output. A pop under a sky with local glow 50
        // (clarity 0.5) earns half the usual Science XP.
        use crate::layer1::environment::light_pollution::SkyGlowGrid;
        use crate::layer1::map::GridPosition;
        let (mut world, mut schedule) = run_world();
        let mut grid = SkyGlowGrid::new(20, 20);
        grid.set(5, 5, 50.0);
        world.insert_resource(grid);
        let pop = world
            .spawn((
                Pop,
                Skills::default(),
                Morale::default(),
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        observe(&mut world, pop);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science),
            OBSERVE_SCIENCE_XP * 0.5,
            "light pollution must scale Observe XP by local sky clarity"
        );
        assert_eq!(
            world.resource::<OverviewLedger>().science_xp_granted,
            OBSERVE_SCIENCE_XP * 0.5
        );
    }

    #[test]
    fn test_ip_guard_no_lifted_names() {
        // Concept-only: the feature's public strings name no real-world
        // programme, franchise, character, or place.
        let banned = ["nasa", "hubble", "apollo", "star trek", "star wars", "iss"];
        for text in [INSPIRATION_LABEL, DREAD_LABEL] {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "label {text:?} lifts {term:?}");
            }
        }
    }
}
