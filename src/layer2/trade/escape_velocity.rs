//! Spec 468: Escape Velocity Economics.
//!
//! Physics dictates the economy: the fuel cost of launching a cargo
//! manifest from Layer 1 to Layer 2 scales linearly with planetary
//! gravity times total cargo mass (`100 + mass * g * 10`). On high-G
//! worlds, heavy raw exports (ore, stone) cost more fuel than they are
//! worth; low-mass, high-value refined goods stay profitable. Gravity
//! itself comes from a real world-gen source: `PlanetaryTraits`
//! (Spec 080/345 quirks) are bridged into [`PlanetaryGravity`] by
//! `escape_velocity_traits_bridge_system` (High Gravity = 2.5 G,
//! Low Gravity = 0.5 G), and syzygy alignments halve `current`
//! against `base`, opening cheap launch windows.
//!
//! Counterplay (spec REFACTOR, adapted to existing systems): a manifest
//! tethered to an undamaged, in-window [`Skyhook`] bypasses the
//! gravity-mass fuel penalty entirely — the skyhook is this game's
//! space-elevator analogue. Every launch attempt is recorded in
//! [`LaunchLedger`] so the trade UI / headless `launch` panel can show
//! Launch Cost vs Cargo Value before the player bankrupts the colony
//! launching rocks into orbit.

use crate::layer1::resources::{ColonyResources, ResourceType};
use crate::layer2::skyhooks::Skyhook;
use crate::layer2::syzygy::PlanetaryGravity;
use bevy_ecs::prelude::*;

/// Flat fuel cost of any launch, before the gravity-mass term.
pub const BASE_LAUNCH_COST: f32 = 100.0;
/// Fuel units charged per ton of cargo per G of planetary gravity.
pub const FUEL_PER_TON_PER_G: f32 = 10.0;

/// A single item of cargo in a trade manifest.
#[derive(Component, Clone)]
pub struct CargoItem {
    /// The mass of the cargo item in tons.
    pub mass: f32,
    /// The economic value of the cargo item in credits.
    pub value: f32,
}

impl CargoItem {
    /// Builds a cargo item for `amount` units of a colony resource.
    ///
    /// Mass/value balance (spec §7): raw bulk goods are heavy for their
    /// price (1 unit of ore = 1.0 t / 10 cr), refined goods are lighter
    /// and dearer, and finished high-tech goods are lightest of all —
    /// a stack of steel-equivalent metal is heavy, a stack of
    /// hyper-valuable salvage is not.
    pub fn from_resource(resource: ResourceType, amount: f32) -> Self {
        let (mass_per_unit, value_per_unit) = match resource {
            ResourceType::Food => (0.5, 12.0),
            ResourceType::Wood => (0.8, 8.0),
            ResourceType::Stone => (1.0, 5.0),
            ResourceType::Ore => (1.0, 10.0),
            ResourceType::Metal => (0.9, 45.0),
            ResourceType::Planks => (0.6, 20.0),
            ResourceType::Blocks => (0.9, 25.0),
            ResourceType::Rations => (0.3, 30.0),
            ResourceType::Fuel => (0.7, 25.0),
            ResourceType::Alcohol | ResourceType::VoidAle => (0.4, 35.0),
            ResourceType::Scrap => (0.6, 15.0),
            ResourceType::Tools => (0.2, 50.0),
            ResourceType::Organs => (0.2, 120.0),
            ResourceType::MemoryCore => (0.05, 300.0),
            ResourceType::AncientTech => (0.05, 400.0),
            ResourceType::StellarAlloy => (0.4, 350.0),
            ResourceType::HyperValuable => (0.1, 500.0),
            _ => (0.5, 10.0),
        };
        Self {
            mass: mass_per_unit * amount,
            value: value_per_unit * amount,
        }
    }
}

/// A manifest of cargo items to be traded or launched.
#[derive(Component)]
pub struct TradeManifest {
    /// The list of cargo items in the manifest.
    pub items: Vec<CargoItem>,
}

impl TradeManifest {
    /// Total cargo mass in tons.
    pub fn total_mass(&self) -> f32 {
        self.items.iter().map(|i| i.mass).sum()
    }

    /// Total cargo value in credits.
    pub fn total_value(&self) -> f32 {
        self.items.iter().map(|i| i.value).sum()
    }

    /// Credits kept after paying the launch cost at the given gravity:
    /// cargo value minus fuel cost. Negative means the launch loses money.
    pub fn launch_profit(&self, gravity: &PlanetaryGravity) -> f32 {
        self.total_value() - calculate_launch_cost(gravity, self)
    }

    /// True when the cargo is worth more than its launch cost.
    pub fn is_profitable(&self, gravity: &PlanetaryGravity) -> bool {
        self.launch_profit(gravity) > 0.0
    }
}

/// Running ledger of launch attempts, for the trade UI / headless panel.
#[derive(Resource, Default)]
pub struct LaunchLedger {
    /// Ships that reached orbit (rocket or skyhook).
    pub launches: u32,
    /// Launch attempts grounded by insufficient fuel.
    pub grounded: u32,
    /// Launches that bypassed fuel via a skyhook tether.
    pub skyhook_launches: u32,
    /// Total fuel burned by rocket launches.
    pub fuel_spent: f32,
    /// Total cargo value successfully launched.
    pub value_launched: f32,
    /// Fuel cost of the most recent rocket launch (0 after a skyhook launch).
    pub last_cost: f32,
}

/// Event triggered when a ship is ready to launch.
#[derive(Event)]
pub struct LaunchShipEvent {
    /// The entity representing the ship's trade manifest.
    pub manifest_entity: Entity,
}

/// Calculates the fuel cost to launch a given mass from the planet:
/// base cost + (mass * gravity * fuel constant). Linear in both mass
/// and gravity, per the spec's acceptance criteria.
pub fn calculate_launch_cost_for_mass(gravity: &PlanetaryGravity, total_mass: f32) -> f32 {
    BASE_LAUNCH_COST + (total_mass * gravity.current * FUEL_PER_TON_PER_G)
}

/// Calculates the fuel cost to launch a manifest from the planet.
pub fn calculate_launch_cost(gravity: &PlanetaryGravity, manifest: &TradeManifest) -> f32 {
    calculate_launch_cost_for_mass(gravity, manifest.total_mass())
}

/// Processes launch events, deducting fuel and despawning the ship if successful.
///
/// A manifest carrying an undamaged, in-window [`Skyhook`] component is
/// tethered: it launches for zero fuel (the REFACTOR space-elevator
/// bypass, adapted to the existing skyhook system). A damaged or
/// out-of-window skyhook falls back to a normal rocket launch.
pub fn process_launch_system(
    mut commands: Commands,
    gravity: Res<PlanetaryGravity>,
    mut events: EventReader<LaunchShipEvent>,
    query: Query<(
        &TradeManifest,
        Option<&crate::layer1::culture::celestial_cemeteries::LaunchSequence>,
        Option<&Skyhook>,
    )>,
    mut resources: ResMut<ColonyResources>,
    mut ledger: Option<ResMut<LaunchLedger>>,
) {
    for event in events.read() {
        if let Ok((manifest, launch_seq, skyhook)) = query.get(event.manifest_entity) {
            let tethered = skyhook.is_some_and(|s| s.active_window && !s.is_damaged);
            if tethered {
                if let Some(seq) = launch_seq {
                    if rand::random::<f32>() < seq.base_risk {
                        commands.entity(event.manifest_entity).despawn();
                        continue;
                    }
                }
                if let Some(ledger) = ledger.as_deref_mut() {
                    ledger.launches += 1;
                    ledger.skyhook_launches += 1;
                    ledger.value_launched += manifest.total_value();
                    ledger.last_cost = 0.0;
                }
                commands.entity(event.manifest_entity).despawn();
                continue;
            }

            let cost = calculate_launch_cost(&gravity, manifest);
            if resources.fuel >= cost {
                resources.fuel -= cost;

                if let Some(seq) = launch_seq {
                    // Fail the launch if pseudo-random check fails
                    let failure_chance = seq.base_risk;
                    if rand::random::<f32>() < failure_chance {
                        // Launch fails! Despawn it as destroyed.
                        commands.entity(event.manifest_entity).despawn();
                        continue;
                    }
                }

                if let Some(ledger) = ledger.as_deref_mut() {
                    ledger.launches += 1;
                    ledger.fuel_spent += cost;
                    ledger.value_launched += manifest.total_value();
                    ledger.last_cost = cost;
                }
                // Despawn the ship after a successful launch
                commands.entity(event.manifest_entity).despawn();
            } else if let Some(ledger) = ledger.as_deref_mut() {
                ledger.grounded += 1;
                ledger.last_cost = cost;
            }
        }
    }
}

/// STATS census for escape-velocity economics: (current gravity in G,
/// completed launches, total fuel spent). Initializes the resources on
/// first use, like the other layer-2 stats helpers.
pub fn escape_stats(world: &mut World) -> (f32, u32, f32) {
    world.init_resource::<PlanetaryGravity>();
    world.init_resource::<LaunchLedger>();
    let gravity = world.resource::<PlanetaryGravity>().current;
    let ledger = world.resource::<LaunchLedger>();
    (gravity, ledger.launches, ledger.fuel_spent)
}

/// One-line status for the headless `launch` panel.
pub fn escape_status_label(world: &mut World) -> String {
    world.init_resource::<PlanetaryGravity>();
    world.init_resource::<LaunchLedger>();
    let (g_current, g_base) = {
        let gravity = world.resource::<PlanetaryGravity>();
        (gravity.current, gravity.base)
    };
    let ledger = world.resource::<LaunchLedger>();
    format!(
        "gravity {:.2} G (base {:.2} G) — launch cost {:.0} fuel + {:.0} per ton; {} launched ({} via skyhook tether), {} grounded, {:.0} fuel spent, {:.0} credits of cargo lifted",
        g_current,
        g_base,
        BASE_LAUNCH_COST,
        g_current * FUEL_PER_TON_PER_G,
        ledger.launches,
        ledger.skyhook_launches,
        ledger.grounded,
        ledger.fuel_spent,
        ledger.value_launched,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_high_gravity_increases_launch_cost_significantly() {
        let gravity_normal = PlanetaryGravity {
            current: 1.0,
            base: 1.0,
        };
        let gravity_high = PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        };

        let manifest = TradeManifest {
            items: vec![
                CargoItem {
                    mass: 50.0,
                    value: 500.0,
                }, // 50 tons of iron ore
            ],
        };

        let cost_normal = calculate_launch_cost(&gravity_normal, &manifest);
        let cost_high = calculate_launch_cost(&gravity_high, &manifest);

        assert!(
            cost_high > cost_normal * 2.0,
            "High gravity should vastly increase launch costs"
        );
        assert_eq!(cost_normal, 600.0); // 100 + (50 * 1 * 10)
        assert_eq!(cost_high, 1350.0); // 100 + (50 * 2.5 * 10)
    }

    #[test]
    fn test_low_mass_high_value_goods_are_profitable_on_high_g() {
        let gravity_high = PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        };

        let raw_ore = TradeManifest {
            items: vec![CargoItem {
                mass: 100.0,
                value: 1000.0,
            }],
        };

        let refined_chips = TradeManifest {
            items: vec![CargoItem {
                mass: 5.0,
                value: 5000.0,
            }],
        };

        let cost_ore = calculate_launch_cost(&gravity_high, &raw_ore);
        let cost_chips = calculate_launch_cost(&gravity_high, &refined_chips);

        let profit_ore = raw_ore.items[0].value - cost_ore;
        let profit_chips = refined_chips.items[0].value - cost_chips;

        assert!(
            profit_ore < 0.0,
            "Exporting heavy raw ore on High G should be unprofitable"
        );
        assert!(
            profit_chips > 0.0,
            "Exporting light refined tech on High G should be profitable"
        );
    }

    #[test]
    fn test_planetary_gravity_default() {
        let default_gravity = PlanetaryGravity::default();
        assert_eq!(default_gravity.current, 1.0);
    }

    #[test]
    fn test_process_launch_system() {
        let mut app = bevy_app::App::new();
        app.add_event::<LaunchShipEvent>();
        app.world_mut().insert_resource(PlanetaryGravity::default());
        app.world_mut().insert_resource(ColonyResources {
            fuel: 2000.0,
            ..Default::default()
        });

        let entity = app
            .world_mut()
            .spawn(TradeManifest {
                items: vec![CargoItem {
                    mass: 50.0,
                    value: 500.0,
                }],
            })
            .id();

        app.world_mut()
            .resource_mut::<Events<LaunchShipEvent>>()
            .send(LaunchShipEvent {
                manifest_entity: entity,
            });
        app.add_systems(bevy_app::Update, process_launch_system);
        app.update();

        let post_res = app.world().resource::<ColonyResources>();
        // Cost is 100 + 50 * 1.0 * 10 = 600. So 2000 - 600 = 1400.
        assert_eq!(post_res.fuel, 1400.0);

        // Ensure entity was despawned
        assert!(app.world().get_entity(entity).is_err());
    }

    #[test]
    fn test_process_launch_system_insufficient_fuel() {
        let mut app = bevy_app::App::new();
        app.add_event::<LaunchShipEvent>();
        app.world_mut().insert_resource(PlanetaryGravity::default());
        app.world_mut().insert_resource(ColonyResources {
            fuel: 100.0,
            ..Default::default()
        });

        let entity = app
            .world_mut()
            .spawn(TradeManifest {
                items: vec![CargoItem {
                    mass: 50.0,
                    value: 500.0,
                }],
            })
            .id();

        app.world_mut()
            .resource_mut::<Events<LaunchShipEvent>>()
            .send(LaunchShipEvent {
                manifest_entity: entity,
            });
        app.add_systems(bevy_app::Update, process_launch_system);
        app.update();

        let post_res = app.world().resource::<ColonyResources>();
        assert_eq!(post_res.fuel, 100.0);

        // Ensure entity was not despawned
        assert!(app.world().get_entity(entity).is_ok());
    }

    // --- Spec 468 completion: profitability, cargo balance, ledger, skyhook ---

    #[test]
    fn test_manifest_totals_profit_and_linear_cost() {
        let gravity = PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        };
        let manifest = TradeManifest {
            items: vec![
                CargoItem {
                    mass: 40.0,
                    value: 400.0,
                },
                CargoItem {
                    mass: 10.0,
                    value: 900.0,
                },
            ],
        };
        assert_eq!(manifest.total_mass(), 50.0);
        assert_eq!(manifest.total_value(), 1300.0);
        // 100 + 50 * 2.5 * 10 = 1350; profit = 1300 - 1350 = -50.
        assert_eq!(manifest.launch_profit(&gravity), -50.0);
        assert!(!manifest.is_profitable(&gravity));
        // Linearity: doubling gravity doubles the variable part.
        let g1 = PlanetaryGravity {
            current: 1.0,
            base: 1.0,
        };
        let variable = |g: &PlanetaryGravity| {
            calculate_launch_cost(g, &manifest) - BASE_LAUNCH_COST
        };
        assert_eq!(variable(&gravity), variable(&g1) * 2.5);
    }

    #[test]
    fn test_cargo_from_resource_mass_value_balance() {
        use crate::layer1::resources::ResourceType;
        // 100 units of raw ore: heavy, cheap — the spec's unprofitable case.
        let ore = CargoItem::from_resource(ResourceType::Ore, 100.0);
        assert_eq!(ore.mass, 100.0);
        assert_eq!(ore.value, 1000.0);
        // Refined / high-tech goods: light for their value.
        let valuable = CargoItem::from_resource(ResourceType::HyperValuable, 50.0);
        assert!(valuable.mass < ore.mass / 10.0);
        assert!(valuable.value > ore.value);
        let gravity_high = PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        };
        let ore_manifest = TradeManifest {
            items: vec![ore],
        };
        let valuable_manifest = TradeManifest {
            items: vec![valuable],
        };
        assert!(!ore_manifest.is_profitable(&gravity_high));
        assert!(valuable_manifest.is_profitable(&gravity_high));
    }

    #[test]
    fn test_launch_ledger_records_success_and_grounding() {
        let mut app = bevy_app::App::new();
        app.add_event::<LaunchShipEvent>();
        app.world_mut().insert_resource(PlanetaryGravity::default());
        app.world_mut().insert_resource(LaunchLedger::default());
        app.world_mut().insert_resource(ColonyResources {
            fuel: 700.0,
            ..Default::default()
        });
        app.add_systems(bevy_app::Update, process_launch_system);

        let ok = app
            .world_mut()
            .spawn(TradeManifest {
                items: vec![CargoItem {
                    mass: 50.0,
                    value: 500.0,
                }],
            })
            .id();
        app.world_mut()
            .resource_mut::<Events<LaunchShipEvent>>()
            .send(LaunchShipEvent {
                manifest_entity: ok,
            });
        app.update();
        // Cost 600, fuel 700 -> 100 left; one launch recorded.
        let ledger = app.world().resource::<LaunchLedger>();
        assert_eq!(ledger.launches, 1);
        assert_eq!(ledger.grounded, 0);
        assert_eq!(ledger.fuel_spent, 600.0);
        assert_eq!(ledger.value_launched, 500.0);
        assert_eq!(ledger.last_cost, 600.0);

        // Second identical manifest cannot afford 600 on 100 fuel: grounded.
        let stuck = app
            .world_mut()
            .spawn(TradeManifest {
                items: vec![CargoItem {
                    mass: 50.0,
                    value: 500.0,
                }],
            })
            .id();
        app.world_mut()
            .resource_mut::<Events<LaunchShipEvent>>()
            .send(LaunchShipEvent {
                manifest_entity: stuck,
            });
        app.update();
        let ledger = app.world().resource::<LaunchLedger>();
        assert_eq!(ledger.launches, 1);
        assert_eq!(ledger.grounded, 1);
        assert!(app.world().get_entity(stuck).is_ok());
    }

    #[test]
    fn test_skyhook_bypass_costs_no_fuel() {
        use crate::layer2::skyhooks::Skyhook;
        let mut app = bevy_app::App::new();
        app.add_event::<LaunchShipEvent>();
        app.world_mut().insert_resource(PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        });
        app.world_mut().insert_resource(LaunchLedger::default());
        app.world_mut().insert_resource(ColonyResources {
            fuel: 0.0,
            ..Default::default()
        });
        app.add_systems(bevy_app::Update, process_launch_system);

        let entity = app
            .world_mut()
            .spawn((
                TradeManifest {
                    items: vec![CargoItem {
                        mass: 100.0,
                        value: 1000.0,
                    }],
                },
                Skyhook {
                    is_damaged: false,
                    active_window: true,
                },
            ))
            .id();
        app.world_mut()
            .resource_mut::<Events<LaunchShipEvent>>()
            .send(LaunchShipEvent {
                manifest_entity: entity,
            });
        app.update();

        assert!(app.world().get_entity(entity).is_err(), "ship launched");
        let ledger = app.world().resource::<LaunchLedger>();
        assert_eq!(ledger.launches, 1);
        assert_eq!(ledger.skyhook_launches, 1);
        assert_eq!(ledger.fuel_spent, 0.0);
    }

    #[test]
    fn test_escape_stats_and_label() {
        let mut world = World::new();
        world.insert_resource(PlanetaryGravity {
            current: 2.5,
            base: 2.5,
        });
        world.insert_resource(LaunchLedger {
            launches: 3,
            fuel_spent: 1250.0,
            ..Default::default()
        });
        let (g, launches, fuel_spent) = escape_stats(&mut world);
        assert_eq!(g, 2.5);
        assert_eq!(launches, 3);
        assert_eq!(fuel_spent, 1250.0);
        let label = escape_status_label(&mut world);
        assert!(label.contains("2.50"), "label shows gravity: {label}");
        // IP guard: panel language stays original, no borrowed franchise terms.
        for banned in ["Kerbal", "SpaceX", "NASA", "Star Trek", "Star Wars"] {
            assert!(!label.contains(banned), "banned term {banned} in label");
        }
    }
}
