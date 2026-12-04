//! Spec 454 — Gravitational Debt.
//!
//! Anti-Grav generators defy physics while powered, and physics keeps
//! the receipts: every powered tick accumulates [`GravitationalDebt`].
//! When power is lost, or the debt exceeds the generator's safe limit,
//! the debt snaps back in a [`DebtReleaseEvent`] and the accumulated
//! amount resets to zero.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `scale::layer1::buildings` / `layer1::grid` /
//!   `layer1::energy::Powered` paths do not exist. Real paths are
//!   `layer1::building::{Building, BuildingType}`,
//!   `layer1::map::GridPosition` (x/y only, no `z`), and the energy
//!   grid's [`crate::layer1::energy::PowerConsumer`] (`active` is the
//!   real "is powered" flag, set by `power_grid_system`).
//! - This module therefore defines the sketch's [`Powered`] component
//!   as a small mirror, kept in sync from `PowerConsumer.active` by
//!   [`sync_antigrav_power_system`] (which runs after the power grid).
//!   The spec's RED tests, adapted to the real `GridPosition`, drive
//!   `Powered` directly and pass unchanged in behaviour.
//! - "Scale to time" (spec §5): this simulation is tick-based — every
//!   economy system advances by a fixed amount per tick — so the
//!   generation rate is per tick, the sim's own time unit.
//! - Damage (spec §5): [`debt_release_damage_system`] forwards each
//!   release through the real explosion pipeline
//!   ([`crate::layer1::environment::volatile::ExplosionEvent`], handled
//!   by `handle_explosion_system`, which damages structures and pops),
//!   and writes a Major chronicle entry on catastrophic releases.

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::energy::PowerConsumer;
use crate::layer1::environment::volatile::ExplosionEvent;
use crate::layer1::map::GridPosition;
use bevy_ecs::prelude::*;

/// Debt generated per powered tick by a default generator.
pub const DEFAULT_DEBT_RATE: f32 = 5.0;
/// Default maximum debt a generator can safely hold.
pub const DEFAULT_MAX_SAFE_DEBT: f32 = 100.0;
/// Power draw of an Anti-Grav generator on the real energy grid.
pub const ANTIGRAV_POWER_DEMAND: f32 = 10.0;
/// Debt at or above which a release is catastrophic (chronicled, Major).
pub const CATASTROPHIC_DEBT: f32 = 100.0;

/// Chronicle text prefix for a catastrophic release. Public for IP guard.
pub const CATASTROPHIC_RELEASE_TEXT: &str = "Gravitational debt collected";

/// Every public-facing string in this module, for the IP-guard test.
pub fn grav_debt_public_strings() -> Vec<String> {
    vec![
        CATASTROPHIC_RELEASE_TEXT.to_string(),
        "Anti-Grav Generator".to_string(),
        "Gravitational Debt".to_string(),
    ]
}

/// Mirror of the real grid's powered state for one generator.
///
/// The authoritative flag is `PowerConsumer.active`, set each tick by
/// `power_grid_system`; [`sync_antigrav_power_system`] copies it here.
/// Minimal/test worlds may set this component directly (spec RED tests).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Powered {
    /// Whether the generator currently has power.
    pub is_powered: bool,
}

/// An Anti-Grav generator: defies gravity while powered, at a price.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct AntiGravGenerator {
    /// Debt accumulated per powered tick.
    pub debt_generation_rate: f32,
    /// Debt above which the debt releases even while powered.
    pub max_safe_debt: f32,
}

impl Default for AntiGravGenerator {
    fn default() -> Self {
        Self {
            debt_generation_rate: DEFAULT_DEBT_RATE,
            max_safe_debt: DEFAULT_MAX_SAFE_DEBT,
        }
    }
}

/// Debt accumulated by one generator, awaiting collection.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct GravitationalDebt {
    /// Currently accumulated debt.
    pub accumulated_debt: f32,
}

/// Fired when accumulated debt violently snaps back: on power loss, or
/// when the debt exceeds the generator's `max_safe_debt`.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct DebtReleaseEvent {
    /// The generator that released.
    pub source_entity: Entity,
    /// Where the generator stands.
    pub position: GridPosition,
    /// How much debt was released (the pre-reset amount).
    pub debt_amount: f32,
}

/// Colony-wide ledger of gravitational debt, for STATS / headless.
#[derive(Resource, Default, Debug, Clone)]
pub struct GravDebtTracker {
    /// Total releases observed.
    pub releases: u64,
    /// Releases at or above [`CATASTROPHIC_DEBT`].
    pub catastrophic_releases: u64,
    /// Sum of all released debt.
    pub total_released: f32,
}

/// Explosion damage a release of `debt_amount` deals through the real
/// explosion pipeline: the debt itself, one-for-one.
#[must_use]
pub fn release_damage(debt_amount: f32) -> f32 {
    debt_amount.max(0.0)
}

/// Explosion radius (Chebyshev tiles) for a release of `debt_amount`.
#[must_use]
pub fn release_radius(debt_amount: f32) -> u32 {
    if debt_amount >= 100.0 {
        3
    } else if debt_amount >= 50.0 {
        2
    } else if debt_amount > 0.0 {
        1
    } else {
        0
    }
}

/// Whether a release of `debt_amount` is catastrophic.
#[must_use]
pub fn is_catastrophic(debt_amount: f32) -> bool {
    debt_amount >= CATASTROPHIC_DEBT
}

/// Keep [`Powered`] in sync with the real energy grid: a generator with
/// a `PowerConsumer` is powered exactly when the grid activates it.
/// Generators without a consumer keep their manually-set `Powered`.
pub fn sync_antigrav_power_system(
    mut query: Query<(&PowerConsumer, &mut Powered), With<AntiGravGenerator>>,
) {
    for (consumer, mut powered) in &mut query {
        powered.is_powered = consumer.active;
    }
}

/// Accumulate debt on every powered generator (spec §3 test 1).
pub fn gravitational_debt_accumulation_system(
    mut query: Query<(&AntiGravGenerator, &Powered, &mut GravitationalDebt)>,
) {
    for (generator, powered, mut debt) in &mut query {
        if powered.is_powered {
            debt.accumulated_debt += generator.debt_generation_rate;
        }
    }
}

/// Release debt — and reset it to zero — when a generator loses power
/// or its debt exceeds `max_safe_debt` (spec §3 tests 2 and 3).
pub fn gravitational_debt_release_system(
    mut query: Query<(
        Entity,
        &AntiGravGenerator,
        &Powered,
        &mut GravitationalDebt,
        Option<&GridPosition>,
    )>,
    mut release_events: EventWriter<DebtReleaseEvent>,
) {
    for (entity, generator, powered, mut debt, pos) in &mut query {
        if debt.accumulated_debt > 0.0
            && (!powered.is_powered || debt.accumulated_debt > generator.max_safe_debt)
        {
            release_events.send(DebtReleaseEvent {
                source_entity: entity,
                position: pos.copied().unwrap_or(GridPosition { x: 0, y: 0 }),
                debt_amount: debt.accumulated_debt,
            });
            debt.accumulated_debt = 0.0;
        }
    }
}

/// REFACTOR (spec §5): process releases through the real damage
/// pipeline. Each release becomes an [`ExplosionEvent`] at the
/// generator's tile (damage = debt, radius scales with debt), which
/// `handle_explosion_system` applies to structures and pops.
/// Catastrophic releases also write a Major chronicle entry, and every
/// release is counted in [`GravDebtTracker`] when present.
pub fn debt_release_damage_system(
    mut events: EventReader<DebtReleaseEvent>,
    mut explosions: EventWriter<ExplosionEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    mut tracker: ResMut<GravDebtTracker>,
) {
    for event in events.read() {
        tracker.releases += 1;
        tracker.total_released += event.debt_amount;
        if is_catastrophic(event.debt_amount) {
            tracker.catastrophic_releases += 1;
        }
        explosions.send(ExplosionEvent {
            center: event.position,
            damage: release_damage(event.debt_amount),
            radius: release_radius(event.debt_amount),
        });
        if is_catastrophic(event.debt_amount) {
            chronicle.send(AddChronicleEvent {
                text: format!(
                    "{}: {:.0} units of debt snapped back at ({}, {}), crushing everything beneath the anti-grav field.",
                    CATASTROPHIC_RELEASE_TEXT, event.debt_amount, event.position.x,
                    event.position.y
                ),
                importance: EventImportance::Major,
            });
        }
    }
}

/// STATS helper: (generator count, total outstanding debt, releases,
/// catastrophic releases).
pub fn grav_debt_stats(world: &mut World) -> (u32, f32, u64, u64) {
    let mut query = world.query::<&GravitationalDebt>();
    let (mut count, mut total) = (0u32, 0.0f32);
    for debt in query.iter(world) {
        count += 1;
        total += debt.accumulated_debt;
    }
    let (releases, catastrophic) = world
        .get_resource::<GravDebtTracker>()
        .map_or((0, 0), |t| (t.releases, t.catastrophic_releases));
    (count, total, releases, catastrophic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::building::{Building, BuildingType};
    use bevy::prelude::*;

    fn spawn_gen(app: &mut App, powered: bool, debt: f32) -> Entity {
        app.world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::AntiGravGenerator,
                },
                AntiGravGenerator {
                    debt_generation_rate: 5.0,
                    max_safe_debt: 100.0,
                },
                Powered {
                    is_powered: powered,
                },
                GravitationalDebt {
                    accumulated_debt: debt,
                },
                GridPosition { x: 10, y: 10 },
            ))
            .id()
    }

    // Spec §3 RED test 1, adapted: real GridPosition has no `z`.
    #[test]
    fn test_gravitational_debt_accumulates_when_powered() {
        let mut app = App::new();
        app.add_systems(Update, gravitational_debt_accumulation_system);
        let e = spawn_gen(&mut app, true, 0.0);
        app.update();
        let debt = app.world().get::<GravitationalDebt>(e).unwrap();
        assert!(
            debt.accumulated_debt > 0.0,
            "Debt should accumulate when generator is powered"
        );
        assert_eq!(debt.accumulated_debt, 5.0);
    }

    #[test]
    fn test_no_accumulation_when_unpowered() {
        let mut app = App::new();
        app.add_systems(Update, gravitational_debt_accumulation_system);
        let e = spawn_gen(&mut app, false, 0.0);
        app.update();
        assert_eq!(
            app.world()
                .get::<GravitationalDebt>(e)
                .unwrap()
                .accumulated_debt,
            0.0
        );
    }

    // Spec §3 RED test 2.
    #[test]
    fn test_gravitational_debt_releases_when_unpowered() {
        let mut app = App::new();
        app.add_event::<DebtReleaseEvent>();
        app.add_systems(Update, gravitational_debt_release_system);
        let e = spawn_gen(&mut app, false, 50.0);
        app.update();
        let events = app.world().resource::<Events<DebtReleaseEvent>>();
        let mut cursor = events.get_cursor();
        let released: Vec<_> = cursor.read(events).collect();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].source_entity, e);
        assert_eq!(released[0].debt_amount, 50.0);
        assert_eq!(released[0].position, GridPosition { x: 10, y: 10 });
        assert_eq!(
            app.world()
                .get::<GravitationalDebt>(e)
                .unwrap()
                .accumulated_debt,
            0.0
        );
    }

    // Spec §3 RED test 3.
    #[test]
    fn test_gravitational_debt_releases_when_exceeding_max() {
        let mut app = App::new();
        app.add_event::<DebtReleaseEvent>();
        app.add_systems(Update, gravitational_debt_release_system);
        let _e = spawn_gen(&mut app, true, 105.0);
        app.update();
        let events = app.world().resource::<Events<DebtReleaseEvent>>();
        let mut cursor = events.get_cursor();
        let released: Vec<_> = cursor.read(events).collect();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].debt_amount, 105.0);
    }

    #[test]
    fn test_no_release_when_powered_and_under_max() {
        let mut app = App::new();
        app.add_event::<DebtReleaseEvent>();
        app.add_systems(Update, gravitational_debt_release_system);
        let e = spawn_gen(&mut app, true, 50.0);
        app.update();
        let events = app.world().resource::<Events<DebtReleaseEvent>>();
        let mut cursor = events.get_cursor();
        assert_eq!(cursor.read(events).count(), 0);
        assert_eq!(
            app.world()
                .get::<GravitationalDebt>(e)
                .unwrap()
                .accumulated_debt,
            50.0
        );
    }

    #[test]
    fn test_sync_from_power_consumer() {
        let mut app = App::new();
        app.add_systems(Update, sync_antigrav_power_system);
        let e = app
            .world_mut()
            .spawn((
                AntiGravGenerator::default(),
                Powered { is_powered: false },
                GravitationalDebt::default(),
                PowerConsumer {
                    demand: ANTIGRAV_POWER_DEMAND,
                    active: true,
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<Powered>(e).unwrap().is_powered);
    }

    #[test]
    fn test_release_damage_forwards_explosion_and_chronicles_catastrophe() {
        let mut app = App::new();
        app.add_event::<DebtReleaseEvent>();
        app.add_event::<ExplosionEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(GravDebtTracker::default());
        app.add_systems(Update, debt_release_damage_system);
        let src = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<Events<DebtReleaseEvent>>()
            .send(DebtReleaseEvent {
                source_entity: src,
                position: GridPosition { x: 3, y: 4 },
                debt_amount: 120.0,
            });
        app.update();
        let explosions = app.world().resource::<Events<ExplosionEvent>>();
        let mut r = explosions.get_cursor();
        let ex: Vec<_> = r.read(explosions).collect();
        assert_eq!(ex.len(), 1);
        assert_eq!(ex[0].damage, 120.0);
        assert_eq!(ex[0].radius, 3);
        assert_eq!(ex[0].center, GridPosition { x: 3, y: 4 });
        let chron = app.world().resource::<Events<AddChronicleEvent>>();
        let mut r2 = chron.get_cursor();
        let ch: Vec<_> = r2.read(chron).collect();
        assert_eq!(ch.len(), 1);
        assert!(matches!(ch[0].importance, EventImportance::Major));
        assert!(ch[0].text.contains("(3, 4)"));
        let tracker = app.world().resource::<GravDebtTracker>();
        assert_eq!(tracker.releases, 1);
        assert_eq!(tracker.catastrophic_releases, 1);
        assert_eq!(tracker.total_released, 120.0);
    }

    #[test]
    fn test_small_release_not_catastrophic() {
        assert!(!is_catastrophic(10.0));
        assert_eq!(release_radius(10.0), 1);
        assert_eq!(release_radius(60.0), 2);
        assert_eq!(release_damage(-5.0), 0.0);
    }

    #[test]
    fn test_ip_guard_public_strings() {
        let banned = [
            "Star Wars",
            "Star Trek",
            "Warhammer",
            "Dune",
            "Foundation",
            "Hitchhiker",
            "Ender",
            "Hyperion",
            "Southern Reach",
        ];
        for s in grav_debt_public_strings() {
            for b in banned {
                assert!(
                    !s.contains(b),
                    "public string {s:?} contains banned term {b}"
                );
            }
        }
    }
}
