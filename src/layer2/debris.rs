//! Orbital debris mechanics.
//!
//! Handles the accumulation of debris from launches and combat,
//! and the risks it poses to ships and future launches.
//!
//! # The Cost of the Void
//! Space is vast, but orbits are narrow. Every failed launch, every shattered hull,
//! leaves behind high-velocity shrapnel that slowly chokes a planet's sky.
//!
//! This module simulates the accumulation and decay of [`OrbitalDebris`]. If left unchecked,
//! the Kessler Syndrome will severely damage orbiting fleets and ground future missions.

use crate::layer2::events::{LaunchEvent, ShipDestroyedEvent};
use crate::layer2::fleet::{Fleet, FleetComposition, FleetHealth, InOrbit};
use bevy_ecs::prelude::*;

/// Component tracking the amount of debris in orbit around a body.
/// The density of debris, where 0.0 is clear and `1.0` is extremely hazardous. Can exceed `1.0`.
/// Also usable as a resource: the simplified colony-level orbital-debris
/// ledger (fed by e.g. satellite shoot-downs in spec 1380).
///
/// # Examples
///
/// ```
/// use scale::layer2::debris::OrbitalDebris;
///
/// let mut sky = OrbitalDebris::default();
/// assert_eq!(sky.0, 0.0);
///
/// sky.0 += 0.5; // A major space battle occurs!
/// assert!(sky.0 > 0.0);
/// ```
#[derive(Component, Resource, Default, Debug)]
pub struct OrbitalDebris(pub f32);

/// System that increases orbital debris based on events.
pub fn debris_accumulation_system(
    mut events_launch: EventReader<LaunchEvent>,
    mut events_destroy: EventReader<ShipDestroyedEvent>,
    mut query: Query<&mut OrbitalDebris>,
) {
    for event in events_launch.read() {
        if let Ok(mut debris) = query.get_mut(event.planet) {
            if event.success {
                debris.0 += 0.05;
            } else {
                debris.0 += 0.10;
            }
        }
    }

    for event in events_destroy.read() {
        if let Ok(mut debris) = query.get_mut(event.planet) {
            debris.0 += 0.20;
        }
    }
}

// ---- Spec 444: Orbital Kessler Rings -------------------------------------
//
// Adaptation notes (spec sketch vs. real codebase):
// * `OrbitalDebris` already exists here as BOTH a planet component and
//   the colony resource ledger -- the sketch's duplicate struct is not
//   re-created. The component stays uncapped on purpose (the Kessler
//   Gambit and attrition tests drive it far past 1.0); the *ring
//   density* derived from it for shadowing / launch risk is the value
//   that caps at 1.0 (see `kessler_effective_density`).
// * `ShipDestroyedEvent` is the real event in `layer2::events`
//   (`{ planet, ship_class }`), not the sketch's unit struct in a
//   `layer2::combat` module. `ship_class` is the `ShipType` debug name
//   written by fleet combat, so debris scales off the ship's class.
// * There is no `LaunchLogistics` system and no `SolarIllumination`
//   resource in the sketch's form: launch risk already lives in
//   `calculate_launch_risk` below (fed by the effective density), and
//   `SolarIllumination` was added to `layer1::nature::solar`, where
//   `update_solar_output_system` consumes it. Crop growth has no light
//   input in the real code (growth cycles are season-scaled), so the
//   shadow lands on solar power, the real light consumer; scavenging
//   already exists via the orbital-junkyard debris-rain bridge, which
//   reads the same component totals and is left alone.

/// Debris added to the ring when a ship of `ship_class` is destroyed.
///
/// Scaled by the class's mass proxy (its construction cost): a hauler
/// leaves a bigger ring than a scout. Unknown classes (including the
/// abstract `"Unknown Fleet"` written by debris attrition) fall back
/// to the legacy flat frigate amount (`0.20`) the pre-444
/// `debris_accumulation_system` used for every hull.
#[must_use]
pub fn debris_for_ship_class(ship_class: &str) -> f32 {
    match ship_class {
        "Scout" => 0.05,
        "Miner" => 0.10,
        "Frigate" => 0.20,
        "Transport" => 0.30,
        _ => 0.20,
    }
}

/// The ring density used for shadowing and launch risk, in `0.0..=1.0`.
///
/// Takes the worse of the summed per-planet component debris and the
/// colony ledger value, then caps at `1.0`: raw component debris is
/// deliberately uncapped (gambits, attrition), but a ring cannot block
/// more than all of the sky.
#[must_use]
pub fn kessler_effective_density(component_total: f32, ledger: f32) -> f32 {
    component_total.max(ledger).clamp(0.0, 1.0)
}

/// Sunlight multiplier under a ring of the given effective density:
/// inverse relationship, max 50% reduction at a saturated ring.
#[must_use]
pub fn kessler_shadow_multiplier(effective_density: f32) -> f32 {
    1.0 - (effective_density.clamp(0.0, 1.0) * 0.5)
}

/// Spec 444: feed the colony-level [`OrbitalDebris`] resource ledger
/// from ship destruction, scaled by ship class and capped at `1.0`.
///
/// The per-planet component feed stays in
/// [`debris_accumulation_system`] (legacy flat amounts, uncapped);
/// this system maintains the ledger the Layer-1 bridges and headless
/// panels read. No-ops when the ledger resource is absent.
pub fn accumulate_kessler_debris(
    mut events: EventReader<ShipDestroyedEvent>,
    ledger: Option<ResMut<OrbitalDebris>>,
) {
    let Some(mut ledger) = ledger else {
        // Still drain the reader so events do not pile up.
        for _ in events.read() {}
        return;
    };
    for event in events.read() {
        ledger.0 = (ledger.0 + debris_for_ship_class(&event.ship_class)).min(1.0);
    }
}

/// Spec 444: derive the surface [`SolarIllumination`] from the ring.
///
/// Runs before `update_solar_output_system` (and therefore before the
/// power grid) in the Economy set, so panels produce shadowed output
/// the same tick the ring thickens. No-ops when either resource is
/// absent (unit worlds, fresh schedule worlds).
///
/// [`SolarIllumination`]: crate::layer1::solar::SolarIllumination
pub fn apply_kessler_shadow(
    components: Query<&OrbitalDebris>,
    ledger: Option<Res<OrbitalDebris>>,
    illumination: Option<ResMut<crate::layer1::solar::SolarIllumination>>,
) {
    let Some(mut illumination) = illumination else {
        return;
    };
    let component_total: f32 = components.iter().map(|d| d.0).sum();
    let ledger_value = ledger.as_deref().map_or(0.0, |d| d.0);
    let density = kessler_effective_density(component_total, ledger_value);
    illumination.multiplier = kessler_shadow_multiplier(density);
}

/// System that applies damage to fleets in orbit if debris is high.
pub fn debris_attrition_system(
    mut commands: Commands,
    planet_query: Query<&OrbitalDebris>,
    mut fleet_query: Query<
        (
            Entity,
            &InOrbit,
            &mut FleetHealth,
            Option<&mut FleetComposition>,
        ),
        With<Fleet>,
    >,
    mut event_writer: EventWriter<ShipDestroyedEvent>,
) {
    for (entity, orbit, mut health, mut maybe_comp) in &mut fleet_query {
        let Ok(debris) = planet_query.get(orbit.parent) else {
            continue;
        };

        if debris.0 > 0.1 {
            // Damage based on debris amount
            let damage = debris.0 * 5.0;

            if let Some(ref mut comp) = maybe_comp {
                // Concrete fleet with ships
                let destroyed = comp.take_damage(damage);
                for ship_type in destroyed {
                    event_writer.send(ShipDestroyedEvent {
                        planet: orbit.parent,
                        ship_class: format!("{ship_type:?}"),
                    });
                }

                // Recalculate health from comp
                let total_health: f32 = comp.ships.iter().map(|s| s.health).sum();
                let max_health: f32 = comp.ships.iter().map(|s| s.max_health).sum();
                health.current = total_health;
                health.max = max_health;

                if comp.ships.is_empty() {
                    commands.entity(entity).despawn();
                }
            } else {
                // Abstract fleet
                health.current = (health.current - damage).max(0.0);
                if health.current <= 0.001 {
                    commands.entity(entity).despawn();
                    event_writer.send(ShipDestroyedEvent {
                        planet: orbit.parent,
                        ship_class: "Unknown Fleet".to_string(),
                    });
                }
            }
        }
    }
}

/// System that slowly decays orbital debris over time due to atmospheric drag.
pub fn debris_decay_system(mut query: Query<&mut OrbitalDebris>) {
    for mut debris in &mut query {
        if debris.0 > 0.0 {
            // Decay by 0.5% per tick
            debris.0 *= 0.995;
            // Floor at very low values to avoid floating point drift
            if debris.0 < 0.001 {
                debris.0 = 0.0;
            }
        }
    }
}

/// Calculates the risk of launch failure given the debris amount.
///
/// Returns a probability between `0.0` and `1.0`.
///
/// # Panics
/// Does not panic.
///
/// # Examples
/// ```
/// use scale::layer2::debris::calculate_launch_risk;
///
/// // A clear sky is safe
/// assert_eq!(calculate_launch_risk(0.0), 0.0);
///
/// // Extreme debris is capped to leave a small sliver of hope
/// assert!(calculate_launch_risk(2.0) <= 0.9);
/// ```
#[must_use]
pub fn calculate_launch_risk(debris_amount: f32) -> f32 {
    // Sigmoid or linear scaling
    // Spec test: calculate_launch_risk(0.8) > 0.5
    // Spec test: calculate_launch_risk(0.0) == 0.0

    // Linear capping at 0.9
    (debris_amount * 0.8).min(0.9)
}

/// Helper function to perform debris cleanup on a planet.
pub fn perform_cleanup(world: &mut World, planet: Entity, amount: f32) {
    if let Some(mut debris) = world.get_mut::<OrbitalDebris>(planet) {
        debris.0 = (debris.0 - amount).max(0.0);
    }
}
