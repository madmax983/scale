//! Spec 466: Phantom Sub-Routines.
//!
//! As an empire leans on automated ship routes and AI governors,
//! small coding errors aggregate as *scrapcode buildup* (the
//! empire-scale companion to Layer 1's Scrapcode infection, spec
//! 178). Past a threshold the buildup stops being inert: it spawns
//! **Ghost Fleets** -- automated ships following bizarre,
//! nonsensical orders (hauling ten thousand units of dirt to a
//! world that ordered none, patrolling an empty sector forever).
//! The player counterplay is defragmentation: spend the effort,
//! lower the buildup, and scuttle or outlast the fleets already
//! loose. Ghost fleets burn a finite fuel ledger and disband on
//! their own, so neglect is chaos, not a permanent tax.
//!
//! Grounding audit (spec sketch vs. the real codebase):
//! * The sketch's `Fleet` / `FleetOrders` did not exist as Layer 2
//!   fleet types -- the real fleet movement (spec 099) lives in
//!   ship/navigation modules with no generic automated-fleet
//!   component. A prior thin version of this module already supplied
//!   [`Fleet`] / [`FleetOrders`] / [`EmpireAutomationState`] and was
//!   wired in `simulation.rs`; this spec keeps those public shapes
//!   (and their original RED tests, verbatim in spirit) and builds
//!   the missing depth on them: a [`GhostFleet`] marker, a
//!   [`PhantomState`] ledger, deterministic bizarre-order generation,
//!   fuel expiry, scuttle/defrag world actions, chronicle, headless
//!   commands, and a STATS census.
//! * Layer 1 Scrapcode (spec 178) is a [`Scrapcode`] resource
//!   (`active` / `severity` / `duration`), not a per-entity
//!   infection. Buildup therefore accrues from it exactly as the
//!   prior version did (`severity * 0.1` per tick while active),
//!   plus a small per-automated-fleet accrual in
//!   [`automation_buildup_system`] (the spec REFACTOR: buildup
//!   scales with the size of the automated network).
//! * Order generation is deterministic (seeded from the ledger's
//!   roll counter, the zero-g-sports / forgotten-machine pattern),
//!   not `thread_rng`, so playtests and unit tests reproduce.
//!
//! [`Scrapcode`]: crate::layer1::scrapcode::Scrapcode

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::scrapcode::Scrapcode;
use crate::layer2::system::SystemBody;
use bevy_ecs::prelude::*;

/// Buildup above which phantom sub-routines start spawning fleets.
/// Matches the spec sketch's RED threshold (`> 100.0`).
pub const SCRAPCODE_THRESHOLD: f32 = 100.0;
/// Ticks between ghost-fleet spawns while over threshold.
pub const SPAWN_INTERVAL_TICKS: f32 = 100.0;
/// Buildup removed by one defragmentation pass.
pub const DEFRAG_AMOUNT: f32 = 50.0;
/// Fuel (ticks) a ghost fleet burns before it disbands on its own.
pub const GHOST_FLEET_FUEL_TICKS: u32 = 300;
/// Buildup accrued per tick per automated fleet in the network.
pub const BUILDUP_PER_AUTOMATED_FLEET: f32 = 0.02;

/// Chronicle text for the first ghost fleet in a run (Major).
pub const FIRST_GHOST_FLEET_TEXT: &str =
    "A ghost fleet has lifted on orders nobody issued: automated ships hauling cargo nobody ordered, to a destination nobody chose. The empire's own sub-routines wrote the manifest.";
/// Chronicle text when a ghost fleet runs dry and disbands (Standard).
pub const GHOST_FLEET_EXPIRED_TEXT: &str =
    "A ghost fleet has burned its fuel ledger dry and gone dark, its nonsensical orders finally unexecuted.";

/// Fleet marker component. Pre-existing public shape (spec sketch).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fleet {
    /// Whether this fleet flies itself (automated route / governor).
    pub is_automated: bool,
}

/// Orders a fleet follows. Pre-existing public shape (spec sketch).
#[derive(Component, Debug, Clone, PartialEq)]
pub enum FleetOrders {
    /// No orders.
    Idle,
    /// Haul `amount` of `resource_type` to `target`.
    Haul {
        /// Destination entity.
        target: Entity,
        /// Cargo name.
        resource_type: String,
        /// Cargo amount.
        amount: u32,
    },
    /// Patrol `target` indefinitely.
    Patrol {
        /// Sector / body patrolled.
        target: Entity,
    },
}

impl FleetOrders {
    /// Short human description of the order, for panels/chronicle.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Idle => "idle (orders blank)".to_string(),
            Self::Haul {
                resource_type,
                amount,
                ..
            } => format!("haul {amount} of {resource_type}"),
            Self::Patrol { .. } => "patrol an empty sector".to_string(),
        }
    }
}

/// Marker + record for a fleet spawned by phantom sub-routines.
/// Distinct from a merely automated fleet: this one answers to
/// corrupted code, not to the empire.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GhostFleet {
    /// Node / body the fleet lifted from.
    pub origin: Entity,
    /// Fuel remaining, in ticks; disbands at zero.
    pub fuel: u32,
    /// Seed that generated its bizarre order.
    pub order_seed: u64,
}

impl Default for GhostFleet {
    fn default() -> Self {
        Self {
            origin: Entity::PLACEHOLDER,
            fuel: GHOST_FLEET_FUEL_TICKS,
            order_seed: 0,
        }
    }
}

/// Empire automation / scrapcode buildup resource.
/// Pre-existing public shape (spec sketch).
#[derive(Resource, Default, Debug, Clone)]
pub struct EmpireAutomationState {
    /// Aggregated scrapcode in the empire's automation.
    pub scrapcode_buildup: f32,
    /// Countdown to the next permitted ghost-fleet spawn.
    pub spawn_timer: f32,
}

/// Ledger for phantom sub-routines (first-tick init pattern).
#[derive(Resource, Default, Debug, Clone)]
pub struct PhantomState {
    /// Ghost fleets ever spawned.
    pub spawned: u32,
    /// Defragmentation passes performed.
    pub defragmentations: u32,
    /// Ghost fleets scuttled by the player.
    pub scuttled: u32,
    /// Ghost fleets that burned dry and disbanded.
    pub expired: u32,
    /// Most ghost fleets loose at once.
    pub peak_ghost_fleets: usize,
    /// Deterministic order-generation counter.
    pub roll_counter: u64,
    /// Whether the first-spawn chronicle has fired.
    pub chronicled_first_spawn: bool,
}

/// Fired when scrapcode buildup spawns a ghost fleet.
#[derive(Event, Debug, Clone, PartialEq)]
pub struct SpawnGhostFleetEvent {
    /// Node the fleet lifts from.
    pub origin_node: Entity,
    /// The bizarre order it will follow.
    pub bizarre_order: FleetOrders,
}

/// Generate a bizarre order deterministically from `seed`.
/// The catalogue is deliberately useless or contradictory work:
/// bulk dirt, empty crates, ballast, and patrols of nothing.
#[must_use]
pub fn generate_bizarre_order(seed: u64, origin: Entity, target: Entity) -> FleetOrders {
    match seed % 5 {
        0 => FleetOrders::Haul {
            target,
            resource_type: "Dirt".to_string(),
            amount: 10_000,
        },
        1 => FleetOrders::Haul {
            target: origin,
            resource_type: "Empty Crates".to_string(),
            amount: 5_000,
        },
        2 => FleetOrders::Haul {
            target,
            resource_type: "Ballast".to_string(),
            amount: 7_777,
        },
        3 => FleetOrders::Patrol { target },
        _ => FleetOrders::Patrol { target: origin },
    }
}

/// Whether buildup is past the ghost-fleet threshold.
#[must_use]
pub fn over_threshold(buildup: f32) -> bool {
    buildup > SCRAPCODE_THRESHOLD
}

/// Buildup accrual: every automated fleet in the network adds a
/// trickle of scrapcode (spec REFACTOR -- buildup scales with the
/// size of the automated network).
pub fn automation_buildup_system(
    state: Option<ResMut<EmpireAutomationState>>,
    fleets: Query<&Fleet>,
) {
    let Some(mut state) = state else { return };
    let automated = fleets.iter().filter(|f| f.is_automated).count();
    if automated > 0 {
        state.scrapcode_buildup += automated as f32 * BUILDUP_PER_AUTOMATED_FLEET;
    }
}

/// Threshold check: while buildup is over [`SCRAPCODE_THRESHOLD`],
/// periodically emit a [`SpawnGhostFleetEvent`] with a bizarre
/// order. Layer 1 Scrapcode (spec 178) feeds the buildup while its
/// infection is active.
pub fn check_scrapcode_threshold_system(
    state: Option<ResMut<EmpireAutomationState>>,
    ledger: Option<ResMut<PhantomState>>,
    mut events: EventWriter<SpawnGhostFleetEvent>,
    nodes: Query<Entity, With<SystemBody>>,
    scrapcode: Option<Res<Scrapcode>>,
) {
    let Some(mut state) = state else { return };
    if let Some(sc) = scrapcode {
        if sc.active {
            state.scrapcode_buildup += sc.severity * 0.1;
        }
    }
    state.spawn_timer -= 1.0;
    if !over_threshold(state.scrapcode_buildup) || state.spawn_timer > 0.0 {
        return;
    }
    // Deterministic seed: ledger counter when present, else buildup.
    let seed = if let Some(mut ledger) = ledger {
        ledger.roll_counter += 1;
        ledger.roll_counter
    } else {
        state.scrapcode_buildup as u64
    };
    let nodes_vec: Vec<Entity> = nodes.iter().collect();
    let (origin, target) = if nodes_vec.is_empty() {
        (Entity::PLACEHOLDER, Entity::PLACEHOLDER)
    } else {
        let origin = nodes_vec[(seed as usize) % nodes_vec.len()];
        let target = nodes_vec[((seed as usize) + 1) % nodes_vec.len()];
        (origin, target)
    };
    events.send(SpawnGhostFleetEvent {
        origin_node: origin,
        bizarre_order: generate_bizarre_order(seed, origin, target),
    });
    state.spawn_timer = SPAWN_INTERVAL_TICKS;
}

/// Spawn consumer: each event lifts one automated [`GhostFleet`]
/// carrying the event's bizarre order, chronicled (first spawn is
/// Major; the component/ledger are the ongoing record).
pub fn spawn_ghost_fleet_system(
    mut commands: Commands,
    mut events: EventReader<SpawnGhostFleetEvent>,
    ledger: Option<ResMut<PhantomState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let mut ledger = ledger;
    for event in events.read() {
        let seed = ledger.as_ref().map_or(0, |l| l.roll_counter);
        commands.spawn((
            Fleet { is_automated: true },
            event.bizarre_order.clone(),
            GhostFleet {
                origin: event.origin_node,
                fuel: GHOST_FLEET_FUEL_TICKS,
                order_seed: seed,
            },
        ));
        if let Some(state) = ledger.as_mut() {
            state.spawned += 1;
            if !state.chronicled_first_spawn {
                state.chronicled_first_spawn = true;
                if let Some(events_out) = chronicle.as_mut() {
                    events_out.send(AddChronicleEvent {
                        text: FIRST_GHOST_FLEET_TEXT.to_string(),
                        importance: EventImportance::Major,
                    });
                }
            }
        }
    }
}

/// Fuel burn: ghost fleets lose one fuel per tick and disband at
/// zero (spec REFACTOR cleanup lane -- neglect is temporary chaos).
pub fn ghost_fleet_lifecycle_system(
    mut commands: Commands,
    ledger: Option<ResMut<PhantomState>>,
    mut fleets: Query<(Entity, &mut GhostFleet)>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let mut ledger = ledger;
    let live = fleets.iter().count();
    if let Some(state) = ledger.as_mut() {
        state.peak_ghost_fleets = state.peak_ghost_fleets.max(live);
    }
    for (entity, mut ghost) in fleets.iter_mut() {
        ghost.fuel = ghost.fuel.saturating_sub(1);
        if ghost.fuel == 0 {
            commands.entity(entity).despawn();
            if let Some(state) = ledger.as_mut() {
                state.expired += 1;
            }
            if let Some(events_out) = chronicle.as_mut() {
                events_out.send(AddChronicleEvent {
                    text: GHOST_FLEET_EXPIRED_TEXT.to_string(),
                    importance: EventImportance::Standard,
                });
            }
        }
    }
}

/// Player defragmentation as a system (manual trigger lane; the
/// headless action is [`defragment_empire`]). One pass lowers
/// buildup by [`DEFRAG_AMOUNT`], floored at zero.
pub fn defragment_automation_system(
    mut state: ResMut<EmpireAutomationState>,
    ledger: Option<ResMut<PhantomState>>,
) {
    state.scrapcode_buildup = (state.scrapcode_buildup - DEFRAG_AMOUNT).max(0.0);
    if let Some(mut ledger) = ledger {
        ledger.defragmentations += 1;
    }
}

// ---- World-level actions / census (headless + tests) ----

/// Defragment the empire's automation: lowers buildup by
/// [`DEFRAG_AMOUNT`]. Returns false when there was nothing to clear.
pub fn defragment_empire(world: &mut World) -> bool {
    world.init_resource::<EmpireAutomationState>();
    world.init_resource::<PhantomState>();
    let cleared = {
        let mut state = world.resource_mut::<EmpireAutomationState>();
        if state.scrapcode_buildup <= 0.0 {
            false
        } else {
            state.scrapcode_buildup = (state.scrapcode_buildup - DEFRAG_AMOUNT).max(0.0);
            true
        }
    };
    if cleared {
        world.resource_mut::<PhantomState>().defragmentations += 1;
    }
    cleared
}

/// Set buildup directly (debug / scenario seeding).
pub fn set_scrapcode_buildup(world: &mut World, value: f32) {
    world.init_resource::<EmpireAutomationState>();
    world.resource_mut::<EmpireAutomationState>().scrapcode_buildup = value.max(0.0);
}

/// Force-spawn one ghost fleet now (debug lane), with a bizarre
/// order seeded from the ledger. Returns the fleet entity.
pub fn force_spawn_ghost_fleet(world: &mut World) -> Entity {
    world.init_resource::<PhantomState>();
    let seed = {
        let mut ledger = world.resource_mut::<PhantomState>();
        ledger.roll_counter += 1;
        ledger.spawned += 1;
        ledger.roll_counter
    };
    let order = generate_bizarre_order(seed, Entity::PLACEHOLDER, Entity::PLACEHOLDER);
    world
        .spawn((
            Fleet { is_automated: true },
            order,
            GhostFleet {
                origin: Entity::PLACEHOLDER,
                fuel: GHOST_FLEET_FUEL_TICKS,
                order_seed: seed,
            },
        ))
        .id()
}

/// Scuttle every loose ghost fleet. Returns how many were removed.
pub fn scuttle_all_ghost_fleets(world: &mut World) -> usize {
    let entities: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<GhostFleet>>();
        q.iter(world).collect()
    };
    let n = entities.len();
    for e in entities {
        world.despawn(e);
    }
    if n > 0 {
        world.init_resource::<PhantomState>();
        world.resource_mut::<PhantomState>().scuttled += n as u32;
    }
    n
}

/// Census: (live ghost fleets, buildup, spawned, scuttled, expired).
pub fn ghost_fleet_census(world: &mut World) -> (usize, f32, u32, u32, u32) {
    let live = {
        let mut q = world.query_filtered::<(), With<GhostFleet>>();
        q.iter(world).count()
    };
    let buildup = world
        .get_resource::<EmpireAutomationState>()
        .map_or(0.0, |s| s.scrapcode_buildup);
    let (spawned, scuttled, expired) = world
        .get_resource::<PhantomState>()
        .map_or((0, 0, 0), |s| (s.spawned, s.scuttled, s.expired));
    (live, buildup, spawned, scuttled, expired)
}

/// One-line status label for panels / STATS-adjacent reporting.
#[must_use]
pub fn phantom_subroutine_status_label(world: &mut World) -> String {
    let (live, buildup, spawned, scuttled, expired) = ghost_fleet_census(world);
    format!(
        "ghostfleets={live} buildup={buildup:.1} spawned={spawned} scuttled={scuttled} expired={expired}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, Update};

    fn phantom_app(buildup: f32) -> App {
        let mut app = App::new();
        app.add_event::<SpawnGhostFleetEvent>();
        app.init_resource::<Events<AddChronicleEvent>>();
        app.insert_resource(EmpireAutomationState {
            scrapcode_buildup: buildup,
            spawn_timer: 0.0,
        });
        app.init_resource::<PhantomState>();
        app
    }

    #[test]
    fn test_high_scrapcode_spawns_ghost_fleet() {
        let mut app = phantom_app(150.0);
        app.add_systems(
            Update,
            (check_scrapcode_threshold_system, spawn_ghost_fleet_system).chain(),
        );
        app.update();
        let mut query = app.world_mut().query::<(&Fleet, &FleetOrders)>();
        assert!(
            query.iter(app.world()).any(|(f, _)| f.is_automated),
            "Ghost fleet should have been spawned due to high scrapcode"
        );
        // And it carries the GhostFleet marker, not just automation.
        let mut ghosts = app.world_mut().query::<&GhostFleet>();
        assert_eq!(ghosts.iter(app.world()).count(), 1);
        assert_eq!(app.world().resource::<PhantomState>().spawned, 1);
    }

    #[test]
    fn test_low_scrapcode_does_not_spawn_ghost_fleet() {
        let mut app = phantom_app(50.0);
        app.add_systems(
            Update,
            (check_scrapcode_threshold_system, spawn_ghost_fleet_system).chain(),
        );
        app.update();
        let mut query = app.world_mut().query::<&Fleet>();
        assert_eq!(query.iter(app.world()).count(), 0);
    }

    #[test]
    fn test_defragmentation_reduces_buildup() {
        let mut app = phantom_app(150.0);
        app.add_systems(Update, defragment_automation_system);
        app.update();
        assert_eq!(app.world().resource::<EmpireAutomationState>().scrapcode_buildup, 100.0);
        assert_eq!(app.world().resource::<PhantomState>().defragmentations, 1);
    }

    #[test]
    fn test_integration_with_layer1_scrapcode() {
        let mut app = phantom_app(99.0);
        app.insert_resource(Scrapcode { active: true, severity: 20.0, duration: 10 });
        app.add_systems(Update, check_scrapcode_threshold_system);
        app.update();
        assert_eq!(app.world().resource::<EmpireAutomationState>().scrapcode_buildup, 101.0);
    }

    #[test]
    fn test_spawn_timer_gates_periodic_spawns() {
        let mut app = phantom_app(150.0);
        app.add_systems(
            Update,
            (check_scrapcode_threshold_system, spawn_ghost_fleet_system).chain(),
        );
        app.update();
        app.update();
        // Second immediate tick is inside the 100-tick interval.
        let mut ghosts = app.world_mut().query::<&GhostFleet>();
        assert_eq!(ghosts.iter(app.world()).count(), 1);
    }

    #[test]
    fn test_bizarre_orders_are_deterministic_and_useless() {
        let a = generate_bizarre_order(0, Entity::PLACEHOLDER, Entity::PLACEHOLDER);
        let b = generate_bizarre_order(0, Entity::PLACEHOLDER, Entity::PLACEHOLDER);
        assert_eq!(a, b, "same seed, same nonsense");
        match a {
            FleetOrders::Haul { ref resource_type, amount, .. } => {
                assert_eq!(resource_type, "Dirt");
                assert_eq!(amount, 10_000);
            }
            other => panic!("seed 0 should haul dirt, got {other:?}"),
        }
        // The catalogue varies with the seed and never hauls anything useful.
        let mut kinds = std::collections::HashSet::new();
        for seed in 0..5 {
            kinds.insert(generate_bizarre_order(seed, Entity::PLACEHOLDER, Entity::PLACEHOLDER).describe());
        }
        assert!(kinds.len() >= 3, "catalogue should vary: {kinds:?}");
        for seed in 0..5 {
            if let FleetOrders::Haul { resource_type, .. } =
                generate_bizarre_order(seed, Entity::PLACEHOLDER, Entity::PLACEHOLDER)
            {
                assert!(
                    ["Dirt", "Empty Crates", "Ballast"].contains(&resource_type.as_str()),
                    "ghost cargo must be useless, got {resource_type}"
                );
            }
        }
    }

    #[test]
    fn test_ghost_fleet_expires_when_fuel_runs_dry() {
        let mut app = phantom_app(0.0);
        app.add_systems(Update, ghost_fleet_lifecycle_system);
        let e = app.world_mut().spawn((Fleet { is_automated: true }, FleetOrders::Idle, GhostFleet { origin: Entity::PLACEHOLDER, fuel: 1, order_seed: 0 })).id();
        app.update();
        assert!(app.world().get::<GhostFleet>(e).is_none(), "dry fleet disbands");
        assert_eq!(app.world().resource::<PhantomState>().expired, 1);
    }

    #[test]
    fn test_automation_buildup_scales_with_fleet_count() {
        let mut app = phantom_app(0.0);
        app.add_systems(Update, automation_buildup_system);
        for _ in 0..10 {
            app.world_mut().spawn(Fleet { is_automated: true });
        }
        app.world_mut().spawn(Fleet { is_automated: false });
        app.update();
        let buildup = app.world().resource::<EmpireAutomationState>().scrapcode_buildup;
        assert!((buildup - 0.2).abs() < 0.001, "10 automated fleets -> 0.2, got {buildup}");
    }

    #[test]
    fn test_defragment_empire_and_scuttle_world_actions() {
        let mut world = World::new();
        set_scrapcode_buildup(&mut world, 120.0);
        assert!(defragment_empire(&mut world));
        assert_eq!(world.resource::<EmpireAutomationState>().scrapcode_buildup, 70.0);
        let _a = force_spawn_ghost_fleet(&mut world);
        let _b = force_spawn_ghost_fleet(&mut world);
        let (live, _, spawned, _, _) = ghost_fleet_census(&mut world);
        assert_eq!((live, spawned), (2, 2));
        assert_eq!(scuttle_all_ghost_fleets(&mut world), 2);
        let (live, _, _, scuttled, _) = ghost_fleet_census(&mut world);
        assert_eq!((live, scuttled), (0, 2));
        // Defrag on an empty ledger is a no-op, not a negative.
        set_scrapcode_buildup(&mut world, 0.0);
        assert!(!defragment_empire(&mut world));
    }

    #[test]
    fn test_over_threshold_boundary() {
        assert!(!over_threshold(100.0));
        assert!(over_threshold(100.1));
        assert!(!over_threshold(0.0));
    }

    #[test]
    fn test_ip_guard_no_borrowed_franchise_terms() {
        // Concept-only: public strings must not name borrowed IP.
        let banned = ["warhammer", "adeptus", "machine spirit", "star trek", "star wars", "borg", "imperium"];
        let texts = [FIRST_GHOST_FLEET_TEXT, GHOST_FLEET_EXPIRED_TEXT];
        for text in texts {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "public text must not contain {term}: {text}");
            }
        }
        for seed in 0..5 {
            let d = generate_bizarre_order(seed, Entity::PLACEHOLDER, Entity::PLACEHOLDER).describe().to_lowercase();
            for term in banned {
                assert!(!d.contains(term), "order text must not contain {term}");
            }
        }
    }
}
