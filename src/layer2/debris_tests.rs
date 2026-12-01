#[cfg(test)]
mod tests {
    use crate::layer2::debris::OrbitalDebris;
    use crate::layer2::debris::{
        debris_accumulation_system, debris_attrition_system, debris_decay_system,
    };
    use crate::layer2::events::{LaunchEvent, ShipDestroyedEvent};
    use crate::layer2::fleet::{Fleet, FleetHealth, InOrbit};
    use crate::layer2::system::SystemBody;
    use bevy_ecs::prelude::*;

    #[test]
    fn test_debris_decay() {
        let mut world = World::new();
        let planet = world.spawn((SystemBody, OrbitalDebris(1.0))).id();

        let mut schedule = Schedule::default();
        schedule.add_systems(debris_decay_system);
        schedule.run(&mut world);

        let debris = world.get::<OrbitalDebris>(planet).unwrap();
        assert!(debris.0 < 1.0, "Debris should decay over time");
        assert!(debris.0 > 0.9, "Decay should be slow");
    }

    #[test]
    fn test_debris_accumulation_on_launch() {
        let mut world = World::new();
        // Register events
        world.init_resource::<Events<LaunchEvent>>();
        world.init_resource::<Events<ShipDestroyedEvent>>();

        let planet = world.spawn((SystemBody, OrbitalDebris(0.0))).id();

        // Trigger Launch Event
        world.send_event(LaunchEvent {
            planet,
            success: true,
        });

        // Run System
        let mut schedule = Schedule::default();
        schedule.add_systems(debris_accumulation_system);
        schedule.run(&mut world);

        // Verify Debris Increase
        let debris = world.get::<OrbitalDebris>(planet).unwrap();
        assert!(debris.0 > 0.0, "Debris should increase after launch");
    }

    #[test]
    fn test_debris_accumulation_on_ship_destruction() {
        let mut world = World::new();
        world.init_resource::<Events<LaunchEvent>>();
        world.init_resource::<Events<ShipDestroyedEvent>>();

        let planet = world.spawn((SystemBody, OrbitalDebris(0.0))).id();

        // Trigger Destruction Event
        world.send_event(ShipDestroyedEvent {
            planet,
            ship_class: "Frigate".to_string(),
        });

        let mut schedule = Schedule::default();
        schedule.add_systems(debris_accumulation_system);
        schedule.run(&mut world);

        let debris = world.get::<OrbitalDebris>(planet).unwrap();
        // Should be higher than launch debris (0.05 vs 0.20 roughly)
        assert!(
            debris.0 >= 0.1,
            "Debris should increase significantly after ship destruction"
        );
    }

    #[test]
    fn test_orbit_attrition_damage() {
        let mut world = World::new();
        // Register events required by system
        world.init_resource::<Events<ShipDestroyedEvent>>();

        let planet = world.spawn((SystemBody, OrbitalDebris(0.5))).id(); // High debris

        let fleet = world
            .spawn((
                Fleet,
                InOrbit { parent: planet },
                FleetHealth {
                    current: 100.0,
                    max: 100.0,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(debris_attrition_system);
        schedule.run(&mut world);

        let health = world.get::<FleetHealth>(fleet).unwrap();
        assert!(
            health.current < 100.0,
            "Fleet should take damage from debris"
        );
    }

    #[test]
    fn test_fleet_destruction_from_debris() {
        let mut world = World::new();
        world.init_resource::<Events<ShipDestroyedEvent>>();

        let planet = world.spawn((SystemBody, OrbitalDebris(10.0))).id(); // Extreme debris

        let fleet = world
            .spawn((
                Fleet,
                InOrbit { parent: planet },
                FleetHealth {
                    current: 1.0,
                    max: 100.0,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems((debris_attrition_system, apply_deferred));
        schedule.run(&mut world);

        assert!(
            world.get::<Fleet>(fleet).is_none(),
            "Fleet should be destroyed by debris"
        );

        // Verify event emitted
        let events = world.resource::<Events<ShipDestroyedEvent>>();
        let mut reader = events.get_cursor();
        assert!(
            reader.read(events).count() > 0,
            "Should emit destruction event"
        );
    }

    #[test]
    fn test_launch_failure_risk_from_debris() {
        // This requires mocking RNG or checking probability calculation function directly
        let risk = crate::layer2::debris::calculate_launch_risk(0.8); // 80% debris
        assert!(risk > 0.5, "Risk should be high for high debris"); // High risk

        let risk_low = crate::layer2::debris::calculate_launch_risk(0.0);
        assert_eq!(risk_low, 0.0, "Risk should be zero for no debris");
    }

    #[test]
    fn test_debris_cleanup_action() {
        let mut world = World::new();
        let planet = world.spawn((SystemBody, OrbitalDebris(0.5))).id();

        // Assume a Cleanup Action system exists or simulate it
        crate::layer2::debris::perform_cleanup(&mut world, planet, 0.2);

        let debris = world.get::<OrbitalDebris>(planet).unwrap();
        assert!(
            (debris.0 - 0.3).abs() < 0.001,
            "Cleanup should reduce debris"
        );
    }

    // ---- Spec 444: Orbital Kessler Rings (adapted to real types) ----
    // Real types: OrbitalDebris is BOTH a planet component and the
    // colony resource ledger; ShipDestroyedEvent lives in
    // layer2::events with { planet, ship_class }; there is no
    // SolarIllumination in the spec sketch's form -- it is added to
    // layer1::nature::solar as the bridge resource the shadow system
    // writes and update_solar_output_system reads.

    #[test]
    fn test_444_ship_destruction_adds_debris_to_ledger() {
        use crate::layer2::debris::accumulate_kessler_debris;
        let mut world = World::new();
        world.init_resource::<Events<ShipDestroyedEvent>>();
        world.init_resource::<Events<LaunchEvent>>();
        world.insert_resource(OrbitalDebris(0.0));
        let planet = world.spawn((SystemBody, OrbitalDebris(0.0))).id();
        world.send_event(ShipDestroyedEvent {
            planet,
            ship_class: "Frigate".to_string(),
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(accumulate_kessler_debris);
        schedule.run(&mut world);
        assert!(
            world.resource::<OrbitalDebris>().0 > 0.0,
            "ShipDestroyedEvent should feed the kessler ledger"
        );
    }

    #[test]
    fn test_444_debris_scales_with_ship_class() {
        use crate::layer2::debris::debris_for_ship_class;
        assert!(debris_for_ship_class("Transport") > debris_for_ship_class("Frigate"));
        assert!(debris_for_ship_class("Frigate") > debris_for_ship_class("Scout"));
        assert!(debris_for_ship_class("Scout") > 0.0);
        // Unknown classes fall back to the legacy flat frigate amount.
        assert!((debris_for_ship_class("Unknown Fleet") - debris_for_ship_class("Frigate")).abs() < 1e-6);
    }

    #[test]
    fn test_444_ledger_caps_at_one() {
        use crate::layer2::debris::accumulate_kessler_debris;
        let mut world = World::new();
        world.init_resource::<Events<ShipDestroyedEvent>>();
        world.insert_resource(OrbitalDebris(0.95));
        let planet = world.spawn((SystemBody, OrbitalDebris(0.0))).id();
        world.send_event(ShipDestroyedEvent {
            planet,
            ship_class: "Transport".to_string(),
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(accumulate_kessler_debris);
        schedule.run(&mut world);
        assert!((world.resource::<OrbitalDebris>().0 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_444_high_debris_reduces_solar_efficiency() {
        use crate::layer1::solar::SolarIllumination;
        use crate::layer2::debris::apply_kessler_shadow;
        let mut world = World::new();
        world.insert_resource(OrbitalDebris(0.8));
        world.insert_resource(SolarIllumination::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_kessler_shadow);
        schedule.run(&mut world);
        let solar = world.resource::<SolarIllumination>();
        assert!(solar.multiplier < 1.0, "80% ring should dim sunlight");
        assert!((solar.multiplier - 0.6).abs() < 1e-4, "max 50% cut: 1 - 0.8*0.5 = 0.6, got {}", solar.multiplier);
    }

    #[test]
    fn test_444_shadow_applies_to_solar_output() {
        use crate::layer1::energy::PowerSource;
        use crate::layer1::solar::{update_solar_output_system, SolarCycle, SolarCycleState, SolarIllumination, SolarPower};
        let mut world = World::new();
        world.insert_resource(SolarCycleState { current_cycle: SolarCycle::Rising });
        world.insert_resource(SolarIllumination { multiplier: 0.5 });
        let panel = world.spawn((PowerSource { output: 0.0, ..Default::default() }, SolarPower { base_output: 10.0 })).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(update_solar_output_system);
        schedule.run(&mut world);
        let out = world.get::<PowerSource>(panel).unwrap().output;
        assert!((out - 5.0).abs() < 1e-4, "kessler shadow should halve solar output, got {out}");
    }

    #[test]
    fn test_444_launch_risk_rises_with_ring() {
        use crate::layer2::debris::{calculate_launch_risk, kessler_effective_density};
        assert_eq!(kessler_effective_density(0.0, 0.0), 0.0);
        assert!((kessler_effective_density(150.0, 0.0) - 1.0).abs() < 1e-6, "shadow density caps at 1.0");
        assert!(calculate_launch_risk(kessler_effective_density(0.8, 0.0)) > 0.5);
    }
}
