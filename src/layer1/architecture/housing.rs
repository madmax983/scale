//! Housing and population shelter management.
//!
//! Housing provides shelter for Pops, allowing them to recover from fatigue (Rest).
//! Without housing, pops will sleep on the ground (recovering slower and taking penalties).
//!
//! # Key Concepts
//!
//! * **Housing**: A component on buildings that tracks capacity and residents.
//! * **Assignment**: Pops are assigned to a specific housing entity.
//! * **Restoration**: The `restore_rest_in_housing_system` ticks up the rest need of residents.

use crate::layer1::needs::Needs;
use crate::layer1::pop::Pop;
use bevy_ecs::prelude::*;

/// Housing component - provides shelter and rest for pops.
///
/// Attached to buildings like Cabins or Dormitories.
///
/// # Examples
///
/// ```
/// use scale::layer1::housing::Housing;
///
/// let housing = Housing {
///     capacity: 5,
///     residents: Vec::new(),
/// };
/// assert_eq!(housing.capacity, 5);
/// ```
#[derive(Component)]
pub struct Housing {
    /// Maximum number of residents this housing can hold.
    pub capacity: usize,
    /// List of residents currently assigned to this housing.
    pub residents: Vec<Entity>,
}

impl Default for Housing {
    fn default() -> Self {
        Self {
            capacity: 2,
            residents: Vec::new(),
        }
    }
}

const REST_RESTORE_PER_TICK: f32 = 0.05; // Full rest in ~20 ticks

/// Restores rest for all pops residing in housing.
///
/// This system should run every tick. It iterates over all housing entities
/// and applies rest restoration to their assigned residents.
///
/// # Examples
///
/// ```
/// use scale::layer1::housing::{Housing, restore_rest_in_housing_system};
/// use scale::layer1::needs::Needs;
/// use scale::layer1::pop::Pop;
/// use scale::layer1::building::{Building, BuildingType};
/// use scale::layer1::GridPosition;
/// use bevy_ecs::prelude::*;
/// use bevy_ecs::system::RunSystemOnce;
///
/// let mut world = World::new();
///
/// // Create a tired pop
/// let pop = world.spawn((Pop, Needs { rest: 0.1, ..Default::default() })).id();
///
/// // Assign to housing
/// world.spawn((
///     Housing {
///         capacity: 1,
///         residents: vec![pop],
///     },
///     Building { building_type: BuildingType::Housing },
///     GridPosition { x: 0, y: 0 },
/// ));
///
/// // Run system
/// world.run_system_once(restore_rest_in_housing_system).unwrap();
///
/// // Check result
/// let needs = world.get::<Needs>(pop).unwrap();
/// assert!(needs.rest > 0.1);
/// ```
pub fn restore_rest_in_housing_system(
    housing_query: Query<(
        &Housing,
        &crate::layer1::building::Building,
        &crate::layer1::GridPosition,
    )>,
    mut needs_query: Query<&mut Needs>,
    zone_grid: Option<Res<crate::layer1::zone::ZoneGrid>>,
    noise_map: Option<Res<crate::layer1::acoustic::NoiseMap>>,
    psychic_background: Option<Res<crate::layer2::environment::PsychicBackground>>,
) {
    // Spec 467: psychic background radiation degrades sleep
    // efficiency — under a screaming sky, housing restores less
    // rest per tick (composed like the zone/noise factors).
    let psychic_efficiency = psychic_background.as_ref().map_or(1.0, |bg| {
        crate::layer2::environment::psychic_sleep_efficiency(bg.intensity)
    });
    for (housing, building, pos) in &housing_query {
        let zone_bonus = zone_grid.as_ref().map_or(0.0, |grid| {
            let zone = grid.get(pos.x, pos.y);
            crate::layer1::zone::calculate_zone_bonus(zone, building.building_type)
        });

        let noise_penalty = noise_map
            .as_ref()
            .map_or(0.0, |map| map.get(pos.x, pos.y) * 0.5);

        for &resident in &housing.residents {
            if let Ok(mut needs) = needs_query.get_mut(resident) {
                let amount = REST_RESTORE_PER_TICK
                    * (1.0 + zone_bonus)
                    * (1.0 - noise_penalty)
                    * psychic_efficiency;
                needs.rest = (needs.rest + amount).min(1.0);
            }
        }
    }
}

/// Removes dead residents from housing.
///
/// This creates a self-healing relationship between housing and pops.
/// If a pop dies (despawns), this system ensures the housing slot is freed.
///
/// # Examples
///
/// ```
/// use scale::layer1::housing::{Housing, clean_dead_residents_system};
/// use scale::layer1::pop::Pop;
/// use bevy_ecs::prelude::*;
/// use bevy_ecs::system::RunSystemOnce;
///
/// let mut world = World::new();
/// let pop = world.spawn(Pop).id();
/// let housing = world.spawn(Housing {
///     capacity: 1,
///     residents: vec![pop],
/// }).id();
///
/// // Kill pop
/// world.despawn(pop);
///
/// // Cleanup
/// world.run_system_once(clean_dead_residents_system).unwrap();
///
/// // Verify
/// let h = world.get::<Housing>(housing).unwrap();
/// assert!(h.residents.is_empty());
/// ```
pub fn clean_dead_residents_system(mut housing_query: Query<&mut Housing>, pop_query: Query<&Pop>) {
    for mut housing in &mut housing_query {
        housing
            .residents
            .retain(|&resident| pop_query.get(resident).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::building::{Building, BuildingType};
    use crate::layer1::needs::Needs;
    use crate::layer1::pop::Pop;
    use crate::layer1::GridPosition;
    use bevy_ecs::system::RunSystemOnce;

    #[test]
    fn test_housing_default() {
        let housing = Housing::default();
        assert_eq!(housing.capacity, 2);
        assert!(housing.residents.is_empty());
    }

    #[test]
    fn test_housing_add_resident() {
        let mut world = World::new();
        let pop_entity = world.spawn(Pop).id();

        let mut housing = Housing::default();
        housing.residents.push(pop_entity);

        assert_eq!(housing.residents.len(), 1);
        assert_eq!(housing.residents[0], pop_entity);
    }

    #[test]
    fn test_housing_capacity_limit() {
        let housing = Housing::default();
        assert!(housing.residents.len() < housing.capacity + 1); // Check against logic, here just ensures < capacity if filled
                                                                 // Spec test:
        assert!(housing.residents.len() < housing.capacity); // 0 < 2
    }

    #[test]
    fn test_restore_rest_in_housing_system() {
        let mut world = World::new();

        let pop = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.5,
                    rest: 0.3,
                    ..Default::default()
                },
            ))
            .id();

        let mut housing = Housing::default();
        housing.residents.push(pop);
        world.spawn((
            housing,
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 0, y: 0 },
        ));

        let rest_before = world.get::<Needs>(pop).unwrap().rest;
        world
            .run_system_once(restore_rest_in_housing_system)
            .unwrap();
        let rest_after = world.get::<Needs>(pop).unwrap().rest;

        assert!(rest_after > rest_before, "Rest should increase");
        assert!(rest_after <= 1.0, "Rest should not exceed 1.0");
    }

    #[test]
    fn test_restore_rest_capped_at_one() {
        let mut world = World::new();

        let pop = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.5,
                    rest: 0.99,
                    ..Default::default()
                },
            ))
            .id();

        let mut housing = Housing::default();
        housing.residents.push(pop);
        world.spawn((
            housing,
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 0, y: 0 },
        ));

        world
            .run_system_once(restore_rest_in_housing_system)
            .unwrap();
        let rest = world.get::<Needs>(pop).unwrap().rest;

        assert!((rest - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_restore_rest_multiple_residents() {
        let mut world = World::new();

        let pop1 = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.5,
                    rest: 0.4,
                    ..Default::default()
                },
            ))
            .id();
        let pop2 = world
            .spawn((
                Pop,
                Needs {
                    hunger: 0.5,
                    rest: 0.3,
                    ..Default::default()
                },
            ))
            .id();

        let mut housing = Housing::default();
        housing.residents.push(pop1);
        housing.residents.push(pop2);
        world.spawn((
            housing,
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 0, y: 0 },
        ));

        world
            .run_system_once(restore_rest_in_housing_system)
            .unwrap();

        assert!(world.get::<Needs>(pop1).unwrap().rest > 0.4);
        assert!(world.get::<Needs>(pop2).unwrap().rest > 0.3);
    }

    #[test]
    fn test_clean_dead_residents_system() {
        let mut world = World::new();

        let pop1 = world.spawn(Pop).id();
        let pop2 = world.spawn(Pop).id();

        let mut housing = Housing::default();
        housing.residents.push(pop1);
        housing.residents.push(pop2);
        let housing_entity = world.spawn(housing).id();

        // Kill one pop
        world.despawn(pop1);

        world.run_system_once(clean_dead_residents_system).unwrap();

        let housing = world.get::<Housing>(housing_entity).unwrap();
        assert_eq!(housing.residents.len(), 1);
        assert_eq!(housing.residents[0], pop2);
    }

    #[test]
    fn test_clean_dead_residents_empty() {
        let mut world = World::new();

        let pop = world.spawn(Pop).id();
        let mut housing = Housing::default();
        housing.residents.push(pop);
        let housing_entity = world.spawn(housing).id();

        // Kill the pop
        world.despawn(pop);

        world.run_system_once(clean_dead_residents_system).unwrap();

        let housing = world.get::<Housing>(housing_entity).unwrap();
        assert!(housing.residents.is_empty());
    }

    #[test]
    fn test_housing_component_with_building() {
        let mut world = World::new();

        world.spawn((
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 5, y: 5 },
            Housing::default(),
        ));

        let count = world.query::<(&Building, &Housing)>().iter(&world).count();
        assert_eq!(count, 1);
    }

    #[test]
    fn test_restore_rest_with_zone_bonus() {
        let mut world = World::new();
        // Setup Grid
        let mut zone_grid = crate::layer1::zone::ZoneGrid::new(10, 10);
        zone_grid.set(0, 0, crate::layer1::zone::ZoneType::Bedroom);
        world.insert_resource(zone_grid);

        let pop = world
            .spawn((
                Pop,
                Needs {
                    rest: 0.5,
                    ..Default::default()
                },
            ))
            .id();

        world.spawn((
            Housing {
                capacity: 1,
                residents: vec![pop],
            },
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 0, y: 0 },
        ));

        // Base restore: 0.05. Bonus (Bedroom): 0.2. Total: 0.05 * 1.2 = 0.06.
        world
            .run_system_once(restore_rest_in_housing_system)
            .unwrap();
        let needs = world.get::<Needs>(pop).unwrap();

        assert!(
            (needs.rest - 0.56).abs() < f32::EPSILON,
            "Expected 0.56 (0.5 + 0.06), got {}",
            needs.rest
        );
    }

    #[test]
    fn test_restore_rest_psychic_background_halves_sleep_efficiency() {
        // Spec 467: at intensity 1.0 the psychic efficiency factor is
        // 0.5, so a resident gains half the usual rest per tick.
        let mut world = World::new();
        let bg = crate::layer2::environment::PsychicBackground {
            intensity: 1.0,
            ..Default::default()
        };
        world.insert_resource(bg);

        let pop = world
            .spawn((
                Pop,
                Needs {
                    rest: 0.5,
                    ..Default::default()
                },
            ))
            .id();

        world.spawn((
            Housing {
                capacity: 1,
                residents: vec![pop],
            },
            Building {
                building_type: BuildingType::Housing,
            },
            GridPosition { x: 0, y: 0 },
        ));

        world
            .run_system_once(restore_rest_in_housing_system)
            .unwrap();
        let needs = world.get::<Needs>(pop).unwrap();

        // 0.5 + 0.05 * 0.5 = 0.525 (vs 0.55 in quiet space).
        assert!(
            (needs.rest - 0.525).abs() < f32::EPSILON,
            "Expected 0.525 under a screaming sky, got {}",
            needs.rest
        );
    }
}
