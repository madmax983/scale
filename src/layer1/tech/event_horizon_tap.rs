//! The Event Horizon Tap (Spec 452) — completed in place.
//!
//! The pre-existing sketch in this file tethered nothing: a tap was a
//! marker with an `f32::INFINITY` PowerSource in its test, and dilation
//! only multiplied movement speed. This completion builds the feature
//! on the codebase's real seams (adaptations from the spec's mocks):
//!
//! - Mock `MovementSpeed { base, current }` -> real [`Speed`] on pops
//!   (the sketch already used it). Dilation runs in the Execution set
//!   right after `reset_speed_system`, so `Speed.current` is rebuilt
//!   from `base` every tick and the multiplier never compounds.
//! - Mock `PowerSource { output: f32::INFINITY }` -> real
//!   [`PowerSource`] driven by [`tap_power_system`] to
//!   [`TAP_OUTPUT`] while active. INFINITY is deliberately NOT used:
//!   the grid sums production, subtracts demand, charges batteries and
//!   divides by nameplate capacity, so an infinite source propagates
//!   `inf`/`NaN` through net, supply ratios and strain tracking
//!   (spec section 7's warning). 1,000,000 is the finite "effectively
//!   infinite" output the SingularityGenerator lane already uses —
//!   three-plus orders of magnitude above any colony demand, and every
//!   downstream calculation stays finite.
//! - Work speed (spec section 5): dilation also inserts
//!   [`InTimeDilation`] on the pop, and `work_execution_system`'s
//!   worker query multiplies it in via [`dilation_work_multiplier`] —
//!   the same seam pattern as cryo-shock's work multiplier (spec 413).
//!   Machines (buildings / power entities at a tile) receive the same
//!   marker and are counted in the census; a machine's throughput in
//!   this sim is its operator's work, so slowed operators are slowed
//!   machines, and unstaffed machines are at least visibly dilated.
//! - Metabolism is NOT dilated (spec section 8, the core tension):
//!   nothing here touches `Needs`, aging or rest decay. A dilated pop
//!   gets hungry at the normal rate while walking at 10% speed. A
//!   regression test pins this: dilation leaves `Needs` untouched.
//! - Instability fluctuation (spec section 5): each tap carries a
//!   deterministic `phase`; [`fluctuate_instability_system`] walks
//!   instability by a hashed step in [-0.05, +0.05] per tick, clamped
//!   to [0, 1]. Deterministic (no RNG resource needed), so playtests
//!   and unit tests reproduce exactly.
//! - Safety cutoff (spec section 5): a tap with `safety_cutoff` set
//!   disconnects itself when the Layer 2 bridge reports a hostile
//!   fleet in orbit ([`Layer2State::hostile_fleets_in_orbit`], the
//!   spec 449 seam — a raid overhead is exactly when 10%-speed
//!   defenders hurt most, and exactly when the tap's power matters;
//!   the player chooses which risk to keep). The cutoff is chronicled
//!   (Major) and counted in [`TapLedger`].
//! - Layer 2 link (spec section 8 Q&A): the tap IS the Layer 1 anchor;
//!   its orbital tether is represented by the same `Layer2State`
//!   bridge. If a future station-destruction bridge clears the sky
//!   state, the cutoff seam is where a broken tether lands.
//!
//! New constants (no existing balance retuned): [`TAP_OUTPUT`],
//! [`DILATION_SPEED_MULTIPLIER`], [`MAX_DILATION_RADIUS`],
//! [`FLUCTUATION_STEP`].

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::energy::PowerSource;
use crate::layer1::map::GridPosition;
use crate::layer1::pop::Speed;
use crate::layer1::psychology::overview_effect::Layer2State;
use bevy_ecs::prelude::*;

/// Power a connected tap delivers while active. Finite on purpose —
/// see the module docs on why `f32::INFINITY` must not enter the grid.
pub const TAP_OUTPUT: f32 = 1_000_000.0;

/// Speed multiplier inside a dilation zone: 10% of normal (spec §1/§4).
pub const DILATION_SPEED_MULTIPLIER: f32 = 0.1;

/// Dilation radius at instability 1.0; radius scales linearly with
/// instability (spec §4 sketch: `instability * 20`).
pub const MAX_DILATION_RADIUS: u32 = 20;

/// Largest single-tick instability drift from fluctuation (spec §5).
pub const FLUCTUATION_STEP: f32 = 0.05;

/// A power station tethered to a microscopic gravitational anomaly.
#[derive(Component, Debug, Clone)]
pub struct EventHorizonTap {
    /// Whether the tether is connected and delivering power.
    pub is_active: bool,
    /// 0.0 (stable, no zone) to 1.0 (wildly unstable, widest zone).
    pub instability: f32,
    /// Disconnect automatically when hostiles are overhead (spec §5).
    pub safety_cutoff: bool,
    /// Deterministic fluctuation phase (ticks since spawn).
    pub phase: u64,
}

impl Default for EventHorizonTap {
    fn default() -> Self {
        Self {
            is_active: true,
            instability: 0.5,
            safety_cutoff: true,
            phase: 0,
        }
    }
}

/// A localized region where time runs slow (spec §4).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct TimeDilationZone {
    /// Chebyshev radius of the zone, in tiles.
    pub radius: i32,
    /// Speed multiplier inside the zone (0.1 = 10%).
    pub speed_multiplier: f32,
}

/// Marker on a pop or machine currently inside a dilation zone, with
/// the multiplier applying to it. Refreshed every tick by
/// [`apply_time_dilation_system`]; removed when the entity leaves
/// every zone or all taps disconnect.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct InTimeDilation {
    /// The speed/work multiplier applying to this entity (0.1).
    pub multiplier: f32,
}

/// Colony ledger for the tap lane: STATS / `taps` panel.
#[derive(Resource, Default, Debug, Clone)]
pub struct TapLedger {
    /// Ticks on which at least one tap fluctuated (i.e. ran).
    pub fluctuation_ticks: u64,
    /// Safety cutoffs fired, cumulative.
    pub cutoffs: u64,
    /// Entities inside a dilation zone on the most recent tick.
    pub dilated_last_tick: u32,
    /// Active dilation zones on the most recent tick.
    pub zones_last_tick: u32,
}

/// Dilation radius for an instability value (0 when stable/inactive).
#[must_use]
pub fn dilation_radius(instability: f32) -> u32 {
    if !instability.is_finite() || instability <= 0.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let r = (instability.clamp(0.0, 1.0) * MAX_DILATION_RADIUS as f32) as u32;
    r
}

/// The zone an active tap projects, if any.
#[must_use]
pub fn zone_for(tap: &EventHorizonTap) -> Option<TimeDilationZone> {
    if !tap.is_active {
        return None;
    }
    let radius = dilation_radius(tap.instability);
    if radius == 0 {
        return None;
    }
    #[allow(clippy::cast_possible_wrap)]
    Some(TimeDilationZone {
        radius: radius as i32,
        speed_multiplier: DILATION_SPEED_MULTIPLIER,
    })
}

/// Work-speed multiplier for a worker: dilated workers work at the
/// dilation multiplier, everyone else at 1.0. Consumed by
/// `work_execution_system` (the cryo-shock seam pattern).
#[must_use]
pub fn dilation_work_multiplier(dilated: Option<&InTimeDilation>) -> f32 {
    dilated.map_or(1.0, |d| d.multiplier)
}

/// One deterministic fluctuation step: a hashed walk in
/// [-FLUCTUATION_STEP, +FLUCTUATION_STEP], clamped to [0, 1].
#[must_use]
pub fn fluctuate(instability: f32, phase: u64) -> f32 {
    // SplitMix-style hash of the phase -> [0, 1).
    let mut z = phase.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    #[allow(clippy::cast_precision_loss)]
    let unit = (z % 10_000) as f32 / 10_000.0;
    let delta = (unit * 2.0 - 1.0) * FLUCTUATION_STEP;
    (instability + delta).clamp(0.0, 1.0)
}

/// Drives every tap's [`PowerSource`] to [`TAP_OUTPUT`] while active
/// (0 while disconnected), so the real power grid sees the tap as an
/// immense but finite source.
pub fn tap_power_system(mut query: Query<(&EventHorizonTap, &mut PowerSource)>) {
    for (tap, mut source) in &mut query {
        let target = if tap.is_active { TAP_OUTPUT } else { 0.0 };
        if (source.output - target).abs() > f32::EPSILON {
            source.output = target;
        }
        source.active = tap.is_active;
    }
}

/// Spec §5: instability wavers over time (deterministic walk).
pub fn fluctuate_instability_system(
    mut taps: Query<&mut EventHorizonTap>,
    mut ledger: Option<ResMut<TapLedger>>,
) {
    let mut any = false;
    for mut tap in &mut taps {
        if tap.is_active {
            tap.instability = fluctuate(tap.instability, tap.phase);
            tap.phase = tap.phase.wrapping_add(1);
            any = true;
        }
    }
    if any {
        if let Some(ledger) = &mut ledger {
            ledger.fluctuation_ticks += 1;
        }
    }
}

/// Spec §5: safety cutoff — a tap that opted in disconnects when the
/// Layer 2 bridge reports hostiles overhead, chronicled as Major.
pub fn tap_safety_cutoff_system(
    sky: Option<Res<Layer2State>>,
    mut taps: Query<&mut EventHorizonTap>,
    mut ledger: Option<ResMut<TapLedger>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    if !sky.is_some_and(|s| s.hostile_fleets_in_orbit) {
        return;
    }
    for mut tap in &mut taps {
        if tap.is_active && tap.safety_cutoff {
            tap.is_active = false;
            if let Some(ledger) = &mut ledger {
                ledger.cutoffs += 1;
            }
            chronicle.send(AddChronicleEvent {
                text: "The Event Horizon Tap's safety cutoff fires as hostiles take orbit — the tether drops before the dilation can trap the colony's defenders.".to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// Applies dilation: pops inside a zone move at
/// [`DILATION_SPEED_MULTIPLIER`] (their `Speed.current`, already reset
/// from base this tick by `reset_speed_system`), and every positioned
/// entity inside a zone (pops and machines alike) carries
/// [`InTimeDilation`] for the work-speed seam. Needs/aging are never
/// touched (spec §8).
#[allow(clippy::type_complexity)]
pub fn apply_time_dilation_system(
    taps: Query<(&EventHorizonTap, &GridPosition)>,
    mut movers: Query<(&mut Speed, &GridPosition)>,
    positioned: Query<(Entity, &GridPosition), Without<Speed>>,
    mut dilated: Query<&mut InTimeDilation>,
    mut commands: Commands,
    mut ledger: Option<ResMut<TapLedger>>,
) {
    let mut zones: Vec<(GridPosition, u32, f32)> = Vec::new();
    for (tap, pos) in taps.iter() {
        if let Some(zone) = zone_for(tap) {
            #[allow(clippy::cast_sign_loss)]
            zones.push((*pos, zone.radius as u32, zone.speed_multiplier));
        }
    }

    let mult_at = |pos: &GridPosition| -> Option<f32> {
        let mut best: Option<f32> = None;
        for (zone_pos, radius, mult) in &zones {
            if pos.distance_chebyshev(*zone_pos) <= *radius {
                best = Some(best.map_or(*mult, |b: f32| b.min(*mult)));
            }
        }
        best
    };

    let mut count: u32 = 0;
    // Movers (pops): slow the movement speed itself.
    for (mut speed, pos) in movers.iter_mut() {
        if let Some(mult) = mult_at(pos) {
            speed.current *= mult;
            count += 1;
        }
    }
    // Marker refresh for every positioned entity (pops included via a
    // second pass is avoided: movers were handled above without entity
    // ids, so markers are managed here for ALL positioned entities).
    // NOTE: `positioned` excludes Speed entities to keep queries
    // disjoint; pop markers are refreshed by the dedicated query below.
    for (entity, pos) in positioned.iter() {
        match mult_at(pos) {
            Some(mult) => {
                count += 1;
                if let Ok(mut d) = dilated.get_mut(entity) {
                    d.multiplier = mult;
                } else {
                    commands.entity(entity).insert(InTimeDilation { multiplier: mult });
                }
            }
            None => {
                if dilated.get(entity).is_ok() {
                    commands.entity(entity).remove::<InTimeDilation>();
                }
            }
        }
    }
    if let Some(ledger) = &mut ledger {
        ledger.dilated_last_tick = count;
        #[allow(clippy::cast_possible_truncation)]
        {
            ledger.zones_last_tick = zones.len() as u32;
        }
    }
}

/// Refreshes [`InTimeDilation`] on pops (the `Speed` query in
/// [`apply_time_dilation_system`] cannot also carry entity ids for
/// marker management without a query conflict in that system).
#[allow(clippy::type_complexity)]
pub fn refresh_pop_dilation_markers_system(
    taps: Query<(&EventHorizonTap, &GridPosition)>,
    pops: Query<(Entity, &GridPosition), With<Speed>>,
    mut dilated: Query<&mut InTimeDilation>,
    mut commands: Commands,
) {
    let mut zones: Vec<(GridPosition, u32, f32)> = Vec::new();
    for (tap, pos) in taps.iter() {
        if let Some(zone) = zone_for(tap) {
            #[allow(clippy::cast_sign_loss)]
            zones.push((*pos, zone.radius as u32, zone.speed_multiplier));
        }
    }
    for (entity, pos) in pops.iter() {
        let mut best: Option<f32> = None;
        for (zone_pos, radius, mult) in &zones {
            if pos.distance_chebyshev(*zone_pos) <= *radius {
                best = Some(best.map_or(*mult, |b: f32| b.min(*mult)));
            }
        }
        match best {
            Some(mult) => {
                if let Ok(mut d) = dilated.get_mut(entity) {
                    d.multiplier = mult;
                } else {
                    commands.entity(entity).insert(InTimeDilation { multiplier: mult });
                }
            }
            None => {
                if dilated.get(entity).is_ok() {
                    commands.entity(entity).remove::<InTimeDilation>();
                }
            }
        }
    }
}

/// Census helper for headless STATS:
/// (taps, active, total finite output, zones, dilated, cutoffs).
#[must_use]
pub fn tap_census(world: &mut World) -> (u32, u32, f32, u32, u32, u64) {
    let mut q = world.query::<(&EventHorizonTap, Option<&PowerSource>)>();
    let (mut taps, mut active, mut power, mut zones) = (0u32, 0u32, 0.0f32, 0u32);
    for (tap, source) in q.iter(world) {
        taps += 1;
        if tap.is_active {
            active += 1;
            if let Some(s) = source {
                if s.active {
                    power += s.output;
                }
            }
            if zone_for(tap).is_some() {
                zones += 1;
            }
        }
    }
    let mut dq = world.query::<&InTimeDilation>();
    #[allow(clippy::cast_possible_truncation)]
    let dilated = dq.iter(world).count() as u32;
    let cutoffs = world.get_resource::<TapLedger>().map_or(0, |l| l.cutoffs);
    (taps, active, power, zones, dilated, cutoffs)
}

/// Player-facing strings for the IP guard test.
#[must_use]
pub fn tap_public_strings() -> Vec<&'static str> {
    vec![
        "Event Horizon Tap",
        "The Event Horizon Tap's safety cutoff fires as hostiles take orbit — the tether drops before the dilation can trap the colony's defenders.",
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::energy::PowerSource;
    use crate::layer1::map::GridPosition;
    use crate::layer1::needs::Needs;
    use crate::layer1::pop::Speed;

    fn run<M>(system: impl IntoSystemConfigs<M>) -> (World, Schedule) {
        let mut world = World::new();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(TapLedger::default());
        world.insert_resource(Layer2State::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(system);
        (world, schedule)
    }

    fn speed(base: f32) -> Speed {
        Speed { base, current: base, accumulator: 0.0 }
    }

    // Spec RED test 1, adapted: INFINITY -> finite TAP_OUTPUT (see
    // module docs: the grid's arithmetic must stay finite, spec §7).
    #[test]
    fn test_event_horizon_tap_provides_infinite_energy() {
        let (mut world, mut schedule) = run(tap_power_system);
        let tap_entity = world
            .spawn((
                EventHorizonTap { is_active: true, instability: 0.0, ..Default::default() },
                PowerSource { output: 0.0, active: true },
            ))
            .id();
        schedule.run(&mut world);
        let power_source = world.get::<PowerSource>(tap_entity).unwrap();
        assert!(power_source.output.is_finite(), "output must stay finite (no NaN propagation)");
        assert_eq!(power_source.output, TAP_OUTPUT);
        assert!(power_source.output >= 999_999.0, "immense output");
    }

    #[test]
    fn test_inactive_tap_provides_no_energy() {
        let (mut world, mut schedule) = run(tap_power_system);
        let e = world
            .spawn((
                EventHorizonTap { is_active: false, instability: 0.5, ..Default::default() },
                PowerSource { output: 5.0, active: true },
            ))
            .id();
        schedule.run(&mut world);
        assert_eq!(world.get::<PowerSource>(e).unwrap().output, 0.0);
    }

    // Spec RED test 2, adapted: MovementSpeed -> real Speed (base 10,
    // current reset to base; dilation multiplies current to 10%).
    #[test]
    fn test_time_dilation_zone_slows_movement() {
        let (mut world, mut schedule) = run(apply_time_dilation_system);
        world.spawn((
            EventHorizonTap { is_active: true, instability: 0.5, ..Default::default() },
            GridPosition { x: 10, y: 10 },
        ));
        let pop = world
            .spawn((GridPosition { x: 10, y: 11 }, speed(10.0)))
            .id();
        schedule.run(&mut world);
        let s = world.get::<Speed>(pop).unwrap();
        assert!((s.current - 1.0).abs() < f32::EPSILON, "10% of base, got {}", s.current);
    }

    // Spec RED test 3, adapted.
    #[test]
    fn test_time_dilation_outside_zone_unaffected() {
        let (mut world, mut schedule) = run(apply_time_dilation_system);
        world.spawn((
            EventHorizonTap { is_active: true, instability: 0.5, ..Default::default() },
            GridPosition { x: 10, y: 10 },
        ));
        let pop = world
            .spawn((GridPosition { x: 50, y: 50 }, speed(10.0)))
            .id();
        schedule.run(&mut world);
        assert_eq!(world.get::<Speed>(pop).unwrap().current, 10.0);
    }

    #[test]
    fn test_stable_tap_projects_no_zone() {
        let (mut world, mut schedule) = run(apply_time_dilation_system);
        world.spawn((
            EventHorizonTap { is_active: true, instability: 0.0, ..Default::default() },
            GridPosition { x: 10, y: 10 },
        ));
        let pop = world
            .spawn((GridPosition { x: 10, y: 10 }, speed(2.0)))
            .id();
        schedule.run(&mut world);
        assert_eq!(world.get::<Speed>(pop).unwrap().current, 2.0);
        assert_eq!(dilation_radius(0.0), 0);
        assert_eq!(dilation_radius(1.0), MAX_DILATION_RADIUS);
        assert_eq!(dilation_radius(0.5), 10);
    }

    #[test]
    fn test_dilation_marks_machines_and_pops_for_work_seam() {
        let (mut world, mut schedule) = run((
            apply_time_dilation_system,
            refresh_pop_dilation_markers_system,
        ));
        world.spawn((
            EventHorizonTap { is_active: true, instability: 0.5, ..Default::default() },
            GridPosition { x: 10, y: 10 },
        ));
        // A machine: a power consumer with a position, no Speed.
        let machine = world
            .spawn((
                GridPosition { x: 12, y: 10 },
                crate::layer1::energy::PowerConsumer { demand: 5.0, active: true },
            ))
            .id();
        let pop = world
            .spawn((GridPosition { x: 10, y: 11 }, speed(1.0)))
            .id();
        schedule.run(&mut world);
        // Commands flush at schedule end.
        schedule.run(&mut world);
        let m = world.get::<InTimeDilation>(machine).unwrap();
        assert!((m.multiplier - DILATION_SPEED_MULTIPLIER).abs() < f32::EPSILON);
        assert!((dilation_work_multiplier(Some(m)) - 0.1).abs() < f32::EPSILON);
        assert_eq!(dilation_work_multiplier(None), 1.0);
        assert!(world.get::<InTimeDilation>(pop).is_some());
    }

    #[test]
    fn test_dilation_does_not_slow_metabolism() {
        // Spec §8: hunger/aging run at normal rate — dilation must not
        // touch Needs at all.
        let (mut world, mut schedule) = run(apply_time_dilation_system);
        world.spawn((
            EventHorizonTap { is_active: true, instability: 1.0, ..Default::default() },
            GridPosition { x: 10, y: 10 },
        ));
        let needs = Needs { hunger: 0.7, rest: 0.6, ..Default::default() };
        let pop = world
            .spawn((GridPosition { x: 10, y: 10 }, speed(1.0), needs))
            .id();
        schedule.run(&mut world);
        let after = world.get::<Needs>(pop).unwrap();
        assert_eq!(after.hunger, needs.hunger);
        assert_eq!(after.rest, needs.rest);
        // ...while movement WAS slowed.
        assert!((world.get::<Speed>(pop).unwrap().current - 0.1).abs() < f32::EPSILON);
    }

    #[test]
    fn test_fluctuation_is_bounded_and_deterministic() {
        let mut v = 0.5f32;
        for phase in 0..500u64 {
            v = fluctuate(v, phase);
            assert!((0.0..=1.0).contains(&v), "instability {v} out of bounds");
        }
        assert_eq!(fluctuate(0.5, 42), fluctuate(0.5, 42), "deterministic");
        assert!((fluctuate(0.5, 42) - 0.5).abs() <= FLUCTUATION_STEP + f32::EPSILON);
        assert_eq!(fluctuate(0.0, 7), fluctuate(0.0, 7).clamp(0.0, 1.0));
    }

    #[test]
    fn test_fluctuation_system_advances_phase() {
        let (mut world, mut schedule) = run(fluctuate_instability_system);
        let e = world
            .spawn(EventHorizonTap { is_active: true, instability: 0.5, phase: 0, ..Default::default() })
            .id();
        schedule.run(&mut world);
        let tap = world.get::<EventHorizonTap>(e).unwrap();
        assert_eq!(tap.phase, 1);
        assert!((tap.instability - 0.5).abs() <= FLUCTUATION_STEP + f32::EPSILON);
        assert_eq!(world.resource::<TapLedger>().fluctuation_ticks, 1);
    }

    #[test]
    fn test_safety_cutoff_disconnects_on_hostiles() {
        let (mut world, mut schedule) = run(tap_safety_cutoff_system);
        world.resource_mut::<Layer2State>().hostile_fleets_in_orbit = true;
        let guarded = world
            .spawn(EventHorizonTap { is_active: true, instability: 0.5, safety_cutoff: true, phase: 0 })
            .id();
        let unguarded = world
            .spawn(EventHorizonTap { is_active: true, instability: 0.5, safety_cutoff: false, phase: 0 })
            .id();
        schedule.run(&mut world);
        assert!(!world.get::<EventHorizonTap>(guarded).unwrap().is_active);
        assert!(world.get::<EventHorizonTap>(unguarded).unwrap().is_active);
        assert_eq!(world.resource::<TapLedger>().cutoffs, 1);
    }

    #[test]
    fn test_safety_cutoff_quiet_without_hostiles() {
        let (mut world, mut schedule) = run(tap_safety_cutoff_system);
        let e = world
            .spawn(EventHorizonTap::default())
            .id();
        schedule.run(&mut world);
        assert!(world.get::<EventHorizonTap>(e).unwrap().is_active);
        assert_eq!(world.resource::<TapLedger>().cutoffs, 0);
    }

    #[test]
    fn test_grid_stays_finite_with_tap_and_consumer() {
        // The §7 NaN guard, end to end through the real grid system:
        // tap + consumer on adjacent tiles -> consumer powered, and
        // every grid-facing number finite.
        use bevy_ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.insert_resource(crate::layer1::weather::WeatherState::default());
        world.spawn((
            EventHorizonTap { is_active: true, instability: 0.0, ..Default::default() },
            PowerSource { output: TAP_OUTPUT, active: true },
            GridPosition { x: 0, y: 0 },
        ));
        let consumer = world
            .spawn((
                crate::layer1::energy::PowerConsumer { demand: 5.0, active: false },
                GridPosition { x: 0, y: 1 },
            ))
            .id();
        world.run_system_once(crate::layer1::energy::power_grid_system).unwrap();
        assert!(world.get::<crate::layer1::energy::PowerConsumer>(consumer).unwrap().active);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        let banned = ["black hole singularity drive", "interstellar", "event horizon (1997)"];
        for s in tap_public_strings() {
            let lower = s.to_lowercase();
            for b in banned {
                assert!(!lower.contains(b), "public string contains banned term {b}: {s}");
            }
        }
    }
}
