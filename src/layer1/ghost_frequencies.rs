//! Spec 459 — Ghost Frequencies.
//!
//! A powered [`QuantumCommArray`] building periodically receives
//! broadcasts from parallel-universe versions of this colony. A
//! broadcast is either a disaster warning (a pirate raid that will —
//! or will not — arrive) or a tech blueprint (a free research unlock
//! that may be garbled). Every broadcast carries a *divergence level*:
//! how far the sender's timeline has drifted from ours. Above
//! [`DIVERGENCE_THRESHOLD`] the signal is misdirection — warned-of
//! disasters never materialise (the colony wasted its prep on a false
//! alarm) and blueprints fail to apply.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's bare `Powered` component / `Powered` marker does not
//!   exist as a standalone type: the real "is powered" flag is the
//!   energy grid's [`crate::layer1::energy::PowerConsumer`] (`active`,
//!   set by `power_grid_system`). This module defines the sketch's
//!   [`Powered`] as a small mirror kept in sync by
//!   [`sync_quantum_power_system`] — the same pattern spec 454 used —
//!   so the spec's RED tests drive `Powered` directly.
//! - The sketch's `TechUnlockEvent` does not exist: the real research
//!   backend is [`crate::layer1::tech::TechState::try_unlock`], which
//!   fails closed when the colony's data capacity is exhausted. A
//!   low-divergence blueprint calls it directly; failure (capacity or
//!   high divergence) is counted, never silently swallowed.
//! - The sketch's disaster queue does not exist as a generic type.
//!   The pending warning lives in [`GhostState`] with a tick countdown
//!   (spec §7): when it pops, a low-divergence warning fires the real
//!   [`crate::layer1::void_weed::PirateRaidEvent`]; a high-divergence
//!   warning is silently cancelled and counted as a false alarm.
//! - No `Timer`/`rand` global: the sim is tick-based, so the array
//!   counts ticks, and randomness comes from the seeded [`GhostRng`]
//!   resource (xorshift) so playthroughs and tests are reproducible.
//! - The array is a real building: `BuildingType::QuantumCommArray`
//!   (Electromagnetism-gated, grid `PowerConsumer` in its configure
//!   hook), not a free-floating component-only entity.

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::energy::PowerConsumer;
use crate::layer1::tech::{Tech, TechState};
use crate::layer1::void_weed::PirateRaidEvent;
use bevy_ecs::prelude::*;

/// Divergence above which a broadcast is misdirection (spec §6:
/// "high divergence broadcasts correctly fail to materialize").
pub const DIVERGENCE_THRESHOLD: f32 = 0.7;
/// Default ticks between broadcasts from one array.
pub const DEFAULT_BROADCAST_INTERVAL: u32 = 200;
/// Power draw of a Quantum Comm Array on the real energy grid.
pub const QUANTUM_ARRAY_POWER_DEMAND: f32 = 5.0;
/// Ticks between a disaster warning and the warned-of raid's arrival.
pub const WARNING_LEAD_TICKS: u32 = 30;

/// Chronicle text for a received broadcast. Public for IP guard.
pub const BROADCAST_TEXT: &str = "A voice from a colony that might have been";
/// Chronicle text for a false alarm. Public for IP guard.
pub const FALSE_ALARM_TEXT: &str = "The warned-of raid never came";
/// Chronicle text for an applied blueprint. Public for IP guard.
pub const BLUEPRINT_TEXT: &str = "A blueprint from the other colony checks out";
/// Name of the building. Public for IP guard.
pub const ARRAY_NAME: &str = "Quantum Comm Array";

/// Every public-facing string in this module, for the IP-guard test.
pub fn ghost_frequencies_public_strings() -> Vec<String> {
    vec![
        BROADCAST_TEXT.to_string(),
        FALSE_ALARM_TEXT.to_string(),
        BLUEPRINT_TEXT.to_string(),
        ARRAY_NAME.to_string(),
        "Ghost Frequencies".to_string(),
        "Divergence Estimate".to_string(),
    ]
}

/// Mirror of the real grid's powered state for one array (see module
/// docs). Minimal/test worlds may set this component directly.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Powered {
    /// Whether the array currently has power.
    pub is_powered: bool,
}

/// The Quantum Comm Array: listens across timelines while powered.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct QuantumCommArray {
    /// Signal strength (flavour/scaling hook; 1.0 is nominal).
    pub signal_strength: f32,
    /// Ticks counted toward the next broadcast.
    pub ticks_since_broadcast: u32,
    /// Ticks between broadcasts.
    pub broadcast_interval: u32,
}

impl Default for QuantumCommArray {
    fn default() -> Self {
        Self {
            signal_strength: 1.0,
            ticks_since_broadcast: 0,
            broadcast_interval: DEFAULT_BROADCAST_INTERVAL,
        }
    }
}

/// What a ghost broadcast carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastType {
    /// A warning of an incoming disaster (a pirate raid).
    DisasterWarning,
    /// A research blueprint from the other colony.
    TechBlueprint,
}

/// A broadcast received from a parallel colony (spec §3/§4).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct QuantumBroadcastEvent {
    /// What the broadcast carries.
    pub broadcast_type: BroadcastType,
    /// How far the sender's timeline diverged (0.0 identical, 1.0 alien).
    pub divergence_level: f32,
    /// The blueprinted tech, for `TechBlueprint` broadcasts.
    pub tech: Option<Tech>,
}

/// A disaster warning derived from a ghost broadcast (spec §3/§4).
/// Carries the divergence so the disaster queue can cancel false alarms.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct DisasterWarningEvent {
    /// Divergence of the originating broadcast.
    pub divergence_level: f32,
}

/// A warned-of disaster waiting out its lead time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingGhostDisaster {
    /// Ticks until the disaster would arrive.
    pub ticks_remaining: u32,
    /// Divergence of the warning that scheduled it.
    pub divergence_level: f32,
}

/// Colony-wide ghost-frequency ledger, for STATS / headless.
#[derive(Resource, Default, Debug, Clone)]
pub struct GhostState {
    /// Total broadcasts received.
    pub broadcasts_received: u64,
    /// Disaster warnings received.
    pub warnings: u64,
    /// Warnings whose disaster never materialised (high divergence).
    pub false_alarms: u64,
    /// Warnings whose disaster arrived (real raid fired).
    pub true_warnings: u64,
    /// Blueprints received.
    pub blueprints_received: u64,
    /// Blueprints successfully applied via `TechState::try_unlock`.
    pub techs_applied: u64,
    /// Blueprints that failed (high divergence or no data capacity).
    pub techs_failed: u64,
    /// Divergence of the most recent broadcast (the player's risk hint).
    pub last_divergence: f32,
    /// Kind of the most recent broadcast.
    pub last_broadcast: Option<BroadcastType>,
    /// A disaster currently counting down, if any.
    pub pending: Option<PendingGhostDisaster>,
}

/// Seeded RNG for broadcast generation (reproducible playthroughs).
#[derive(Resource, Debug, Clone, Copy)]
pub struct GhostRng {
    state: u64,
}

impl Default for GhostRng {
    fn default() -> Self {
        Self { state: 0x4590_2026_1205 }
    }
}

impl GhostRng {
    /// A RNG with an explicit seed (tests / scenarios).
    #[must_use]
    pub const fn seeded(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Next float in [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        #[allow(clippy::cast_precision_loss)]
        let v = (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        v
    }

    /// Next index in [0, n).
    pub fn next_below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() % n as u64) as usize
    }
}

/// All techs a blueprint can carry, in a stable order.
pub const BLUEPRINT_TECHS: [Tech; 12] = [
    Tech::Masonry,
    Tech::MetalWorking,
    Tech::SocialStructures,
    Tech::Astronomy,
    Tech::Hydroponics,
    Tech::Militia,
    Tech::Medical,
    Tech::Electromagnetism,
    Tech::VoidWhispers,
    Tech::Terraforming,
    Tech::ClosedCycleBreathing,
    Tech::ExpeditionSystems,
];

/// Whether a broadcast at `divergence_level` is misdirection.
#[must_use]
pub fn is_misdirection(divergence_level: f32) -> bool {
    divergence_level > DIVERGENCE_THRESHOLD
}

/// Keep [`Powered`] in sync with the real energy grid.
pub fn sync_quantum_power_system(
    mut query: Query<(&PowerConsumer, &mut Powered), With<QuantumCommArray>>,
) {
    for (consumer, mut powered) in &mut query {
        powered.is_powered = consumer.active;
    }
}

/// Periodically emit a broadcast from every powered array (spec §3
/// test 1 / §5 timers + RNG). Unpowered arrays stay silent (test 2).
pub fn process_quantum_array_system(
    mut query: Query<(&mut QuantumCommArray, &Powered)>,
    mut events: EventWriter<QuantumBroadcastEvent>,
    mut rng: ResMut<GhostRng>,
) {
    for (mut array, powered) in &mut query {
        if !powered.is_powered {
            continue;
        }
        array.ticks_since_broadcast += 1;
        if array.ticks_since_broadcast < array.broadcast_interval.max(1) {
            continue;
        }
        array.ticks_since_broadcast = 0;
        let divergence_level = rng.next_f32();
        if rng.next_below(2) == 0 {
            events.send(QuantumBroadcastEvent {
                broadcast_type: BroadcastType::DisasterWarning,
                divergence_level,
                tech: None,
            });
        } else {
            let tech = BLUEPRINT_TECHS[rng.next_below(BLUEPRINT_TECHS.len())];
            events.send(QuantumBroadcastEvent {
                broadcast_type: BroadcastType::TechBlueprint,
                divergence_level,
                tech: Some(tech),
            });
        }
    }
}

/// Handle a broadcast (spec §3 test 3 / §6 / §7): warnings become
/// [`DisasterWarningEvent`]s plus a pending disaster in [`GhostState`];
/// blueprints attempt a real `TechState::try_unlock` unless divergence
/// garbles them. Every broadcast is chronicled with its divergence
/// estimate — the player's only hint of the risk.
pub fn handle_quantum_broadcast_system(
    mut broadcasts: EventReader<QuantumBroadcastEvent>,
    mut warnings: EventWriter<DisasterWarningEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    mut state: ResMut<GhostState>,
    mut tech_state: Option<ResMut<TechState>>,
) {
    for event in broadcasts.read() {
        state.broadcasts_received += 1;
        state.last_divergence = event.divergence_level;
        state.last_broadcast = Some(event.broadcast_type);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pct = (event.divergence_level.clamp(0.0, 1.0) * 100.0).round() as u32;
        match event.broadcast_type {
            BroadcastType::DisasterWarning => {
                state.warnings += 1;
                warnings.send(DisasterWarningEvent {
                    divergence_level: event.divergence_level,
                });
                // A second warning replaces the pending one: one
                // countdown, the freshest signal wins.
                state.pending = Some(PendingGhostDisaster {
                    ticks_remaining: WARNING_LEAD_TICKS,
                    divergence_level: event.divergence_level,
                });
                chronicle.send(AddChronicleEvent {
                    text: format!(
                        "{BROADCAST_TEXT}: raiders are coming, they said. Divergence Estimate: {pct}%."
                    ),
                    importance: EventImportance::Standard,
                });
            }
            BroadcastType::TechBlueprint => {
                state.blueprints_received += 1;
                let tech = event.tech.unwrap_or(Tech::Masonry);
                if is_misdirection(event.divergence_level) {
                    state.techs_failed += 1;
                    chronicle.send(AddChronicleEvent {
                        text: format!(
                            "{BROADCAST_TEXT}: a blueprint for {}, too diverged to trust. Divergence Estimate: {pct}%.",
                            tech.label()
                        ),
                        importance: EventImportance::Standard,
                    });
                } else if let Some(techs) = tech_state.as_deref_mut() {
                    if techs.is_unlocked(tech) || techs.try_unlock(tech) {
                        state.techs_applied += 1;
                        chronicle.send(AddChronicleEvent {
                            text: format!(
                                "{BLUEPRINT_TEXT}: {} joins the databank. Divergence Estimate: {pct}%.",
                                tech.label()
                            ),
                            importance: EventImportance::Major,
                        });
                    } else {
                        state.techs_failed += 1;
                        chronicle.send(AddChronicleEvent {
                            text: format!(
                                "{BROADCAST_TEXT}: a blueprint for {} arrived, but the databank has no room for it. Divergence Estimate: {pct}%.",
                                tech.label()
                            ),
                            importance: EventImportance::Standard,
                        });
                    }
                } else {
                    state.techs_failed += 1;
                }
            }
        }
    }
}

/// Count down a pending warned-of disaster (spec §7): on arrival, a
/// low-divergence warning fires the real [`PirateRaidEvent`]; a
/// high-divergence warning is silently cancelled — a false alarm.
pub fn ghost_disaster_countdown_system(
    mut state: ResMut<GhostState>,
    mut raids: EventWriter<PirateRaidEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let Some(mut pending) = state.pending else {
        return;
    };
    if pending.ticks_remaining > 0 {
        pending.ticks_remaining -= 1;
        state.pending = Some(pending);
        return;
    }
    state.pending = None;
    if is_misdirection(pending.divergence_level) {
        state.false_alarms += 1;
        chronicle.send(AddChronicleEvent {
            text: format!(
                "{FALSE_ALARM_TEXT}. The other colony's sky is not ours — the prep was wasted."
            ),
            importance: EventImportance::Minor,
        });
    } else {
        state.true_warnings += 1;
        raids.send(PirateRaidEvent);
        chronicle.send(AddChronicleEvent {
            text: "The ghost frequency was true: raiders, exactly as the other colony warned."
                .to_string(),
            importance: EventImportance::Major,
        });
    }
}

/// STATS helper: (array count, broadcasts, warnings, false alarms,
/// techs applied, last divergence).
pub fn ghost_stats(world: &mut World) -> (u32, u64, u64, u64, u64, f32) {
    let mut query = world.query::<&QuantumCommArray>();
    let arrays = query.iter(world).count() as u32;
    world.get_resource::<GhostState>().map_or(
        (arrays, 0, 0, 0, 0, 0.0),
        |s| {
            (
                arrays,
                s.broadcasts_received,
                s.warnings,
                s.false_alarms,
                s.techs_applied,
                s.last_divergence,
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    fn powered_array(app: &mut App, interval: u32) -> Entity {
        app.world_mut()
            .spawn((
                QuantumCommArray {
                    signal_strength: 1.0,
                    ticks_since_broadcast: 0,
                    broadcast_interval: interval,
                },
                Powered { is_powered: true },
            ))
            .id()
    }

    // Spec §3 RED test 1, adapted: the sketch fired every tick; the
    // REFACTOR phase (§5) requires a timer, so the array is spawned
    // with a 1-tick interval — one update, one broadcast.
    #[test]
    fn test_quantum_array_receives_broadcast() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.insert_resource(GhostRng::seeded(7));
        app.add_systems(Update, process_quantum_array_system);
        powered_array(&mut app, 1);
        app.update();
        let events = app.world().resource::<Events<QuantumBroadcastEvent>>();
        assert_eq!(events.len(), 1, "Array should receive a broadcast when powered.");
    }

    // Spec §3 RED test 2.
    #[test]
    fn test_unpowered_array_no_broadcast() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.insert_resource(GhostRng::seeded(7));
        app.add_systems(Update, process_quantum_array_system);
        app.world_mut().spawn((
            QuantumCommArray {
                broadcast_interval: 1,
                ..QuantumCommArray::default()
            },
            Powered { is_powered: false },
        ));
        app.update();
        let events = app.world().resource::<Events<QuantumBroadcastEvent>>();
        assert_eq!(events.len(), 0, "Unpowered array should not receive broadcasts.");
    }

    #[test]
    fn test_array_waits_for_its_interval() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.insert_resource(GhostRng::seeded(7));
        app.add_systems(Update, process_quantum_array_system);
        powered_array(&mut app, 5);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(app.world().resource::<Events<QuantumBroadcastEvent>>().len(), 0);
        app.update();
        assert_eq!(app.world().resource::<Events<QuantumBroadcastEvent>>().len(), 1);
    }

    // Spec §3 RED test 3, adapted: the sketch asserted only that a
    // warning is generated; the handler also enqueues the pending
    // disaster with its divergence preserved (spec §5/§7).
    #[test]
    fn test_broadcast_triggers_false_alarm_disaster() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.add_event::<DisasterWarningEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState::default());
        app.add_systems(Update, handle_quantum_broadcast_system);
        app.world_mut().send_event(QuantumBroadcastEvent {
            broadcast_type: BroadcastType::DisasterWarning,
            divergence_level: 0.8,
            tech: None,
        });
        app.update();
        let warnings = app.world().resource::<Events<DisasterWarningEvent>>();
        assert_eq!(warnings.len(), 1, "Warning should be generated.");
        let state = app.world().resource::<GhostState>();
        assert_eq!(state.warnings, 1);
        let pending = state.pending.expect("warning enqueues a pending disaster");
        assert_eq!(pending.divergence_level, 0.8);
    }

    #[test]
    fn test_high_divergence_disaster_never_materializes() {
        let mut app = App::new();
        app.add_event::<PirateRaidEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState {
            pending: Some(PendingGhostDisaster {
                ticks_remaining: 0,
                divergence_level: 0.8,
            }),
            ..GhostState::default()
        });
        app.add_systems(Update, ghost_disaster_countdown_system);
        app.update();
        assert_eq!(app.world().resource::<Events<PirateRaidEvent>>().len(), 0);
        let state = app.world().resource::<GhostState>();
        assert_eq!(state.false_alarms, 1);
        assert_eq!(state.true_warnings, 0);
        assert!(state.pending.is_none());
    }

    #[test]
    fn test_low_divergence_disaster_materializes_as_real_raid() {
        let mut app = App::new();
        app.add_event::<PirateRaidEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState {
            pending: Some(PendingGhostDisaster {
                ticks_remaining: 0,
                divergence_level: 0.2,
            }),
            ..GhostState::default()
        });
        app.add_systems(Update, ghost_disaster_countdown_system);
        app.update();
        assert_eq!(app.world().resource::<Events<PirateRaidEvent>>().len(), 1);
        assert_eq!(app.world().resource::<GhostState>().true_warnings, 1);
    }

    #[test]
    fn test_low_divergence_blueprint_unlocks_real_tech() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.add_event::<DisasterWarningEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState::default());
        app.insert_resource(TechState {
            total_capacity: 200.0,
            ..TechState::default()
        });
        app.add_systems(Update, handle_quantum_broadcast_system);
        app.world_mut().send_event(QuantumBroadcastEvent {
            broadcast_type: BroadcastType::TechBlueprint,
            divergence_level: 0.1,
            tech: Some(Tech::Masonry),
        });
        app.update();
        assert!(app.world().resource::<TechState>().is_unlocked(Tech::Masonry));
        let state = app.world().resource::<GhostState>();
        assert_eq!(state.techs_applied, 1);
        assert_eq!(state.techs_failed, 0);
    }

    #[test]
    fn test_high_divergence_blueprint_fails_to_apply() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.add_event::<DisasterWarningEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState::default());
        app.insert_resource(TechState {
            total_capacity: 200.0,
            ..TechState::default()
        });
        app.add_systems(Update, handle_quantum_broadcast_system);
        app.world_mut().send_event(QuantumBroadcastEvent {
            broadcast_type: BroadcastType::TechBlueprint,
            divergence_level: 0.95,
            tech: Some(Tech::Masonry),
        });
        app.update();
        assert!(!app.world().resource::<TechState>().is_unlocked(Tech::Masonry));
        let state = app.world().resource::<GhostState>();
        assert_eq!(state.techs_applied, 0);
        assert_eq!(state.techs_failed, 1);
    }

    #[test]
    fn test_blueprint_fails_closed_without_capacity() {
        let mut app = App::new();
        app.add_event::<QuantumBroadcastEvent>();
        app.add_event::<DisasterWarningEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GhostState::default());
        app.insert_resource(TechState::default()); // total_capacity 0
        app.add_systems(Update, handle_quantum_broadcast_system);
        app.world_mut().send_event(QuantumBroadcastEvent {
            broadcast_type: BroadcastType::TechBlueprint,
            divergence_level: 0.1,
            tech: Some(Tech::Masonry),
        });
        app.update();
        assert!(!app.world().resource::<TechState>().is_unlocked(Tech::Masonry));
        assert_eq!(app.world().resource::<GhostState>().techs_failed, 1);
    }

    #[test]
    fn test_sync_from_power_consumer() {
        let mut app = App::new();
        app.add_systems(Update, sync_quantum_power_system);
        let e = app
            .world_mut()
            .spawn((
                QuantumCommArray::default(),
                Powered { is_powered: false },
                PowerConsumer {
                    demand: QUANTUM_ARRAY_POWER_DEMAND,
                    active: true,
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<Powered>(e).unwrap().is_powered);
    }

    #[test]
    fn test_divergence_threshold() {
        assert!(!is_misdirection(0.0));
        assert!(!is_misdirection(DIVERGENCE_THRESHOLD));
        assert!(is_misdirection(0.71));
        assert!(is_misdirection(1.0));
    }

    #[test]
    fn test_rng_is_deterministic_and_bounded() {
        let mut a = GhostRng::seeded(42);
        let mut b = GhostRng::seeded(42);
        for _ in 0..100 {
            let (x, y) = (a.next_f32(), b.next_f32());
            assert_eq!(x, y);
            assert!((0.0..1.0).contains(&x));
            assert!(a.next_below(12) < 12);
            let _ = b.next_below(12);
        }
    }

    #[test]
    fn test_ip_guard_original_names_only() {
        let banned = [
            "star trek", "star wars", "stargate", "doctor who", "rick and morty",
            "multiverse of", "marvel", "dc comics", "mirror universe",
            "enterprise", "tardis",
        ];
        for s in ghost_frequencies_public_strings() {
            let lower = s.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "public string {s:?} contains banned term {term:?}");
            }
        }
    }
}
