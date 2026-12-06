//! Biological Transit (Spec 463).
//!
//! A living fungal transit network beneath the colony: feed it
//! nutrients and it trains up throughput, acting as a fast,
//! frictionless conveyor for raw resources between connected nodes.
//! The core risk is symmetrical — a pathogen present at any connected
//! node is carried to *every* connected node simultaneously.
//!
//! Dependency note (spec §2): Spec 457 Subterranean Mycelial Network
//! IS implemented in this codebase
//! ([`crate::layer1::logistics::mycelial`]: `MycelialNode` entities,
//! instant node-to-node `MycelialTransportEvent` transfers, carrier
//! spread). Spec 463 is therefore built as its own module per its
//! §4 sketch — a colony-scale [`FungalNetwork`] component holding the
//! connected-node list and trained throughput — rather than blocking
//! on 457, and it interoperates: disease transmission here also marks
//! any 457 `MycelialNode` standing on an infected tile contaminated.
//!
//! Adaptations from the spec sketch (documented per loop protocol):
//! * §5 REFACTOR nutrient mechanics are taken as normative: training
//!   strictly requires nutrients ([`BioTransitNutrients`] fed from
//!   the colony's `NutrientPaste` / `BiologicalWaste` stock, or the
//!   headless `biotransit feed` debug lane) instead of the §4
//!   sketch's passive +1.0/tick growth. The spec's RED training test
//!   is adapted to feed nutrients first.
//! * The spec sketch imports `ResourceType` from
//!   `crate::layer1::item`; the real type lives in
//!   `crate::layer1::resources` (re-exported at
//!   `crate::layer1::map` sibling paths used elsewhere), and node
//!   inventories are the real
//!   [`crate::layer1::crafting::byproducts::Inventory`].
//! * §7 loop guard is implemented: disease transmission checks the
//!   positions that already carry a [`Pathogen`] and never spawns a
//!   duplicate there, so re-running the system is idempotent.
//! * §5 pruning is implemented as [`FungalNetwork::prune_node`]
//!   (headless `biotransit prune <x> <y>`): severing a node cuts
//!   trained throughput by 20%.

use crate::layer1::crafting::byproducts::Inventory;
use crate::layer1::logistics::mycelial::MycelialNode;
use crate::layer1::map::GridPosition;
use crate::layer1::resources::{ColonyResources, ResourceType};
use bevy_ecs::prelude::*;

/// Maximum trained throughput for one network.
pub const MAX_THROUGHPUT: f32 = 100.0;
/// Throughput gained per unit of nutrients consumed.
pub const THROUGHPUT_PER_NUTRIENT: f32 = 1.0;

/// One colony-scale fungal transit network (Spec 463 §4).
#[derive(Component, Debug, Clone)]
pub struct FungalNetwork {
    /// Trained carrying capacity: units moved per transit run.
    pub throughput: f32,
    /// Tiles linked into this network (stockpiles / zones).
    pub connected_nodes: Vec<GridPosition>,
    /// Whether a pathogen has entered the network.
    pub is_diseased: bool,
    /// Total nutrients consumed training this network.
    pub nutrients_fed: f32,
    /// Total resource units this network has conveyed.
    pub total_transferred: u32,
}

impl FungalNetwork {
    /// A fresh, untrained, clean network over `nodes`.
    #[must_use]
    pub fn new(nodes: Vec<GridPosition>) -> Self {
        Self {
            throughput: 0.0,
            connected_nodes: nodes,
            is_diseased: false,
            nutrients_fed: 0.0,
            total_transferred: 0,
        }
    }

    /// Sever one node (Spec §5 pruning): removes it and burns 20% of
    /// trained throughput. Returns true when the node was present.
    pub fn prune_node(&mut self, pos: &GridPosition) -> bool {
        if let Some(idx) = self.connected_nodes.iter().position(|n| n == pos) {
            self.connected_nodes.remove(idx);
            self.throughput *= 0.8;
            true
        } else {
            false
        }
    }
}

/// Marker: a pathogen resting at a tile (Spec 463 §4).
#[derive(Component, Debug)]
pub struct Pathogen;

/// Nutrients staged for training (fed via headless or gameplay).
#[derive(Resource, Default, Debug)]
pub struct BioTransitNutrients {
    /// Nutrient units waiting to be consumed by training.
    pub pending: f32,
}

/// Colony-wide ledger for headless STATS / the `biotransit` panel.
#[derive(Resource, Default, Debug)]
pub struct BioTransitState {
    /// Training runs that consumed nutrients.
    pub trainings: u32,
    /// Individual conveyor transfers performed.
    pub transfers: u32,
    /// Total resource units conveyed.
    pub total_transferred: u32,
    /// Nodes newly infected by network transmission.
    pub infections: u32,
}

/// Explicit transfer request between two connected node tiles.
#[derive(Event, Debug, Clone)]
pub struct BioTransitEvent {
    /// Tile to draw the resource from.
    pub source: GridPosition,
    /// Tile to deliver the resource to.
    pub destination: GridPosition,
    /// Resource to move.
    pub resource: ResourceType,
    /// Maximum amount requested (clamped by throughput and stock).
    pub amount: u32,
}

/// Public-facing strings for this module, for the IP-guard test.
#[must_use]
pub fn biological_transit_public_strings() -> Vec<String> {
    vec![
        "The living transit stirs beneath the colony.".to_string(),
        "The fungal conveyor pulses, frictionless and fast.".to_string(),
        "The network carries the sickness to every linked node.".to_string(),
    ]
}

/// Training (Spec 463 §4, with §5 nutrient rule): consume staged
/// nutrients first, else one unit of colony NutrientPaste /
/// BiologicalWaste per network, converting them into throughput.
pub fn train_network_system(
    mut networks: Query<&mut FungalNetwork>,
    mut nutrients: ResMut<BioTransitNutrients>,
    mut state: ResMut<BioTransitState>,
    mut colony: ResMut<ColonyResources>,
) {
    for mut network in networks.iter_mut() {
        let mut fed: f32 = 0.0;
        if nutrients.pending > 0.0 {
            fed = nutrients.pending;
            nutrients.pending = 0.0;
        } else if colony.get_amount(ResourceType::NutrientPaste) >= 1.0 {
            colony.consume(ResourceType::NutrientPaste, 1.0);
            fed = 1.0;
        } else if colony.get_amount(ResourceType::BiologicalWaste) >= 1.0 {
            colony.consume(ResourceType::BiologicalWaste, 1.0);
            fed = 1.0;
        }
        if fed > 0.0 {
            network.throughput =
                (network.throughput + fed * THROUGHPUT_PER_NUTRIENT).min(MAX_THROUGHPUT);
            network.nutrients_fed += fed;
            state.trainings += 1;
        }
    }
}

/// Disease transmission (Spec 463 §4 + §7): a pathogen at any
/// connected node infects the network and is spawned at every other
/// connected node that does not already carry one. Also marks any
/// Spec 457 `MycelialNode` on an infected tile contaminated.
pub fn disease_transmission_system(
    mut commands: Commands,
    mut networks: Query<&mut FungalNetwork>,
    pathogens: Query<&GridPosition, With<Pathogen>>,
    mut state: ResMut<BioTransitState>,
    mut mycelial_nodes: Query<(&GridPosition, &mut MycelialNode)>,
) {
    let existing: Vec<GridPosition> = pathogens.iter().copied().collect();
    for mut network in networks.iter_mut() {
        if !existing.iter().any(|p| network.connected_nodes.contains(p)) {
            continue;
        }
        network.is_diseased = true;
        for node in network.connected_nodes.clone() {
            if !existing.contains(&node) {
                commands.spawn((Pathogen, node));
                state.infections += 1;
            }
            for (pos, mut mycelial) in mycelial_nodes.iter_mut() {
                if *pos == node {
                    mycelial.is_contaminated = true;
                }
            }
        }
    }
}

/// Event-driven transfer between inventories standing on connected
/// node tiles, clamped to trained throughput (0 throughput = the
/// network conveys nothing).
pub fn biological_transit_system(
    mut events: EventReader<BioTransitEvent>,
    mut networks: Query<&mut FungalNetwork>,
    mut inventories: Query<(&GridPosition, &mut Inventory)>,
    mut state: ResMut<BioTransitState>,
) {
    for event in events.read() {
        if event.source == event.destination {
            continue;
        }
        // Find a network linking both tiles and read its capacity.
        let mut capacity: Option<u32> = None;
        for network in networks.iter() {
            if network.connected_nodes.contains(&event.source)
                && network.connected_nodes.contains(&event.destination)
            {
                capacity = Some(network.throughput.ceil() as u32);
                break;
            }
        }
        let Some(capacity) = capacity else { continue };
        if capacity == 0 {
            continue;
        }
        let want = event.amount.min(capacity);
        // Two-pass mutable transfer (a single query cannot hand out
        // two &mut Inventories at once):
        let mut moved = 0u32;
        // Pass 1: remove from source.
        for (pos, mut inv) in inventories.iter_mut() {
            if *pos == event.source {
                moved = inv.remove(&event.resource, want);
                break;
            }
        }
        if moved == 0 {
            continue;
        }
        // Pass 2: add to destination; refund on failure is impossible
        // (Inventory::add never fails), so delivery always lands.
        for (pos, mut inv) in inventories.iter_mut() {
            if *pos == event.destination {
                inv.add(event.resource, moved);
                break;
            }
        }
        for mut network in networks.iter_mut() {
            if network.connected_nodes.contains(&event.source)
                && network.connected_nodes.contains(&event.destination)
            {
                network.total_transferred += moved;
                break;
            }
        }
        state.transfers += 1;
        state.total_transferred += moved;
    }
}

/// Automatic conveyor leg: each run, every trained network moves up
/// to `throughput` units of the first stocked resource from its
/// first stocked node tile to its last node tile. This is the
/// frictionless-hauler replacement in live play.
pub fn fungal_conveyor_system(
    mut networks: Query<&mut FungalNetwork>,
    mut inventories: Query<(&GridPosition, &mut Inventory)>,
    mut state: ResMut<BioTransitState>,
) {
    // Snapshot plans first (immutable pass), then apply (mutable).
    let mut plans: Vec<(GridPosition, GridPosition, ResourceType, u32)> = Vec::new();
    for network in networks.iter() {
        if network.throughput < 1.0 || network.connected_nodes.len() < 2 {
            continue;
        }
        let capacity = network.throughput.floor() as u32;
        for source_pos in &network.connected_nodes {
            let mut found: Option<(ResourceType, u32)> = None;
            for (pos, inv) in inventories.iter() {
                if pos == source_pos {
                    if let Some((res, amt)) = inv.items.iter().find(|(_, a)| *a > 0) {
                        found = Some((*res, (*amt).min(capacity)));
                    }
                    break;
                }
            }
            if let Some((resource, amount)) = found {
                if let Some(dest_pos) = network
                    .connected_nodes
                    .iter()
                    .rev()
                    .find(|p| *p != source_pos)
                {
                    plans.push((*source_pos, *dest_pos, resource, amount));
                }
                break;
            }
        }
    }
    for (source, destination, resource, amount) in plans {
        let mut moved = 0u32;
        for (pos, mut inv) in inventories.iter_mut() {
            if *pos == source {
                moved = inv.remove(&resource, amount);
                break;
            }
        }
        if moved == 0 {
            continue;
        }
        for (pos, mut inv) in inventories.iter_mut() {
            if *pos == destination {
                inv.add(resource, moved);
                break;
            }
        }
        for mut network in networks.iter_mut() {
            if network.connected_nodes.contains(&source)
                && network.connected_nodes.contains(&destination)
            {
                network.total_transferred += moved;
                break;
            }
        }
        state.transfers += 1;
        state.total_transferred += moved;
    }
}

/// Census for headless STATS / the `biotransit` panel:
/// (networks, nodes, throughput, diseased, transferred, pathogens).
#[must_use]
pub fn biological_transit_stats(
    world: &mut World,
) -> (u32, u32, f32, u32, u32, u32) {
    let (mut networks, mut nodes, mut throughput, mut diseased) =
        (0u32, 0u32, 0.0f32, 0u32);
    let mut query = world.query::<&FungalNetwork>();
    for network in query.iter(world) {
        networks += 1;
        nodes += network.connected_nodes.len() as u32;
        throughput += network.throughput;
        if network.is_diseased {
            diseased += 1;
        }
    }
    let transferred = world
        .get_resource::<BioTransitState>()
        .map_or(0, |s| s.total_transferred);
    let mut pathogen_query = world.query::<&Pathogen>();
    let pathogens = pathogen_query.iter(world).count() as u32;
    (networks, nodes, throughput, diseased, transferred, pathogens)
}

#[cfg(test)]
#[path = "biological_transit_tests.rs"]
mod tests;
