//! Spec 463 RED tests, adapted to real codebase types (see the
//! parent module's adaptation notes). Written first; they failed
//! before the implementation existed.

use super::*;
use bevy_ecs::system::RunSystemOnce;

fn world_with() -> World {
    let mut world = World::new();
    world.init_resource::<BioTransitNutrients>();
    world.init_resource::<BioTransitState>();
    world.init_resource::<Events<BioTransitEvent>>();
    world.init_resource::<ColonyResources>();
    world
}

// Spec §3 test 1, adapted: §5 nutrient rule — training consumes
// staged nutrients instead of growing passively.
#[test]
fn test_network_training() {
    let mut world = world_with();
    let network_entity = world
        .spawn(FungalNetwork::new(vec![GridPosition { x: 0, y: 0 }]))
        .id();
    world.resource_mut::<BioTransitNutrients>().pending = 5.0;
    world.run_system_once(train_network_system).unwrap();
    let network = world.get::<FungalNetwork>(network_entity).unwrap();
    assert!(network.throughput > 0.0, "throughput trains up when fed");
    assert_eq!(network.nutrients_fed, 5.0);
    // Nutrients are consumed, not conjured again next run.
    world.run_system_once(train_network_system).unwrap();
    let network = world.get::<FungalNetwork>(network_entity).unwrap();
    assert_eq!(network.throughput, 5.0);
}

#[test]
fn test_network_training_from_colony_paste() {
    let mut world = world_with();
    let mut colony = ColonyResources::default();
    colony.add_resource(&ResourceType::NutrientPaste, 2.0);
    world.insert_resource(colony);
    let e = world
        .spawn(FungalNetwork::new(vec![GridPosition { x: 0, y: 0 }]))
        .id();
    world.run_system_once(train_network_system).unwrap();
    assert_eq!(world.get::<FungalNetwork>(e).unwrap().throughput, 1.0);
    let colony = world.get_resource::<ColonyResources>().unwrap();
    assert_eq!(colony.get_amount(ResourceType::NutrientPaste), 1.0);
}

// Spec §3 test 2, near-verbatim.
#[test]
fn test_disease_transmission() {
    let mut world = world_with();
    let network_entity = world
        .spawn(FungalNetwork {
            throughput: 10.0,
            connected_nodes: vec![
                GridPosition { x: 0, y: 0 },
                GridPosition { x: 10, y: 10 },
            ],
            is_diseased: false,
            nutrients_fed: 0.0,
            total_transferred: 0,
        })
        .id();
    world.spawn((Pathogen, GridPosition { x: 0, y: 0 }));
    world.run_system_once(disease_transmission_system).unwrap();
    world.flush();
    let network = world.get::<FungalNetwork>(network_entity).unwrap();
    assert!(network.is_diseased);
    let mut query = world.query::<(&Pathogen, &GridPosition)>();
    assert!(
        query
            .iter(&world)
            .any(|(_, pos)| pos.x == 10 && pos.y == 10),
        "pathogen transmitted to node B"
    );
    // §7 guard: re-running must not duplicate pathogens.
    let before = query.iter(&world).count();
    world.run_system_once(disease_transmission_system).unwrap();
    world.flush();
    let mut query2 = world.query::<(&Pathogen, &GridPosition)>();
    assert_eq!(query2.iter(&world).count(), before);
}

#[test]
fn test_disease_marks_mycelial_node_contaminated() {
    let mut world = world_with();
    world.spawn(FungalNetwork {
        throughput: 10.0,
        connected_nodes: vec![GridPosition { x: 0, y: 0 }, GridPosition { x: 10, y: 10 }],
        is_diseased: false,
        nutrients_fed: 0.0,
        total_transferred: 0,
    });
    let node = world
        .spawn((MycelialNode::connected(), GridPosition { x: 10, y: 10 }))
        .id();
    world.spawn((Pathogen, GridPosition { x: 0, y: 0 }));
    world.run_system_once(disease_transmission_system).unwrap();
    assert!(world.get::<MycelialNode>(node).unwrap().is_contaminated);
}

#[test]
fn test_conveyor_moves_stock_up_to_throughput() {
    let mut world = world_with();
    world.spawn(FungalNetwork {
        throughput: 10.0,
        connected_nodes: vec![GridPosition { x: 0, y: 0 }, GridPosition { x: 10, y: 10 }],
        is_diseased: false,
        nutrients_fed: 0.0,
        total_transferred: 0,
    });
    let source = world
        .spawn((
            GridPosition { x: 0, y: 0 },
            Inventory { items: vec![(ResourceType::Stone, 100)], capacity: 1000 },
        ))
        .id();
    let dest = world
        .spawn((
            GridPosition { x: 10, y: 10 },
            Inventory { items: vec![], capacity: 1000 },
        ))
        .id();
    world.run_system_once(fungal_conveyor_system).unwrap();
    assert_eq!(world.get::<Inventory>(source).unwrap().get_amount(&ResourceType::Stone), 90);
    assert_eq!(world.get::<Inventory>(dest).unwrap().get_amount(&ResourceType::Stone), 10);
    assert_eq!(world.get_resource::<BioTransitState>().unwrap().total_transferred, 10);
}

#[test]
fn test_untrained_network_conveys_nothing() {
    let mut world = world_with();
    world.spawn(FungalNetwork::new(vec![
        GridPosition { x: 0, y: 0 },
        GridPosition { x: 10, y: 10 },
    ]));
    let source = world
        .spawn((
            GridPosition { x: 0, y: 0 },
            Inventory { items: vec![(ResourceType::Stone, 100)], capacity: 1000 },
        ))
        .id();
    world.run_system_once(fungal_conveyor_system).unwrap();
    assert_eq!(world.get::<Inventory>(source).unwrap().get_amount(&ResourceType::Stone), 100);
}

#[test]
fn test_transit_event_clamped_by_throughput() {
    let mut world = world_with();
    world.spawn(FungalNetwork {
        throughput: 5.0,
        connected_nodes: vec![GridPosition { x: 0, y: 0 }, GridPosition { x: 10, y: 10 }],
        is_diseased: false,
        nutrients_fed: 0.0,
        total_transferred: 0,
    });
    let source = world
        .spawn((
            GridPosition { x: 0, y: 0 },
            Inventory { items: vec![(ResourceType::Stone, 100)], capacity: 1000 },
        ))
        .id();
    let dest = world
        .spawn((
            GridPosition { x: 10, y: 10 },
            Inventory { items: vec![], capacity: 1000 },
        ))
        .id();
    world
        .resource_mut::<Events<BioTransitEvent>>()
        .send(BioTransitEvent {
            source: GridPosition { x: 0, y: 0 },
            destination: GridPosition { x: 10, y: 10 },
            resource: ResourceType::Stone,
            amount: 50,
        });
    world.run_system_once(biological_transit_system).unwrap();
    assert_eq!(world.get::<Inventory>(dest).unwrap().get_amount(&ResourceType::Stone), 5);
    assert_eq!(world.get::<Inventory>(source).unwrap().get_amount(&ResourceType::Stone), 95);
}

#[test]
fn test_prune_node_severs_and_costs_throughput() {
    let mut network = FungalNetwork {
        throughput: 10.0,
        connected_nodes: vec![GridPosition { x: 0, y: 0 }, GridPosition { x: 10, y: 10 }],
        is_diseased: false,
        nutrients_fed: 0.0,
        total_transferred: 0,
    };
    assert!(network.prune_node(&GridPosition { x: 10, y: 10 }));
    assert_eq!(network.connected_nodes.len(), 1);
    assert!((network.throughput - 8.0).abs() < f32::EPSILON);
    assert!(!network.prune_node(&GridPosition { x: 99, y: 99 }));
}

#[test]
fn test_ip_guard_no_lifted_terms() {
    let banned = [
        "tyranid", "zerg", "flood", "halo", "starcraft", "warhammer",
        "xenomorph", "thing", "cordyceps", "last of us",
    ];
    for s in biological_transit_public_strings() {
        let lower = s.to_lowercase();
        for term in banned {
            assert!(!lower.contains(term), "public string lifts IP term {term}: {s}");
        }
    }
}
