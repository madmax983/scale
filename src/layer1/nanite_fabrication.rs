//! Spec 453 — Nanite Fabrication.
//!
//! Nanoforges are advanced buildings that print goods instantly — no pop,
//! no labor ticks — by converting colony mass (metal) and energy (fuel)
//! directly into a finished item. The price of that convenience is
//! containment: every production cycle degrades the forge's containment
//! field a little, so its breach risk accumulates until a maintenance
//! pass resets it. When a breach wins the roll, the forge's nanite swarm
//! escapes as Grey Goo: a self-replicating tile that consumes adjacent
//! buildings and loose resource matter to copy itself, capped so a
//! runaway swarm cannot grow without bound.

use crate::layer1::building::Building;
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::inventory::{Inventory, InventoryItem};
use crate::layer1::items::ItemType;
use crate::layer1::map::GridPosition;
use crate::layer1::resources::{ColonyResources, ResourceItem};
use bevy_ecs::prelude::*;
use rand::Rng;

/// Colony metal consumed per fabrication cycle (the "raw mass" input).
pub const PRODUCTION_MASS_COST: f32 = 5.0;
/// Colony fuel consumed per fabrication cycle (the energy input).
pub const PRODUCTION_ENERGY_COST: f32 = 2.0;
/// Breach risk of a freshly built / freshly maintained nanoforge.
/// The containment roll runs every tick, so this is a per-tick
/// probability: 0.001 gives a dormant forge a ~1000-tick mean time
/// to breach, while production wear (below) shortens that fast.
pub const BASE_BREACH_RISK: f32 = 0.001;
/// Breach risk added per successful production cycle (spec §5:
/// containment degrades with use until maintenance resets it).
/// A forge printing every tick without maintenance accumulates
/// enough wear to breach within a few hundred ticks.
pub const BREACH_RISK_PER_CYCLE: f32 = 0.00005;
/// Grey Goo replication progress gained per tick (50 ticks to replicate).
pub const GOO_REPLICATION_PER_TICK: f32 = 0.02;
/// Hard cap on simultaneous Grey Goo tiles (spec §7: replication is
/// capped so a swarm can never run away into unbounded growth).
pub const MAX_GREY_GOO: usize = 512;

/// Chronicle text emitted (Major) when a containment breach is handled.
/// Public so the IP-guard test can inspect it.
pub const BREACH_CHRONICLE_TEXT: &str =
    "Catastrophic Containment Breach! Grey goo unleashed";

/// Every public-facing string in this module, for the IP-guard test.
pub fn nanite_public_strings() -> Vec<String> {
    vec![
        BREACH_CHRONICLE_TEXT.to_string(),
        "Nanoforge".to_string(),
        "Grey Goo".to_string(),
        "Containment Breach".to_string(),
    ]
}

/// A nanoforge: instant, labor-free fabrication at a containment risk.
#[derive(Component, Default)]
pub struct Nanoforge {
    /// The item this forge prints each cycle, if configured.
    pub active_recipe: Option<ItemType>,
    /// Probability (0.0–1.0) that any given tick's containment roll
    /// breaches. Accumulates with production; reset by maintenance.
    pub breach_risk: f32,
}

impl Nanoforge {
    /// Maintenance pass: reseat the containment field, resetting the
    /// accumulated breach risk to the fresh-forge baseline (spec §5).
    pub fn perform_maintenance(&mut self) {
        self.breach_risk = BASE_BREACH_RISK;
    }
}

/// A tile of escaped nanites. Accumulates replication progress and, once
/// charged, consumes an adjacent building or resource pile to copy
/// itself onto that tile.
#[derive(Component, Default)]
pub struct GreyGoo {
    /// 0.0–1.0; reaching 1.0 lets the tile replicate into adjacent matter.
    pub replication_progress: f32,
}

/// Fired when a nanoforge's containment roll fails. Handled by
/// [`containment_breach_system`].
#[derive(Event)]
pub struct ContainmentBreachEvent {
    /// The nanoforge that breached.
    pub source_entity: Entity,
    /// Where the forge stood (the first Grey Goo tile spawns here).
    pub position: GridPosition,
}

/// Instant fabrication: each nanoforge rolls containment, then — given
/// mass + energy in the colony stockpile and room in its own output
/// buffer — prints one item with no labor. Each successful cycle
/// accumulates breach risk (spec §5).
pub fn nanite_fabrication_system(
    mut query: Query<(
        Entity,
        &mut Nanoforge,
        Option<&mut Inventory>,
        Option<&GridPosition>,
    )>,
    mut resources: ResMut<ColonyResources>,
    mut breach_events: EventWriter<ContainmentBreachEvent>,
) {
    let mut rng = rand::thread_rng();

    for (entity, mut forge, mut inventory_opt, pos_opt) in query.iter_mut() {
        // Containment roll first: a breached forge produces nothing.
        if rng.gen::<f32>() < forge.breach_risk {
            let pos = pos_opt.copied().unwrap_or(GridPosition { x: 0, y: 0 });
            breach_events.send(ContainmentBreachEvent {
                source_entity: entity,
                position: pos,
            });
            continue;
        }

        // Instant production: no pop, no labor ticks — just inputs.
        let Some(recipe) = forge.active_recipe else {
            continue;
        };
        if resources.metal < PRODUCTION_MASS_COST || resources.fuel < PRODUCTION_ENERGY_COST {
            continue;
        }
        let Some(inv) = inventory_opt.as_mut() else {
            continue;
        };
        if !inv.try_add(InventoryItem {
            item_type: recipe,
            entity: None,
        }) {
            continue; // Output buffer full: don't burn inputs.
        }
        resources.metal -= PRODUCTION_MASS_COST;
        resources.fuel -= PRODUCTION_ENERGY_COST;
        // Containment degrades with every cycle until maintenance.
        forge.breach_risk = (forge.breach_risk + BREACH_RISK_PER_CYCLE).min(1.0);
    }
}

/// Dedicated containment-breach handler (spec §7): the breached forge is
/// destroyed, the first Grey Goo tile spawns at the forge's location,
/// and a Major chronicle entry records the catastrophe.
pub fn containment_breach_system(
    mut commands: Commands,
    mut breach_events: EventReader<ContainmentBreachEvent>,
    mut chronicle_events: EventWriter<AddChronicleEvent>,
) {
    for event in breach_events.read() {
        if let Some(mut entity_commands) = commands.get_entity(event.source_entity) {
            entity_commands.despawn();
        }
        commands.spawn((
            GreyGoo {
                replication_progress: 0.0,
            },
            event.position,
        ));
        chronicle_events.send(AddChronicleEvent {
            text: format!(
                "{} at ({}, {}).",
                BREACH_CHRONICLE_TEXT, event.position.x, event.position.y
            ),
            importance: EventImportance::Major,
        });
    }
}

/// Grey Goo replication: every goo tile charges up over time; a charged
/// tile consumes one orthogonally adjacent building or loose resource
/// pile and copies itself onto that tile. Replication only ever lands
/// on a tile already occupied by consumed matter (in-world by
/// construction) and stops entirely at [`MAX_GREY_GOO`] tiles, so the
/// swarm is bounded.
pub fn grey_goo_replication_system(
    mut commands: Commands,
    mut goo_query: Query<(&mut GreyGoo, &GridPosition)>,
    building_query: Query<(Entity, &GridPosition), With<Building>>,
    resource_query: Query<(Entity, &GridPosition), With<ResourceItem>>,
) {
    let goo_count = goo_query.iter().count();
    let mut planned: Vec<(Entity, GridPosition)> = Vec::new();

    for (mut goo, goo_pos) in goo_query.iter_mut() {
        goo.replication_progress =
            (goo.replication_progress + GOO_REPLICATION_PER_TICK).min(1.0);
        if goo.replication_progress < 1.0 {
            continue;
        }
        if goo_count + planned.len() >= MAX_GREY_GOO {
            continue; // Cap reached: the swarm can grow no further.
        }
        // Buildings first (the tasty infrastructure), then loose matter.
        let target = building_query
            .iter()
            .find(|(_, pos)| goo_pos.distance_manhattan(**pos) == 1)
            .or_else(|| {
                resource_query
                    .iter()
                    .find(|(_, pos)| goo_pos.distance_manhattan(**pos) == 1)
            });
        if let Some((target_entity, target_pos)) = target {
            if planned.iter().any(|(e, _)| *e == target_entity) {
                continue; // A neighbouring goo already claimed this tile.
            }
            planned.push((target_entity, *target_pos));
            goo.replication_progress = 0.0;
        }
    }

    for (target_entity, target_pos) in planned {
        commands.entity(target_entity).despawn();
        commands.spawn((
            GreyGoo {
                replication_progress: 0.0,
            },
            target_pos,
        ));
    }
}

/// Census for headless STATS: (nanoforge count, grey goo tiles, highest
/// breach risk across live forges).
pub fn nanite_stats(world: &mut World) -> (usize, usize, f32) {
    let mut forge_query = world.query::<&Nanoforge>();
    let mut forges = 0usize;
    let mut max_risk = 0.0f32;
    for forge in forge_query.iter(world) {
        forges += 1;
        max_risk = max_risk.max(forge.breach_risk);
    }
    let mut goo_query = world.query::<&GreyGoo>();
    let goo = goo_query.iter(world).count();
    (forges, goo, max_risk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::building::BuildingType;
    use bevy_app::App;
    use bevy_app::Update;
    use bevy_ecs::event::Events;

    #[test]
    fn test_nanoforge_instant_production() {
        let mut app = App::new();
        app.add_event::<ContainmentBreachEvent>();
        app.add_systems(Update, nanite_fabrication_system);

        app.insert_resource(ColonyResources {
            metal: 50.0,
            fuel: 20.0,
            ..Default::default()
        });

        let forge_entity = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Nanoforge,
                },
                Nanoforge {
                    active_recipe: Some(ItemType::Tool),
                    breach_risk: 0.0,
                },
                Inventory::default(),
            ))
            .id();

        app.update();

        let res = app.world().get_resource::<ColonyResources>().unwrap();
        assert!(res.metal < 50.0);

        let inventory_after = app.world().get::<Inventory>(forge_entity).unwrap();
        assert!(inventory_after
            .items
            .iter()
            .any(|i| i.item_type == ItemType::Tool));
    }

    #[test]
    fn test_nanoforge_containment_breach_event() {
        let mut app = App::new();
        app.add_event::<ContainmentBreachEvent>();
        app.add_systems(Update, nanite_fabrication_system);

        app.insert_resource(ColonyResources::default());

        let forge_entity = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Nanoforge,
                },
                Nanoforge {
                    active_recipe: Some(ItemType::Tool),
                    breach_risk: 1.0, // Guaranteed breach
                },
            ))
            .id();

        app.update();

        let events = app.world().resource::<Events<ContainmentBreachEvent>>();
        let mut cursor = events.get_cursor();
        let breach_events: Vec<_> = cursor.read(events).collect();

        assert_eq!(breach_events.len(), 1);
        assert_eq!(breach_events[0].source_entity, forge_entity);
    }

    #[test]
    fn test_grey_goo_replication() {
        let mut app = App::new();
        app.add_systems(Update, grey_goo_replication_system);

        let pos_goo = GridPosition { x: 10, y: 10 };
        let pos_target = GridPosition { x: 10, y: 11 };

        let target_entity = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Housing,
                },
                pos_target,
            ))
            .id();

        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 1.0,
            },
            pos_goo,
        ));

        app.update();

        assert!(
            app.world().get_entity(target_entity).is_err()
                || app.world().get::<Building>(target_entity).is_none()
        );

        let mut new_goo_found = false;
        let mut query = app.world_mut().query::<(&GreyGoo, &GridPosition)>();
        for (_, pos) in query.iter(app.world()) {
            if pos.x == 10 && pos.y == 11 {
                new_goo_found = true;
                break;
            }
        }
        assert!(
            new_goo_found,
            "Grey Goo failed to replicate to adjacent tile."
        );
    }
}

#[cfg(test)]
mod spec453_tests {
    use super::*;
    use crate::layer1::building::BuildingType;
    use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
    use crate::layer1::resources::ResourceType;
    use bevy_app::App;
    use bevy_app::Update;
    use bevy_ecs::event::Events;
    use bevy_ecs::schedule::IntoSystemConfigs;

    fn forge_bundle(risk: f32) -> (Building, Nanoforge, Inventory) {
        (
            Building {
                building_type: BuildingType::Nanoforge,
            },
            Nanoforge {
                active_recipe: Some(ItemType::Tool),
                breach_risk: risk,
            },
            Inventory::default(),
        )
    }

    #[test]
    fn test_production_consumes_mass_and_energy_and_accumulates_risk() {
        let mut app = App::new();
        app.add_event::<ContainmentBreachEvent>();
        app.add_systems(Update, nanite_fabrication_system);
        app.insert_resource(ColonyResources {
            metal: 50.0,
            fuel: 20.0,
            ..Default::default()
        });
        let forge_entity = app.world_mut().spawn(forge_bundle(0.0)).id();
        app.update();
        let res = app.world().get_resource::<ColonyResources>().unwrap();
        assert!((res.metal - (50.0 - PRODUCTION_MASS_COST)).abs() < 0.001);
        assert!((res.fuel - (20.0 - PRODUCTION_ENERGY_COST)).abs() < 0.001);
        let inv = app.world().get::<Inventory>(forge_entity).unwrap();
        assert!(inv.items.iter().any(|i| i.item_type == ItemType::Tool));
        let forge = app.world().get::<Nanoforge>(forge_entity).unwrap();
        assert!((forge.breach_risk - BREACH_RISK_PER_CYCLE).abs() < 0.0001);
    }

    #[test]
    fn test_production_requires_energy() {
        let mut app = App::new();
        app.add_event::<ContainmentBreachEvent>();
        app.add_systems(Update, nanite_fabrication_system);
        app.insert_resource(ColonyResources {
            metal: 50.0,
            fuel: 0.0,
            ..Default::default()
        });
        let forge_entity = app.world_mut().spawn(forge_bundle(0.0)).id();
        app.update();
        let res = app.world().get_resource::<ColonyResources>().unwrap();
        assert!((res.metal - 50.0).abs() < 0.001);
        let inv = app.world().get::<Inventory>(forge_entity).unwrap();
        assert!(inv.items.is_empty());
    }

    #[test]
    fn test_maintenance_resets_breach_risk() {
        let mut forge = Nanoforge {
            active_recipe: Some(ItemType::Tool),
            breach_risk: 0.87,
        };
        forge.perform_maintenance();
        assert!((forge.breach_risk - BASE_BREACH_RISK).abs() < 0.0001);
    }

    #[test]
    fn test_breach_handler_spawns_goo_destroys_forge_and_chronicles() {
        let mut app = App::new();
        app.add_event::<ContainmentBreachEvent>();
        app.add_event::<AddChronicleEvent>();
        app.add_systems(
            Update,
            (
                nanite_fabrication_system,
                containment_breach_system.after(nanite_fabrication_system),
            ),
        );
        app.insert_resource(ColonyResources::default());
        let forge_entity = app
            .world_mut()
            .spawn((forge_bundle(1.0), GridPosition { x: 7, y: 9 }))
            .id();
        app.update();
        app.update();
        assert!(
            app.world().get_entity(forge_entity).is_err(),
            "breach must destroy the forge"
        );
        let mut q = app.world_mut().query::<(&GreyGoo, &GridPosition)>();
        let goos: Vec<_> = q.iter(app.world()).collect();
        assert_eq!(goos.len(), 1);
        assert_eq!((goos[0].1.x, goos[0].1.y), (7, 9));
        let events = app.world().resource::<Events<AddChronicleEvent>>();
        let mut cursor = events.get_cursor();
        let chron: Vec<_> = cursor.read(events).collect();
        assert_eq!(chron.len(), 1);
        assert_eq!(chron[0].importance, EventImportance::Major);
        assert!(chron[0].text.contains("Grey goo"));
    }

    #[test]
    fn test_grey_goo_replication_progress_accumulates() {
        let mut app = App::new();
        app.add_systems(Update, grey_goo_replication_system);
        let target = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Housing,
                },
                GridPosition { x: 10, y: 11 },
            ))
            .id();
        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 0.0,
            },
            GridPosition { x: 10, y: 10 },
        ));
        for _ in 0..60 {
            app.update();
        }
        assert!(app.world().get_entity(target).is_err());
        let mut q = app.world_mut().query::<(&GreyGoo, &GridPosition)>();
        assert!(q
            .iter(app.world())
            .any(|(_, p)| p.x == 10 && p.y == 11));
    }

    #[test]
    fn test_grey_goo_consumes_resource_item() {
        let mut app = App::new();
        app.add_systems(Update, grey_goo_replication_system);
        let item = app
            .world_mut()
            .spawn((
                crate::layer1::resources::ResourceItem {
                    resource_type: ResourceType::Metal,
                    amount: 5.0,
                },
                GridPosition { x: 3, y: 4 },
            ))
            .id();
        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 1.0,
            },
            GridPosition { x: 3, y: 3 },
        ));
        app.update();
        assert!(app.world().get_entity(item).is_err());
        let mut q = app.world_mut().query::<(&GreyGoo, &GridPosition)>();
        assert!(q.iter(app.world()).any(|(_, p)| p.x == 3 && p.y == 4));
    }

    #[test]
    fn test_grey_goo_replication_capped() {
        let mut app = App::new();
        app.add_systems(Update, grey_goo_replication_system);
        let target = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Housing,
                },
                GridPosition { x: 10, y: 11 },
            ))
            .id();
        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 1.0,
            },
            GridPosition { x: 10, y: 10 },
        ));
        for i in 0..MAX_GREY_GOO {
            app.world_mut().spawn((
                GreyGoo {
                    replication_progress: 0.0,
                },
                GridPosition {
                    x: 500 + (i as i32 % 50),
                    y: 500 + (i as i32 / 50),
                },
            ));
        }
        app.update();
        assert!(
            app.world().get_entity(target).is_ok(),
            "cap must stop replication"
        );
    }

    #[test]
    fn test_grey_goo_no_adjacent_matter_no_replication() {
        let mut app = App::new();
        app.add_systems(Update, grey_goo_replication_system);
        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 1.0,
            },
            GridPosition { x: 0, y: 0 },
        ));
        app.update();
        let mut q = app.world_mut().query::<&GreyGoo>();
        assert_eq!(q.iter(app.world()).count(), 1);
    }

    #[test]
    fn test_nanite_stats_counts() {
        let mut app = App::new();
        app.world_mut().spawn(forge_bundle(0.25));
        app.world_mut().spawn((
            GreyGoo {
                replication_progress: 0.0,
            },
            GridPosition { x: 1, y: 1 },
        ));
        let (forges, goo, max_risk) = nanite_stats(app.world_mut());
        assert_eq!(forges, 1);
        assert_eq!(goo, 1);
        assert!((max_risk - 0.25).abs() < 0.0001);
    }

    #[test]
    fn ip_guard_no_banned_terms() {
        let banned = [
            "skynet",
            "terminator",
            "borg",
            "stargate",
            "starfleet",
            "star trek",
            "hal 9000",
        ];
        for s in nanite_public_strings() {
            let low = s.to_lowercase();
            for b in banned {
                assert!(!low.contains(b), "IP leak: '{b}' in public string: {s}");
            }
        }
    }
}
