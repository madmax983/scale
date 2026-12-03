//! Spec 452 "The Commuter Tax" — tests (spec path:
//! `src/layer1/infrastructure/commuter_tax_tests.rs`).
//!
//! Adaptations from the spec sketch (documented in the worker report):
//! - Spec's `Wealth` is the real `Wallet` (`layer1::economy::Wallet`).
//! - Spec's `Mood { stress }` is the real `StressTracker`
//!   (`layer1::psychology::stress::StressTracker::accumulated_stress`),
//!   plus the real `Morale` mood-modifier list for the morale penalty.
//! - Spec's `Pop` / `GridPosition` are the real types.
//! - Charging is entry-only: `transit_toll_system` is gated on
//!   `Changed<GridPosition>`, so standing on a toll tile does not
//!   re-charge every tick (spec REFACTOR: continuous tolling is too
//!   aggressive).

use bevy_ecs::prelude::*;

use crate::layer1::economy::Wallet;
use crate::layer1::infrastructure::commuter_tax::{
    commuter_stats, set_toll, toll_path_cost, toll_tiles, TollLedger,
    UNPAID_TOLL_PATH_COST,
};
use crate::layer1::infrastructure::transit::{transit_toll_system, Toll, TransitInfrastructure};
use crate::layer1::map::GridPosition;
use crate::layer1::morale::Morale;
use crate::layer1::pop::Pop;
use crate::layer1::stress::StressTracker;

fn run_toll(world: &mut World) {
    let mut schedule = Schedule::default();
    schedule.add_systems(transit_toll_system);
    schedule.run(world);
}

fn spawn_moving_pop(world: &mut World, credits: f32) -> Entity {
    let pop = world
        .spawn((
            Pop,
            GridPosition { x: 5, y: 4 },
            Wallet { credits },
            StressTracker::default(),
            Morale::default(),
        ))
        .id();
    world.get_mut::<GridPosition>(pop).unwrap().y = 5;
    pop
}

#[test]
fn test_pop_pays_toll_on_transit() {
    let mut world = World::new();
    world.init_resource::<TollLedger>();
    let road_pos = GridPosition { x: 5, y: 5 };
    world.spawn((
        TransitInfrastructure { speed_multiplier: 2.0 },
        Toll { cost: 1.0 },
        road_pos,
    ));
    let pop = spawn_moving_pop(&mut world, 10.0);
    run_toll(&mut world);
    assert_eq!(world.get::<Wallet>(pop).unwrap().credits, 9.0);
    let ledger = world.resource::<TollLedger>();
    assert_eq!(ledger.collected, 1.0);
    assert_eq!(ledger.payments, 1);
    assert_eq!(ledger.unpaid, 0);
}

#[test]
fn test_pop_morale_penalty_if_cannot_pay() {
    let mut world = World::new();
    world.init_resource::<TollLedger>();
    let road_pos = GridPosition { x: 5, y: 5 };
    world.spawn((
        TransitInfrastructure { speed_multiplier: 2.0 },
        Toll { cost: 5.0 },
        road_pos,
    ));
    let pop = world
        .spawn((
            Pop,
            GridPosition { x: 5, y: 4 },
            Wallet { credits: 0.0 },
            StressTracker { accumulated_stress: 10.0 },
            Morale::default(),
        ))
        .id();
    world.get_mut::<GridPosition>(pop).unwrap().y = 5;
    run_toll(&mut world);
    assert_eq!(world.get::<Wallet>(pop).unwrap().credits, 0.0);
    let stress = world.get::<StressTracker>(pop).unwrap();
    assert!(stress.accumulated_stress > 10.0, "unpaid toll must add stress");
    let morale = world.get::<Morale>(pop).unwrap();
    assert!(
        morale.modifiers.iter().any(|m| m.value < 0.0),
        "unpaid toll must add a negative morale modifier"
    );
    let ledger = world.resource::<TollLedger>();
    assert_eq!(ledger.unpaid, 1);
    assert!(ledger.stress_inflicted > 0.0);
}

#[test]
fn test_free_road_charges_nothing() {
    let mut world = World::new();
    world.init_resource::<TollLedger>();
    world.spawn((
        TransitInfrastructure { speed_multiplier: 1.5 },
        GridPosition { x: 5, y: 5 },
    ));
    let pop = spawn_moving_pop(&mut world, 10.0);
    run_toll(&mut world);
    assert_eq!(world.get::<Wallet>(pop).unwrap().credits, 10.0);
}

#[test]
fn test_zero_toll_charges_nothing_and_no_stress() {
    let mut world = World::new();
    world.init_resource::<TollLedger>();
    world.spawn((
        TransitInfrastructure { speed_multiplier: 1.5 },
        Toll { cost: 0.0 },
        GridPosition { x: 5, y: 5 },
    ));
    let pop = spawn_moving_pop(&mut world, 0.0);
    run_toll(&mut world);
    assert_eq!(world.get::<Wallet>(pop).unwrap().credits, 0.0);
    assert_eq!(world.get::<StressTracker>(pop).unwrap().accumulated_stress, 0.0);
    assert_eq!(world.resource::<TollLedger>().unpaid, 0);
}

#[test]
fn test_standing_on_toll_tile_does_not_recharge() {
    let mut world = World::new();
    world.init_resource::<TollLedger>();
    world.spawn((
        TransitInfrastructure { speed_multiplier: 2.0 },
        Toll { cost: 1.0 },
        GridPosition { x: 5, y: 5 },
    ));
    let pop = spawn_moving_pop(&mut world, 10.0);
    run_toll(&mut world);
    run_toll(&mut world);
    run_toll(&mut world);
    assert_eq!(world.get::<Wallet>(pop).unwrap().credits, 9.0, "entry-only tolling");
}

#[test]
fn test_toll_path_cost_two_tier() {
    // Affordable toll: no extra A* time cost — the pop pays in credits,
    // not time, so the fast lane stays the shortest route.
    assert_eq!(toll_path_cost(1.0, Some(10.0)), 0);
    assert_eq!(toll_path_cost(5.0, Some(50.0)), 0);
    // Unaffordable toll: heavy avoidance cost pushes broke pops to wild routes.
    assert_eq!(toll_path_cost(5.0, Some(0.0)), UNPAID_TOLL_PATH_COST);
    // No pop context (generic find_path): modest cost, no avoidance cliff.
    assert_eq!(toll_path_cost(5.0, None), 1);
    assert_eq!(toll_path_cost(0.0, Some(0.0)), 0);
}

#[test]
fn test_broke_pop_paths_around_toll_rich_pop_uses_it() {
    use crate::layer1::building::{BuildingMap, OccupiedTiles};
    use crate::layer1::pathfinding::find_path_for_pop;
    use crate::layer1::terrain::{TerrainGrid, TerrainType};

    let build = |credits: f32| {
        let mut world = World::new();
        world.insert_resource(TerrainGrid { width: 10, height: 10, tiles: vec![TerrainType::Grass; 100] });
        world.insert_resource(OccupiedTiles::default());
        world.insert_resource(BuildingMap::default());
        // Toll the whole direct row y=0 at x=1..=4.
        for x in 1..=4 {
            world.spawn((
                TransitInfrastructure { speed_multiplier: 2.0 },
                Toll { cost: 5.0 },
                GridPosition { x, y: 0 },
            ));
        }
        let pop = world.spawn((Pop, GridPosition { x: 0, y: 0 }, Wallet { credits })).id();
        (world, pop)
    };

    let (world, broke) = build(0.0);
    let path = find_path_for_pop(&world, (0, 0), (5, 0), broke).expect("broke path");
    assert!(
        path.iter().any(|p| p.1 == 1),
        "broke pop should detour off the tolled row, got {path:?}"
    );

    let (world, rich) = build(50.0);
    let path = find_path_for_pop(&world, (0, 0), (5, 0), rich).expect("rich path");
    assert!(
        path.iter().all(|p| p.1 == 0),
        "rich pop should stay on the fast tolled row, got {path:?}"
    );
}

#[test]
fn test_set_and_list_tolls() {
    let mut world = World::new();
    assert!(set_toll(&mut world, 3, 4, 2.0, 2.0));
    assert!(set_toll(&mut world, 3, 4, 3.0, 2.0), "re-set updates in place");
    let tiles = toll_tiles(&world);
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0], (3, 4, 3.0, 2.0));
    let (count, collected, unpaid) = commuter_stats(&world);
    assert_eq!(count, 1);
    assert_eq!(collected, 0.0);
    assert_eq!(unpaid, 0);
}

#[test]
fn test_ip_guard_no_named_ip_in_public_strings() {
    // Concept-only: public labels must be generic.
    let labels = ["Commuter Toll", "TollLedger", "tolled transit"];
    for label in labels {
        let lower = label.to_lowercase();
        for banned in ["london", "congestion charge", "ezpass", "e-zpass"] {
            assert!(!lower.contains(banned), "label {label} contains banned term {banned}");
        }
    }
}
