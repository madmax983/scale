//! Spec 448 REFACTOR tests: contiguous sub-grid load sharing, battery
//! surge degradation, and sparking/glow feedback. The spec's three RED
//! tests (overload heat, extreme-overload fire, battery buffering) live
//! adapted in `load_limits::tests` and are not duplicated here.

#[cfg(test)]
mod tests {
    use crate::layer1::energy::grid_instability::{
        degrade_battery_capacity, GridInstabilityTracker, BATTERY_DEGRADATION_RATE,
        MIN_BATTERY_CAPACITY, SPARK_RATIO,
    };
    use crate::layer1::energy::load_limits::{evaluate_grid_load_system, PowerCable};
    use crate::layer1::energy::{Battery, PowerConsumer};
    use crate::layer1::map::GridPosition;
    use crate::layer1::temperature::TemperatureGrid;
    use bevy_ecs::prelude::*;
    use bevy_ecs::system::RunSystemOnce;

    fn world_with_tracker() -> World {
        let mut world = World::new();
        world.init_resource::<Events<crate::layer1::chronicle::AddChronicleEvent>>();
        world.insert_resource(TemperatureGrid::new(20, 20, 0.0));
        world.insert_resource(GridInstabilityTracker::default());
        world
    }

    fn heat_at(world: &World, x: i32, y: i32) -> f32 {
        world
            .resource::<TemperatureGrid>()
            .get(x as usize, y as usize)
    }

    #[test]
    fn test_adjacent_parallel_cable_shares_load_and_prevents_overload() {
        // One cable of capacity 100 carrying 150 demand overheats alone;
        // a second adjacent cable of capacity 100 forms one contiguous
        // sub-grid (total capacity 200), so the shared ratio is 0.75
        // and neither cable overloads or heats.
        let mut world = world_with_tracker();
        let a = GridPosition { x: 5, y: 5 };
        let b = GridPosition { x: 6, y: 5 };
        let cable_a = world
            .spawn((
                PowerCable {
                    capacity: 100.0,
                    current_load: 0.0,
                },
                a,
            ))
            .id();
        let cable_b = world
            .spawn((
                PowerCable {
                    capacity: 100.0,
                    current_load: 0.0,
                },
                b,
            ))
            .id();
        world.spawn((
            PowerConsumer {
                demand: 150.0,
                active: true,
            },
            a,
        ));

        let _ = world.run_system_once(evaluate_grid_load_system);

        for e in [cable_a, cable_b] {
            let cable = world.get::<PowerCable>(e).unwrap();
            assert!(
                !cable.is_overloaded(),
                "shared sub-grid load must not overload either cable: load={} cap={}",
                cable.current_load,
                cable.capacity
            );
            assert!((cable.current_load - 75.0).abs() < 0.01);
        }
        assert_eq!(heat_at(&world, 5, 5), 0.0, "no overload, no heat");
        let tracker = world.resource::<GridInstabilityTracker>();
        assert_eq!(tracker.overloaded_cables, 0);
    }

    #[test]
    fn test_distant_cables_do_not_share_load() {
        // Same capacities, but the second cable is far away: no shared
        // sub-grid, so the loaded cable still overheats on its own.
        let mut world = world_with_tracker();
        let a = GridPosition { x: 5, y: 5 };
        let far = GridPosition { x: 15, y: 15 };
        let cable_a = world
            .spawn((
                PowerCable {
                    capacity: 100.0,
                    current_load: 0.0,
                },
                a,
            ))
            .id();
        world.spawn((
            PowerCable {
                capacity: 100.0,
                current_load: 0.0,
            },
            far,
        ));
        world.spawn((
            PowerConsumer {
                demand: 150.0,
                active: true,
            },
            a,
        ));

        let _ = world.run_system_once(evaluate_grid_load_system);

        let cable = world.get::<PowerCable>(cable_a).unwrap();
        assert!(cable.is_overloaded());
        assert!(heat_at(&world, 5, 5) > 0.0, "isolated overload must heat");
        assert_eq!(
            world.resource::<GridInstabilityTracker>().overloaded_cables,
            1
        );
    }

    #[test]
    fn test_battery_surge_buffering_degrades_capacity_permanently() {
        // Battery buffers a 150-demand surge on a 100-capacity cable.
        // It discharges 100 (its throughput), so capacity permanently
        // loses 100 * BATTERY_DEGRADATION_RATE and charge clamps.
        let mut world = world_with_tracker();
        let pos = GridPosition { x: 2, y: 2 };
        world.spawn((
            PowerCable {
                capacity: 100.0,
                current_load: 0.0,
            },
            pos,
        ));
        let battery = world
            .spawn((
                Battery {
                    capacity: 500.0,
                    charge: 500.0,
                    max_throughput: 100.0,
                },
                pos,
            ))
            .id();
        world.spawn((
            PowerConsumer {
                demand: 150.0,
                active: true,
            },
            pos,
        ));

        let _ = world.run_system_once(evaluate_grid_load_system);

        let bat = world.get::<Battery>(battery).unwrap();
        let expected_loss = 100.0 * BATTERY_DEGRADATION_RATE;
        assert!(
            (bat.capacity - (500.0 - expected_loss)).abs() < 0.01,
            "surge buffering must degrade max capacity, got {}",
            bat.capacity
        );
        assert!(bat.charge <= bat.capacity, "charge clamps to degraded cap");
        let tracker = world.resource::<GridInstabilityTracker>();
        assert!((tracker.total_battery_capacity_lost - expected_loss).abs() < 0.01);
        assert_eq!(tracker.surge_buffer_events, 1);
        // And the surge was still buffered: no heat on the tile.
        assert_eq!(heat_at(&world, 2, 2), 0.0);
    }

    #[test]
    fn test_ordinary_battery_discharge_does_not_degrade() {
        // Demand (80) is within cable capacity (100): the battery still
        // discharges in the existing lane, but that is not a surge, so
        // no degradation.
        let mut world = world_with_tracker();
        let pos = GridPosition { x: 2, y: 2 };
        world.spawn((
            PowerCable {
                capacity: 100.0,
                current_load: 0.0,
            },
            pos,
        ));
        let battery = world
            .spawn((
                Battery {
                    capacity: 500.0,
                    charge: 500.0,
                    max_throughput: 100.0,
                },
                pos,
            ))
            .id();
        world.spawn((
            PowerConsumer {
                demand: 80.0,
                active: true,
            },
            pos,
        ));

        let _ = world.run_system_once(evaluate_grid_load_system);

        let bat = world.get::<Battery>(battery).unwrap();
        assert_eq!(bat.capacity, 500.0, "non-surge discharge must not degrade");
        assert_eq!(
            world
                .resource::<GridInstabilityTracker>()
                .surge_buffer_events,
            0
        );
    }

    #[test]
    fn test_degrade_helper_floors_at_minimum_capacity() {
        assert_eq!(degrade_battery_capacity(500.0, 0.0), 0.0);
        let loss = degrade_battery_capacity(2.0, 100.0);
        assert!((2.0 - loss - MIN_BATTERY_CAPACITY).abs() < 0.001);
        assert_eq!(degrade_battery_capacity(MIN_BATTERY_CAPACITY, 100.0), 0.0);
    }

    #[test]
    fn test_sparking_and_glow_thresholds() {
        let calm = PowerCable {
            capacity: 100.0,
            current_load: 90.0,
        };
        assert!(!calm.is_overloaded());
        assert!(!calm.is_sparking());
        assert_eq!(calm.glow_intensity(), 0.0);

        let hot = PowerCable {
            capacity: 100.0,
            current_load: 120.0,
        };
        assert!(hot.is_overloaded());
        assert!(!hot.is_sparking());
        assert!(hot.glow_intensity() > 0.0 && hot.glow_intensity() < 1.0);

        let sparking = PowerCable {
            capacity: 100.0,
            current_load: 100.0 * SPARK_RATIO,
        };
        assert!(
            sparking.is_sparking(),
            "1.5x load must spark before 2x ignition"
        );
        assert_eq!(sparking.glow_intensity(), 1.0);
    }

    #[test]
    fn test_tracker_counts_sparking_cables() {
        let mut world = world_with_tracker();
        let pos = GridPosition { x: 4, y: 4 };
        world.spawn((
            PowerCable {
                capacity: 50.0,
                current_load: 0.0,
            },
            pos,
        ));
        // 80 demand: ratio 1.6 — sparking and heating, but below the
        // 2.0x deterministic ignition threshold, so no fire yet.
        world.spawn((
            PowerConsumer {
                demand: 80.0,
                active: true,
            },
            pos,
        ));

        let _ = world.run_system_once(evaluate_grid_load_system);

        let tracker = world.resource::<GridInstabilityTracker>();
        assert_eq!(tracker.overloaded_cables, 1);
        assert_eq!(tracker.sparking_cables, 1);
        assert!((tracker.max_ratio - 1.6).abs() < 0.01);
        assert!(heat_at(&world, 4, 4) > 0.0);
    }
}
