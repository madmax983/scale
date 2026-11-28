//! Spec 436: The Debt Collector's Blockade.
//!
//! When the colony's debt to the Layer 3 megacorp ledger ([`ColonyDebt`])
//! crosses its threshold, the creditor deploys a Collection Sphere that
//! envelops the whole Layer 2 system. While the sphere hangs in orbit:
//!
//! * Every incoming [`TradeShipArrivalEvent`] is intercepted — its cargo
//!   value is seized against the debt instead of reaching the colony
//!   ([`blockade_interception_system`]), and a [`TradeInterceptionEvent`]
//!   plus a chronicle line tell the player exactly what was taken.
//! * Migrant ships are turned away at the sphere: the INT-762 beacon
//!   migrant bridge (`beacon_migrant_arrival_bridge`) refuses to land
//!   them and counts them in the [`BlockadeLedger`].
//! * The colony chafes: a standing unrest modifier is held open for as
//!   long as the sphere is up ([`blockade_unrest_system`]).
//!
//! The sphere is indestructible and patient. It lifts only when the debt
//! falls back below the threshold — seized cargo is the way out, short of
//! the Layer 3 bailout (debt prison) clearing the ledger outright.
//!
//! Seams are all real: [`ColonyDebt`] is the same ledger the Layer 3
//! bailout reads, [`TradeShipArrivalEvent`] is the canonical arrival
//! event fired by the beacon, the Director and the Long-Haulers, and the
//! migrant gate consults the live sphere component exactly the way the
//! spawn system does. Known narrowing, recorded honestly: Bevy events are
//! broadcast, so flavour readers of an arrival (stowaways, invasive
//! hitchhikers, the privateer escort bonus) still observe a seized ship —
//! the sphere takes the *cargo*, which is the economic substance of the
//! arrival; it does not rewrite the event bus. No production system yet
//! *writes* [`ColonyDebt`] organically (verified by audit: the resource
//! had readers only) — debt is seeded via the headless `blockade debt`
//! command, and wiring an organic creditor is the follow-up.

use bevy::prelude::*;

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::unrest::{Unrest, UnrestModifier};

/// Default debt level (credits) at which the Collection Sphere deploys.
pub const DEFAULT_DEBT_THRESHOLD: f32 = 50_000.0;

/// Standing unrest pressure while the sphere envelops the system.
pub const BLOCKADE_UNREST_VALUE: f32 = 0.15;

/// Label of the blockade's unrest modifier (refreshed, never stacked).
pub const BLOCKADE_UNREST_LABEL: &str = "Collection Sphere blockade";

/// The colony's outstanding debt with the Layer 3 megacorp ledger.
#[derive(Resource)]
pub struct ColonyDebt {
    pub amount: f32,
    pub threshold: f32,
}

impl Default for ColonyDebt {
    fn default() -> Self {
        Self {
            amount: 0.0,
            threshold: DEFAULT_DEBT_THRESHOLD,
        }
    }
}

/// The Collection Sphere itself: one entity, enveloping Layer 2.
/// Indestructible — it despawns only when the debt is paid down.
#[derive(Component)]
pub struct CollectionSphereBlockade {
    pub active: bool,
}

/// Canonical trade arrival (fired by the beacon, the Director, the
/// Long-Haulers and the headless harness). `cargo_value` is the credit
/// value of the ship's hold — what the sphere seizes under blockade.
#[derive(Event)]
pub struct TradeShipArrivalEvent {
    pub cargo_value: f32,
    pub faction: String,
}

/// Emitted for every ship the sphere seizes, so the player (and any
/// listening system) can see the cargo that never arrived.
#[derive(Event)]
pub struct TradeInterceptionEvent {
    /// Cargo value seized from this ship.
    pub cargo_value: f32,
    /// The ship's faction.
    pub faction: String,
    /// Debt still owed after this seizure.
    pub debt_remaining: f32,
}

/// Running totals for the current blockade era (and the colony's whole
/// history of being collected on). Read by the headless panel / STATS.
#[derive(Resource, Default)]
pub struct BlockadeLedger {
    /// Total cargo value seized by the sphere, all time.
    pub total_seized: f32,
    /// Trade ships intercepted, all time.
    pub ships_intercepted: u64,
    /// Migrants turned away at the sphere, all time.
    pub migrants_turned_away: u64,
}

/// True while a Collection Sphere entity hangs over the system.
pub fn collection_sphere_active(world: &mut World) -> bool {
    let mut query = world.query::<&CollectionSphereBlockade>();
    query.iter(world).any(|sphere| sphere.active)
}

/// One-line status for the headless panel:
/// `"clear"`, or `"BLOCKADED debt=<n> seized=<n> ships=<n> turned=<n>"`.
pub fn blockade_status_label(world: &mut World) -> String {
    if !collection_sphere_active(world) {
        return "clear".to_string();
    }
    let debt = world.get_resource::<ColonyDebt>().map_or(0.0, |d| d.amount);
    let (seized, ships, turned) = world
        .get_resource::<BlockadeLedger>()
        .map_or((0.0, 0, 0), |l| {
            (l.total_seized, l.ships_intercepted, l.migrants_turned_away)
        });
    format!("BLOCKADED debt={debt:.0} seized={seized:.0} ships={ships} turned={turned}")
}

/// Deploys the sphere when debt crosses the threshold; lifts it when the
/// debt falls back below. Edge-triggered chronicle lines both ways, so a
/// blockade is never silent.
pub fn debt_blockade_system(
    mut commands: Commands,
    debt: Res<ColonyDebt>,
    query: Query<Entity, With<CollectionSphereBlockade>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    // A zero threshold with zero debt must not conjure a sphere from
    // nothing: the creditor only comes when something is actually owed.
    let is_critical = debt.amount > 0.0 && debt.amount >= debt.threshold;
    let has_blockade = !query.is_empty();

    if is_critical && !has_blockade {
        commands.spawn(CollectionSphereBlockade { active: true });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "THE COLLECTION SPHERE: the colony's debt of {:.0} credits has crossed the {:.0} collection threshold. A megacorp Collection Sphere now envelops the system — every trade ship's cargo will be seized against the debt, and no migrant ship will land, until it is paid.",
                debt.amount, debt.threshold
            ),
            importance: EventImportance::Major,
        });
    } else if !is_critical && has_blockade {
        for entity in query.iter() {
            commands.entity(entity).despawn();
        }
        chronicle.send(AddChronicleEvent {
            text: format!(
                "THE SPHERE WITHDRAWS: the colony's debt is down to {:.0} credits, below the collection threshold. The Collection Sphere folds away and the trade lanes reopen.",
                debt.amount
            ),
            importance: EventImportance::Major,
        });
    }
}

/// The sphere's teeth: while it is up, every arriving trade ship's cargo
/// is seized against the debt. The seizure is total — if a cargo exceeds
/// the remaining debt, the collectors keep the surplus and the sphere
/// lifts on the next pass of [`debt_blockade_system`].
pub fn blockade_interception_system(
    mut debt: ResMut<ColonyDebt>,
    blockade_query: Query<&CollectionSphereBlockade>,
    mut trade_events: EventReader<TradeShipArrivalEvent>,
    mut ledger: ResMut<BlockadeLedger>,
    mut interceptions: EventWriter<TradeInterceptionEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let has_blockade = blockade_query.iter().any(|sphere| sphere.active);

    for event in trade_events.read() {
        if !has_blockade {
            continue; // No blockade, ships pass normally (we still drain our cursor)
        }

        // Intercept ship cargo to pay debt
        debt.amount -= event.cargo_value;
        if debt.amount < 0.0 {
            debt.amount = 0.0;
        }
        ledger.total_seized += event.cargo_value;
        ledger.ships_intercepted += 1;
        interceptions.send(TradeInterceptionEvent {
            cargo_value: event.cargo_value,
            faction: event.faction.clone(),
            debt_remaining: debt.amount,
        });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "BLOCKADE SEIZURE: a {} trade ship was stopped at the Collection Sphere — {:.0} credits of cargo seized against the colony's debt ({:.0} still owed). Nothing reached the docks.",
                event.faction, event.cargo_value, debt.amount
            ),
            importance: EventImportance::Minor,
        });
    }
}

/// Life under the sphere chafes. Holds a single labeled unrest modifier
/// open for exactly as long as the blockade lasts (refreshed in place —
/// never stacked), then lets it expire on its own schedule.
pub fn blockade_unrest_system(
    blockade_query: Query<&CollectionSphereBlockade>,
    mut unrest: ResMut<Unrest>,
) {
    if !blockade_query.iter().any(|sphere| sphere.active) {
        return;
    }
    if let Some(existing) = unrest
        .modifiers
        .iter_mut()
        .find(|m| m.label == BLOCKADE_UNREST_LABEL)
    {
        existing.duration = existing.duration.max(2);
    } else {
        unrest.modifiers.push(UnrestModifier {
            value: BLOCKADE_UNREST_VALUE,
            duration: 2,
            label: BLOCKADE_UNREST_LABEL.to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_test_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.init_resource::<ColonyDebt>();
        app.init_resource::<BlockadeLedger>();
        app.add_event::<TradeShipArrivalEvent>();
        app.add_event::<TradeInterceptionEvent>();
        app.add_event::<AddChronicleEvent>();
        app.add_systems(Update, (debt_blockade_system, blockade_interception_system));
        app
    }

    #[test]
    fn test_blockade_spawns_when_debt_critical() {
        let mut app = setup_test_app();

        app.world_mut().resource_mut::<ColonyDebt>().amount = 100_000.0;
        app.world_mut().resource_mut::<ColonyDebt>().threshold = 50_000.0;

        app.update();

        let mut query = app.world_mut().query::<&CollectionSphereBlockade>();
        let blockades = query.iter(app.world()).count();
        assert_eq!(
            blockades, 1,
            "A Collection Sphere should spawn when debt exceeds threshold"
        );
    }

    #[test]
    fn test_blockade_intercepts_trade_ships() {
        let mut app = setup_test_app();

        // Setup blockade
        app.world_mut()
            .spawn(CollectionSphereBlockade { active: true });

        // Setup a pending trade ship arrival
        app.world_mut().send_event(TradeShipArrivalEvent {
            cargo_value: 5000.0,
            faction: "Megacorp".to_string(),
        });

        // Debt before interception
        app.world_mut().resource_mut::<ColonyDebt>().amount = 50_000.0;

        app.update();

        // The event should have been intercepted, reducing debt instead of delivering cargo
        let debt = app.world().resource::<ColonyDebt>().amount;
        assert_eq!(
            debt, 45_000.0,
            "The trade ship's cargo should be siphoned to pay debt"
        );

        // Verify no actual cargo was added to colony (assuming ColonyResources is checked)
    }

    #[test]
    fn test_blockade_lifts_when_debt_paid() {
        let mut app = setup_test_app();

        // Setup blockade and zero debt
        let blockade_entity = app
            .world_mut()
            .spawn(CollectionSphereBlockade { active: true })
            .id();
        app.world_mut().resource_mut::<ColonyDebt>().amount = 0.0;
        app.world_mut().resource_mut::<ColonyDebt>().threshold = 50_000.0;

        app.update();

        // The blockade should despawn or deactivate
        assert!(
            app.world()
                .get::<CollectionSphereBlockade>(blockade_entity)
                .is_none(),
            "Blockade should despawn when debt is cleared"
        );
    }

    #[test]
    fn test_no_blockade_ships_pass_and_debt_untouched() {
        let mut app = setup_test_app();
        app.world_mut().resource_mut::<ColonyDebt>().amount = 10_000.0;

        app.world_mut().send_event(TradeShipArrivalEvent {
            cargo_value: 5000.0,
            faction: "Independent Merchants".to_string(),
        });
        app.update();

        assert_eq!(app.world().resource::<ColonyDebt>().amount, 10_000.0);
        let ledger = app.world().resource::<BlockadeLedger>();
        assert_eq!(ledger.ships_intercepted, 0);
        assert_eq!(ledger.total_seized, 0.0);
    }

    #[test]
    fn test_oversized_cargo_clears_debt_and_sphere_lifts() {
        let mut app = setup_test_app();
        app.world_mut().resource_mut::<ColonyDebt>().amount = 60_000.0;
        app.world_mut().resource_mut::<ColonyDebt>().threshold = 50_000.0;
        app.update(); // sphere spawns

        // One fat cargo worth more than the whole debt.
        app.world_mut().send_event(TradeShipArrivalEvent {
            cargo_value: 75_000.0,
            faction: "Megacorp".to_string(),
        });
        app.update(); // seized; debt clamps to zero
        assert_eq!(app.world().resource::<ColonyDebt>().amount, 0.0);
        assert_eq!(
            app.world().resource::<BlockadeLedger>().total_seized,
            75_000.0,
            "the collectors keep the surplus"
        );

        app.update(); // sphere lifts now that debt is below threshold
        let mut query = app.world_mut().query::<&CollectionSphereBlockade>();
        assert_eq!(query.iter(app.world()).count(), 0);
    }

    #[test]
    fn test_interception_event_and_ledger_record_each_seizure() {
        let mut app = setup_test_app();
        app.world_mut()
            .spawn(CollectionSphereBlockade { active: true });
        app.world_mut().resource_mut::<ColonyDebt>().amount = 50_000.0;

        for _ in 0..2 {
            app.world_mut().send_event(TradeShipArrivalEvent {
                cargo_value: 5000.0,
                faction: "Megacorp".to_string(),
            });
        }
        app.update();

        let ledger = app.world().resource::<BlockadeLedger>();
        assert_eq!(ledger.ships_intercepted, 2);
        assert_eq!(ledger.total_seized, 10_000.0);
        assert_eq!(app.world().resource::<ColonyDebt>().amount, 40_000.0);

        let events = app.world().resource::<Events<TradeInterceptionEvent>>();
        let mut cursor = events.get_cursor();
        let seen: Vec<_> = cursor.read(events).collect();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].debt_remaining, 45_000.0);
        assert_eq!(seen[1].debt_remaining, 40_000.0);
    }

    #[test]
    fn test_sphere_does_not_double_spawn() {
        let mut app = setup_test_app();
        app.world_mut().resource_mut::<ColonyDebt>().amount = 100_000.0;
        app.update();
        app.update();
        let mut query = app.world_mut().query::<&CollectionSphereBlockade>();
        assert_eq!(query.iter(app.world()).count(), 1);
    }

    #[test]
    fn test_zero_debt_with_zero_threshold_spawns_nothing() {
        let mut app = setup_test_app();
        app.world_mut().resource_mut::<ColonyDebt>().threshold = 0.0;
        app.update();
        let mut query = app.world_mut().query::<&CollectionSphereBlockade>();
        assert_eq!(query.iter(app.world()).count(), 0);
    }

    #[test]
    fn test_unrest_modifier_held_while_blockaded() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.init_resource::<Unrest>();
        app.add_systems(Update, blockade_unrest_system);
        app.world_mut()
            .spawn(CollectionSphereBlockade { active: true });

        app.update();
        app.update(); // second pass must refresh, not stack

        let unrest = app.world().resource::<Unrest>();
        let mine: Vec<_> = unrest
            .modifiers
            .iter()
            .filter(|m| m.label == BLOCKADE_UNREST_LABEL)
            .collect();
        assert_eq!(mine.len(), 1, "exactly one labeled modifier");
        assert_eq!(mine[0].value, BLOCKADE_UNREST_VALUE);
    }
}
