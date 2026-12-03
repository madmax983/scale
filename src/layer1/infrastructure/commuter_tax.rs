//! Spec 452 "The Commuter Tax" — toll ledger, path-cost and headless helpers.
//!
//! The core charge lives in [`super::transit::transit_toll_system`]
//! (pre-existing, adapted from this spec's sketch by an earlier pass:
//! `Wallet` instead of the sketch's `Wealth`, `StressTracker` instead of
//! `Mood`). This module adds what that system lacked:
//! - [`TollLedger`]: colony-wide record of toll revenue / unpaid crossings.
//! - [`toll_path_cost`]: A* traversal weight so pops who cannot afford a
//!   toll naturally path around tolled fast lanes onto slower free
//!   ("wild") routes — the two-tier tension the spec asks for.
//! - World helpers (`set_toll` / `clear_toll` / `toll_tiles` /
//!   `commuter_stats`) backing the headless `toll` / `tolls` commands.
//!
//! Charging is entry-only: the toll system is gated on
//! `Changed<GridPosition>`, so a pop is charged once when stepping onto
//! a tolled tile, never per tick while standing on it.

use bevy_ecs::prelude::*;

use crate::layer1::infrastructure::transit::{Toll, TransitInfrastructure};
use crate::layer1::map::GridPosition;

/// A* extra cost for entering a tolled tile a pop cannot afford.
/// Large enough that a short detour over free tiles always wins, small
/// enough that a tolled tile is never a hard wall (no route = pay the
/// stress, not get stuck forever).
pub const UNPAID_TOLL_PATH_COST: i32 = 10;

/// Morale modifier value applied on an unpaid crossing.
pub const UNPAID_TOLL_MORALE_PENALTY: f32 = -0.05;
/// Duration (ticks) of the unpaid-toll morale modifier.
pub const UNPAID_TOLL_MORALE_DURATION: u32 = 200;

/// Colony-wide ledger of commuter-toll activity (Resource).
#[derive(Resource, Default, Debug)]
pub struct TollLedger {
    /// Total credits collected from pops.
    pub collected: f32,
    /// Number of paid crossings.
    pub payments: u32,
    /// Number of crossings a pop could not afford.
    pub unpaid: u32,
    /// Total stress inflicted by unpaid crossings.
    pub stress_inflicted: f32,
    /// Entry-only guard: last tile each pop was charged on. A pop is
    /// charged once when stepping onto a tolled tile; standing there
    /// (or a recreated schedule re-firing `Changed<GridPosition>`)
    /// must not re-charge. Cleared when the pop steps off tolled tiles.
    pub last_charged: std::collections::HashMap<bevy_ecs::entity::Entity, (i32, i32)>,
}

/// Extra A* cost for entering a tile tolled at `cost`.
///
/// A* models travel time, not money: a pop who can afford the toll pays
/// in credits, so the (faster) tolled lane keeps its plain traversal
/// cost — adding any positive time cost would make even rich pops
/// detour onto longer free routes, erasing the fast lane entirely.
/// A pop who cannot afford the toll instead gets
/// [`UNPAID_TOLL_PATH_COST`], which pushes them onto slower free
/// ("wild") routes — the two-tier tension.
///
/// - `credits = Some(c)`: the travelling pop's balance.
/// - `credits = None`: no pop context (generic `find_path`); a modest
///   flat cost of 1, no avoidance cliff.
/// - A zero toll is always free.
#[must_use]
pub fn toll_path_cost(cost: f32, credits: Option<f32>) -> i32 {
    if cost <= 0.0 {
        return 0;
    }
    match credits {
        Some(c) if c < cost => UNPAID_TOLL_PATH_COST,
        Some(_) => 0,
        None => 1,
    }
}

/// Snapshot of all tolled tiles as `(x, y, cost, speed_multiplier)`, sorted.
pub fn toll_tiles(world: &World) -> Vec<(i32, i32, f32, f32)> {
    let mut out: Vec<(i32, i32, f32, f32)> = Vec::new();
    // Archetype scan (world is shared here): find entities carrying all
    // of Toll + TransitInfrastructure + GridPosition.
    let toll_id = world.components().component_id::<Toll>();
    let infra_id = world.components().component_id::<TransitInfrastructure>();
    let pos_id = world.components().component_id::<GridPosition>();
    let (Some(toll_id), Some(infra_id), Some(pos_id)) = (toll_id, infra_id, pos_id) else {
        return out;
    };
    for archetype in world.archetypes().iter() {
        if !(archetype.contains(toll_id) && archetype.contains(infra_id) && archetype.contains(pos_id)) {
            continue;
        }
        for entity in archetype.entities() {
            let id = entity.id();
            if let (Some(pos), Some(toll), Some(infra)) = (
                world.get::<GridPosition>(id),
                world.get::<Toll>(id),
                world.get::<TransitInfrastructure>(id),
            ) {
                out.push((pos.x, pos.y, toll.cost, infra.speed_multiplier));
            }
        }
    }
    out.sort_by_key(|t| (t.0, t.1));
    out
}

/// Create or update the tolled transit tile at `(x, y)`. Returns true.
pub fn set_toll(world: &mut World, x: i32, y: i32, cost: f32, speed: f32) -> bool {
    let existing: Option<Entity> = {
        let mut query = world.query::<(Entity, &GridPosition, &TransitInfrastructure)>();
        query
            .iter(world)
            .find(|(_, pos, _)| pos.x == x && pos.y == y)
            .map(|(e, _, _)| e)
    };
    if let Some(entity) = existing {
        if let Some(mut toll) = world.get_mut::<Toll>(entity) {
            toll.cost = cost;
        } else {
            world.entity_mut(entity).insert(Toll { cost });
        }
        if let Some(mut infra) = world.get_mut::<TransitInfrastructure>(entity) {
            infra.speed_multiplier = speed;
        }
        return true;
    }
    world.spawn((
        TransitInfrastructure { speed_multiplier: speed },
        Toll { cost },
        GridPosition { x, y },
    ));
    true
}

/// Remove the toll (but not the transit tile) at `(x, y)`. True if one existed.
pub fn clear_toll(world: &mut World, x: i32, y: i32) -> bool {
    let existing: Option<Entity> = {
        let mut query = world.query::<(Entity, &GridPosition, &Toll)>();
        query
            .iter(world)
            .find(|(_, pos, _)| pos.x == x && pos.y == y)
            .map(|(e, _, _)| e)
    };
    match existing {
        Some(entity) => {
            world.entity_mut(entity).remove::<Toll>();
            true
        }
        None => false,
    }
}

/// `(tolled_tile_count, collected, unpaid)` for STATS / panels.
pub fn commuter_stats(world: &World) -> (usize, f32, u32) {
    let count = toll_tiles(world).len();
    let (collected, unpaid) = world
        .get_resource::<TollLedger>()
        .map_or((0.0, 0), |l| (l.collected, l.unpaid));
    (count, collected, unpaid)
}
