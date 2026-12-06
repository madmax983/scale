//! Spec 462 — Zero-G Sports.
//!
//! Pops engage in culturally evolved sports in low-gravity / zero-G
//! environments (specialized arenas, orbital stations). A match is a
//! risk/reward morale valve for advanced colonies: the winner gets a
//! massive morale boost, the loser suffers injury or severe
//! exhaustion.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `Morale { current }` (0..100, default 50) does not
//!   exist: the real [`Morale`] is 0..1 (default 0.8) with a
//!   `Vec<MoodModifier>` lane, and its cached `value` is recomputed
//!   from modifiers every tick. The win therefore applies BOTH an
//!   immediate `value` bump and a lasting [`MoodModifier`]
//!   ("Zero-G Victory", +0.30 — the sketch's +30 on its 0..100 scale)
//!   so the boost survives the cache recompute.
//! - The sketch's `Health { current }` is the real [`Health`]
//!   (`current`/`max`, `take_damage` clamps at 0); the loser takes
//!   [`LOSE_HEALTH_DAMAGE`] through `take_damage`, plus severe
//!   exhaustion: `Needs.rest` drained by [`LOSE_REST_DRAIN`] and a
//!   "Zero-G Defeat" mood modifier.
//! - The sketch's `PopBundle::default()` does not exist (PopBundle has
//!   no Default impl); tests spawn the real components directly, the
//!   same pattern as Spec 461's tests.
//! - There is no agility/athletics skill in the real [`Skills`] enum
//!   (Mining..Science). Per the spec REFACTOR phase, win odds are
//!   skill-influenced instead of a pure coin flip: a pop's total XP
//!   across all skills is its athleticism proxy, shifting the win
//!   probability by up to ±0.35 (see [`win_probability`]).
//! - The roll is deterministic (xorshift seeded from the match
//!   counter in [`ZeroGSportsState`]) rather than `thread_rng`, so
//!   playtests and tests are reproducible.
//! - Utility-AI integration is provided as the pure scoring helper
//!   [`zero_g_sports_utility`]: low morale weighs heavily, low health
//!   suppresses the urge entirely. Wiring it into the global utility
//!   evaluator is left alone (the evaluator is shared by every action
//!   and prior spec workers have not hot-wired it from a spec module).
//! - Chronicle integration per REFACTOR: every match emits a
//!   [`SportsMatchEvent`]; [`sports_chronicle_system`] records it
//!   (Major when the loser is badly hurt) and
//!   [`spectator_morale_system`] gives nearby non-participants a
//!   small watching boost.
//! - All names are original and generic; nothing is lifted from
//!   outside fiction (see the IP-guard test).

use crate::layer1::biology::health::Health;
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::psychology::needs::Needs;
use crate::layer1::skills::Skills;
use crate::layer1::social::morale::{MoodModifier, Morale};
use bevy_ecs::prelude::*;

/// Morale boost for the winner, on the real 0..1 morale scale
/// (the spec sketch's +30 on a 0..100 scale).
pub const WIN_MORALE_BONUS: f32 = 0.30;
/// Ticks the winner's victory modifier lasts.
pub const WIN_MORALE_DURATION: u32 = 600;
/// Health damage suffered by the loser (real `Health` points).
pub const LOSE_HEALTH_DAMAGE: f32 = 20.0;
/// `Needs.rest` drained from the loser (0..1 scale): severe exhaustion.
pub const LOSE_REST_DRAIN: f32 = 0.4;
/// Morale penalty modifier for the loser (0..1 scale).
pub const LOSE_MORALE_PENALTY: f32 = -0.15;
/// Ticks the loser's defeat modifier lasts.
pub const LOSE_MORALE_DURATION: u32 = 300;
/// Small morale boost for spectators near the arena.
pub const SPECTATOR_MORALE_BONUS: f32 = 0.05;
/// Ticks the spectator modifier lasts.
pub const SPECTATOR_DURATION: u32 = 300;
/// Spectators within this Chebyshev radius of the arena get the boost.
pub const ARENA_RADIUS: i32 = 8;
/// Maximum win-probability shift from the skill gap (±).
pub const MAX_SKILL_SHIFT: f32 = 0.35;
/// XP gap that produces a 0.10 win-probability shift.
pub const SKILL_SHIFT_PER_XP: f32 = 0.10 / 1000.0;
/// Pops below this health never seek a match (utility helper).
pub const MIN_HEALTH_TO_PLAY: f32 = 40.0;

/// Arena name, for panels and the IP guard.
pub const ARENA_NAME: &str = "Zero-G Arena";
/// The sport's original name.
pub const SPORT_NAME: &str = "Driftball";
/// Winner mood-modifier label.
pub const WIN_LABEL: &str = "Zero-G Victory";
/// Loser mood-modifier label.
pub const LOSE_LABEL: &str = "Zero-G Defeat";
/// Spectator mood-modifier label.
pub const SPECTATOR_LABEL: &str = "Watched Driftball";

/// Every public-facing string in this module, for the IP-guard test.
pub fn zero_g_public_strings() -> Vec<String> {
    vec![
        ARENA_NAME.to_string(),
        SPORT_NAME.to_string(),
        WIN_LABEL.to_string(),
        LOSE_LABEL.to_string(),
        SPECTATOR_LABEL.to_string(),
        "A driftball match in the Zero-G Arena: glory for one, bruises for the other."
            .to_string(),
    ]
}

/// A Zero-G sports arena: a building/zone entity pops play at.
/// Spawned directly in tests/debug and by the headless `zerog place`
/// command; pathfinding/targeting uses its `GridPosition` when present.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroGArena {
    /// Spectator radius in tiles (Chebyshev).
    pub radius: i32,
}

impl Default for ZeroGArena {
    fn default() -> Self {
        Self { radius: ARENA_RADIUS }
    }
}

/// A pop committed to a driftball match at an arena against an opponent.
/// Inserted in linked pairs (each names the other as `opponent`);
/// [`zero_g_sports_system`] resolves each pair exactly once and
/// removes the action from both pops.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayZeroGSportsAction {
    /// The arena entity the match is played at.
    pub target_arena: Entity,
    /// The opposing pop, if paired.
    pub opponent: Option<Entity>,
}

/// Emitted for every resolved match (spec REFACTOR: Chronicle hook).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SportsMatchEvent {
    /// Winning pop.
    pub winner: Entity,
    /// Losing pop.
    pub loser: Entity,
    /// Arena the match was played at.
    pub arena: Entity,
    /// Loser's health after the injury/exhaustion was applied.
    pub loser_health_after: f32,
}

/// Colony ledger for Zero-G sports.
#[derive(Resource, Default, Debug, Clone)]
pub struct ZeroGSportsState {
    /// Matches resolved so far.
    pub matches_played: u64,
    /// Losers who took damage.
    pub injuries: u64,
    /// Spectator boosts granted.
    pub spectator_boosts: u64,
}

/// Total XP across all skills: the athleticism proxy (see module docs).
fn total_xp(skills: Option<&Skills>) -> f32 {
    skills.map_or(0.0, |s| s.xp.values().sum())
}

/// Win probability for the first pop, skill-shifted from 50/50.
#[must_use]
pub fn win_probability(xp_a: f32, xp_b: f32) -> f32 {
    let shift = ((xp_a - xp_b) * SKILL_SHIFT_PER_XP).clamp(-MAX_SKILL_SHIFT, MAX_SKILL_SHIFT);
    (0.5 + shift).clamp(0.05, 0.95)
}

/// Pure winner pick: `roll` in [0,1) against [`win_probability`].
#[must_use]
pub fn pick_winner(a: Entity, b: Entity, xp_a: f32, xp_b: f32, roll: f32) -> (Entity, Entity) {
    if roll < win_probability(xp_a, xp_b) {
        (a, b)
    } else {
        (b, a)
    }
}

/// Utility-AI scoring helper (spec REFACTOR): pops with low morale
/// heavily weight a driftball match; pops in poor health avoid it
/// entirely (a loss could finish them).
#[must_use]
pub fn zero_g_sports_utility(morale_value: f32, health_current: f32) -> f32 {
    if health_current < MIN_HEALTH_TO_PLAY {
        return 0.0;
    }
    (1.0 - morale_value.clamp(0.0, 1.0)) * 0.9
}

/// Deterministic roll in [0,1) from a match counter (xorshift32).
fn deterministic_roll(seed: u64) -> f32 {
    let mut x = (seed.wrapping_mul(0x9E37_79B9) ^ 0xA53A_9D01) as u32;
    if x == 0 {
        x = 0x1234_5678;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    (x as f32) / (u32::MAX as f32 + 1.0)
}

/// Resolve every paired [`PlayZeroGSportsAction`] exactly once.
///
/// Pairs are processed from the lower entity id only (the spec §7
/// pattern), and only when the named arena actually carries a
/// [`ZeroGArena`]. Winner: morale bump + lasting victory modifier.
/// Loser: `take_damage` injury, rest exhaustion, defeat modifier.
/// Both pops have the action removed. Unpaired actions are left alone.
#[allow(clippy::type_complexity)]
pub fn zero_g_sports_system(
    mut commands: Commands,
    mut state: Option<ResMut<ZeroGSportsState>>,
    mut events: EventWriter<SportsMatchEvent>,
    arenas: Query<(), With<ZeroGArena>>,
    mut query: Query<(
        Entity,
        &PlayZeroGSportsAction,
        &mut Morale,
        &mut Health,
        Option<&mut Needs>,
        Option<&Skills>,
    )>,
) {
    // First pass: collect unique pairs (lower id drives, per spec §7).
    let mut pairs: Vec<(Entity, Entity, Entity)> = Vec::new();
    for (entity, action, _, _, _, _) in query.iter() {
        let Some(opponent) = action.opponent else {
            continue;
        };
        if entity >= opponent {
            continue;
        }
        if !arenas.contains(action.target_arena) {
            continue;
        }
        if query.get(opponent).is_ok() {
            pairs.push((entity, opponent, action.target_arena));
        }
    }

    for (a, b, arena) in pairs {
        let roll = deterministic_roll(state.as_deref().map_or(0, |s| s.matches_played));
        let (xp_a, xp_b) = {
            let a_xp = query.get(a).map_or(0.0, |(_, _, _, _, _, s)| total_xp(s));
            let b_xp = query.get(b).map_or(0.0, |(_, _, _, _, _, s)| total_xp(s));
            (a_xp, b_xp)
        };
        let (winner, loser) = pick_winner(a, b, xp_a, xp_b, roll);

        if let Ok((_, _, mut morale, _, _, _)) = query.get_mut(winner) {
            morale.value = (morale.value + WIN_MORALE_BONUS).clamp(0.0, 1.0);
            morale.add_modifier(MoodModifier {
                label: WIN_LABEL.to_string(),
                value: WIN_MORALE_BONUS,
                duration: WIN_MORALE_DURATION,
            });
        }
        let mut loser_health_after = 0.0;
        if let Ok((_, _, mut morale, mut health, needs, _)) = query.get_mut(loser) {
            health.take_damage(LOSE_HEALTH_DAMAGE);
            loser_health_after = health.current;
            morale.value = (morale.value + LOSE_MORALE_PENALTY).clamp(0.0, 1.0);
            morale.add_modifier(MoodModifier {
                label: LOSE_LABEL.to_string(),
                value: LOSE_MORALE_PENALTY,
                duration: LOSE_MORALE_DURATION,
            });
            if let Some(mut needs) = needs {
                needs.rest = (needs.rest - LOSE_REST_DRAIN).clamp(0.0, 1.0);
            }
        }
        commands.entity(winner).remove::<PlayZeroGSportsAction>();
        commands.entity(loser).remove::<PlayZeroGSportsAction>();
        if let Some(state) = state.as_deref_mut() {
            state.matches_played += 1;
            state.injuries += 1;
        }
        events.send(SportsMatchEvent {
            winner,
            loser,
            arena,
            loser_health_after,
        });
    }
}

/// Spectator lane: pops near the arena (not playing) get a small
/// morale boost from watching. Reads [`SportsMatchEvent`].
pub fn spectator_morale_system(
    mut events: EventReader<SportsMatchEvent>,
    mut state: Option<ResMut<ZeroGSportsState>>,
    arenas: Query<(&GridPosition, &ZeroGArena)>,
    mut pops: Query<(Entity, &GridPosition, &mut Morale), Without<PlayZeroGSportsAction>>,
) {
    for event in events.read() {
        let Ok((arena_pos, arena)) = arenas.get(event.arena) else {
            continue;
        };
        for (entity, pos, mut morale) in pops.iter_mut() {
            if entity == event.winner || entity == event.loser {
                continue;
            }
            if pos.distance_chebyshev(*arena_pos) as i32 <= arena.radius {
                morale.add_modifier(MoodModifier {
                    label: SPECTATOR_LABEL.to_string(),
                    value: SPECTATOR_MORALE_BONUS,
                    duration: SPECTATOR_DURATION,
                });
                if let Some(state) = state.as_deref_mut() {
                    state.spectator_boosts += 1;
                }
            }
        }
    }
}

/// Chronicle lane: record matches; a badly hurt loser is Major news
/// (spec REFACTOR: a notable injury belongs in the Chronicle).
pub fn sports_chronicle_system(
    mut events: EventReader<SportsMatchEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    for event in events.read() {
        let badly_hurt = event.loser_health_after < 50.0;
        {
            chronicle.send(AddChronicleEvent {
                text: if badly_hurt {
                    "A driftball match in the Zero-G Arena ended in a serious injury — the crowd went quiet.".to_string()
                } else {
                    "A driftball match in the Zero-G Arena: glory for one, bruises for the other.".to_string()
                },
                importance: if badly_hurt {
                    EventImportance::Major
                } else {
                    EventImportance::Minor
                },
            });
        }
    }
}

/// Census for STATS/headless: (arenas, matches played, injuries,
/// spectator boosts).
#[must_use]
pub fn zero_g_stats(world: &mut World) -> (usize, u64, u64, u64) {
    let arenas = {
        let mut q = world.query_filtered::<Entity, With<ZeroGArena>>();
        q.iter(world).count()
    };
    let (matches, injuries, boosts) = world
        .get_resource::<ZeroGSportsState>()
        .map_or((0, 0, 0), |s| {
            (s.matches_played, s.injuries, s.spectator_boosts)
        });
    (arenas, matches, injuries, boosts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;

    fn setup_world() -> World {
        let mut world = World::new();
        world.init_resource::<ZeroGSportsState>();
        world.init_resource::<Events<SportsMatchEvent>>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world
    }

    fn player(world: &mut World, arena: Entity, opponent: Option<Entity>) -> Entity {
        world
            .spawn((
                Morale::default(),
                Health::default(),
                Needs::default(),
                PlayZeroGSportsAction {
                    target_arena: arena,
                    opponent,
                },
            ))
            .id()
    }

    // --- Spec §3 RED test, adapted to real types (Morale 0..1 /
    // Health.take_damage lane; see module docs) ---

    #[test]
    fn test_zero_g_sports_applies_buff_and_debuff() {
        let mut world = setup_world();
        let arena = world.spawn(ZeroGArena::default()).id();
        let pop1 = player(&mut world, arena, None);
        let pop2 = player(&mut world, arena, Some(pop1));
        world
            .get_mut::<PlayZeroGSportsAction>(pop1)
            .unwrap()
            .opponent = Some(pop2);

        let mut schedule = Schedule::default();
        schedule.add_systems(zero_g_sports_system);
        schedule.run(&mut world);

        let m1 = world.get::<Morale>(pop1).unwrap();
        let h1 = world.get::<Health>(pop1).unwrap().current;
        let m2 = world.get::<Morale>(pop2).unwrap();
        let h2 = world.get::<Health>(pop2).unwrap().current;

        // One winner (morale up, untouched health), one loser (hurt).
        let p1_won = m1.value > 0.8 && (h1 - 100.0).abs() < f32::EPSILON;
        let p2_won = m2.value > 0.8 && (h2 - 100.0).abs() < f32::EPSILON;
        assert!(p1_won ^ p2_won, "exactly one pop should win");
        if p1_won {
            assert!((h2 - 80.0).abs() < f32::EPSILON, "loser takes 20 damage");
            assert!(m2.modifiers.iter().any(|m| m.label == LOSE_LABEL));
            assert!(m1.modifiers.iter().any(|m| m.label == WIN_LABEL));
        } else {
            assert!((h1 - 80.0).abs() < f32::EPSILON);
        }
        // Actions consumed; ledger + event recorded.
        assert!(world.get::<PlayZeroGSportsAction>(pop1).is_none());
        assert!(world.get::<PlayZeroGSportsAction>(pop2).is_none());
        assert_eq!(world.resource::<ZeroGSportsState>().matches_played, 1);
        assert_eq!(world.resource::<ZeroGSportsState>().injuries, 1);
    }

    #[test]
    fn test_loser_suffers_exhaustion() {
        let mut world = setup_world();
        let arena = world.spawn(ZeroGArena::default()).id();
        let pop1 = player(&mut world, arena, None);
        let pop2 = player(&mut world, arena, Some(pop1));
        world
            .get_mut::<PlayZeroGSportsAction>(pop1)
            .unwrap()
            .opponent = Some(pop2);
        world.run_system_once(zero_g_sports_system).unwrap();
        let rests: Vec<f32> = [pop1, pop2]
            .iter()
            .map(|p| world.get::<Needs>(*p).unwrap().rest)
            .collect();
        assert!(rests.iter().any(|r| (*r - 0.4).abs() < f32::EPSILON), "loser rest 0.8 -> 0.4: {rests:?}");
        assert!(rests.iter().any(|r| (*r - 0.8).abs() < f32::EPSILON), "winner rest untouched");
    }

    #[test]
    fn test_unpaired_and_missing_arena_do_nothing() {
        let mut world = setup_world();
        let arena = world.spawn(ZeroGArena::default()).id();
        let lonely = player(&mut world, arena, None);
        world.run_system_once(zero_g_sports_system).unwrap();
        assert!(world.get::<PlayZeroGSportsAction>(lonely).is_some());
        assert_eq!(world.resource::<ZeroGSportsState>().matches_played, 0);

        // A pair pointing at a non-arena entity never resolves.
        let fake = world.spawn_empty().id();
        let p1 = player(&mut world, fake, None);
        let p2 = player(&mut world, fake, Some(p1));
        world.get_mut::<PlayZeroGSportsAction>(p1).unwrap().opponent = Some(p2);
        world.run_system_once(zero_g_sports_system).unwrap();
        assert_eq!(world.resource::<ZeroGSportsState>().matches_played, 0);
        assert_eq!(world.get::<Health>(p1).unwrap().current, 100.0);
    }

    #[test]
    fn test_pair_resolves_exactly_once() {
        let mut world = setup_world();
        let arena = world.spawn(ZeroGArena::default()).id();
        let pop1 = player(&mut world, arena, None);
        let pop2 = player(&mut world, arena, Some(pop1));
        world.get_mut::<PlayZeroGSportsAction>(pop1).unwrap().opponent = Some(pop2);
        let mut schedule = Schedule::default();
        schedule.add_systems(zero_g_sports_system);
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert_eq!(world.resource::<ZeroGSportsState>().matches_played, 1);
    }

    #[test]
    fn test_skill_shifts_win_probability() {
        assert!((win_probability(0.0, 0.0) - 0.5).abs() < f32::EPSILON);
        assert!(win_probability(5000.0, 0.0) > 0.8);
        assert!(win_probability(0.0, 5000.0) < 0.2);
        // A heavily favoured pop wins even on a mediocre roll.
        let skilled = Entity::from_raw(1);
        let novice = Entity::from_raw(2);
        let (winner, _) = pick_winner(skilled, novice, 5000.0, 0.0, 0.7);
        assert_eq!(winner, skilled);
        let (winner, _) = pick_winner(skilled, novice, 0.0, 0.0, 0.7);
        assert_eq!(winner, novice);
    }

    #[test]
    fn test_utility_helper_low_morale_seeks_low_health_avoids() {
        assert!(zero_g_sports_utility(0.1, 100.0) > zero_g_sports_utility(0.9, 100.0));
        assert_eq!(zero_g_sports_utility(0.1, 30.0), 0.0);
        assert_eq!(zero_g_sports_utility(1.0, 100.0), 0.0);
    }

    #[test]
    fn test_spectators_get_small_boost() {
        let mut world = setup_world();
        let arena = world
            .spawn((ZeroGArena::default(), GridPosition { x: 10, y: 10 }))
            .id();
        let watcher = world
            .spawn((Morale::default(), GridPosition { x: 11, y: 10 }))
            .id();
        let far = world
            .spawn((Morale::default(), GridPosition { x: 40, y: 40 }))
            .id();
        world.send_event(SportsMatchEvent {
            winner: watcher,
            loser: far,
            arena,
            loser_health_after: 80.0,
        });
        // Winner/loser are excluded even though `watcher` is near.
        let mut schedule = Schedule::default();
        schedule.add_systems(spectator_morale_system);
        schedule.run(&mut world);
        assert!(world.get::<Morale>(watcher).unwrap().modifiers.is_empty());
        assert!(world.get::<Morale>(far).unwrap().modifiers.is_empty());

        // A genuine bystander near the arena is boosted.
        let bystander = world
            .spawn((Morale::default(), GridPosition { x: 12, y: 10 }))
            .id();
        world.send_event(SportsMatchEvent {
            winner: watcher,
            loser: far,
            arena,
            loser_health_after: 80.0,
        });
        schedule.run(&mut world);
        let morale = world.get::<Morale>(bystander).unwrap();
        assert_eq!(morale.modifiers.len(), 1);
        assert_eq!(morale.modifiers[0].label, SPECTATOR_LABEL);
        assert_eq!(world.resource::<ZeroGSportsState>().spectator_boosts, 1);
    }

    #[test]
    fn test_chronicle_lane_records_match() {
        let mut world = setup_world();
        world.send_event(SportsMatchEvent {
            winner: Entity::from_raw(1),
            loser: Entity::from_raw(2),
            arena: Entity::from_raw(3),
            loser_health_after: 30.0,
        });
        world.run_system_once(sports_chronicle_system).unwrap();
        let events = world.resource::<Events<AddChronicleEvent>>();
        let mut reader = events.get_cursor();
        let sent: Vec<&AddChronicleEvent> = reader.read(events).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].importance, EventImportance::Major);
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = [
            "ender", "zero-g football", "star trek", "warhammer", "dune",
            "the expanse", "rocket league", "harry potter", "quidditch",
        ];
        for text in zero_g_public_strings() {
            let lower = text.to_ascii_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "{text} contains banned term {term}");
            }
        }
    }
}
