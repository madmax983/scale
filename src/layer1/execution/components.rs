use crate::layer1::map::GridPosition;
use crate::layer1::utility_types::ActionType;
use bevy_ecs::prelude::*;
use std::collections::VecDeque;

/// Component indicating a pop is moving toward a target.
#[derive(Component, Debug)]
pub struct MovementTarget {
    /// The entity being targeted (farm, housing, or designation).
    pub target_entity: Entity,
    /// The grid position of the target.
    pub target_position: GridPosition,
    /// The action type this movement is for.
    pub for_action: ActionType,
}

/// Marker component indicating a pop has arrived at its target.
#[derive(Component, Debug)]
pub struct AtTarget;

/// Stall bookkeeping for a pop holding a [`MovementTarget`]
/// (balance-report 2026-11-30, dist-2 building-band stall).
///
/// `movement_system` counts consecutive ticks in which the pop's
/// Manhattan distance to its target did not improve while it held
/// a live target (position-change alone is not progress: a pop can
/// oscillate between two tiles forever). At
/// `STALL_TIMEOUT_TICKS` the plan is failed visibly instead of
/// silently spinning forever: the target is dropped (the utility
/// decider re-plans from Idle), the speed accumulator is reset,
/// and a Chronicle line is written — once per target position,
/// remembered in `chronicled_target` across re-plans so a truly
/// trapped pop cannot spam the Chronicle every timeout cycle.
#[derive(Component, Debug, Default)]
pub struct MovementStall {
    /// Consecutive ticks with a live target and no distance improvement.
    pub ticks_without_progress: u32,
    /// Best (smallest) Manhattan distance to the target seen so far.
    pub best_distance: Option<u64>,
    /// Target position a stall has already been chronicled for.
    pub chronicled_target: Option<GridPosition>,
}

/// Ticks without progress before a movement plan is failed and
/// re-planned. Matches the balance loop's stall-episode floor
/// (episodes are counted from 20 ticks), and is far above the
/// longest legitimate speed-accumulation wait (~3 ticks).
pub const STALL_TIMEOUT_TICKS: u32 = 20;

/// Item 94: a committed detour around an obstacle that greedy
/// movement cannot pass.
///
/// When both greedy candidate steps are unwalkable (the aligned-axis
/// wedge: `calculate_next_positions` offers only ONE candidate when
/// dx == 0 or dy == 0), movement plans a full shortest walkable path
/// and stores the remaining steps here. While this component is
/// present and its target still matches the pop's `MovementTarget`,
/// movement follows the stored steps instead of re-deciding greedily
/// each tick — a bare sidestep without this commitment oscillates,
/// because greedy horizontal preference steps straight back into the
/// blocked column/row from the sidestep tile. The component is
/// dropped on arrival, on a new plan, when its target no longer
/// matches, or when a stored step becomes unwalkable (movement then
/// replans).
#[derive(Component, Debug)]
pub struct DetourPath {
    /// The `MovementTarget` position this detour was planned for.
    pub target: GridPosition,
    /// Remaining steps, front = next tile to enter. Excludes the
    /// pop's position at plan time; last step is the goal tile.
    pub steps: VecDeque<GridPosition>,
}

#[derive(Component, Debug, Clone)]
pub struct HabituatedRoute {
    pub path: Vec<GridPosition>,
    pub urgency: f32,
    pub frustration: u32,
    pub last_pos: Option<GridPosition>,
}
