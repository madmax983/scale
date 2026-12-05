//! Subterranean Mycelial Network (Spec 457).
//!
//! A biological transit system beneath the colony: trained fungal nodes
//! move raw resources between connected stockpile nodes instantly, with
//! no haulers and no tubes. The same connectivity is the risk — a
//! disease-carrying connected node exposes every other connected node.
//!
//! Grounding notes (spec §7): the spec sketch's `Inventory` /
//! `DiseaseCarrier` / `ContagionEvent` did not exist in that shape.
//! This module adapts to the real codebase:
//! * node inventories are the real
//!   [`crate::layer1::crafting::byproducts::Inventory`] (integer
//!   `(ResourceType, u32)` stacks with `get_amount`/`add`/`remove`);
//! * there is no `src/layer1/contagion.rs` file — `src/layer1/contagion/`
//!   is the hive-mind module and carries no disease types, so
//!   [`DiseaseCarrier`] / [`ContagionEvent`] are defined here, aligned
//!   with this module's pre-existing [`ContaminationEvent`] leg (a
//!   carrier-driven spread also marks its targets `is_contaminated`);
//! * the pre-existing ground-item pickup leg of
//!   [`mycelial_transport_system`] (items resting on network tiles flow
//!   into `ColonyResources`) is preserved unchanged — the new
//!   node-to-node [`MycelialTransportEvent`] leg shares the same system
//!   rather than duplicating it.

use crate::layer1::crafting::byproducts::Inventory;
use crate::layer1::map::GridPosition;
use crate::layer1::resources::{ColonyResources, ResourceItem, ResourceType};
use bevy_ecs::prelude::*;
use std::collections::HashSet;

/// One trained fungal node in the subterranean network.
///
/// `connected` is the Spec 457 leg: only connected nodes transport or
/// infect. `is_contaminated` is the pre-existing contamination flag,
/// driven by [`ContaminationEvent`] and now also by carrier spread.
#[derive(Component, Debug, Clone)]
pub struct MycelialNode {
    /// Whether this node is currently linked into the network.
    pub connected: bool,
    /// Whether contamination has reached this node.
    pub is_contaminated: bool,
}

impl MycelialNode {
    /// A fresh, connected, clean node.
    #[must_use]
    pub fn connected() -> Self {
        Self {
            connected: true,
            is_contaminated: false,
        }
    }
}

/// Marker: this node carries a pathogen into the network (Spec 457).
#[derive(Component, Debug, Clone)]
pub struct DiseaseCarrier {
    /// Original strain label for the carried pathogen.
    pub pathogen_id: String,
}

/// Event fired when the network attempts to spread a pathogen to a
/// connected node (Spec 457). Defined here because no equivalent event
/// exists in `src/layer1/contagion/` (see module docs).
#[derive(Event, Debug, Clone)]
pub struct ContagionEvent {
    /// The node entity exposed to the pathogen.
    pub target: Entity,
    /// The pathogen strain being spread.
    pub pathogen_id: String,
}

/// Marker (Spec 457 §5 REFACTOR leg): a filter grown over this node.
/// Filtered nodes never receive pathogens from the network.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct MycelialFilter;

/// Instant node-to-node transfer request (Spec 457). Both nodes must be
/// connected; the transfer is clamped to what the source actually holds.
#[derive(Event, Debug, Clone)]
pub struct MycelialTransportEvent {
    /// Node entity to draw the resource from.
    pub source: Entity,
    /// Node entity to deliver the resource to.
    pub destination: Entity,
    /// Resource to move.
    pub resource: ResourceType,
    /// Maximum amount to move.
    pub amount: u32,
}

#[derive(Resource, Default)]
pub struct MycelialNetwork {
    pub nodes: HashSet<GridPosition>,
}

#[derive(Event, Debug, Clone)]
pub struct ContaminationEvent {
    pub source: GridPosition,
}

/// Public-facing strings for this module, for the IP-guard test.
#[must_use]
pub fn mycelial_public_strings() -> Vec<String> {
    vec![
        "The subterranean mycelial network stirs beneath the colony.".to_string(),
        "A mycelial node links into the network.".to_string(),
        "The network carries the blight to a connected node.".to_string(),
    ]
}

/// Census for headless STATS / the `mycelial` panel:
/// (nodes, connected, contaminated, stored_total).
#[must_use]
pub fn mycelial_stats(world: &mut World) -> (u32, u32, u32, u32) {
    let (mut nodes, mut connected, mut contaminated, mut stored) = (0u32, 0u32, 0u32, 0u32);
    let mut query = world.query::<(&MycelialNode, Option<&Inventory>)>();
    for (node, inventory) in query.iter(world) {
        nodes += 1;
        if node.connected {
            connected += 1;
        }
        if node.is_contaminated {
            contaminated += 1;
        }
        if let Some(inventory) = inventory {
            stored += inventory.total_amount();
        }
    }
    (nodes, connected, contaminated, stored)
}

#[allow(clippy::type_complexity, clippy::cast_sign_loss)]
pub fn mycelial_transport_system(
    network: Res<MycelialNetwork>,
    mut resources: ResMut<ColonyResources>,
    mut transport_events: EventReader<MycelialTransportEvent>,
    items: Query<(Entity, &GridPosition, &ResourceItem)>,
    mut node_inventories: Query<(&MycelialNode, &mut Inventory)>,
    mut commands: Commands,
) {
    // Spec 457 leg: instant transfer between two connected nodes.
    // `get_many_mut` is required — the transfer borrows both node
    // inventories simultaneously (spec §7).
    for event in transport_events.read() {
        if event.source == event.destination {
            continue;
        }
        if let Ok([(source_node, mut source_inv), (_dest_node, mut dest_inv)]) =
            node_inventories.get_many_mut([event.source, event.destination])
        {
            // Re-check connectivity from the destination borrow: both
            // flags must be set or nothing moves.
            let dest_connected = _dest_node.connected;
            if source_node.connected && dest_connected {
                let removed = source_inv.remove(&event.resource, event.amount);
                if removed > 0 {
                    dest_inv.add(event.resource, removed);
                }
            }
        }
    }

    // Pre-existing leg: ground items resting on network tiles flow
    // into the colony stockpile.
    if network.nodes.is_empty() {
        return;
    }

    let mut consumed_items = Vec::new();
    for (entity, pos, item) in &items {
        if network.nodes.contains(pos) {
            consumed_items.push((entity, item.resource_type, item.amount));
        }
    }

    for (entity, res_type, amount) in consumed_items {
        resources.add_resource(&res_type, amount);
        commands.entity(entity).despawn();
    }
}

pub fn mycelial_upkeep_system(
    network: Res<MycelialNetwork>,
    mut resources: ResMut<ColonyResources>,
    mut nodes: Query<&mut MycelialNode>,
) {
    if network.nodes.is_empty() {
        return;
    }
    let cost = network.nodes.len() as f32 * 0.1;

    if resources.get_amount(ResourceType::Waste) >= cost {
        resources.consume(ResourceType::Waste, cost);
    } else if resources.get_amount(ResourceType::Food) >= cost {
        resources.consume(ResourceType::Food, cost);
    } else {
        // Spec 457 §5 REFACTOR leg (nutrient training): upkeep failed,
        // so trained nodes lose their connection until re-fed.
        for mut node in &mut nodes {
            node.connected = false;
        }
    }
}

#[allow(clippy::type_complexity)]
pub fn mycelial_contamination_system(
    network: Res<MycelialNetwork>,
    mut contamination_events: EventReader<ContaminationEvent>,
    mut contagion_events: EventWriter<ContagionEvent>,
    mut nodes: Query<(
        Entity,
        &GridPosition,
        &mut MycelialNode,
        Option<&DiseaseCarrier>,
        Option<&MycelialFilter>,
    )>,
) {
    // Pre-existing leg: a contamination event sourced on a network tile
    // contaminates every node.
    let mut infected = false;
    for event in contamination_events.read() {
        if network.nodes.contains(&event.source) {
            infected = true;
            break;
        }
    }
    if infected {
        for (_, _, mut node, _, _) in &mut nodes {
            node.is_contaminated = true;
        }
    }

    // Spec 457 leg: pathogens carried by connected nodes spread to all
    // other connected, unfiltered, carrier-free nodes.
    let mut pathogens: Vec<String> = Vec::new();
    for (_, _, node, carrier, _) in nodes.iter() {
        if node.connected {
            if let Some(carrier) = carrier {
                if !pathogens.contains(&carrier.pathogen_id) {
                    pathogens.push(carrier.pathogen_id.clone());
                }
            }
        }
    }
    if pathogens.is_empty() {
        return;
    }
    let pathogen = pathogens[0].clone();
    for (entity, _, mut node, carrier, filter) in &mut nodes {
        if node.connected && carrier.is_none() && filter.is_none() {
            node.is_contaminated = true;
            contagion_events.send(ContagionEvent {
                target: entity,
                pathogen_id: pathogen.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;
    use bevy_ecs::system::RunSystemOnce;

    fn setup_app() -> App {
        let mut app = App::new();
        app.init_resource::<ColonyResources>();
        app.init_resource::<MycelialNetwork>();
        app.add_event::<ContaminationEvent>();
        app.add_event::<ContagionEvent>();
        app.add_event::<MycelialTransportEvent>();
        app
    }

    #[test]
    fn test_mycelial_network_transports_resources() {
        let mut app = setup_app();

        let mut network = MycelialNetwork::default();
        network.nodes.insert(GridPosition { x: 0, y: 0 });
        app.insert_resource(network);

        app.world_mut().spawn((
            GridPosition { x: 0, y: 0 },
            ResourceItem {
                resource_type: ResourceType::Ore,
                amount: 10.0,
            },
        ));

        app.world_mut()
            .run_system_once(mycelial_transport_system)
            .unwrap();

        let resources = app.world().get_resource::<ColonyResources>().unwrap();
        assert_eq!(resources.get_amount(ResourceType::Ore), 10.0);
    }

    #[test]
    fn test_mycelial_network_upkeep() {
        let mut app = setup_app();
        let mut resources = ColonyResources {
            max_waste: 100.0,
            ..Default::default()
        };
        resources.add_resource(&ResourceType::Waste, 10.0);
        app.insert_resource(resources);

        let mut network = MycelialNetwork::default();
        network.nodes.insert(GridPosition { x: 0, y: 0 });
        network.nodes.insert(GridPosition { x: 1, y: 0 });
        app.insert_resource(network);

        app.world_mut()
            .run_system_once(mycelial_upkeep_system)
            .unwrap();

        let res = app.world().get_resource::<ColonyResources>().unwrap();
        assert!((res.get_amount(ResourceType::Waste) - 9.8).abs() < f32::EPSILON);
    }

    #[test]
    fn test_mycelial_network_spreads_disease() {
        let mut app = setup_app();

        let mut network = MycelialNetwork::default();
        network.nodes.insert(GridPosition { x: 0, y: 0 });
        network.nodes.insert(GridPosition { x: 5, y: 5 });
        app.insert_resource(network);

        let node1 = app
            .world_mut()
            .spawn((
                GridPosition { x: 0, y: 0 },
                MycelialNode {
                    connected: true,
                    is_contaminated: false,
                },
            ))
            .id();
        let node2 = app
            .world_mut()
            .spawn((
                GridPosition { x: 5, y: 5 },
                MycelialNode {
                    connected: true,
                    is_contaminated: false,
                },
            ))
            .id();

        app.world_mut()
            .resource_mut::<Events<ContaminationEvent>>()
            .send(ContaminationEvent {
                source: GridPosition { x: 0, y: 0 },
            });

        app.world_mut()
            .run_system_once(mycelial_contamination_system)
            .unwrap();

        let n1 = app.world().get::<MycelialNode>(node1).unwrap();
        let n2 = app.world().get::<MycelialNode>(node2).unwrap();

        assert!(n1.is_contaminated);
        assert!(n2.is_contaminated);
    }

    // Spec 457 §3 RED test 1, adapted to the real byproducts Inventory
    // (integer stacks, `get_amount(&ResourceType) -> u32`).
    #[test]
    fn test_mycelial_network_transports_resources_instantly() {
        let mut app = setup_app();

        let source_node = app
            .world_mut()
            .spawn((
                MycelialNode::connected(),
                GridPosition { x: 10, y: 10 },
                Inventory {
                    items: vec![(ResourceType::Stone, 100)],
                    capacity: 1000,
                },
            ))
            .id();
        let dest_node = app
            .world_mut()
            .spawn((
                MycelialNode::connected(),
                GridPosition { x: 50, y: 50 },
                Inventory {
                    items: vec![],
                    capacity: 1000,
                },
            ))
            .id();

        app.world_mut().send_event(MycelialTransportEvent {
            source: source_node,
            destination: dest_node,
            resource: ResourceType::Stone,
            amount: 50,
        });
        app.world_mut()
            .run_system_once(mycelial_transport_system)
            .unwrap();

        let source_inv = app.world().get::<Inventory>(source_node).unwrap();
        let dest_inv = app.world().get::<Inventory>(dest_node).unwrap();
        assert_eq!(source_inv.get_amount(&ResourceType::Stone), 50);
        assert_eq!(dest_inv.get_amount(&ResourceType::Stone), 50);
    }

    // Spec 457 §3 RED test 2, adapted: no pre-existing ContagionEvent
    // existed, so the event defined in this module is the alignment.
    #[test]
    fn test_mycelial_network_spreads_disease_via_carrier() {
        let mut app = setup_app();

        let _infected_node = app
            .world_mut()
            .spawn((
                MycelialNode::connected(),
                GridPosition { x: 10, y: 10 },
                DiseaseCarrier {
                    pathogen_id: "blight_strain_a".to_string(),
                },
            ))
            .id();
        let clean_node_1 = app
            .world_mut()
            .spawn((MycelialNode::connected(), GridPosition { x: 20, y: 20 }))
            .id();
        let clean_node_2 = app
            .world_mut()
            .spawn((MycelialNode::connected(), GridPosition { x: 30, y: 30 }))
            .id();

        app.world_mut()
            .run_system_once(mycelial_contamination_system)
            .unwrap();

        let events = app.world().resource::<Events<ContagionEvent>>();
        let mut reader = events.get_cursor();
        let contagion_events: Vec<&ContagionEvent> = reader.read(events).collect();
        assert_eq!(
            contagion_events.len(),
            2,
            "Disease should spread to all connected clean nodes"
        );
        assert!(contagion_events.iter().any(|e| e.target == clean_node_1));
        assert!(contagion_events.iter().any(|e| e.target == clean_node_2));
        // Carrier spread also marks targets contaminated (legacy flag).
        assert!(
            app.world()
                .get::<MycelialNode>(clean_node_1)
                .unwrap()
                .is_contaminated
        );
    }

    // Spec 457 §3 RED test 3, adapted to integer amounts.
    #[test]
    fn test_unconnected_nodes_do_not_transport_or_infect() {
        let mut app = setup_app();

        let source_node = app
            .world_mut()
            .spawn((
                MycelialNode {
                    connected: false,
                    is_contaminated: false,
                },
                GridPosition { x: 10, y: 10 },
                Inventory {
                    items: vec![(ResourceType::Stone, 100)],
                    capacity: 1000,
                },
                DiseaseCarrier {
                    pathogen_id: "blight_strain_a".to_string(),
                },
            ))
            .id();
        let dest_node = app
            .world_mut()
            .spawn((
                MycelialNode::connected(),
                GridPosition { x: 50, y: 50 },
                Inventory {
                    items: vec![],
                    capacity: 1000,
                },
            ))
            .id();

        app.world_mut().send_event(MycelialTransportEvent {
            source: source_node,
            destination: dest_node,
            resource: ResourceType::Stone,
            amount: 50,
        });
        app.world_mut()
            .run_system_once(mycelial_transport_system)
            .unwrap();
        app.world_mut()
            .run_system_once(mycelial_contamination_system)
            .unwrap();

        let dest_inv = app.world().get::<Inventory>(dest_node).unwrap();
        assert_eq!(
            dest_inv.get_amount(&ResourceType::Stone),
            0,
            "Unconnected nodes should not transport"
        );
        let events = app.world().resource::<Events<ContagionEvent>>();
        let mut reader = events.get_cursor();
        assert_eq!(
            reader.read(events).count(),
            0,
            "Unconnected nodes should not spread disease"
        );
    }

    // Spec 457 §5 REFACTOR leg: a filtered node receives no pathogen.
    #[test]
    fn test_filtered_node_does_not_receive_pathogen() {
        let mut app = setup_app();
        app.world_mut().spawn((
            MycelialNode::connected(),
            GridPosition { x: 10, y: 10 },
            DiseaseCarrier {
                pathogen_id: "blight_strain_a".to_string(),
            },
        ));
        let filtered = app
            .world_mut()
            .spawn((
                MycelialNode::connected(),
                GridPosition { x: 20, y: 20 },
                MycelialFilter,
            ))
            .id();
        let clean = app
            .world_mut()
            .spawn((MycelialNode::connected(), GridPosition { x: 30, y: 30 }))
            .id();

        app.world_mut()
            .run_system_once(mycelial_contamination_system)
            .unwrap();

        let events = app.world().resource::<Events<ContagionEvent>>();
        let mut reader = events.get_cursor();
        let targets: Vec<Entity> = reader.read(events).map(|e| e.target).collect();
        assert_eq!(targets, vec![clean]);
        assert!(
            !app.world()
                .get::<MycelialNode>(filtered)
                .unwrap()
                .is_contaminated
        );
    }

    // Spec 457 §5 REFACTOR leg: failed nutrient upkeep disconnects nodes.
    #[test]
    fn test_failed_upkeep_disconnects_nodes() {
        let mut app = setup_app();
        app.insert_resource(ColonyResources::zeroed());
        let mut network = MycelialNetwork::default();
        network.nodes.insert(GridPosition { x: 0, y: 0 });
        app.insert_resource(network);
        let node = app
            .world_mut()
            .spawn((MycelialNode::connected(), GridPosition { x: 0, y: 0 }))
            .id();

        app.world_mut()
            .run_system_once(mycelial_upkeep_system)
            .unwrap();

        assert!(
            !app.world().get::<MycelialNode>(node).unwrap().connected,
            "Unfed nodes should lose their network connection"
        );
    }

    #[test]
    fn test_ip_guard_no_lifted_terms() {
        let banned = [
            "the last of us",
            "cordyceps",
            "clicker",
            "mushroom kingdom",
            "toad",
            "nausicaa",
            "ohmu",
            "warhammer",
            "nurgle",
        ];
        for s in mycelial_public_strings() {
            let lower = s.to_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "public string {s:?} contains {term:?}"
                );
            }
        }
    }
}
