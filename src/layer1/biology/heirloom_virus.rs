//! Spec 445: The Heirloom Virus — a dormant inheritance that wakes.
//!
//! Grounding audit: the spec's sketch types do not exist as written.
//! What already exists and is reused unchanged:
//! * The REAL birth paths: [`PopBorn`] (fired by the clone vat and other
//!   spawn sources; the newborn's parentage is read through the real
//!   [`Lineage`] component, exactly as `inherit_grudges_on_birth_system`
//!   does) and [`ReproductionEvent`] (`{ parent_a, parent_b, child }`,
//!   the breeding event `inherit_spite_system` already consumes).
//! * The REAL population ledger: [`PopulationCount`], maintained by the
//!   PopBorn/PopDied integration systems — the spec's mock
//!   `ColonyStats { population }` maps onto it.
//! * The REAL sabotage pipeline: utility AI's `evaluate_sabotage`
//!   (nostalgia/bitter lanes) chooses `ActionType::Sabotage`, and
//!   `sabotage_action_system` damages the target's [`Structure`] HP.
//!   Active carriers gain a lane in that evaluator (see
//!   `actions::sabotage`), and — because a woken bloodline strikes
//!   *simultaneously*, not whenever the chore wheel gets to it — a
//!   direct critical-systems system below damages the same `Structure`
//!   HP of the nearest critical building (Life Support / Generator).
//!
//! What is new here: the dormant/active markers, the dynamic
//! [`VirusTrigger`] resource (REFACTOR: no hardcoded `population > 100`
//! in the system — the threshold lives in the resource and the headless
//! seam can retune it), inheritance across both real birth paths, the
//! activation wave (which reveals the virus and chronicles once), and
//! the hidden-until-revealed UI seam: standard UI surfaces gate on
//! [`heirloom_visible_to_ui`], so dormant carriers are invisible until
//! the virus is researched (headless `heirloom research`) or it wakes.
//!
//! Patient zero remains headless-seeded (`heirloom seed`), the same
//! documented posture as specs 435/438/442: no organic source inserts
//! the first dormant carrier yet.

use crate::layer1::architecture::{Building, BuildingType, Structure};
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::pop::{Pop, PopBorn, PopulationCount, ReproductionEvent};
use crate::layer1::social::inherited_grudges::Lineage;
use crate::shared::time::SimulationTime;
use bevy_ecs::prelude::*;

/// The dormant virus, carried silently in a bloodline. Inherited
/// parent → child across both real birth paths; does nothing until
/// the [`VirusTrigger`] condition is met.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DormantHeirloomVirus {
    /// Generations since patient zero (0 = seeded carrier).
    pub generation: u32,
}

/// The woken virus. The carrier sabotages critical systems through
/// the real sabotage/damage pipelines.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActiveHeirloomVirus {
    /// Tick of this carrier's last direct sabotage strike, if any.
    pub last_sabotage_tick: Option<u64>,
}

/// Dynamic activation condition (Spec 445 REFACTOR): the trigger is
/// data, not a hardcoded constant in the activation system.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct VirusTrigger {
    /// Colony population at (or above) which the virus wakes.
    pub population_threshold: usize,
    /// A disarmed trigger never fires, whatever the population.
    pub armed: bool,
}

impl Default for VirusTrigger {
    fn default() -> Self {
        Self {
            population_threshold: 100,
            armed: true,
        }
    }
}

impl VirusTrigger {
    /// Whether the trigger condition is met at `population`.
    #[must_use]
    pub fn is_met(&self, population: usize) -> bool {
        self.armed && population >= self.population_threshold
    }
}

/// Bookkeeping + the reveal latch for the hidden-UI seam.
#[derive(Resource, Debug, Default)]
pub struct HeirloomVirusState {
    /// True once the colony knows the virus exists (activation wave
    /// or deliberate research). Gates standard UI visibility.
    pub revealed: bool,
    /// Total dormant → active conversions, all waves.
    pub total_activations: u32,
    /// Total direct critical-system sabotage strikes.
    pub total_sabotages: u32,
    /// Chronicle latches: one Major entry per kind, not per carrier.
    pub activation_chronicled: bool,
    /// Latch for the first-sabotage chronicle entry.
    pub sabotage_chronicled: bool,
}

/// Whether standard player UI may show heirloom-virus information.
/// Dormant carriers are hidden until the virus is revealed —
/// by research or by waking (Spec 445 REFACTOR).
#[must_use]
pub fn heirloom_visible_to_ui(state: &HeirloomVirusState) -> bool {
    state.revealed
}

/// Direct sabotage damage per strike (matches `sabotage_action_system`).
pub const HEIRLOOM_SABOTAGE_DAMAGE: f32 = 10.0;
/// Ticks between one carrier's direct strikes.
pub const HEIRLOOM_SABOTAGE_COOLDOWN_TICKS: u64 = 50;
/// Chebyshev reach for a carrier's direct strike on a critical system.
pub const HEIRLOOM_SABOTAGE_RADIUS: i32 = 12;
/// Utility granted to the virus lane in `evaluate_sabotage` — below a
/// full nostalgia heat (100), above cold bitterness at its floor (60).
pub const HEIRLOOM_SABOTAGE_UTILITY: f32 = 90.0;

/// Chronicle text when the bloodline wakes.
pub const HEIRLOOM_ACTIVATION_TEXT: &str =
    "The heirloom wakes: an old inheritance stirs in the bloodline, and trusted hands turn against the machines.";
/// Chronicle text for the first confirmed sabotage strike.
pub const HEIRLOOM_SABOTAGE_TEXT: &str =
    "Sabotage from within: a critical system is damaged by one of the colony's own.";

/// Whether a building type counts as a critical system for the
/// virus's direct strikes: life support and power generation.
#[must_use]
pub fn is_critical_system(building_type: BuildingType) -> bool {
    matches!(
        building_type,
        BuildingType::LifeSupport | BuildingType::Generator
    )
}

/// Census of dormant carriers (headless/STATS seam).
#[must_use]
pub fn dormant_census(world: &mut World) -> usize {
    let mut q = world.query::<&DormantHeirloomVirus>();
    q.iter(world).count()
}

/// Census of active carriers (headless/STATS seam).
#[must_use]
pub fn active_census(world: &mut World) -> usize {
    let mut q = world.query::<&ActiveHeirloomVirus>();
    q.iter(world).count()
}

/// The dormant generation a child inherits from a parent, if the
/// parent carries the virus in either state. Active parents pass the
/// virus on dormant — it goes latent in the next generation.
fn inherited_generation(
    parent: Entity,
    dormant: &Query<&DormantHeirloomVirus>,
    active: &Query<&ActiveHeirloomVirus>,
) -> Option<u32> {
    if let Ok(d) = dormant.get(parent) {
        return Some(d.generation + 1);
    }
    if active.get(parent).is_ok() {
        return Some(1);
    }
    None
}

/// Inheritance, breeding path: a child of a carrier (either parent,
/// either state) is born a dormant carrier.
pub fn inherit_heirloom_virus_repro_system(
    mut commands: Commands,
    mut events: EventReader<ReproductionEvent>,
    dormant: Query<&DormantHeirloomVirus>,
    active: Query<&ActiveHeirloomVirus>,
) {
    for event in events.read() {
        let generation = inherited_generation(event.parent_a, &dormant, &active)
            .or_else(|| inherited_generation(event.parent_b, &dormant, &active));
        if let Some(generation) = generation {
            commands.entity(event.child).insert(DormantHeirloomVirus { generation });
        }
    }
}

/// Inheritance, spawn path: a [`PopBorn`] newborn whose [`Lineage`]
/// parent carries the virus is born a dormant carrier. Mirrors
/// `inherit_grudges_on_birth_system`'s shape.
pub fn inherit_heirloom_virus_birth_system(
    mut commands: Commands,
    mut events: EventReader<PopBorn>,
    lineage: Query<&Lineage>,
    dormant: Query<&DormantHeirloomVirus>,
    active: Query<&ActiveHeirloomVirus>,
) {
    for event in events.read() {
        let Some(parent) = lineage
            .get(event.entity)
            .ok()
            .and_then(|lineage| lineage.parent_entity)
        else {
            continue;
        };
        if let Some(generation) = inherited_generation(parent, &dormant, &active) {
            commands
                .entity(event.entity)
                .insert(DormantHeirloomVirus { generation });
        }
    }
}

/// Activation: when the dynamic [`VirusTrigger`] is met by the real
/// [`PopulationCount`], every dormant carrier wakes at once. The wave
/// reveals the virus to the colony's UI and chronicles once.
pub fn check_heirloom_virus_trigger_system(
    mut commands: Commands,
    trigger: Option<Res<VirusTrigger>>,
    pop_count: Option<Res<PopulationCount>>,
    mut state: ResMut<HeirloomVirusState>,
    dormant: Query<Entity, With<DormantHeirloomVirus>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    let Some(trigger) = trigger else { return };
    let population = pop_count.map_or(0, |count| count.total);
    if !trigger.is_met(population) {
        return;
    }
    let mut woken = 0u32;
    for entity in dormant.iter() {
        commands
            .entity(entity)
            .remove::<DormantHeirloomVirus>()
            .insert(ActiveHeirloomVirus::default());
        woken += 1;
    }
    if woken == 0 {
        return;
    }
    state.total_activations += woken;
    state.revealed = true;
    if !state.activation_chronicled {
        state.activation_chronicled = true;
        if let Some(events) = chronicle.as_deref_mut() {
            events.send(AddChronicleEvent {
                text: HEIRLOOM_ACTIVATION_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// Direct critical-systems sabotage: each active carrier, at most
/// once per [`HEIRLOOM_SABOTAGE_COOLDOWN_TICKS`], damages the nearest
/// critical building within reach through the same [`Structure`] HP
/// the sabotage action pipeline drains. The utility-AI lane (see
/// `actions::sabotage`) additionally steers carriers onto the normal
/// Sabotage action against advanced tech.
pub fn heirloom_sabotage_system(
    time: Res<SimulationTime>,
    mut state: ResMut<HeirloomVirusState>,
    mut carriers: Query<(&mut ActiveHeirloomVirus, &GridPosition), With<Pop>>,
    mut buildings: Query<(&Building, &mut Structure, &GridPosition)>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    for (mut active, carrier_pos) in carriers.iter_mut() {
        if let Some(last) = active.last_sabotage_tick {
            if time.tick < last + HEIRLOOM_SABOTAGE_COOLDOWN_TICKS {
                continue;
            }
        }
        let mut best: Option<(i32, Mut<Structure>)> = None;
        for (building, structure, building_pos) in buildings.iter_mut() {
            if !is_critical_system(building.building_type) {
                continue;
            }
            let dist = (carrier_pos.x - building_pos.x)
                .abs()
                .max((carrier_pos.y - building_pos.y).abs());
            if dist > HEIRLOOM_SABOTAGE_RADIUS {
                continue;
            }
            if best.as_ref().is_none_or(|(best_dist, _)| dist < *best_dist) {
                best = Some((dist, structure));
            }
        }
        let Some((_, mut structure)) = best else { continue };
        structure.current_hp = (structure.current_hp - HEIRLOOM_SABOTAGE_DAMAGE).max(0.0);
        active.last_sabotage_tick = Some(time.tick);
        state.total_sabotages += 1;
        if !state.sabotage_chronicled {
            state.sabotage_chronicled = true;
            if let Some(events) = chronicle.as_deref_mut() {
                events.send(AddChronicleEvent {
                    text: HEIRLOOM_SABOTAGE_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, Update};

    fn trigger_app(population: usize) -> App {
        let mut app = App::new();
        app.init_resource::<HeirloomVirusState>();
        app.init_resource::<Events<AddChronicleEvent>>();
        app.insert_resource(VirusTrigger::default());
        app.insert_resource(PopulationCount { total: population });
        app.add_systems(Update, check_heirloom_virus_trigger_system);
        app
    }

    #[test]
    fn test_heirloom_virus_activation() {
        // Spec RED test, adapted: ColonyStats{population:150} is the
        // real PopulationCount ledger; Pop is the real marker.
        let mut app = trigger_app(150);
        let entity = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()))
            .id();
        app.update();
        assert!(app.world().get::<ActiveHeirloomVirus>(entity).is_some());
        assert!(app.world().get::<DormantHeirloomVirus>(entity).is_none());
        // The wave reveals the virus and is ledgered.
        let state = app.world().resource::<HeirloomVirusState>();
        assert!(state.revealed);
        assert_eq!(state.total_activations, 1);
    }

    #[test]
    fn test_heirloom_virus_stays_dormant_below_threshold() {
        let mut app = trigger_app(50);
        let entity = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()))
            .id();
        app.update();
        assert!(app.world().get::<DormantHeirloomVirus>(entity).is_some());
        assert!(app.world().get::<ActiveHeirloomVirus>(entity).is_none());
    }

    #[test]
    fn test_virus_trigger_is_dynamic_not_hardcoded() {
        // A retuned threshold of 10 wakes a colony of 20 — impossible
        // if the spec sketch's hardcoded `> 100` had survived.
        let mut app = trigger_app(20);
        app.insert_resource(VirusTrigger {
            population_threshold: 10,
            armed: true,
        });
        let entity = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()))
            .id();
        app.update();
        assert!(app.world().get::<ActiveHeirloomVirus>(entity).is_some());

        // And a threshold of 500 holds a colony of 150 dormant.
        let mut app = trigger_app(150);
        app.insert_resource(VirusTrigger {
            population_threshold: 500,
            armed: true,
        });
        let entity = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()))
            .id();
        app.update();
        assert!(app.world().get::<DormantHeirloomVirus>(entity).is_some());

        // A disarmed trigger never fires.
        let mut app = trigger_app(10_000);
        app.insert_resource(VirusTrigger {
            population_threshold: 1,
            armed: false,
        });
        let entity = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()))
            .id();
        app.update();
        assert!(app.world().get::<DormantHeirloomVirus>(entity).is_some());
    }

    #[test]
    fn test_activation_chronicles_once_per_outbreak() {
        let mut app = trigger_app(150);
        app.world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()));
        app.world_mut()
            .spawn((Pop, DormantHeirloomVirus::default()));
        let mut cursor = app
            .world()
            .resource::<Events<AddChronicleEvent>>()
            .get_cursor();
        app.update();
        let events = app.world().resource::<Events<AddChronicleEvent>>();
        let sent: Vec<&AddChronicleEvent> = cursor.read(events).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].text, HEIRLOOM_ACTIVATION_TEXT);
        assert_eq!(sent[0].importance, EventImportance::Major);
    }

    #[test]
    fn test_virus_inherits_via_reproduction_event() {
        // Spec RED test, adapted: the spec's mock BirthEvent{parent,
        // child} is the real ReproductionEvent{parent_a, parent_b,
        // child} the breeding system emits.
        let mut app = App::new();
        app.add_event::<ReproductionEvent>();
        app.add_systems(Update, inherit_heirloom_virus_repro_system);
        let parent = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus { generation: 2 }))
            .id();
        let other = app.world_mut().spawn(Pop).id();
        let child = app.world_mut().spawn(Pop).id();
        app.world_mut().send_event(ReproductionEvent {
            parent_a: parent,
            parent_b: other,
            child,
        });
        app.update();
        let inherited = app.world().get::<DormantHeirloomVirus>(child).unwrap();
        assert_eq!(inherited.generation, 3);
    }

    #[test]
    fn test_virus_inherits_from_second_parent_and_from_active_parent() {
        let mut app = App::new();
        app.add_event::<ReproductionEvent>();
        app.add_systems(Update, inherit_heirloom_virus_repro_system);
        let clean = app.world_mut().spawn(Pop).id();
        let active = app
            .world_mut()
            .spawn((Pop, ActiveHeirloomVirus::default()))
            .id();
        let child = app.world_mut().spawn(Pop).id();
        app.world_mut().send_event(ReproductionEvent {
            parent_a: clean,
            parent_b: active,
            child,
        });
        app.update();
        // An active parent's child carries the virus dormant (latent).
        let inherited = app.world().get::<DormantHeirloomVirus>(child).unwrap();
        assert_eq!(inherited.generation, 1);
        assert!(app.world().get::<ActiveHeirloomVirus>(child).is_none());
    }

    #[test]
    fn test_virus_not_inherited_from_clean_parents() {
        let mut app = App::new();
        app.add_event::<ReproductionEvent>();
        app.add_systems(Update, inherit_heirloom_virus_repro_system);
        let a = app.world_mut().spawn(Pop).id();
        let b = app.world_mut().spawn(Pop).id();
        let child = app.world_mut().spawn(Pop).id();
        app.world_mut().send_event(ReproductionEvent {
            parent_a: a,
            parent_b: b,
            child,
        });
        app.update();
        assert!(app.world().get::<DormantHeirloomVirus>(child).is_none());
    }

    #[test]
    fn test_virus_inherits_via_popborn_lineage() {
        // The clone-vat / spawn path: PopBorn + Lineage parentage,
        // the same seam inherited grudges use.
        let mut app = App::new();
        app.add_event::<PopBorn>();
        app.add_systems(Update, inherit_heirloom_virus_birth_system);
        let parent = app
            .world_mut()
            .spawn((Pop, DormantHeirloomVirus { generation: 0 }))
            .id();
        let child = app
            .world_mut()
            .spawn((
                Pop,
                Lineage {
                    parent_entity: Some(parent),
                },
            ))
            .id();
        app.world_mut().send_event(PopBorn {
            entity: child,
            name: "Kid".to_string(),
            tick: 1,
            source: "Test".to_string(),
        });
        app.update();
        let inherited = app.world().get::<DormantHeirloomVirus>(child).unwrap();
        assert_eq!(inherited.generation, 1);
    }

    #[test]
    fn test_popborn_without_carrier_parent_stays_clean() {
        let mut app = App::new();
        app.add_event::<PopBorn>();
        app.add_systems(Update, inherit_heirloom_virus_birth_system);
        let parent = app.world_mut().spawn(Pop).id();
        let child = app
            .world_mut()
            .spawn((
                Pop,
                Lineage {
                    parent_entity: Some(parent),
                },
            ))
            .id();
        app.world_mut().send_event(PopBorn {
            entity: child,
            name: "Kid".to_string(),
            tick: 1,
            source: "Test".to_string(),
        });
        app.update();
        assert!(app.world().get::<DormantHeirloomVirus>(child).is_none());
    }

    fn sabotage_world(tick: u64, building_type: BuildingType) -> (World, Schedule, Entity, Entity) {
        let mut world = World::new();
        world.init_resource::<HeirloomVirusState>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(SimulationTime {
            tick,
            ..Default::default()
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(heirloom_sabotage_system);
        let carrier = world
            .spawn((
                Pop,
                ActiveHeirloomVirus::default(),
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        let building = world
            .spawn((
                Building { building_type },
                Structure {
                    current_hp: 100.0,
                    max_hp: 100.0,
                },
                GridPosition { x: 6, y: 5 },
            ))
            .id();
        (world, schedule, carrier, building)
    }

    #[test]
    fn test_active_carrier_sabotages_critical_system() {
        let (mut world, mut schedule, _carrier, building) =
            sabotage_world(0, BuildingType::LifeSupport);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Structure>(building).unwrap().current_hp,
            100.0 - HEIRLOOM_SABOTAGE_DAMAGE
        );
        assert_eq!(world.resource::<HeirloomVirusState>().total_sabotages, 1);
    }

    #[test]
    fn test_active_carrier_ignores_noncritical_building() {
        let (mut world, mut schedule, _carrier, building) = sabotage_world(0, BuildingType::Farm);
        schedule.run(&mut world);
        assert_eq!(world.get::<Structure>(building).unwrap().current_hp, 100.0);
        assert_eq!(world.resource::<HeirloomVirusState>().total_sabotages, 0);
    }

    #[test]
    fn test_sabotage_respects_cooldown() {
        let (mut world, mut schedule, _carrier, building) =
            sabotage_world(0, BuildingType::Generator);
        schedule.run(&mut world);
        assert_eq!(world.get::<Structure>(building).unwrap().current_hp, 90.0);
        // 10 ticks later: still cooling down, no second strike.
        world.resource_mut::<SimulationTime>().tick = 10;
        schedule.run(&mut world);
        assert_eq!(world.get::<Structure>(building).unwrap().current_hp, 90.0);
        // After the cooldown, the carrier strikes again.
        world.resource_mut::<SimulationTime>().tick = HEIRLOOM_SABOTAGE_COOLDOWN_TICKS;
        schedule.run(&mut world);
        assert_eq!(world.get::<Structure>(building).unwrap().current_hp, 80.0);
        assert_eq!(world.resource::<HeirloomVirusState>().total_sabotages, 2);
    }

    #[test]
    fn test_sabotage_out_of_reach_does_nothing() {
        let mut world = World::new();
        world.init_resource::<HeirloomVirusState>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(SimulationTime::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(heirloom_sabotage_system);
        world.spawn((
            Pop,
            ActiveHeirloomVirus::default(),
            GridPosition { x: 0, y: 0 },
        ));
        let building = world
            .spawn((
                Building {
                    building_type: BuildingType::LifeSupport,
                },
                Structure {
                    current_hp: 100.0,
                    max_hp: 100.0,
                },
                GridPosition { x: 90, y: 90 },
            ))
            .id();
        schedule.run(&mut world);
        assert_eq!(world.get::<Structure>(building).unwrap().current_hp, 100.0);
    }

    #[test]
    fn test_virus_hidden_from_ui_until_revealed() {
        // Dormant and unresearched: standard UI sees nothing.
        let state = HeirloomVirusState::default();
        assert!(!heirloom_visible_to_ui(&state));
        // Research reveals it.
        let researched = HeirloomVirusState {
            revealed: true,
            ..Default::default()
        };
        assert!(heirloom_visible_to_ui(&researched));
    }

    #[test]
    fn test_ip_guard_no_lifted_terms() {
        // Concept-only: player-facing strings carry no lifted names
        // or distinctive IP from any source work.
        const BANNED: &[&str] = &[
            "umbrella corporation",
            "t-virus",
            "resident evil",
            "cordyceps",
            "the flood",
            "weyland",
            "tyrell",
            "sad king",
            "windsor",
        ];
        for text in [HEIRLOOM_ACTIVATION_TEXT, HEIRLOOM_SABOTAGE_TEXT] {
            let lower = text.to_lowercase();
            for term in BANNED {
                assert!(!lower.contains(term), "banned term {term} in: {text}");
            }
        }
    }
}
