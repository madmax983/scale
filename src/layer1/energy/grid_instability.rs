//! Grid Instability (Spec 448) — the REFACTOR layer over the per-tile
//! cable lane in `load_limits::evaluate_grid_load_system`.
//!
//! What already existed before Spec 448 (and is NOT re-implemented here):
//! - Per-tile overload heat: `evaluate_grid_load_system` adds
//!   `(demand - capacity) * 0.1` to the real `TemperatureGrid` when a
//!   cable's local demand exceeds its capacity (Spec 042 lane).
//! - Extreme overload fire: demand > 2x capacity spawns a real
//!   `crate::layer1::fire::Fire` entity, which the existing fire
//!   propagation systems (Spec 033) then spread; ignition is chronicled.
//! - Battery surge buffering: a battery on the cable's tile discharges
//!   (bounded by its real `Battery::max_throughput`) before the cable
//!   load is computed, so a charged battery can absorb a surge.
//! - Heat dissipation: `TemperatureGrid::diffuse` (Spec 140 lane)
//!   diffuses heat to neighbours and drifts tiles back toward ambient,
//!   so overload heat accumulates and cools slowly rather than vanishing.
//! - Pre-ignition telegraphs: `cable_heat` (Item 125) and `grid_strain`
//!   (Item 117) chronicle sustained overloads before ignition.
//!
//! What Spec 448 adds in this module + the `load_limits` changes:
//! 1. **Contiguous sub-grid load sharing** (spec §5/§7 guidance:
//!    "aggregate load on connected contiguous cable groups"). Cables
//!    that touch (4-neighbour adjacency, or share a tile) form one
//!    sub-grid; the group's buffered demand is distributed across its
//!    cables in proportion to capacity. A lone cable behaves exactly as
//!    before; adding a parallel adjacent cable genuinely relieves the
//!    bottleneck instead of leaving it to burn alone.
//! 2. **Battery degradation** (spec §5): buffering a surge — discharging
//!    to cover demand that exceeds the local cable capacity — wears the
//!    battery. Its maximum `capacity` permanently shrinks by
//!    [`BATTERY_DEGRADATION_RATE`] of the surge discharge, floored at
//!    [`MIN_BATTERY_CAPACITY`], and `charge` is clamped to the new cap.
//!    Ordinary discharge at or below cable capacity does not degrade.
//! 3. **Sparking / glow feedback** (spec §5): `PowerCable` gains
//!    `overload_ratio` / `is_overloaded` / `is_sparking` /
//!    `glow_intensity` helpers (in `load_limits`); a cable at or above
//!    [`SPARK_RATIO`] x capacity is sparking and glowing, which the TUI
//!    inspector renders in warning colours before any fire starts.
//! 4. **A census for STATS**: [`GridInstabilityTracker`] (updated by
//!    `evaluate_grid_load_system` when present) counts overloaded and
//!    sparking cables, the worst overload ratio, cumulative battery
//!    capacity lost to surge degradation, and surge-buffer events.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - Spec types `GridPos` / `HeatMap` / `PowerGridPlugin` /
//!   `Battery { max_discharge_rate }` do not exist under those names;
//!   the real types are `GridPosition`, `TemperatureGrid`, the Economy
//!   schedule wiring in `systems::economy`, and
//!   `Battery { max_throughput }`. The spec's three RED tests were
//!   already adapted to the real types in `load_limits::tests` and pass
//!   unchanged; this module's tests cover the REFACTOR criteria.
//! - Spec §6 says massive overloads "have a chance to ignite": the real
//!   lane ignites deterministically above 2x (an established, chronicled
//!   behaviour from the Item 120 lane). Left as-is — retuning it would
//!   change balance constants other work relies on.

use bevy_ecs::prelude::*;

/// Load ratio at or above which an overloaded cable visibly sparks and
/// glows (visual feedback threshold, spec §5). Below the 2.0x ignition
/// threshold, so the warning lands before any fire.
pub const SPARK_RATIO: f32 = 1.5;

/// Fraction of a surge discharge permanently lost from a battery's
/// maximum capacity when it buffers an overload surge (spec §5).
pub const BATTERY_DEGRADATION_RATE: f32 = 0.02;

/// A battery's maximum capacity never degrades below this floor, so a
/// worn battery stays a small buffer rather than a zero-capacity husk
/// that would divide-by-zero downstream charge percentages.
pub const MIN_BATTERY_CAPACITY: f32 = 1.0;

/// Permanent capacity lost when `battery` discharges `discharged` to
/// buffer a surge. Pure helper so the degradation rule is unit-testable
/// without a World. Returns the capacity actually lost (0 when the
/// battery is already at the floor).
pub fn degrade_battery_capacity(capacity: f32, discharged: f32) -> f32 {
    if discharged <= 0.0 || capacity <= MIN_BATTERY_CAPACITY {
        return 0.0;
    }
    let loss = discharged * BATTERY_DEGRADATION_RATE;
    let new_capacity = (capacity - loss).max(MIN_BATTERY_CAPACITY);
    capacity - new_capacity
}

/// Census of grid instability, refreshed every tick by
/// `evaluate_grid_load_system` when this resource is present (it is
/// optional there, mirroring `CableHeatTracker`, so minimal test worlds
/// keep working without it).
#[derive(Resource, Default, Debug, Clone)]
pub struct GridInstabilityTracker {
    /// Cables whose effective (sub-grid shared) load exceeded capacity
    /// on the most recent evaluation.
    pub overloaded_cables: u32,
    /// Cables at or above [`SPARK_RATIO`] on the most recent evaluation.
    pub sparking_cables: u32,
    /// Worst effective load/capacity ratio on the most recent evaluation
    /// (0.0 when there are no cables).
    pub max_ratio: f32,
    /// Cumulative battery capacity permanently lost to surge buffering.
    pub total_battery_capacity_lost: f32,
    /// Cumulative ticks on which at least one battery buffered a surge
    /// (and therefore degraded).
    pub surge_buffer_events: u64,
}

impl GridInstabilityTracker {
    /// Record one evaluation tick.
    pub fn observe(&mut self, overloaded: u32, sparking: u32, max_ratio: f32, degraded: f32) {
        self.overloaded_cables = overloaded;
        self.sparking_cables = sparking;
        self.max_ratio = max_ratio;
        if degraded > 0.0 {
            self.total_battery_capacity_lost += degraded;
            self.surge_buffer_events += 1;
        }
    }
}

/// STATS helper: (overloaded, sparking, max_ratio, capacity_lost).
pub fn grid_instability_stats(world: &World) -> (u32, u32, f32, f32) {
    world
        .get_resource::<GridInstabilityTracker>()
        .map_or((0, 0, 0.0, 0.0), |t| {
            (
                t.overloaded_cables,
                t.sparking_cables,
                t.max_ratio,
                t.total_battery_capacity_lost,
            )
        })
}
