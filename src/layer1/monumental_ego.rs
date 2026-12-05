//! Spec 458 — The Monumental Ego.
//!
//! A Layer 1 Mayor/Governor who sits at maximum leader prestige for too
//! long develops [`TraitMegalomania`], issues an edict demanding a
//! colossal, mechanically useless [`VanityMegastructure`] (a Layer 2
//! visible monument), and — if the colony refuses — their loyalists
//! start a targeted civil war. Completing the monument impresses
//! superficial Layer 3 empires ([`FactionRelations`] boost) while its
//! shadow permanently lowers the morale of pops living near its base.
//!
//! Adaptations from the spec sketch (documented per worker protocol):
//! - The sketch's `layer1::leader::{Leader, Prestige}` does not exist.
//!   The real ascension leader is the bare marker
//!   `layer1::leader_ascension::Leader` (no role/prestige fields), the
//!   real Layer 2 office is `layer2::governance::Governor` (a planet
//!   component, not a pop), and the real `Prestige` is
//!   `layer1::social::Prestige { value: u8 }` (social class, 0–10).
//!   This module therefore defines the smallest real equivalents:
//!   [`MonumentLeader`] (the Mayor/Governor office on a pop) and
//!   [`LeaderPrestige`] (current/max/time_at_max, per spec §3/§7).
//! - The sketch's `layer1::edicts::{EdictType, ActiveEdicts}` does not
//!   exist: real colony edicts are `administration::edicts::ColonyPolicies`
//!   / `Policy`, which has no vanity variant, and `EdictType` is already
//!   taken by `administration::malicious_compliance`. This module keeps
//!   its own [`ActiveVanityEdicts`] registry + [`VanityEdictType`].
//! - The sketch's `layer1::factions::{Faction, FactionStance}` does not
//!   exist: real Layer 1 factions are the [`crate::layer1::factions::Factions`]
//!   resource whose `FactionState` has no civil-war state. Civil war is
//!   modelled here with [`LoyalistFaction`] + [`LoyalistStance`] entities
//!   (targeted by loyalty, per spec §5 REFACTOR — never all factions),
//!   and mirrored into the real `Factions` resource as `Striking` for
//!   the loyalist guild when that resource is present.
//! - The sketch's `layer1::buildings::VanityMegastructure` path does not
//!   exist. The monument is a real [`crate::layer1::building::Building`]
//!   entity (`BuildingType::Statue`, the existing monumental building)
//!   carrying [`VanityMegastructure`] + the real
//!   [`crate::layer1::construction::ConstructionProgress`], instead of a
//!   new `BuildingType` variant (which would break exhaustive matches
//!   across the UI). Its cost is NOT the statue's stock cost: it is a
//!   wealth-scaled sink computed by [`vanity_cost_for_wealth`] and paid
//!   out of the real [`ColonyResources`] ledger before ground breaks.
//! - Layer 2 visibility (spec dependency 152) has no building registry
//!   seam; the monument carries `visible_from_orbit = true` and is
//!   counted in STATS, which is the smallest real equivalent.
//! - Layer 3 "superficial empires" have no named registry; this module
//!   names two original empire ids in [`SUPERFICIAL_EMPIRE_IDS`] and
//!   warms their real [`FactionRelations`] scores on completion.

use crate::layer1::building::Building;
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::construction::ConstructionProgress;
use crate::layer1::factions::{FactionId, FactionState, Factions};
use crate::layer1::map::GridPosition;
use crate::layer1::resources::{ColonyResources, ResourceType};
use crate::layer1::social::{MoodModifier, Morale};
use crate::layer3::diplomacy::system_sovereignty::FactionRelations;
use bevy_ecs::prelude::*;
use std::collections::HashSet;

/// Ticks at max prestige beyond which megalomania develops (spec §4:
/// `time_at_max > 40.0`).
pub const MEGALOMANIA_THRESHOLD_TICKS: f32 = 40.0;
/// Loyalty at or above which a faction counts as leader-loyalist and
/// rebels on refusal (spec §5: targeted, not all factions).
pub const LOYALIST_LOYALTY_THRESHOLD: f32 = 0.7;
/// Chebyshev radius of the monument's morale-lowering shadow.
pub const SHADOW_RADIUS: i32 = 6;
/// Morale modifier value applied in the shadow.
pub const SHADOW_MORALE_VALUE: f32 = -0.15;
/// Duration (ticks) of one shadow modifier application; the system
/// refreshes it while a pop stands in the shadow, so the effect is
/// effectively permanent for residents (spec §1/§5).
pub const SHADOW_MORALE_DURATION: u32 = 120;
/// Layer 3 relations boost per superficial empire on completion.
pub const VANITY_DIPLOMACY_BOOST: i32 = 30;
/// Work points required to raise the monument.
pub const VANITY_WORK_REQUIRED: f32 = 100.0;
/// Work points of construction progress per tick.
pub const VANITY_WORK_PER_TICK: f32 = 10.0;
/// Original Layer 3 empire ids that admire grand monuments.
pub const SUPERFICIAL_EMPIRE_IDS: [u32; 2] = [4581, 4582];
/// Mood modifier label for the monument's shadow. Public for IP guard.
pub const SHADOW_LABEL: &str = "In the Monument's Shadow";
/// Chronicle text for the onset of megalomania. Public for IP guard.
pub const MEGALOMANIA_TEXT: &str = "has begun to speak of a legacy in stone";
/// Name of the loyalist faction spawned by the headless demo seam.
pub const LOYALIST_FACTION_NAME: &str = "Leader Loyalists";

/// Every public-facing string in this module, for the IP-guard test.
pub fn monumental_ego_public_strings() -> Vec<String> {
    vec![
        SHADOW_LABEL.to_string(),
        MEGALOMANIA_TEXT.to_string(),
        LOYALIST_FACTION_NAME.to_string(),
        "Vanity Megastructure".to_string(),
        "The Monumental Ego".to_string(),
        "Build the Vanity Megastructure".to_string(),
    ]
}

/// The Mayor/Governor office held by a pop (adaptation — see module
/// docs). Only office-holders can develop megalomania.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonumentLeader {
    /// True for a planetary Governor.
    pub is_governor: bool,
    /// True for a settlement Mayor.
    pub is_mayor: bool,
}

impl MonumentLeader {
    /// Whether this leader holds a qualifying office.
    #[must_use]
    pub const fn holds_office(&self) -> bool {
        self.is_governor || self.is_mayor
    }
}

/// Leader prestige with time-at-max tracking (spec §3/§7; distinct
/// from the social-class `layer1::social::Prestige`).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct LeaderPrestige {
    /// Current prestige.
    pub current: f32,
    /// Maximum prestige.
    pub max: f32,
    /// Ticks spent continuously at maximum prestige.
    pub time_at_max: f32,
}

impl Default for LeaderPrestige {
    fn default() -> Self {
        Self {
            current: 0.0,
            max: 100.0,
            time_at_max: 0.0,
        }
    }
}

/// Marker: this leader has developed megalomania (spec §3).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraitMegalomania;

/// Vanity edicts a megalomaniac can issue (adaptation — see module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VanityEdictType {
    /// Build the colossal, useless Vanity Megastructure.
    BuildVanityMegastructure,
}

/// Registry of currently active vanity edicts (the spec sketch's
/// `ActiveEdicts`, scoped to this module).
#[derive(Resource, Default, Debug, Clone)]
pub struct ActiveVanityEdicts {
    active: HashSet<VanityEdictType>,
}

impl ActiveVanityEdicts {
    /// Whether the given edict is active.
    #[must_use]
    pub fn contains(&self, edict: &VanityEdictType) -> bool {
        self.active.contains(edict)
    }
    /// Activate an edict (idempotent).
    pub fn add(&mut self, edict: VanityEdictType) {
        self.active.insert(edict);
    }
    /// Retire an edict.
    pub fn remove(&mut self, edict: &VanityEdictType) {
        self.active.remove(edict);
    }
    /// Number of active vanity edicts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.active.len()
    }
    /// Whether no vanity edict is active.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }
}

/// Event: a vanity edict was refused (spec §3).
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdictRefusedEvent {
    /// The refused edict.
    pub edict: VanityEdictType,
}

/// A faction defined by its loyalty to one leader.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct LoyalistFaction {
    /// Display name (e.g. "Leader Loyalists").
    pub name: String,
    /// The leader this faction is loyal to.
    pub leader: Entity,
    /// Loyalty 0.0–1.0; >= [`LOYALIST_LOYALTY_THRESHOLD`] rebels.
    pub loyalty: f32,
}

/// Political stance of a [`LoyalistFaction`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoyalistStance {
    /// At peace with the colony administration.
    #[default]
    Neutral,
    /// In open civil war over the refused edict.
    CivilWar,
}

/// The Vanity Megastructure itself: colossal, visible from orbit, and
/// mechanically useless except for the diplomacy boost and the shadow.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct VanityMegastructure {
    /// The megalomaniac who demanded it.
    pub leader: Entity,
    /// Metal paid from the colony ledger.
    pub cost_metal: f32,
    /// Fuel paid from the colony ledger.
    pub cost_fuel: f32,
    /// Work accumulated toward completion.
    pub work_done: f32,
    /// Whether construction has finished.
    pub complete: bool,
    /// Whether the completion diplomacy boost has been applied.
    pub diplomacy_boost_applied: bool,
    /// Visible from Layer 2 / orbit (spec dependency 152).
    pub visible_from_orbit: bool,
}

/// Colony-wide monumental-ego ledger, for STATS / headless.
#[derive(Resource, Default, Debug, Clone)]
pub struct MonumentalEgoState {
    /// A vanity edict has been issued at least once.
    pub edict_issued: bool,
    /// The edict was refused.
    pub edict_refused: bool,
    /// A loyalist civil war is underway.
    pub civil_war: bool,
    /// Name of the faction that declared civil war, if any.
    pub civil_war_faction: Option<String>,
    /// The monument entity, once ground has broken.
    pub megastructure: Option<Entity>,
    /// Monuments completed (all time).
    pub completions: u32,
    /// Total Layer 3 relations boost granted by completions.
    pub diplomacy_boost_total: i32,
}

/// Total colony wealth for the resource-sink scaling: the liquid and
/// stockpiled value the monument can bankrupt.
#[must_use]
pub fn total_wealth(resources: &ColonyResources) -> f32 {
    resources.metal
        + resources.fuel
        + resources.stone
        + resources.wood
        + resources.credits
        + resources.hyper_alloys * 10.0
}

/// Wealth-scaled monument cost (spec §5 REFACTOR): the sink always
/// takes a heavy, wealth-proportional share of the colony's liquid
/// wealth plus a base, so it severely impacts rich and poor colonies
/// alike (the split across metal/fuel keeps the sink payable from a
/// diversified treasury while still draining it).
/// Returns `(metal, fuel)`.
#[must_use]
pub fn vanity_cost_for_wealth(wealth: f32) -> (f32, f32) {
    let wealth = wealth.max(0.0);
    (50.0 + wealth * 0.25, 12.5 + wealth * 0.0625)
}

/// Spec §7: keep `time_at_max` honest — it grows while prestige is at
/// max and resets the moment prestige slips.
pub fn track_prestige_time_system(mut query: Query<&mut LeaderPrestige>) {
    for mut prestige in &mut query {
        if prestige.max > 0.0 && prestige.current >= prestige.max {
            prestige.time_at_max += 1.0;
        } else {
            prestige.time_at_max = 0.0;
        }
    }
}

/// RED test 1 / spec §4: an office-holder at max prestige for longer
/// than the threshold develops megalomania (Major chronicle).
pub fn monumental_ego_development_system(
    mut commands: Commands,
    query: Query<(Entity, &MonumentLeader, &LeaderPrestige), Without<TraitMegalomania>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    for (entity, leader, prestige) in &query {
        if leader.holds_office()
            && prestige.max > 0.0
            && prestige.current >= prestige.max
            && prestige.time_at_max > MEGALOMANIA_THRESHOLD_TICKS
        {
            commands.entity(entity).insert(TraitMegalomania);
            chronicle.send(AddChronicleEvent {
                text: format!(
                    "The colony's leader {MEGALOMANIA_TEXT}. A grand design is being drafted."
                ),
                importance: EventImportance::Major,
            });
        }
    }
}

/// RED test 2 / spec §4: a megalomaniac issues the vanity edict (once).
pub fn megalomania_edict_system(
    query: Query<&TraitMegalomania, With<MonumentLeader>>,
    edicts: Option<ResMut<ActiveVanityEdicts>>,
    state: Option<ResMut<MonumentalEgoState>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let mut edicts = edicts;
    let mut state = state;
    for _ in &query {
        let Some(edicts) = edicts.as_mut() else {
            return;
        };
        if !edicts.contains(&VanityEdictType::BuildVanityMegastructure) {
            edicts.add(VanityEdictType::BuildVanityMegastructure);
            if let Some(state) = state.as_mut() {
                state.edict_issued = true;
            }
            chronicle.send(AddChronicleEvent {
                text: "EDICT: Build the Vanity Megastructure — a colossal monument, visible from orbit, of no practical use whatsoever.".to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// RED test 3 / spec §5 REFACTOR: refusing the vanity edict triggers a
/// civil war led by the leader's loyalists — only factions whose
/// loyalty clears the threshold rebel; everyone else stays neutral.
pub fn handle_vanity_edict_refusal_system(
    mut events: EventReader<EdictRefusedEvent>,
    mut factions: Query<(&LoyalistFaction, &mut LoyalistStance)>,
    state: Option<ResMut<MonumentalEgoState>>,
    guilds: Option<ResMut<Factions>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let mut state = state;
    let mut guilds = guilds;
    for event in events.read() {
        if event.edict != VanityEdictType::BuildVanityMegastructure {
            continue;
        }
        if let Some(state) = state.as_mut() {
            state.edict_refused = true;
        }
        for (faction, mut stance) in &mut factions {
            if faction.loyalty >= LOYALIST_LOYALTY_THRESHOLD && *stance != LoyalistStance::CivilWar
            {
                *stance = LoyalistStance::CivilWar;
                if let Some(state) = state.as_mut() {
                    state.civil_war = true;
                    state.civil_war_faction = Some(faction.name.clone());
                }
                // Mirror into the real Layer 1 guild ledger: the
                // loyalists down tools (closest real state to war).
                if let Some(guilds) = guilds.as_mut() {
                    guilds.initialize();
                    if let Some(data) = guilds.map.get_mut(&FactionId::MasonsGuild) {
                        data.state = FactionState::Striking;
                    }
                }
                chronicle.send(AddChronicleEvent {
                    text: format!(
                        "CIVIL WAR: the {} have taken up arms for their leader. The monument will be built, or the colony will burn.",
                        faction.name
                    ),
                    importance: EventImportance::Major,
                });
            }
        }
    }
}

/// Pay for and place the monument (world-based seam shared by the
/// headless console and tests). Deducts the wealth-scaled cost from
/// the real ledger; on insufficient funds nothing is placed and no
/// resources are taken. Returns the monument entity on success.
pub fn start_vanity_megastructure(
    world: &mut World,
    leader: Entity,
    position: GridPosition,
) -> Option<Entity> {
    let (metal, fuel) = {
        let resources = world.get_resource::<ColonyResources>()?;
        vanity_cost_for_wealth(total_wealth(resources))
    };
    {
        let mut resources = world.get_resource_mut::<ColonyResources>()?;
        if resources.get_amount(ResourceType::Metal) < metal
            || resources.get_amount(ResourceType::Fuel) < fuel
        {
            return None;
        }
        resources.try_consume(ResourceType::Metal, metal);
        resources.try_consume(ResourceType::Fuel, fuel);
    }
    let entity = world
        .spawn((
            Building {
                building_type: crate::layer1::building::BuildingType::Statue,
            },
            VanityMegastructure {
                leader,
                cost_metal: metal,
                cost_fuel: fuel,
                work_done: 0.0,
                complete: false,
                diplomacy_boost_applied: false,
                visible_from_orbit: true,
            },
            ConstructionProgress {
                total_work_required: VANITY_WORK_REQUIRED,
                current_work: 0.0,
            },
            position,
        ))
        .id();
    if let Some(mut state) = world.get_resource_mut::<MonumentalEgoState>() {
        state.megastructure = Some(entity);
    }
    if let Some(mut events) = world.get_resource_mut::<Events<AddChronicleEvent>>() {
        events.send(AddChronicleEvent {
            text: format!(
                "Ground breaks on the Vanity Megastructure at ({}, {}). The treasury groans: {:.0} metal and {:.0} fuel, gone to glory.",
                position.x, position.y, metal, fuel
            ),
            importance: EventImportance::Major,
        });
    }
    Some(entity)
}

/// Construction progress: funded monuments rise by
/// [`VANITY_WORK_PER_TICK`] per tick until complete (Major chronicle).
pub fn vanity_construction_system(
    mut query: Query<(&mut VanityMegastructure, &mut ConstructionProgress)>,
    state: Option<ResMut<MonumentalEgoState>>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let mut state = state;
    for (mut monument, mut progress) in &mut query {
        if monument.complete {
            continue;
        }
        monument.work_done = (monument.work_done + VANITY_WORK_PER_TICK).min(VANITY_WORK_REQUIRED);
        progress.current_work = monument.work_done;
        if monument.work_done >= VANITY_WORK_REQUIRED {
            monument.complete = true;
            if let Some(state) = state.as_mut() {
                state.completions += 1;
            }
            chronicle.send(AddChronicleEvent {
                text: "The Vanity Megastructure is complete. It does nothing. It is magnificent. Distant empires take note.".to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// REFACTOR / Layer 3 integration: a completed monument warms the
/// real [`FactionRelations`] scores of the superficial empires.
pub fn vanity_diplomacy_system(
    mut query: Query<&mut VanityMegastructure>,
    relations: Option<ResMut<FactionRelations>>,
    state: Option<ResMut<MonumentalEgoState>>,
) {
    let mut relations = relations;
    let mut state = state;
    for mut monument in &mut query {
        if !monument.complete || monument.diplomacy_boost_applied {
            continue;
        }
        monument.diplomacy_boost_applied = true;
        if let Some(relations) = relations.as_mut() {
            for empire in SUPERFICIAL_EMPIRE_IDS {
                let score = relations.scores.entry(empire).or_insert(0);
                *score = (*score + VANITY_DIPLOMACY_BOOST).clamp(-100, 100);
            }
        }
        if let Some(state) = state.as_mut() {
            state.diplomacy_boost_total +=
                VANITY_DIPLOMACY_BOOST * i32::try_from(SUPERFICIAL_EMPIRE_IDS.len()).unwrap_or(0);
        }
    }
}

/// REFACTOR / shadow effect: pops within [`SHADOW_RADIUS`] of a
/// standing monument carry the shadow mood modifier (refreshed, so
/// residents feel it permanently).
pub fn vanity_shadow_morale_system(
    monuments: Query<&GridPosition, With<VanityMegastructure>>,
    mut pops: Query<(&GridPosition, &mut Morale)>,
) {
    if monuments.iter().next().is_none() {
        return;
    }
    let bases: Vec<GridPosition> = monuments.iter().copied().collect();
    for (pos, mut morale) in &mut pops {
        let in_shadow = bases
            .iter()
            .any(|base| (pos.x - base.x).abs().max((pos.y - base.y).abs()) <= SHADOW_RADIUS);
        if !in_shadow {
            continue;
        }
        if let Some(existing) = morale
            .modifiers
            .iter_mut()
            .find(|m| m.label == SHADOW_LABEL)
        {
            existing.duration = existing.duration.max(SHADOW_MORALE_DURATION);
        } else {
            morale.add_modifier(MoodModifier {
                label: SHADOW_LABEL.to_string(),
                value: SHADOW_MORALE_VALUE,
                duration: SHADOW_MORALE_DURATION,
            });
        }
    }
}

/// STATS helper: (megalomaniacs, edict active, civil war, monuments
/// standing, monuments complete, diplomacy boost total, shadowed pops).
pub fn monumental_ego_stats(world: &mut World) -> (u32, bool, bool, u32, u32, i32, u32) {
    let megalomaniacs = {
        let mut q = world.query::<&TraitMegalomania>();
        q.iter(world).count() as u32
    };
    let (edict_active, civil_war, boost) =
        world
            .get_resource::<MonumentalEgoState>()
            .map_or((false, false, 0), |s| {
                (
                    s.edict_issued && !s.edict_refused,
                    s.civil_war,
                    s.diplomacy_boost_total,
                )
            });
    let edict_active = edict_active
        || world
            .get_resource::<ActiveVanityEdicts>()
            .is_some_and(|e| e.contains(&VanityEdictType::BuildVanityMegastructure));
    let (mut standing, mut complete) = (0u32, 0u32);
    {
        let mut q = world.query::<&VanityMegastructure>();
        for monument in q.iter(world) {
            standing += 1;
            if monument.complete {
                complete += 1;
            }
        }
    }
    let shadowed = {
        let mut q = world.query::<&Morale>();
        q.iter(world)
            .filter(|m| m.modifiers.iter().any(|modif| modif.label == SHADOW_LABEL))
            .count() as u32
    };
    (
        megalomaniacs,
        edict_active,
        civil_war,
        standing,
        complete,
        boost,
        shadowed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_world() -> World {
        let mut world = World::new();
        world.insert_resource(ActiveVanityEdicts::default());
        world.insert_resource(MonumentalEgoState::default());
        world.init_resource::<Events<AddChronicleEvent>>();
        world.init_resource::<Events<EdictRefusedEvent>>();
        world
    }

    fn run<M>(world: &mut World, systems: impl IntoSystemConfigs<M>) {
        let mut schedule = Schedule::default();
        schedule.add_systems(systems);
        schedule.run(world);
    }

    // RED test 1 (spec §3), adapted to the real-equivalent types.
    #[test]
    fn test_leader_develops_megalomania() {
        let mut world = setup_world();
        let leader_entity = world
            .spawn((
                MonumentLeader {
                    is_governor: true,
                    is_mayor: false,
                },
                LeaderPrestige {
                    current: 100.0,
                    max: 100.0,
                    time_at_max: 50.0,
                },
            ))
            .id();
        run(&mut world, monumental_ego_development_system);
        assert!(world.get::<TraitMegalomania>(leader_entity).is_some());
    }

    #[test]
    fn test_mayor_also_develops_megalomania_and_commoner_does_not() {
        let mut world = setup_world();
        let mayor = world
            .spawn((
                MonumentLeader {
                    is_governor: false,
                    is_mayor: true,
                },
                LeaderPrestige {
                    current: 100.0,
                    max: 100.0,
                    time_at_max: 41.0,
                },
            ))
            .id();
        let commoner = world
            .spawn((
                MonumentLeader {
                    is_governor: false,
                    is_mayor: false,
                },
                LeaderPrestige {
                    current: 100.0,
                    max: 100.0,
                    time_at_max: 500.0,
                },
            ))
            .id();
        let brief = world
            .spawn((
                MonumentLeader {
                    is_governor: true,
                    is_mayor: false,
                },
                LeaderPrestige {
                    current: 100.0,
                    max: 100.0,
                    time_at_max: 40.0,
                },
            ))
            .id();
        run(&mut world, monumental_ego_development_system);
        assert!(world.get::<TraitMegalomania>(mayor).is_some());
        assert!(world.get::<TraitMegalomania>(commoner).is_none());
        assert!(world.get::<TraitMegalomania>(brief).is_none());
    }

    #[test]
    fn test_prestige_time_tracking_resets_below_max() {
        let mut world = setup_world();
        let entity = world
            .spawn(LeaderPrestige {
                current: 90.0,
                max: 100.0,
                time_at_max: 30.0,
            })
            .id();
        run(&mut world, track_prestige_time_system);
        assert_eq!(
            world.get::<LeaderPrestige>(entity).unwrap().time_at_max,
            0.0
        );
        world.get_mut::<LeaderPrestige>(entity).unwrap().current = 100.0;
        run(&mut world, track_prestige_time_system);
        assert_eq!(
            world.get::<LeaderPrestige>(entity).unwrap().time_at_max,
            1.0
        );
    }

    // RED test 2 (spec §3).
    #[test]
    fn test_megalomania_issues_vanity_edict() {
        let mut world = setup_world();
        world.spawn((
            MonumentLeader {
                is_governor: true,
                is_mayor: false,
            },
            LeaderPrestige {
                current: 100.0,
                max: 100.0,
                time_at_max: 50.0,
            },
            TraitMegalomania,
        ));
        run(&mut world, megalomania_edict_system);
        let edicts = world.get_resource::<ActiveVanityEdicts>().unwrap();
        assert!(edicts.contains(&VanityEdictType::BuildVanityMegastructure));
        assert!(world.resource::<MonumentalEgoState>().edict_issued);
        // Idempotent: a second run adds nothing new.
        run(&mut world, megalomania_edict_system);
        assert_eq!(world.resource::<ActiveVanityEdicts>().len(), 1);
    }

    // RED test 3 (spec §3) + REFACTOR targeted rebellion (§5).
    #[test]
    fn test_refusing_vanity_edict_triggers_targeted_civil_war() {
        let mut world = setup_world();
        let leader = world
            .spawn(MonumentLeader {
                is_governor: true,
                is_mayor: false,
            })
            .id();
        let loyalists = world
            .spawn((
                LoyalistFaction {
                    name: LOYALIST_FACTION_NAME.to_string(),
                    leader,
                    loyalty: 0.95,
                },
                LoyalistStance::Neutral,
            ))
            .id();
        let indifferent = world
            .spawn((
                LoyalistFaction {
                    name: "Harbour Independents".to_string(),
                    leader,
                    loyalty: 0.2,
                },
                LoyalistStance::Neutral,
            ))
            .id();
        world.send_event(EdictRefusedEvent {
            edict: VanityEdictType::BuildVanityMegastructure,
        });
        run(&mut world, handle_vanity_edict_refusal_system);
        assert_eq!(
            *world.get::<LoyalistStance>(loyalists).unwrap(),
            LoyalistStance::CivilWar
        );
        // Targeted: the low-loyalty faction does NOT rebel.
        assert_eq!(
            *world.get::<LoyalistStance>(indifferent).unwrap(),
            LoyalistStance::Neutral
        );
        assert!(world.resource::<MonumentalEgoState>().civil_war);
    }

    #[test]
    fn test_vanity_cost_scales_with_wealth() {
        let (metal_poor, fuel_poor) = vanity_cost_for_wealth(0.0);
        let (metal_rich, fuel_rich) = vanity_cost_for_wealth(10_000.0);
        assert_eq!((metal_poor, fuel_poor), (50.0, 12.5));
        assert!(metal_rich > metal_poor * 10.0);
        assert!(fuel_rich > fuel_poor * 10.0);
    }

    fn funded_world() -> World {
        let mut world = setup_world();
        let mut resources = ColonyResources::zeroed();
        resources.metal = 1_000.0;
        resources.fuel = 1_000.0;
        resources.credits = 500.0;
        world.insert_resource(resources);
        world.init_resource::<FactionRelations>();
        world
    }

    #[test]
    fn test_megastructure_is_a_wealth_sink_and_completes() {
        let mut world = funded_world();
        let leader = world
            .spawn(MonumentLeader {
                is_governor: true,
                is_mayor: false,
            })
            .id();
        let before = world.resource::<ColonyResources>().metal;
        let monument =
            start_vanity_megastructure(&mut world, leader, GridPosition { x: 10, y: 10 })
                .expect("funded colony can break ground");
        let after = world.resource::<ColonyResources>().metal;
        assert!(after < before, "the monument must drain the ledger");
        assert!(world.get::<Building>(monument).is_some());
        assert!(
            world
                .get::<VanityMegastructure>(monument)
                .unwrap()
                .visible_from_orbit
        );
        for _ in 0..10 {
            run(&mut world, vanity_construction_system);
        }
        assert!(world.get::<VanityMegastructure>(monument).unwrap().complete);
        assert_eq!(world.resource::<MonumentalEgoState>().completions, 1);
    }

    #[test]
    fn test_unfunded_colony_cannot_break_ground() {
        let mut world = setup_world();
        world.insert_resource(ColonyResources::zeroed());
        let leader = world
            .spawn(MonumentLeader {
                is_governor: true,
                is_mayor: false,
            })
            .id();
        assert!(
            start_vanity_megastructure(&mut world, leader, GridPosition { x: 0, y: 0 }).is_none()
        );
        assert_eq!(world.resource::<ColonyResources>().metal, 0.0);
    }

    #[test]
    fn test_completion_grants_superficial_empire_boost() {
        let mut world = funded_world();
        let leader = world
            .spawn(MonumentLeader {
                is_governor: true,
                is_mayor: false,
            })
            .id();
        let monument =
            start_vanity_megastructure(&mut world, leader, GridPosition { x: 0, y: 0 }).unwrap();
        world
            .get_mut::<VanityMegastructure>(monument)
            .unwrap()
            .complete = true;
        run(&mut world, vanity_diplomacy_system);
        let relations = world.resource::<FactionRelations>();
        for empire in SUPERFICIAL_EMPIRE_IDS {
            assert_eq!(relations.scores[&empire], VANITY_DIPLOMACY_BOOST);
        }
        // Idempotent: running again does not double-apply.
        run(&mut world, vanity_diplomacy_system);
        assert_eq!(
            world.resource::<FactionRelations>().scores[&SUPERFICIAL_EMPIRE_IDS[0]],
            VANITY_DIPLOMACY_BOOST
        );
    }

    #[test]
    fn test_shadow_lowers_morale_near_base_only() {
        let mut world = setup_world();
        let leader = world
            .spawn(MonumentLeader {
                is_governor: true,
                is_mayor: false,
            })
            .id();
        world.spawn((
            VanityMegastructure {
                leader,
                cost_metal: 0.0,
                cost_fuel: 0.0,
                work_done: VANITY_WORK_REQUIRED,
                complete: true,
                diplomacy_boost_applied: true,
                visible_from_orbit: true,
            },
            GridPosition { x: 20, y: 20 },
        ));
        let near = world
            .spawn((GridPosition { x: 22, y: 21 }, Morale::default()))
            .id();
        let far = world
            .spawn((GridPosition { x: 60, y: 60 }, Morale::default()))
            .id();
        run(&mut world, vanity_shadow_morale_system);
        let near_morale = world.get::<Morale>(near).unwrap();
        assert!(near_morale
            .modifiers
            .iter()
            .any(|m| m.label == SHADOW_LABEL && m.value < 0.0));
        assert!(world.get::<Morale>(far).unwrap().modifiers.is_empty());
        // Refresh, not duplication.
        run(&mut world, vanity_shadow_morale_system);
        assert_eq!(
            world
                .get::<Morale>(near)
                .unwrap()
                .modifiers
                .iter()
                .filter(|m| m.label == SHADOW_LABEL)
                .count(),
            1
        );
    }

    #[test]
    fn test_ip_guard_no_distinctive_ip() {
        let banned = [
            "napoleon",
            "caesar",
            "pyramid of",
            "statue of liberty",
            "eiffel",
            "colossus of rhodes",
            "hitler",
            "stalin",
            "mao",
            "kim jong",
            "trump",
            "mussolini",
        ];
        for text in monumental_ego_public_strings() {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "public string {text:?} contains banned IP term {term:?}"
                );
            }
        }
    }
}
