//! Spec 477: The Ransom Broker — pirates stop killing specialists and
//! start *pricing* them.
//!
//! # Grounding audit (spec §8 adaptation pattern)
//!
//! The spec's sketch types were audited against the real codebase first.
//! Note: a minimal demand/pay/refuse core for this spec already existed
//! on trunk (with a chronicle bridge in `tests/integration/`); this pass
//! keeps that core and builds the missing spec facets on top of it —
//! specialist targeting/capture, the captured state, the rescue choice,
//! the split expiration system (§5), the ledger, and headless control.
//!
//! * `Pop` / `Skills { engineering: 10 }` — **MOCK shape.** The real
//!   [`crate::layer1::entities::pop::Pop`] is a marker; the real
//!   [`crate::layer1::skills::Skills`] is an XP map keyed by
//!   [`crate::layer1::skills::SkillType`] (level = `floor(sqrt(xp/100))`).
//!   A "high-skilled pop" here is a *specialist*: best skill level
//!   >= [`SPECIALIST_MIN_LEVEL`] (level 2 = 400+ XP in one discipline).
//! * `ColonyResources.add(ResourceType::RareMetals, ..)` — **MOCK.**
//!   There is no `RareMetals`; the pre-existing core already adapted the
//!   ransom currency to the real rare lane,
//!   `ResourceType::HyperValuable` (`get_amount` / `consume` /
//!   `add_hyper_valuable`). Kept: ransoms are paid in hyper-valuable
//!   goods — the "rare resources" of the spec.
//! * `SimulationTime` — **REAL** (`crate::shared::time::SimulationTime`,
//!   `tick: u64`). Deadlines are absolute ticks.
//! * Pirate fleets — **REAL seam:** `PirateRaidEvent` in
//!   [`crate::layer1::void_weed`] is the raid event every pirate lane
//!   bridges into (layer-2 privateers, layer-3 threat, director).
//!   [`pirate_capture_system`] listens on that same event: a raid that
//!   finds a specialist aboard takes *them* instead of only cargo —
//!   one capture per raid, the highest-skilled eligible pop.
//! * Captured state (§7 guidance) — the spec suggests removing
//!   `GridPosition` or adding a `Captured` marker so the kidnapped pop
//!   stops working. This module adds the [`Captured`] marker (the
//!   non-destructive option: position/history survive a rescue) and
//!   demand insertion always pairs `RansomDemand` with `Captured`;
//!   pay/rescue remove both.
//! * Rescue (§1: "paying vs. organizing a risky rescue mission or
//!   accepting the loss") — the spec's RED tests name only pay/refuse,
//!   but its overview names three choices. [`RescueRansomEvent`] is the
//!   third: a deterministic hash roll ([`rescue_roll`], the void-weed
//!   cultivation-roll pattern — reproducible in tests and replays) at
//!   [`RESCUE_SUCCESS_PERCENT`]%. Success frees the pop for free;
//!   failure loses them permanently ([`PopLostToPiratesEvent`]).
//! * Despawn bypass (§5 smell) — pay/rescue/refuse/expire all emit
//!   [`PopRansomedEvent`] / [`PopRescuedEvent`] /
//!   [`PopLostToPiratesEvent`]; chronicle bridges turn them into Major
//!   chronicle entries, so a lost specialist is never silent.
//! * Expiration (§5 REFACTOR) — deadline handling is split into its own
//!   [`ransom_expiration_system`]; [`process_ransom_decisions_system`]
//!   handles only player choices (pay / refuse).
//! * Lexicon — all strings are original in-world terms ("ransom
//!   broker", "specialist"); no borrowed IP (guard test below).

use crate::layer1::economy::resources::{ColonyResources, ResourceType};
use crate::layer1::skills::{SkillType, Skills};
use crate::layer1::void_weed::PirateRaidEvent;
use crate::shared::time::SimulationTime;
use bevy::prelude::*;

/// Best-skill level at which a pop counts as a specialist worth
/// kidnapping (level 2 = 400+ XP in a single discipline).
pub const SPECIALIST_MIN_LEVEL: u32 = 2;
/// Ticks between a pirate capture and its ransom deadline.
pub const RANSOM_DEADLINE_TICKS: u64 = 500;
/// Flat part of a capture ransom, in hyper-valuable goods. Priced
/// against the real stockpile cap (`ColonyResources` default
/// `max_hyper_valuable` is 50): a ransom must be *payable*, or the
/// pay choice is theatre.
pub const RANSOM_BASE_COST: u32 = 10;
/// Extra ransom per total skill level across all disciplines.
pub const RANSOM_COST_PER_LEVEL: u32 = 5;
/// Percent chance a rescue mission frees the captive (rest: lost).
pub const RESCUE_SUCCESS_PERCENT: u64 = 60;

/// Every skill discipline, for level aggregation.
pub const ALL_SKILLS: [SkillType; 8] = [
    SkillType::Mining,
    SkillType::Forestry,
    SkillType::Farming,
    SkillType::Construction,
    SkillType::Crafting,
    SkillType::Husbandry,
    SkillType::Engineering,
    SkillType::Science,
];

/// A pirate fleet demands ransom for `target_pop`.
#[derive(Event)]
pub struct RansomDemandEvent {
    pub target_pop: Entity,
    pub cost: u32,
    pub deadline_tick: u64,
}

/// The colony pays the ransom for `target_pop`.
#[derive(Event)]
pub struct PayRansomEvent {
    pub target_pop: Entity,
}

/// The colony refuses the ransom for `target_pop`.
#[derive(Event)]
pub struct RefuseRansomEvent {
    pub target_pop: Entity,
}

/// The colony attempts a risky rescue of `target_pop` (spec §1).
#[derive(Event)]
pub struct RescueRansomEvent {
    pub target_pop: Entity,
}

/// A pop was ransomed back (paid and returned).
#[derive(Event)]
pub struct PopRansomedEvent {
    pub target_pop: Entity,
}

/// A pop was rescued by force (freed without payment).
#[derive(Event)]
pub struct PopRescuedEvent {
    pub target_pop: Entity,
}

/// A specialist was captured by pirates (demand attached).
#[derive(Event)]
pub struct PopCapturedEvent {
    pub target_pop: Entity,
}

/// A pop was permanently lost to pirates (refused / expired / failed rescue).
#[derive(Event)]
pub struct PopLostToPiratesEvent {
    pub target_pop: Entity,
}

/// An active ransom demand attached to a captured pop.
#[derive(Component)]
pub struct RansomDemand {
    pub cost: u32,
    pub deadline_tick: u64,
}

/// Marker: this pop is held by pirates and is not available for work
/// (spec §7). Always paired with [`RansomDemand`]; removed with it.
#[derive(Component, Debug, Clone, Copy)]
pub struct Captured;

/// Colony-wide ledger of ransom-broker outcomes (STATS / panel).
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct RansomLedger {
    /// Demands issued (captures).
    pub demands: u32,
    /// Ransoms paid.
    pub paid: u32,
    /// Hyper-valuable goods paid out in total.
    pub hyper_paid: f32,
    /// Captives freed by rescue.
    pub rescued: u32,
    /// Captives permanently lost.
    pub lost: u32,
}

/// Highest single-discipline skill level of a pop.
#[must_use]
pub fn best_skill_level(skills: &Skills) -> u32 {
    ALL_SKILLS.iter().map(|s| skills.get_level(*s)).max().unwrap_or(0)
}

/// Sum of levels across all disciplines (the broker's price signal).
#[must_use]
pub fn total_skill_level(skills: &Skills) -> u32 {
    ALL_SKILLS.iter().map(|s| skills.get_level(*s)).sum()
}

/// True when a pop is skilled enough for pirates to bother pricing.
#[must_use]
pub fn is_specialist(skills: &Skills) -> bool {
    best_skill_level(skills) >= SPECIALIST_MIN_LEVEL
}

/// Ransom demanded for a specialist, in hyper-valuable goods.
#[must_use]
pub fn ransom_cost_for(skills: &Skills) -> u32 {
    RANSOM_BASE_COST + RANSOM_COST_PER_LEVEL * total_skill_level(skills)
}

/// Deterministic rescue roll (void-weed hash pattern): reproducible in
/// tests and replays, no RNG resource. ~[`RESCUE_SUCCESS_PERCENT`]%.
#[must_use]
pub fn rescue_roll(pop_bits: u64, tick: u64) -> bool {
    let mut h = pop_bits ^ tick.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h % 100 < RESCUE_SUCCESS_PERCENT
}

pub fn ransom_demand_system(
    mut commands: Commands,
    mut events: EventReader<RansomDemandEvent>,
    mut captured_events: EventWriter<PopCapturedEvent>,
    mut ledger: Option<ResMut<RansomLedger>>,
) {
    for event in events.read() {
        commands.entity(event.target_pop).insert((
            RansomDemand {
                cost: event.cost,
                deadline_tick: event.deadline_tick,
            },
            Captured,
        ));
        if let Some(ledger) = ledger.as_deref_mut() {
            ledger.demands += 1;
        }
        captured_events.send(PopCapturedEvent {
            target_pop: event.target_pop,
        });
    }
}

/// Pirate raids capture specialists (spec §1): on a [`PirateRaidEvent`],
/// the single highest-skilled eligible pop is taken and priced, with a
/// deadline [`RANSOM_DEADLINE_TICKS`] out. Raids that find no specialist
/// change nothing here (the ordinary raid bridge handles cargo theft).
pub fn pirate_capture_system(
    mut commands: Commands,
    mut raids: EventReader<PirateRaidEvent>,
    time: Res<SimulationTime>,
    candidates: Query<(Entity, &Skills), Without<RansomDemand>>,
    mut captured_events: EventWriter<PopCapturedEvent>,
    mut ledger: Option<ResMut<RansomLedger>>,
) {
    for _raid in raids.read() {
        let best = candidates
            .iter()
            .filter(|(_, skills)| is_specialist(skills))
            .max_by_key(|(_, skills)| total_skill_level(skills));
        let Some((entity, skills)) = best else {
            continue;
        };
        let cost = ransom_cost_for(skills);
        commands.entity(entity).insert((
            RansomDemand {
                cost,
                deadline_tick: time.tick + RANSOM_DEADLINE_TICKS,
            },
            Captured,
        ));
        if let Some(ledger) = ledger.as_deref_mut() {
            ledger.demands += 1;
        }
        captured_events.send(PopCapturedEvent { target_pop: entity });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn process_ransom_decisions_system(
    mut commands: Commands,
    mut resources: ResMut<ColonyResources>,
    mut pay_events: EventReader<PayRansomEvent>,
    mut refuse_events: EventReader<RefuseRansomEvent>,
    mut ransomed_events: EventWriter<PopRansomedEvent>,
    mut lost_events: EventWriter<PopLostToPiratesEvent>,
    mut ledger: Option<ResMut<RansomLedger>>,
    query: Query<(Entity, &RansomDemand)>,
) {
    let mut resolved_entities = bevy::utils::HashSet::new();

    // Handle payments: insufficient funds fails closed — the demand
    // (and the deadline) stay in force.
    for event in pay_events.read() {
        if let Ok((entity, demand)) = query.get(event.target_pop) {
            if resources.get_amount(ResourceType::HyperValuable) >= demand.cost as f32 {
                resources.consume(ResourceType::HyperValuable, demand.cost as f32);
                commands.entity(entity).remove::<(RansomDemand, Captured)>();
                resolved_entities.insert(entity);
                if let Some(ledger) = ledger.as_deref_mut() {
                    ledger.paid += 1;
                    ledger.hyper_paid += demand.cost as f32;
                }
                ransomed_events.send(PopRansomedEvent { target_pop: entity });
            }
        }
    }

    // Handle refusals
    for event in refuse_events.read() {
        if query.get(event.target_pop).is_ok() && !resolved_entities.contains(&event.target_pop) {
            commands.entity(event.target_pop).despawn();
            resolved_entities.insert(event.target_pop);
            if let Some(ledger) = ledger.as_deref_mut() {
                ledger.lost += 1;
            }
            lost_events.send(PopLostToPiratesEvent {
                target_pop: event.target_pop,
            });
        }
    }
}

/// Deadline expiration, split out per spec §5 REFACTOR.
pub fn ransom_expiration_system(
    mut commands: Commands,
    time: Res<SimulationTime>,
    mut lost_events: EventWriter<PopLostToPiratesEvent>,
    mut ledger: Option<ResMut<RansomLedger>>,
    query: Query<(Entity, &RansomDemand)>,
) {
    for (entity, demand) in query.iter() {
        if time.tick > demand.deadline_tick {
            commands.entity(entity).despawn();
            if let Some(ledger) = ledger.as_deref_mut() {
                ledger.lost += 1;
            }
            lost_events.send(PopLostToPiratesEvent { target_pop: entity });
        }
    }
}

/// Risky rescue (spec §1): success frees the captive for free; failure
/// loses them to the pirates permanently.
pub fn process_rescue_system(
    mut commands: Commands,
    time: Res<SimulationTime>,
    mut rescue_events: EventReader<RescueRansomEvent>,
    mut rescued_events: EventWriter<PopRescuedEvent>,
    mut lost_events: EventWriter<PopLostToPiratesEvent>,
    mut ledger: Option<ResMut<RansomLedger>>,
    query: Query<(Entity, &RansomDemand)>,
) {
    for event in rescue_events.read() {
        if query.get(event.target_pop).is_err() {
            continue;
        }
        if rescue_roll(event.target_pop.to_bits(), time.tick) {
            commands
                .entity(event.target_pop)
                .remove::<(RansomDemand, Captured)>();
            if let Some(ledger) = ledger.as_deref_mut() {
                ledger.rescued += 1;
            }
            rescued_events.send(PopRescuedEvent {
                target_pop: event.target_pop,
            });
        } else {
            commands.entity(event.target_pop).despawn();
            if let Some(ledger) = ledger.as_deref_mut() {
                ledger.lost += 1;
            }
            lost_events.send(PopLostToPiratesEvent {
                target_pop: event.target_pop,
            });
        }
    }
}

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};

pub fn ransom_broker_chronicle_bridge(
    mut ransomed_events: EventReader<PopRansomedEvent>,
    mut lost_events: EventReader<PopLostToPiratesEvent>,
    mut chronicle_events: EventWriter<AddChronicleEvent>,
) {
    for _ in ransomed_events.read() {
        chronicle_events.send(AddChronicleEvent {
            text: "A colonist was successfully ransomed from pirates.".to_string(),
            importance: EventImportance::Major,
        });
    }

    for _ in lost_events.read() {
        chronicle_events.send(AddChronicleEvent {
            text: "A colonist was permanently lost to pirates.".to_string(),
            importance: EventImportance::Major,
        });
    }
}

/// Chronicle bridge for capture / rescue outcomes (kept separate so the
/// original bridge's signature — and its integration test — is stable).
pub fn ransom_capture_chronicle_bridge(
    mut captured_events: EventReader<PopCapturedEvent>,
    mut rescued_events: EventReader<PopRescuedEvent>,
    mut chronicle_events: EventWriter<AddChronicleEvent>,
) {
    for _ in captured_events.read() {
        chronicle_events.send(AddChronicleEvent {
            text: "Pirates have captured a colony specialist. The ransom broker has named a price in rare goods — pay, rescue, or refuse before the deadline.".to_string(),
            importance: EventImportance::Major,
        });
    }
    for _ in rescued_events.read() {
        chronicle_events.send(AddChronicleEvent {
            text: "A rescue mission freed a captured specialist from the pirates.".to_string(),
            importance: EventImportance::Major,
        });
    }
}

/// Census for headless STATS / panel: (held, demands, paid, rescued, lost).
pub fn ransom_stats(world: &mut World) -> (usize, u32, u32, u32, u32) {
    let held = {
        let mut q = world.query::<&RansomDemand>();
        q.iter(world).count()
    };
    let ledger = world.get_resource::<RansomLedger>().copied().unwrap_or_default();
    (held, ledger.demands, ledger.paid, ledger.rescued, ledger.lost)
}

/// STATS label: `held/demands/paid/rescued/lost`.
pub fn ransom_stats_label(world: &mut World) -> String {
    let (held, demands, paid, rescued, lost) = ransom_stats(world);
    format!("{held}/{demands}/{paid}/{rescued}/{lost}")
}

/// Headless/world helper: pirates capture the highest-skilled eligible
/// specialist right now. Returns the captive, or `None` when no pop is
/// skilled enough to be worth pricing.
pub fn capture_best_specialist(world: &mut World) -> Option<Entity> {
    let tick = world.get_resource::<SimulationTime>().map(|t| t.tick).unwrap_or(0);
    let best = {
        let mut q = world.query::<(Entity, &Skills)>();
        q.iter(world)
            .filter(|(e, skills)| {
                is_specialist(skills) && world.get::<RansomDemand>(*e).is_none()
            })
            .max_by_key(|(_, skills)| total_skill_level(skills))
            .map(|(e, skills)| (e, ransom_cost_for(skills)))
    };
    let (entity, cost) = best?;
    world.entity_mut(entity).insert((
        RansomDemand {
            cost,
            deadline_tick: tick + RANSOM_DEADLINE_TICKS,
        },
        Captured,
    ));
    if let Some(mut ledger) = world.get_resource_mut::<RansomLedger>() {
        ledger.demands += 1;
    }
    if let Some(mut events) = world.get_resource_mut::<Events<PopCapturedEvent>>() {
        events.send(PopCapturedEvent { target_pop: entity });
    }
    Some(entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::economy::resources::{ColonyResources, ResourceType};
    use crate::layer1::entities::pop::Pop;
    use crate::layer1::skills::{SkillType, Skills};
    use crate::shared::time::SimulationTime;

    fn setup_app() -> App {
        let mut app = App::new();
        app.add_event::<RansomDemandEvent>();
        app.add_event::<PayRansomEvent>();
        app.add_event::<RefuseRansomEvent>();
        app.add_event::<RescueRansomEvent>();
        app.add_event::<PopRansomedEvent>();
        app.add_event::<PopRescuedEvent>();
        app.add_event::<PopCapturedEvent>();
        app.add_event::<PopLostToPiratesEvent>();
        app.add_event::<PirateRaidEvent>();
        app.init_resource::<ColonyResources>();
        app.init_resource::<SimulationTime>();
        app.init_resource::<RansomLedger>();
        app.add_systems(
            Update,
            (
                ransom_demand_system,
                pirate_capture_system,
                process_ransom_decisions_system,
                process_rescue_system,
                ransom_expiration_system,
            ),
        );
        app
    }

    fn specialist(app: &mut App, xp: f32) -> Entity {
        let e = app.world_mut().spawn((Pop, Skills::default())).id();
        app.world_mut()
            .get_mut::<Skills>(e)
            .unwrap()
            .add_xp(SkillType::Engineering, xp);
        e
    }

    #[test]
    fn test_ransom_demand_creation() {
        let mut app = setup_app();
        let pop_entity = specialist(&mut app, 10.0);
        app.world_mut().send_event(RansomDemandEvent {
            target_pop: pop_entity,
            cost: 500,
            deadline_tick: 100,
        });
        app.update();
        assert!(app.world().entity(pop_entity).contains::<RansomDemand>());
        // Spec §7: a demanded pop is also Captured (out of the work pool).
        assert!(app.world().entity(pop_entity).contains::<Captured>());
        let demand = app.world().get::<RansomDemand>(pop_entity).unwrap();
        assert_eq!(demand.cost, 500);
        assert_eq!(app.world().resource::<RansomLedger>().demands, 1);
    }

    #[test]
    fn test_pay_ransom_returns_pop() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((
                Pop,
                RansomDemand { cost: 500, deadline_tick: 100 },
                Captured,
            ))
            .id();
        app.world_mut().resource_mut::<ColonyResources>().max_hyper_valuable = 1000.0;
        app.world_mut().resource_mut::<ColonyResources>().add_hyper_valuable(1000.0);
        app.world_mut().send_event(PayRansomEvent { target_pop: pop_entity });
        app.update();
        let resources = app.world().resource::<ColonyResources>();
        assert_eq!(resources.get_amount(ResourceType::HyperValuable), 500.0);
        assert!(!app.world().entity(pop_entity).contains::<RansomDemand>());
        assert!(!app.world().entity(pop_entity).contains::<Captured>());
        let ledger = app.world().resource::<RansomLedger>();
        assert_eq!(ledger.paid, 1);
        assert_eq!(ledger.hyper_paid, 500.0);
    }

    #[test]
    fn test_pay_ransom_insufficient_funds_keeps_demand() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((Pop, RansomDemand { cost: 500, deadline_tick: 100 }, Captured))
            .id();
        app.world_mut().send_event(PayRansomEvent { target_pop: pop_entity });
        app.update();
        // Fails closed: still captured, still demanded, nothing deducted.
        assert!(app.world().entity(pop_entity).contains::<RansomDemand>());
        assert_eq!(app.world().resource::<RansomLedger>().paid, 0);
    }

    #[test]
    fn test_refuse_ransom_loses_pop() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((Pop, RansomDemand { cost: 500, deadline_tick: 100 }))
            .id();
        app.world_mut().send_event(RefuseRansomEvent { target_pop: pop_entity });
        app.update();
        assert!(app.world().get_entity(pop_entity).is_err());
        assert_eq!(app.world().resource::<RansomLedger>().lost, 1);
    }

    #[test]
    fn test_ransom_deadline_expires() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((Pop, RansomDemand { cost: 500, deadline_tick: 10 }))
            .id();
        app.world_mut().resource_mut::<SimulationTime>().tick = 11;
        app.update();
        assert!(app.world().get_entity(pop_entity).is_err());
        assert_eq!(app.world().resource::<RansomLedger>().lost, 1);
    }

    #[test]
    fn test_specialist_threshold_and_cost() {
        let mut low = Skills::default();
        low.add_xp(SkillType::Engineering, 100.0); // level 1
        assert!(!is_specialist(&low));
        let mut high = Skills::default();
        high.add_xp(SkillType::Engineering, 400.0); // level 2
        high.add_xp(SkillType::Science, 100.0); // level 1
        assert!(is_specialist(&high));
        assert_eq!(best_skill_level(&high), 2);
        assert_eq!(total_skill_level(&high), 3);
        assert_eq!(ransom_cost_for(&high), RANSOM_BASE_COST + 3 * RANSOM_COST_PER_LEVEL);
    }

    #[test]
    fn test_pirate_raid_captures_best_specialist() {
        let mut app = setup_app();
        let _rookie = specialist(&mut app, 100.0); // level 1: ignored
        let ace = specialist(&mut app, 900.0); // level 3
        let mid = specialist(&mut app, 400.0); // level 2
        app.world_mut().send_event(PirateRaidEvent);
        app.update();
        // Highest-skilled pop is taken; the other specialist is not.
        assert!(app.world().entity(ace).contains::<RansomDemand>());
        assert!(app.world().entity(ace).contains::<Captured>());
        assert!(!app.world().entity(mid).contains::<RansomDemand>());
        let demand = app.world().get::<RansomDemand>(ace).unwrap();
        assert_eq!(demand.deadline_tick, RANSOM_DEADLINE_TICKS);
        assert_eq!(demand.cost, ransom_cost_for(app.world().get::<Skills>(ace).unwrap()));
    }

    #[test]
    fn test_pirate_raid_without_specialist_captures_nobody() {
        let mut app = setup_app();
        let rookie = specialist(&mut app, 100.0);
        app.world_mut().send_event(PirateRaidEvent);
        app.update();
        assert!(!app.world().entity(rookie).contains::<RansomDemand>());
        assert_eq!(app.world().resource::<RansomLedger>().demands, 0);
    }

    #[test]
    fn test_rescue_success_frees_pop_for_free() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((Pop, RansomDemand { cost: 500, deadline_tick: 10_000 }, Captured))
            .id();
        // Find a tick whose deterministic roll succeeds for this pop.
        let tick = (0..10_000u64)
            .find(|t| rescue_roll(pop_entity.to_bits(), *t))
            .expect("some tick must succeed");
        app.world_mut().resource_mut::<SimulationTime>().tick = tick;
        app.world_mut().send_event(RescueRansomEvent { target_pop: pop_entity });
        app.update();
        assert!(app.world().get_entity(pop_entity).is_ok());
        assert!(!app.world().entity(pop_entity).contains::<RansomDemand>());
        assert!(!app.world().entity(pop_entity).contains::<Captured>());
        assert_eq!(app.world().resource::<RansomLedger>().rescued, 1);
    }

    #[test]
    fn test_rescue_failure_loses_pop() {
        let mut app = setup_app();
        let pop_entity = app
            .world_mut()
            .spawn((Pop, RansomDemand { cost: 500, deadline_tick: 10_000 }, Captured))
            .id();
        let tick = (0..10_000u64)
            .find(|t| !rescue_roll(pop_entity.to_bits(), *t))
            .expect("some tick must fail");
        app.world_mut().resource_mut::<SimulationTime>().tick = tick;
        app.world_mut().send_event(RescueRansomEvent { target_pop: pop_entity });
        app.update();
        assert!(app.world().get_entity(pop_entity).is_err());
        assert_eq!(app.world().resource::<RansomLedger>().lost, 1);
    }

    #[test]
    fn test_rescue_roll_is_deterministic_and_mixed() {
        let bits = 42u64;
        let successes = (0..1000u64).filter(|t| rescue_roll(bits, *t)).count();
        assert_eq!(rescue_roll(bits, 7), rescue_roll(bits, 7));
        assert!(successes > 400 && successes < 800, "roughly 60%: got {successes}");
    }

    #[test]
    fn test_capture_best_specialist_world_helper() {
        let mut app = setup_app();
        let ace = specialist(&mut app, 900.0);
        let taken = capture_best_specialist(app.world_mut());
        assert_eq!(taken, Some(ace));
        assert!(app.world().entity(ace).contains::<Captured>());
        // Already demanded: a second capture finds nobody new.
        assert_eq!(capture_best_specialist(app.world_mut()), None);
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let src = include_str!("ransom_broker.rs");
        // Terms are split so this guard's own source does not self-match.
        for banned in [
            concat!("Jack ", "Sparrow"),
            concat!("Black ", "Pearl"),
            concat!("Davy ", "Jones"),
        ] {
            assert!(!src.contains(banned), "banned term present: {banned}");
        }
    }
}
