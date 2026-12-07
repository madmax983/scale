//! Spec 465: The Cult of the Forgotten Machine.
//!
//! When complex machinery goes unmaintained for a long time it does not
//! simply break down — it develops a *quirk*: a strange, persistent
//! behaviour (a hum at the edge of hearing, a rhythm in the indicator
//! lights, a warmth that comes and goes like breathing). Pops who work
//! near a quirky machine for long enough may stop seeing a fault and
//! start seeing a mandate. Those pops become [`Cultist`]s of the
//! Forgotten Machine: they sabotage repair work aimed at their machine,
//! and they carry offerings out of the colony stockpile to appease it.
//!
//! Grounding audit (spec sketch vs. the real codebase):
//! * The sketch's `MaintenanceDebt { amount }` does NOT exist as a
//!   building component. Spec 112's name survives in two unrelated
//!   places: `biology::grafting::MaintenanceDebt` (grafted buildings
//!   only) and `tech::rogue_automation_cults::MaintenanceDebt`
//!   (bots/shrines, `current`/`threshold`). Neither rides on ordinary
//!   buildings, so this module supplies the smallest real equivalent,
//!   [`MachineMaintenance`], accrued by [`machine_neglect_system`]
//!   from the REAL building damage state ([`Structure`] HP below max
//!   is what "unmaintained" means in the live sim).
//! * The sketch's `RepairJob` entity does NOT exist. Repair work in
//!   the real sim is a [`Designation`] with
//!   `DesignationType::Repair` placed on the building's tile, executed
//!   by `structure::process_repair`. Cult sabotage therefore targets
//!   Repair designations on the revered machine's tile — the real
//!   repair-work entity — and re-damages the machine's [`Structure`].
//! * Spec 068's factions are not a per-pop group component; the real
//!   per-pop belief lane is [`Traits`] (with the pre-existing
//!   `Trait::EngineCultist` and `Trait::Skeptic` doing exactly the
//!   susceptibility/resistance work the spec's REFACTOR phase asks
//!   for), plus [`Morale`] and [`EducationLevel`] as the other two
//!   resistance inputs. No new trait was needed.
//! * The rogue-automation cult (Spec-adjacent,
//!   `tech::rogue_automation_cults`) converts *bots* around shrine
//!   buildings; this cult converts *pops* around any quirky machine.
//!   The two coexist deliberately — different congregations.
//! * Conversion rolls are deterministic (xorshift seeded from a
//!   ledger counter, the zero-g-sports pattern), so playtests and
//!   unit tests are reproducible.
//!
//! [`Structure`]: crate::layer1::structure::Structure

use crate::layer1::building::{Building, BuildingType};
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::designation::{Designation, DesignationType};
use crate::layer1::pop::{EducationLevel, Pop};
use crate::layer1::resources::ColonyResources;
use crate::layer1::social::morale::Morale;
use crate::layer1::structure::Structure;
use crate::layer1::traits::{Trait, Traits};
use crate::layer1::GridPosition;
use bevy_ecs::prelude::*;
use std::collections::HashSet;

/// Maintenance debt at which a neglected machine develops a quirk.
/// Matches the spec sketch's RED threshold (`debt > 100.0`).
pub const QUIRK_DEBT_THRESHOLD: f32 = 100.0;
/// Whether a building type is complex machinery -- the kind that
/// can develop a quirk. The spec's overview scopes quirks to
/// "highly complex machinery (such as advanced power cores or
/// production facilities)"; walls, farms, and housing left damaged
/// are just damaged. (Balance refinement found in playtest: the
/// starter scenario leaves many simple buildings damaged for
/// 100+ ticks, and without this gate every one of them went
/// quirky by tick ~101 and the cult drained the stockpile.)
#[must_use]
pub fn is_complex_machinery(building_type: BuildingType) -> bool {
    matches!(
        building_type,
        BuildingType::Generator
            | BuildingType::AncientReactor
            | BuildingType::AncientFabricator
            | BuildingType::Refinery
            | BuildingType::Smelter
            | BuildingType::LifeSupport
            | BuildingType::ServerBank
            | BuildingType::AICore
            | BuildingType::Mainframe
            | BuildingType::CommsRelay
            | BuildingType::Nanoforge
            | BuildingType::CloneVat
            | BuildingType::DroneHub
            | BuildingType::AtmosphericProcessor
            | BuildingType::QuantumPad
            | BuildingType::CoreDrill
            | BuildingType::Lander
            | BuildingType::Spaceport
            | BuildingType::HydroponicsBay
            | BuildingType::BiomassExtractor
            | BuildingType::TetherArray
    )
}

/// Debt accrued per tick while a building sits damaged.
pub const NEGLECT_DEBT_PER_TICK: f32 = 1.0;
/// Debt paid down per tick while a building is at full health
/// (someone is, in fact, maintaining it).
pub const MAINTENANCE_DEBT_RELIEF: f32 = 2.0;
/// Chebyshev radius (tiles) within which a quirky machine can
/// convert nearby pops.
pub const CULT_RADIUS: u32 = 8;
/// Chebyshev radius (tiles) a cultist must be within to sabotage a
/// repair designation on their machine's tile.
pub const SABOTAGE_RADIUS: u32 = 6;
/// Structure damage a sabotage act re-inflicts on the revered
/// machine (the cult "un-repairs" it).
pub const SABOTAGE_DAMAGE: f32 = 5.0;
/// Cultist-ticks of devotion that fund one offering. With a handful
/// of cultists an offering leaves the stockpile every month or so
/// of ticks -- a tithe, not a famine.
pub const OFFERING_INTERVAL_TICKS: u64 = 250;
/// The cult saturates: once a third of the colony keeps the
/// machine, its call stops converting new pops (the congregation
/// is large enough to tend it; the spec's overview calls for "a
/// faction of Pops", not the whole colony). At least one pop can
/// always convert, so a lone listener can still found the cult.
/// (Balance refinement found in playtest: uncapped exposure
/// converted ~80% of the colony by tick 1000, because everyone
/// lives within earshot of the LifeSupport.)
pub const CULT_SATURATION_DIVISOR: usize = 3;

/// Per-tick exposure rate: the susceptibility from
/// [`conversion_chance`] is a per-exposure measure, and a tick is a
/// very small exposure. At this rate a miserable pop working beside
/// a quirky machine converts over ~60 ticks, a contented educated
/// one over several hundred -- dread, not a stampede. (Balance
/// refinement found in playtest: raw per-tick rolls converted most
/// of the colony within 100 ticks of the first quirk.)
pub const EXPOSURE_RATE: f32 = 0.02;
/// Metal carried to the machine per offering.
pub const OFFERING_METAL: f32 = 1.0;
/// Food carried to the machine per offering.
pub const OFFERING_FOOD: f32 = 1.0;

/// Chronicle text when a cult forms around a machine (Major).
pub const CULT_FORMATION_TEXT: &str = "A cult of the Forgotten Machine has formed around a neglected engine. Its keepers insist the machine's quirks are mandates, and they will not let it be silenced.";
/// Chronicle text for the first sabotage against a given machine
/// (Standard; later sabotage against the same machine is counted in
/// the ledger, not re-chronicled, to keep the record readable).
pub const SABOTAGE_TEXT: &str = "Keepers of the Forgotten Machine have sabotaged repair work on their revered engine. The scattered tools were found arranged in a neat, reverent spiral.";

/// The strange behaviour a neglected machine develops. Each quirk is
/// the machine misbehaving in a way that invites interpretation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuirkKind {
    /// A low tone at the edge of hearing that never quite stops.
    TheHum,
    /// Indicator lights blinking in a repeating pattern.
    TheSong,
    /// The casing warms and cools in a slow rhythm.
    TheBreathing,
    /// The machine ticks off counts nobody programmed.
    TheCounting,
}

impl QuirkKind {
    /// Short original name of the quirk.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TheHum => "the Hum",
            Self::TheSong => "the Song",
            Self::TheBreathing => "the Breathing",
            Self::TheCounting => "the Counting",
        }
    }

    /// One-line description of the quirk's behaviour.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::TheHum => "a low tone at the edge of hearing that never quite stops",
            Self::TheSong => "indicator lights blinking in a pattern that repeats every ninth cycle",
            Self::TheBreathing => "a casing that warms and cools in a slow, patient rhythm",
            Self::TheCounting => "a tally ticking upward in a register nobody programmed",
        }
    }
}

/// Pick a quirk kind deterministically from an entity and its debt,
/// so the same machine always develops the same quirk.
#[must_use]
pub fn quirk_kind_for(entity: Entity, debt: f32) -> QuirkKind {
    let seed = u64::from(entity.index()).wrapping_mul(31) + debt as u64;
    match seed % 4 {
        0 => QuirkKind::TheHum,
        1 => QuirkKind::TheSong,
        2 => QuirkKind::TheBreathing,
        _ => QuirkKind::TheCounting,
    }
}

/// Chronicle text when a machine develops a quirk (Standard).
#[must_use]
pub fn quirk_formation_text(kind: QuirkKind) -> String {
    format!(
        "An unmaintained machine has developed a quirk: {}. The mechanics call it a fault. Not everyone agrees.",
        kind.description()
    )
}

/// How neglected a building is: maintenance debt accrued while it
/// sits damaged, paid down while it is whole. Supplied by this spec
/// as the building-side equivalent of Spec 112's debt (see the
/// module-level grounding audit).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct MachineMaintenance {
    /// Accumulated maintenance debt.
    pub debt: f32,
    /// Consecutive ticks spent damaged.
    pub ticks_unmaintained: u32,
}

/// Marker + record: this building has developed a [`QuirkKind`].
/// Inserted by [`generate_machine_quirks_system`] once its
/// [`MachineMaintenance`] debt passes [`QUIRK_DEBT_THRESHOLD`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineQuirk {
    /// Which strange behaviour the machine developed.
    pub kind: QuirkKind,
}

/// A pop who reveres a quirky machine. Cultists sabotage repair
/// work targeting their machine and fund offerings from the
/// stockpile. Mirrors the spec sketch's `Cultist` shape exactly.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cultist {
    /// The revered machine.
    pub target_machine: Entity,
}

/// Fired when a cultist sabotages a repair designation on their
/// machine. Mirrors the spec sketch's `SabotageEvent`, extended
/// with the machine so listeners do not need a second lookup.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CultSabotageEvent {
    /// The cultist who acted.
    pub saboteur: Entity,
    /// The revered machine whose repair was sabotaged.
    pub machine: Entity,
    /// The repair designation that was destroyed.
    pub designation: Entity,
}

/// Ledger for the Forgotten Machine cult (first-tick init pattern).
#[derive(Resource, Default, Debug, Clone)]
pub struct ForgottenMachineState {
    /// Machines that have developed a quirk.
    pub quirks_formed: u32,
    /// Distinct machines around which a cult has formed (and been
    /// chronicled).
    pub cults_formed: u32,
    /// Pops converted to the cult.
    pub conversions: u32,
    /// Conversion rolls resisted (including Skeptic refusals).
    pub resistances: u32,
    /// Repair designations sabotaged.
    pub sabotages: u32,
    /// Offerings carried to revered machines.
    pub offerings: u32,
    /// Total metal offered.
    pub offerings_metal: f32,
    /// Total food offered.
    pub offerings_food: f32,
    /// Most cultists alive at once.
    pub peak_cultists: usize,
    /// Deterministic roll counter (seeds conversion rolls).
    pub roll_counter: u64,
    /// Cultist-ticks accrued toward the next offering.
    pub offering_ticks: u64,
    /// Machines whose cult formation has been chronicled.
    pub chronicled_cults: HashSet<Entity>,
    /// Machines whose first sabotage has been chronicled.
    pub chronicled_sabotages: HashSet<Entity>,
}

/// Deterministic roll in [0,1) from a counter (xorshift32, the
/// zero-g-sports pattern).
fn deterministic_roll(seed: u64) -> f32 {
    let mut x = (seed.wrapping_mul(0x9E37_79B9) ^ 0xA53A_9D01) as u32;
    if x == 0 {
        x = 0x1234_5678;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    (x as f32) / (u32::MAX as f32 + 1.0)
}

/// A pop's resistance to conversion, in [0,1] (higher = harder to
/// convert). Inputs are the real pop state the spec's REFACTOR phase
/// names: morale (contented pops resist; miserable pops are
/// susceptible), traits (Skeptics are immune in practice, existing
/// Engine Cultists have none), and education (each level of formal
/// education hardens a pop against machine-mandates).
#[must_use]
pub fn conversion_resistance(
    morale: Option<f32>,
    traits: Option<&Traits>,
    education: Option<u32>,
) -> f32 {
    if traits.is_some_and(|t| t.has(Trait::Skeptic)) {
        return 1.0;
    }
    if traits.is_some_and(|t| t.has(Trait::EngineCultist)) {
        return 0.0;
    }
    let morale_resistance = morale.unwrap_or(0.8).clamp(0.0, 1.0) * 0.45;
    let education_resistance = (education.unwrap_or(0) as f32 * 0.12).min(0.36);
    (0.20 + morale_resistance + education_resistance).clamp(0.0, 1.0)
}

/// Chance per exposure tick that a pop converts: the complement of
/// resistance, floored so even a contented, educated pop standing
/// next to a singing machine is not perfectly safe forever, and
/// capped so conversion is never a certainty on any single tick.
#[must_use]
pub fn conversion_chance(morale: Option<f32>, traits: Option<&Traits>, education: Option<u32>) -> f32 {
    if traits.is_some_and(|t| t.has(Trait::Skeptic)) {
        return 0.0;
    }
    (1.0 - conversion_resistance(morale, traits, education)).clamp(0.05, 0.95)
}

/// Attach [`MachineMaintenance`] to every building that lacks one,
/// so neglect can be tracked from the building's first tick.
pub fn attach_maintenance_system(
    mut commands: Commands,
    buildings: Query<Entity, (With<Building>, Without<MachineMaintenance>)>,
) {
    for entity in buildings.iter() {
        commands.entity(entity).insert(MachineMaintenance::default());
    }
}

/// Neglect accrual: a building that sits damaged accrues debt (and
/// eventually a quirk); a building at full health pays its debt
/// down — maintenance is happening, even if nobody logs it.
pub fn machine_neglect_system(
    mut query: Query<(&Structure, &mut MachineMaintenance), With<Building>>,
) {
    for (structure, mut maintenance) in query.iter_mut() {
        if structure.current_hp < structure.max_hp {
            maintenance.debt += NEGLECT_DEBT_PER_TICK;
            maintenance.ticks_unmaintained += 1;
        } else {
            maintenance.debt = (maintenance.debt - MAINTENANCE_DEBT_RELIEF).max(0.0);
            maintenance.ticks_unmaintained = 0;
        }
    }
}

/// The spec's core system: a machine whose maintenance debt passes
/// [`QUIRK_DEBT_THRESHOLD`] develops a [`MachineQuirk`], chronicled
/// once (the component insert is itself the once-guard).
#[allow(clippy::type_complexity)]
pub fn generate_machine_quirks_system(
    mut commands: Commands,
    mut state: ResMut<ForgottenMachineState>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    query: Query<(Entity, &Building, &MachineMaintenance), Without<MachineQuirk>>,
) {
    for (entity, building, maintenance) in query.iter() {
        if !is_complex_machinery(building.building_type) {
            continue;
        }
        if maintenance.debt > QUIRK_DEBT_THRESHOLD {
            let kind = quirk_kind_for(entity, maintenance.debt);
            commands.entity(entity).insert(MachineQuirk { kind });
            state.quirks_formed += 1;
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: quirk_formation_text(kind),
                    importance: EventImportance::Standard,
                });
            }
        }
    }
}

/// Cult formation: pops within [`CULT_RADIUS`] of a quirky machine
/// are exposed to it. Existing Engine Cultists convert on sight (no
/// roll — they were already believers); Skeptics never convert;
/// everyone else rolls against their resistance each tick. The
/// first conversion around a machine chronicles the cult's
/// formation (Major) and counts it in the ledger.
#[allow(clippy::type_complexity)]
pub fn form_machine_cult_system(
    mut commands: Commands,
    mut state: ResMut<ForgottenMachineState>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    machines: Query<(Entity, &GridPosition), With<MachineQuirk>>,
    pops: Query<
        (
            Entity,
            &GridPosition,
            Option<&Morale>,
            Option<&Traits>,
            Option<&EducationLevel>,
        ),
        (With<Pop>, Without<Cultist>),
    >,
) {
    let machine_list: Vec<(Entity, GridPosition)> =
        machines.iter().map(|(e, p)| (e, *p)).collect();
    if machine_list.is_empty() {
        return;
    }
    // Saturation bookkeeping: pops never leave the cult, so the
    // ledger's conversion count is the live cultist count, and the
    // colony total is cultists + the not-yet-converted query size.
    let colony_total = pops.iter().count() + state.conversions as usize;
    for (pop, pop_pos, morale, traits, education) in pops.iter() {
        let cultist_count = state.conversions as usize;
        if cultist_count > 0
            && cultist_count * CULT_SATURATION_DIVISOR >= colony_total
        {
            break;
        }
        // Nearest quirky machine in radius is the one that calls.
        let Some((machine, _)) = machine_list
            .iter()
            .filter(|(_, mpos)| pop_pos.distance_chebyshev(*mpos) <= CULT_RADIUS)
            .min_by_key(|(_, mpos)| pop_pos.distance_chebyshev(*mpos))
        else {
            continue;
        };
        let machine = *machine;
        let already_believer = traits.is_some_and(|t| t.has(Trait::EngineCultist));
        let converts = if already_believer {
            true
        } else {
            state.roll_counter += 1;
            let chance = conversion_chance(
                morale.map(|m| m.value),
                traits,
                education.map(|e| e.0),
            );
            let rolled = deterministic_roll(state.roll_counter) < chance * EXPOSURE_RATE;
            if !rolled {
                state.resistances += 1;
            }
            rolled
        };
        if converts {
            commands.entity(pop).insert(Cultist {
                target_machine: machine,
            });
            state.conversions += 1;
            if state.chronicled_cults.insert(machine) {
                state.cults_formed += 1;
                if let Some(events) = chronicle.as_mut() {
                    events.send(AddChronicleEvent {
                        text: CULT_FORMATION_TEXT.to_string(),
                        importance: EventImportance::Major,
                    });
                }
            }
        }
    }
}

/// Cult sabotage: a cultist within [`SABOTAGE_RADIUS`] of a Repair
/// designation sitting on their revered machine's tile destroys the
/// designation (the repair work never happens) and re-damages the
/// machine. Physical and local, per the spec's REFACTOR phase —
/// not a global instant despawn. Fires [`CultSabotageEvent`]; the
/// first sabotage per machine is chronicled.
#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
pub fn cult_sabotage_system(
    mut commands: Commands,
    mut state: ResMut<ForgottenMachineState>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut events: EventWriter<CultSabotageEvent>,
    cultists: Query<(Entity, &Cultist, &GridPosition)>,
    machines: Query<&GridPosition, With<MachineQuirk>>,
    designations: Query<(Entity, &Designation, &GridPosition)>,
    mut structures: Query<&mut Structure>,
) {
    // Revered-machine positions, for tile matching.
    let mut sabotaged: Vec<(Entity, Entity, Entity)> = Vec::new();
    for (designation_entity, designation, designation_pos) in designations.iter() {
        if designation.designation_type != DesignationType::Repair {
            continue;
        }
        for (cultist_entity, cultist, cultist_pos) in cultists.iter() {
            let Ok(machine_pos) = machines.get(cultist.target_machine) else {
                continue;
            };
            if *machine_pos != *designation_pos {
                continue;
            }
            if cultist_pos.distance_chebyshev(*designation_pos) > SABOTAGE_RADIUS {
                continue;
            }
            sabotaged.push((cultist_entity, cultist.target_machine, designation_entity));
            break;
        }
    }
    for (saboteur, machine, designation) in sabotaged {
        commands.entity(designation).despawn();
        if let Ok(mut structure) = structures.get_mut(machine) {
            structure.current_hp = (structure.current_hp - SABOTAGE_DAMAGE).max(1.0);
        }
        events.send(CultSabotageEvent {
            saboteur,
            machine,
            designation,
        });
        state.sabotages += 1;
        if state.chronicled_sabotages.insert(machine) {
            if let Some(events_out) = chronicle.as_mut() {
                events_out.send(AddChronicleEvent {
                    text: SABOTAGE_TEXT.to_string(),
                    importance: EventImportance::Standard,
                });
            }
        }
    }
}

/// Resource hoarding: devotion accrues per cultist-tick; every
/// [`OFFERING_INTERVAL_TICKS`] the cult carries an offering of
/// metal and food out of the colony stockpile to a revered machine.
/// Offered resources leave the economy (the machine does not give
/// them back) and are totalled in the ledger.
pub fn cult_offering_system(
    mut state: ResMut<ForgottenMachineState>,
    resources: Option<ResMut<ColonyResources>>,
    cultists: Query<(), With<Cultist>>,
) {
    let count = cultists.iter().count();
    if count > state.peak_cultists {
        state.peak_cultists = count;
    }
    if count == 0 {
        return;
    }
    state.offering_ticks += count as u64;
    let Some(mut resources) = resources else {
        return;
    };
    while state.offering_ticks >= OFFERING_INTERVAL_TICKS {
        state.offering_ticks -= OFFERING_INTERVAL_TICKS;
        let metal = OFFERING_METAL.min(resources.metal.max(0.0));
        let food = OFFERING_FOOD.min(resources.food.max(0.0));
        resources.metal -= metal;
        resources.food -= food;
        if metal + food > 0.0 {
            state.offerings += 1;
            state.offerings_metal += metal;
            state.offerings_food += food;
        }
    }
}

/// Census for STATS / the headless panel:
/// (quirky machines, cultists, sabotages, offerings count).
pub fn forgotten_machine_census(world: &mut World) -> (usize, usize, u32, u32) {
    let quirks = {
        let mut q = world.query_filtered::<(), With<MachineQuirk>>();
        q.iter(world).count()
    };
    let cultists = {
        let mut q = world.query_filtered::<(), (With<Pop>, With<Cultist>)>();
        q.iter(world).count()
    };
    let (sabotages, offerings) = world
        .get_resource::<ForgottenMachineState>()
        .map_or((0, 0), |s| (s.sabotages, s.offerings));
    (quirks, cultists, sabotages, offerings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, Update};
    use bevy_ecs::system::RunSystemOnce;

    fn cult_app() -> App {
        let mut app = App::new();
        app.init_resource::<ForgottenMachineState>();
        app.init_resource::<Events<AddChronicleEvent>>();
        app.add_event::<CultSabotageEvent>();
        app
    }

    fn spawn_machine(world: &mut World, x: i32, y: i32, debt: f32) -> Entity {
        world
            .spawn((
                Building {
                    building_type: BuildingType::Generator,
                },
                GridPosition { x, y },
                Structure::default(),
                MachineMaintenance {
                    debt,
                    ticks_unmaintained: 200,
                },
            ))
            .id()
    }

    // --- RED test 1 (spec §3): high debt develops a quirk. ---

    #[test]
    fn test_machine_develops_quirk_from_high_debt() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .run_system_once(generate_machine_quirks_system)
            .unwrap();
        assert!(
            app.world().get::<MachineQuirk>(machine).is_some(),
            "machine with debt 150 should develop a quirk"
        );
        assert_eq!(
            app.world().resource::<ForgottenMachineState>().quirks_formed,
            1
        );
    }

    #[test]
    fn test_simple_buildings_never_develop_quirks() {
        // A farm left damaged forever is just a damaged farm.
        let mut app = cult_app();
        let farm = app
            .world_mut()
            .spawn((
                Building {
                    building_type: BuildingType::Farm,
                },
                GridPosition { x: 5, y: 5 },
                Structure::default(),
                MachineMaintenance {
                    debt: 500.0,
                    ticks_unmaintained: 900,
                },
            ))
            .id();
        app.world_mut()
            .run_system_once(generate_machine_quirks_system)
            .unwrap();
        assert!(app.world().get::<MachineQuirk>(farm).is_none());
        assert!(is_complex_machinery(BuildingType::LifeSupport));
        assert!(is_complex_machinery(BuildingType::AncientReactor));
        assert!(!is_complex_machinery(BuildingType::Wall));
        assert!(!is_complex_machinery(BuildingType::Housing));
    }

    #[test]
    fn test_machine_below_threshold_stays_mundane() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 50.0);
        app.world_mut()
            .run_system_once(generate_machine_quirks_system)
            .unwrap();
        assert!(app.world().get::<MachineQuirk>(machine).is_none());
    }

    #[test]
    fn test_neglect_accrues_debt_only_while_damaged() {
        let mut app = cult_app();
        let damaged = app
            .world_mut()
            .spawn((
                Building::default(),
                Structure {
                    current_hp: 40.0,
                    max_hp: 100.0,
                },
                MachineMaintenance::default(),
            ))
            .id();
        let whole = app
            .world_mut()
            .spawn((
                Building::default(),
                Structure::default(),
                MachineMaintenance {
                    debt: 10.0,
                    ticks_unmaintained: 5,
                },
            ))
            .id();
        app.world_mut()
            .run_system_once(machine_neglect_system)
            .unwrap();
        let d = app.world().get::<MachineMaintenance>(damaged).unwrap();
        assert_eq!(d.debt, NEGLECT_DEBT_PER_TICK);
        assert_eq!(d.ticks_unmaintained, 1);
        let w = app.world().get::<MachineMaintenance>(whole).unwrap();
        assert_eq!(w.debt, 10.0 - MAINTENANCE_DEBT_RELIEF);
        assert_eq!(w.ticks_unmaintained, 0);
    }

    // --- RED test 2 (spec §3): nearby pops become cultists. ---

    #[test]
    fn test_pops_become_cultists_near_quirky_machine() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheHum,
            });
        // An existing Engine Cultist converts on sight (no roll).
        let mut traits = Traits::default();
        traits.add(Trait::EngineCultist);
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                GridPosition { x: 11, y: 10 },
                Morale::default(),
                traits,
                EducationLevel(0),
            ))
            .id();
        app.world_mut()
            .run_system_once(form_machine_cult_system)
            .unwrap();
        let cultist = app.world().get::<Cultist>(pop).unwrap();
        assert_eq!(cultist.target_machine, machine);
        let state = app.world().resource::<ForgottenMachineState>();
        assert_eq!(state.conversions, 1);
        assert_eq!(state.cults_formed, 1);
    }

    #[test]
    fn test_distant_pop_is_not_converted() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheSong,
            });
        let mut traits = Traits::default();
        traits.add(Trait::EngineCultist);
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                GridPosition { x: 40, y: 40 },
                Morale::default(),
                traits,
                EducationLevel(0),
            ))
            .id();
        app.world_mut()
            .run_system_once(form_machine_cult_system)
            .unwrap();
        assert!(app.world().get::<Cultist>(pop).is_none());
    }

    #[test]
    fn test_skeptic_never_converts() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheBreathing,
            });
        let mut traits = Traits::default();
        traits.add(Trait::Skeptic);
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                GridPosition { x: 10, y: 11 },
                Morale { value: 0.0, modifiers: Vec::new() },
                traits,
                EducationLevel(0),
            ))
            .id();
        for _ in 0..10 {
            app.world_mut()
                .run_system_once(form_machine_cult_system)
                .unwrap();
        }
        assert!(app.world().get::<Cultist>(pop).is_none());
        assert!(
            app.world().resource::<ForgottenMachineState>().resistances >= 10,
            "each resisted exposure should be counted"
        );
    }

    #[test]
    fn test_resistance_inputs_move_the_chance() {
        // Miserable, uneducated, no traits: highly susceptible.
        let low = conversion_chance(Some(0.0), None, Some(0));
        // Contented, educated, no traits: much harder to convert.
        let high = conversion_chance(Some(1.0), None, Some(3));
        assert!(low > high, "low-morale pops should convert more easily");
        assert!(low <= 0.95 && high >= 0.05);
        let mut skeptic = Traits::default();
        skeptic.add(Trait::Skeptic);
        assert_eq!(conversion_chance(Some(0.0), Some(&skeptic), Some(0)), 0.0);
        let mut believer = Traits::default();
        believer.add(Trait::EngineCultist);
        assert_eq!(
            conversion_chance(Some(1.0), Some(&believer), Some(3)),
            0.95
        );
    }

    #[test]
    fn test_miserable_pops_convert_in_practice() {
        // Statistical-but-deterministic: fixed roll sequence means a
        // crowd of miserable pops near a quirky machine yields
        // conversions well inside 20 exposure ticks.
        let mut app = cult_app();
        app.add_systems(Update, form_machine_cult_system);
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheCounting,
            });
        for i in 0..12 {
            app.world_mut().spawn((
                Pop,
                GridPosition {
                    x: 10 + (i % 3),
                    y: 10 + (i / 3),
                },
                Morale { value: 0.0, modifiers: Vec::new() },
                Traits::default(),
                EducationLevel(0),
            ));
        }
        for _ in 0..60 {
            app.update();
        }
        let state = app.world().resource::<ForgottenMachineState>();
        // Saturation caps the cult at a third of the 12 pops.
        assert_eq!(
            state.conversions, 4,
            "cult should saturate at a third of the colony"
        );
        assert_eq!(state.cults_formed, 1);
    }

    // --- RED test 3 (spec §3): cultists sabotage repair jobs. ---

    #[test]
    fn test_cultists_sabotage_repair_jobs() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheHum,
            });
        let cultist = app
            .world_mut()
            .spawn((
                Pop,
                GridPosition { x: 11, y: 10 },
                Cultist {
                    target_machine: machine,
                },
            ))
            .id();
        let _ = cultist;
        // The real repair-work entity: a Repair designation on the
        // machine's tile.
        let repair = app
            .world_mut()
            .spawn((
                Designation {
                    designation_type: DesignationType::Repair,
                },
                GridPosition { x: 10, y: 10 },
            ))
            .id();
        app.world_mut()
            .run_system_once(cult_sabotage_system)
            .unwrap();
        assert!(
            app.world().get_entity(repair).is_err(),
            "repair designation should be sabotaged away"
        );
        assert_eq!(app.world().resource::<ForgottenMachineState>().sabotages, 1);
        // The machine itself is un-repaired by the act.
        let hp = app.world().get::<Structure>(machine).unwrap().current_hp;
        assert_eq!(hp, 100.0 - SABOTAGE_DAMAGE);
    }

    #[test]
    fn test_sabotage_requires_proximity_and_matching_machine() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheSong,
            });
        // Cultist reveres this machine but stands far away.
        app.world_mut().spawn((
            Pop,
            GridPosition { x: 40, y: 40 },
            Cultist {
                target_machine: machine,
            },
        ));
        let repair = app
            .world_mut()
            .spawn((
                Designation {
                    designation_type: DesignationType::Repair,
                },
                GridPosition { x: 10, y: 10 },
            ))
            .id();
        // A non-repair designation on the tile is not a target either.
        let mine = app
            .world_mut()
            .spawn((
                Designation {
                    designation_type: DesignationType::Mine,
                },
                GridPosition { x: 10, y: 10 },
            ))
            .id();
        app.world_mut()
            .run_system_once(cult_sabotage_system)
            .unwrap();
        assert!(app.world().get_entity(repair).is_ok());
        assert!(app.world().get_entity(mine).is_ok());
        assert_eq!(app.world().resource::<ForgottenMachineState>().sabotages, 0);
    }

    // --- REFACTOR: resource hoarding / offerings. ---

    #[test]
    fn test_cultists_hoard_offerings_from_stockpile() {
        let mut app = cult_app();
        let resources = ColonyResources {
            metal: 5.0,
            food: 10.0,
            ..Default::default()
        };
        app.insert_resource(resources);
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        for i in 0..2 {
            app.world_mut().spawn((
                Pop,
                GridPosition { x: 10 + i, y: 10 },
                Cultist {
                    target_machine: machine,
                },
            ));
        }
        // Pre-load the devotion clock to just before an offering.
        app.world_mut()
            .resource_mut::<ForgottenMachineState>()
            .offering_ticks = OFFERING_INTERVAL_TICKS - 2;
        app.world_mut()
            .run_system_once(cult_offering_system)
            .unwrap();
        let state = app.world().resource::<ForgottenMachineState>();
        assert_eq!(state.offerings, 1);
        assert_eq!(state.offerings_metal, OFFERING_METAL);
        assert_eq!(state.offerings_food, OFFERING_FOOD);
        let resources = app.world().resource::<ColonyResources>();
        assert_eq!(resources.metal, 5.0 - OFFERING_METAL);
        assert_eq!(resources.food, 10.0 - OFFERING_FOOD);
    }

    #[test]
    fn test_no_cultists_no_offerings() {
        let mut app = cult_app();
        app.insert_resource(ColonyResources::default());
        app.world_mut()
            .run_system_once(cult_offering_system)
            .unwrap();
        assert_eq!(app.world().resource::<ForgottenMachineState>().offerings, 0);
    }

    // --- Census + quirk kinds + IP guard. ---

    #[test]
    fn test_census_counts_quirks_and_cultists() {
        let mut app = cult_app();
        let machine = spawn_machine(app.world_mut(), 10, 10, 150.0);
        app.world_mut()
            .entity_mut(machine)
            .insert(MachineQuirk {
                kind: QuirkKind::TheHum,
            });
        app.world_mut().spawn((
            Pop,
            GridPosition { x: 10, y: 10 },
            Cultist {
                target_machine: machine,
            },
        ));
        let (quirks, cultists, sabotages, offerings) =
            forgotten_machine_census(app.world_mut());
        assert_eq!((quirks, cultists, sabotages, offerings), (1, 1, 0, 0));
    }

    #[test]
    fn test_quirk_kinds_are_deterministic_and_named() {
        let mut world = World::new();
        let e = world.spawn_empty().id();
        assert_eq!(quirk_kind_for(e, 150.0), quirk_kind_for(e, 150.0));
        for kind in [
            QuirkKind::TheHum,
            QuirkKind::TheSong,
            QuirkKind::TheBreathing,
            QuirkKind::TheCounting,
        ] {
            assert!(!kind.name().is_empty());
            assert!(!kind.description().is_empty());
        }
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        let texts = [
            CULT_FORMATION_TEXT,
            SABOTAGE_TEXT,
            QuirkKind::TheHum.name(),
            QuirkKind::TheSong.name(),
            QuirkKind::TheBreathing.name(),
            QuirkKind::TheCounting.name(),
            QuirkKind::TheHum.description(),
            QuirkKind::TheSong.description(),
            QuirkKind::TheBreathing.description(),
            QuirkKind::TheCounting.description(),
        ];
        for text in texts {
            for banned in [
                "Adeptus",
                "Mechanicus",
                "Omnissiah",
                "Machine God",
                "Tech-Priest",
                "Warhammer",
                "Canticle",
                "Noosphere",
                "Machine Spirit",
            ] {
                assert!(
                    !text.contains(banned),
                    "public text must stay original: {text:?} contains {banned:?}"
                );
            }
        }
        assert!(!quirk_formation_text(QuirkKind::TheHum).contains("Omnissiah"));
    }
}
