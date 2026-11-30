//! Spec 442: The Mimetic Plague — an obsession that spreads by talk.
//!
//! Grounding audit: the spec's sketch types already exist as REAL code
//! from the parasitic-broadcast work, but the chain was inert in live
//! play. What already existed and is reused unchanged:
//! [`MemeticInfection`] / [`ObsessionType`] (DigHoles / StackChairs /
//! HumCatchyTune) and the [`Quarantined`] marker in
//! `memetics::parasitic_broadcast`; the REAL
//! [`ConversationEvent`] (`{ initiator, receiver }`, not the spec's
//! `participants: Vec<Entity>` mock) in `memetics::memetic_hazards`;
//! `process_memetic_transmission_system` (registered, spreads the
//! infection across conversations, respects the marker);
//! `evaluate_memetic_obsession` (registered, utility 10.0 — the spec's
//! REFACTOR scorer, so infected pops abandon jobs for the obsession);
//! `ActionType::MemeticObsession` execution (pop stays occupied, work
//! efficiency halved). What was MISSING — no production system ever
//! inserted the first infection, nothing ever sent a
//! `ConversationEvent` outside tests, and nothing ever removed an
//! infection — is supplied here:
//! 1. Conversations: pops performing Socialize/Gossip periodically hold
//!    a conversation with the nearest nearby pop (the transmission
//!    system's missing event source).
//! 2. Cure: quarantine (Spec 406 zone tile or the memetic marker,
//!    the Spec 437 predicate) starves the obsession — intensity drains
//!    and the infection is removed (the spec's isolation cure).
//! 3. Outbreak chronicle + ledger, and the headless seed seam.
//! Patient zero remains headless-seeded (`mimetic infect`), the same
//! documented posture as specs 435/438: no organic source inserts the
//! first `MemeticInfection` yet.
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::memory_plague::is_plague_quarantined;
use crate::layer1::memetics::memetic_hazards::ConversationEvent;
use crate::layer1::memetics::parasitic_broadcast::{MemeticInfection, Quarantined};
use crate::layer1::pop::Pop;
use crate::layer1::utility_types::{ActionType, PopAction};
use crate::layer1::zone::ZoneGrid;
use crate::shared::time::SimulationTime;
use bevy_ecs::prelude::*;

/// Conversation reach in tiles (Chebyshev).
pub const CONVERSATION_RADIUS: u32 = 2;
/// Ticks between conversation rounds for socializing pops.
pub const CONVERSATION_INTERVAL_TICKS: u64 = 25;
/// Intensity drained per tick while quarantined.
pub const MIMETIC_CURE_RATE: f32 = 0.02;
/// Intensity a headless-seeded infection starts with.
pub const MIMETIC_SEED_INTENSITY: f32 = 0.5;
/// Chronicle text when an outbreak is first noticed.
pub const MIMETIC_OUTBREAK_TEXT: &str =
    "An obsession is loose in the colony. It spreads by talk, and it does no useful work.";
/// Chronicle text when quarantine cures a pop.
pub const MIMETIC_CURED_TEXT: &str =
    "Isolation starves the obsession: a mind returns to its own thoughts.";

/// Bookkeeping for the outbreak.
#[derive(Resource, Debug, Default)]
pub struct MimeticPlagueState {
    /// Conversation events emitted by socializing pops.
    pub total_conversations: u32,
    /// Total cures via quarantine.
    pub total_cured: u32,
    /// Latched while an outbreak is ongoing (chronicle once per outbreak).
    pub outbreak_chronicled: bool,
}

/// Census of currently infected pops.
#[must_use]
pub fn mimetic_census(world: &mut World) -> usize {
    let mut q = world.query::<&MemeticInfection>();
    q.iter(world).count()
}

/// Conversations: every [`CONVERSATION_INTERVAL_TICKS`], each pop that
/// is socializing (Socialize/Gossip action) holds a conversation with
/// the nearest other pop within [`CONVERSATION_RADIUS`]. This is the
/// event source `process_memetic_transmission_system` always needed:
/// the transmission system itself decides who catches the obsession.
/// Quarantined pops (zone tile or marker) hold no conversations.
#[allow(clippy::type_complexity)]
pub fn mimetic_conversation_system(
    time: Option<Res<SimulationTime>>,
    zone_grid: Option<Res<ZoneGrid>>,
    mut state: Option<ResMut<MimeticPlagueState>>,
    mut events: Option<ResMut<Events<ConversationEvent>>>,
    social: Query<
        (Entity, &GridPosition, &PopAction, Option<&Quarantined>),
        With<Pop>,
    >,
    pops: Query<(Entity, &GridPosition), With<Pop>>,
) {
    if let Some(t) = time.as_deref() {
        if t.tick % CONVERSATION_INTERVAL_TICKS != 0 {
            return;
        }
    }
    let Some(events) = events.as_mut() else {
        return;
    };
    let zg = zone_grid.as_deref();
    let everyone: Vec<(Entity, GridPosition)> = pops.iter().map(|(e, p)| (e, *p)).collect();
    for (entity, pos, action, marker) in social.iter() {
        if action.current != ActionType::Socialize && action.current != ActionType::Gossip {
            continue;
        }
        if is_plague_quarantined(zg, pos, marker.is_some()) {
            continue;
        }
        let mut best: Option<(u32, u32, Entity)> = None;
        for (other, other_pos) in &everyone {
            if *other == entity {
                continue;
            }
            let d = pos.distance_chebyshev(*other_pos);
            if d > CONVERSATION_RADIUS {
                continue;
            }
            let key = (d, other.index(), *other);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
        if let Some((_, _, partner)) = best {
            events.send(ConversationEvent {
                initiator: entity,
                receiver: partner,
            });
            if let Some(s) = state.as_mut() {
                s.total_conversations += 1;
            }
        }
    }
}

/// Cure: a quarantined infected pop's obsession starves — intensity
/// drains per tick and the infection is removed at zero. Mirrors the
/// Spec 437 quarantine cure, against the memetic infection.
#[allow(clippy::type_complexity)]
pub fn mimetic_quarantine_cure_system(
    mut commands: Commands,
    zone_grid: Option<Res<ZoneGrid>>,
    mut state: Option<ResMut<MimeticPlagueState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut query: Query<(
        Entity,
        &GridPosition,
        Option<&Quarantined>,
        &mut MemeticInfection,
    )>,
) {
    let zg = zone_grid.as_deref();
    for (entity, pos, marker, mut infection) in query.iter_mut() {
        if !is_plague_quarantined(zg, pos, marker.is_some()) {
            continue;
        }
        infection.intensity -= MIMETIC_CURE_RATE;
        if infection.intensity <= 0.0 {
            commands.entity(entity).remove::<MemeticInfection>();
            if let Some(s) = state.as_mut() {
                s.total_cured += 1;
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: MIMETIC_CURED_TEXT.to_string(),
                    importance: EventImportance::Minor,
                });
            }
        }
    }
}

/// Outbreak watch: chronicle the first noticed infection once per
/// outbreak; the latch resets when the colony is clean again.
pub fn mimetic_outbreak_watch_system(
    mut state: Option<ResMut<MimeticPlagueState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    infected: Query<(), (With<MemeticInfection>, With<Pop>)>,
) {
    let Some(state) = state.as_mut() else {
        return;
    };
    if infected.iter().count() > 0 {
        if !state.outbreak_chronicled {
            state.outbreak_chronicled = true;
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: MIMETIC_OUTBREAK_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
        }
    } else {
        state.outbreak_chronicled = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::memetics::memetic_hazards::process_memetic_transmission_system;
    use crate::layer1::memetics::parasitic_broadcast::ObsessionType;
    use crate::layer1::zone::ZoneType;
    use bevy_ecs::system::RunSystemOnce;

    fn conv_world() -> World {
        let mut w = World::new();
        w.init_resource::<Events<ConversationEvent>>();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.insert_resource(MimeticPlagueState::default());
        w
    }

    fn social_pop(w: &mut World, x: i32, y: i32, action: ActionType) -> Entity {
        w.spawn((
            Pop,
            GridPosition { x, y },
            PopAction {
                current: action,
                ..Default::default()
            },
        ))
        .id()
    }

    #[test]
    fn test_socializing_pop_holds_conversation() {
        let mut world = conv_world();
        let a = social_pop(&mut world, 0, 0, ActionType::Gossip);
        let b = social_pop(&mut world, 1, 0, ActionType::Idle);
        world.run_system_once(mimetic_conversation_system).unwrap();
        let events = world.resource::<Events<ConversationEvent>>();
        let mut reader = events.get_cursor();
        let sent: Vec<&ConversationEvent> = reader.read(events).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].initiator, a);
        assert_eq!(sent[0].receiver, b);
        assert_eq!(world.resource::<MimeticPlagueState>().total_conversations, 1);
    }

    #[test]
    fn test_no_conversation_when_not_socializing() {
        let mut world = conv_world();
        social_pop(&mut world, 0, 0, ActionType::Work);
        social_pop(&mut world, 1, 0, ActionType::Idle);
        world.run_system_once(mimetic_conversation_system).unwrap();
        let events = world.resource::<Events<ConversationEvent>>();
        let mut reader = events.get_cursor();
        assert_eq!(reader.read(events).count(), 0);
    }

    #[test]
    fn test_no_conversation_beyond_radius() {
        let mut world = conv_world();
        social_pop(&mut world, 0, 0, ActionType::Socialize);
        social_pop(&mut world, 20, 20, ActionType::Idle);
        world.run_system_once(mimetic_conversation_system).unwrap();
        let events = world.resource::<Events<ConversationEvent>>();
        let mut reader = events.get_cursor();
        assert_eq!(reader.read(events).count(), 0);
    }

    #[test]
    fn test_quarantined_pop_holds_no_conversation() {
        let mut world = conv_world();
        let mut zones = ZoneGrid::new(10, 10);
        zones.set(0, 0, ZoneType::Quarantine);
        world.insert_resource(zones);
        social_pop(&mut world, 0, 0, ActionType::Gossip);
        social_pop(&mut world, 1, 0, ActionType::Idle);
        world.run_system_once(mimetic_conversation_system).unwrap();
        let events = world.resource::<Events<ConversationEvent>>();
        let mut reader = events.get_cursor();
        assert_eq!(reader.read(events).count(), 0);
    }

    #[test]
    fn test_conversation_spreads_obsession_end_to_end() {
        // The full production chain: emission -> real transmission system.
        let mut world = conv_world();
        let infected = social_pop(&mut world, 0, 0, ActionType::Gossip);
        world.entity_mut(infected).insert(MemeticInfection {
            obsession_type: ObsessionType::DigHoles,
            intensity: 0.5,
        });
        let clean = social_pop(&mut world, 1, 0, ActionType::Idle);
        let mut schedule = Schedule::default();
        schedule.add_systems((
            mimetic_conversation_system,
            process_memetic_transmission_system,
        ).chain());
        schedule.run(&mut world);
        let got = world.get::<MemeticInfection>(clean).unwrap();
        assert_eq!(got.obsession_type, ObsessionType::DigHoles);
    }

    #[test]
    fn test_quarantine_zone_cures_infection() {
        let mut world = conv_world();
        let mut zones = ZoneGrid::new(10, 10);
        zones.set(0, 0, ZoneType::Quarantine);
        world.insert_resource(zones);
        let pop = social_pop(&mut world, 0, 0, ActionType::Idle);
        world.entity_mut(pop).insert(MemeticInfection {
            obsession_type: ObsessionType::StackChairs,
            intensity: 0.01,
        });
        world.run_system_once(mimetic_quarantine_cure_system).unwrap();
        world.run_system_once(mimetic_quarantine_cure_system).unwrap();
        assert!(world.get::<MemeticInfection>(pop).is_none(), "isolation cures");
        assert_eq!(world.resource::<MimeticPlagueState>().total_cured, 1);
    }

    #[test]
    fn test_quarantine_marker_cures_infection() {
        let mut world = conv_world();
        let pop = social_pop(&mut world, 5, 5, ActionType::Idle);
        world.entity_mut(pop).insert((
            Quarantined,
            MemeticInfection {
                obsession_type: ObsessionType::HumCatchyTune,
                intensity: 0.01,
            },
        ));
        world.run_system_once(mimetic_quarantine_cure_system).unwrap();
        world.run_system_once(mimetic_quarantine_cure_system).unwrap();
        assert!(world.get::<MemeticInfection>(pop).is_none());
    }

    #[test]
    fn test_unquarantined_infection_not_cured() {
        let mut world = conv_world();
        let pop = social_pop(&mut world, 5, 5, ActionType::Idle);
        world.entity_mut(pop).insert(MemeticInfection {
            obsession_type: ObsessionType::DigHoles,
            intensity: 0.5,
        });
        world.run_system_once(mimetic_quarantine_cure_system).unwrap();
        let after = world.get::<MemeticInfection>(pop).unwrap();
        assert_eq!(after.intensity, 0.5, "no drain outside quarantine");
    }

    #[test]
    fn test_outbreak_watch_latches_and_resets() {
        let mut world = conv_world();
        world.run_system_once(mimetic_outbreak_watch_system).unwrap();
        assert!(!world.resource::<MimeticPlagueState>().outbreak_chronicled);
        let pop = social_pop(&mut world, 0, 0, ActionType::Idle);
        world.entity_mut(pop).insert(MemeticInfection {
            obsession_type: ObsessionType::DigHoles,
            intensity: 0.5,
        });
        world.run_system_once(mimetic_outbreak_watch_system).unwrap();
        assert!(world.resource::<MimeticPlagueState>().outbreak_chronicled);
        world.entity_mut(pop).remove::<MemeticInfection>();
        world.run_system_once(mimetic_outbreak_watch_system).unwrap();
        assert!(!world.resource::<MimeticPlagueState>().outbreak_chronicled);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for text in [MIMETIC_OUTBREAK_TEXT, MIMETIC_CURED_TEXT] {
            for banned in ["SCP", "cognitohazard", "Keter", "Euclid", "antimemetic"] {
                assert!(!text.contains(banned), "banned term {banned} in mimetic text");
            }
        }
    }
}
