//! Spec 469: The Galactic Council.
//!
//! You can win the war but lose the vote. On Layer 3, civilizations
//! vote on binding [`Resolution`]s — "Ban Strip Mining", "Universal
//! Rights" — with vote weight derived from Population and Prestige
//! ([`VoteWeight`]). A resolution that wins a weighted ballot becomes
//! galactic law: it lands in [`GalacticCouncil::active_resolutions`]
//! and binds every [`CouncilMember`].
//!
//! Breach & sanctions (spec RED/GREEN, adapted to the real codebase):
//! the pre-existing council stub carried only a
//! `has_active_resolutions: bool`; the GREEN implementation replaces
//! it with the real resolution list while keeping
//! `has_active_resolutions()` as a derived check, so the existing
//! enforcement seam is preserved. A member in breach of an active
//! resolution receives [`TradeSanctions`] at 0.5x trade value through
//! [`enforce_resolutions_system`]; sanctions lift automatically on
//! compliance. Breach is reported via [`CouncilBreachEvent`] (the
//! Layer 1 conduct seam: e.g. a colony running strip mines while
//! BanStripMining is law) and cleared via [`CouncilComplianceEvent`].
//!
//! Defiance (spec REFACTOR): [`DefyCouncilEvent`] is the explicit
//! "defy the Council" choice — the member is marked defied, every
//! score in the real Layer 3 [`FactionRelations`] map drops to -100
//! (Hostile), sanctions harden to 0.25x, and the ledger flags a
//! punitive fleet inbound (the fleet itself rides the existing Layer 3
//! fleet systems; spawning it is left to that seam).
//!
//! Headless-first: the `council` console panel and the
//! `council propose|breach|comply|defy` debug commands drive the
//! world-level helpers at the bottom of this module
//! ([`run_council_ballot`], [`mark_council_breach`], [`defy_council`],
//! [`council_stats`], [`council_status_label`]), which share the same
//! tally/breach logic as the scheduled systems. All names are
//! original; the mechanic is concept-only.

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer3::diplomacy::system_sovereignty::FactionRelations;
use bevy::prelude::*;

/// Faction id of the player's colony in [`FactionRelations`] and on
/// its [`CouncilMember`].
pub const PLAYER_FACTION_ID: u32 = 0;
/// Faction id of the Velani Compact, a demo council civilization.
pub const VELANI_FACTION_ID: u32 = 1;
/// Faction id of the Krell Foundries, a demo council civilization.
pub const KRELL_FACTION_ID: u32 = 2;

/// Trade multiplier applied to a member in breach of an active
/// resolution: half trade value.
pub const SANCTION_MULTIPLIER: f32 = 0.5;
/// Trade multiplier applied to a member that has openly defied the
/// Council: a quarter of trade value.
pub const DEFIANCE_MULTIPLIER: f32 = 0.25;

/// A binding galactic law voted on by the Council.
#[derive(PartialEq, Eq, Clone, Copy, Debug, Hash)]
pub enum Resolution {
    /// Civilizations may not strip-mine worlds.
    BanStripMining,
    /// Civilizations must guarantee basic rights to all pops.
    UniversalRights,
}

impl Resolution {
    /// Every resolution that can be put to a ballot.
    pub fn all() -> [Resolution; 2] {
        [Resolution::BanStripMining, Resolution::UniversalRights]
    }

    /// Short original name used in the console and the chronicle.
    pub fn name(&self) -> &'static str {
        match self {
            Resolution::BanStripMining => "Ban Strip Mining",
            Resolution::UniversalRights => "Universal Rights",
        }
    }

    /// One-line statement of what the resolution binds members to do.
    pub fn description(&self) -> &'static str {
        match self {
            Resolution::BanStripMining => {
                "No member civilization may strip-mine a world while this law stands."
            }
            Resolution::UniversalRights => {
                "Every member civilization must guarantee basic rights to all its pops."
            }
        }
    }

    /// Parses a console/spec name (case-insensitive, spaces optional).
    pub fn parse(raw: &str) -> Option<Resolution> {
        let key = raw.trim().to_ascii_lowercase().replace([' ', '_', '-'], "");
        match key.as_str() {
            "banstripmining" | "stripmining" | "stripmine" => Some(Resolution::BanStripMining),
            "universalrights" | "rights" => Some(Resolution::UniversalRights),
            _ => None,
        }
    }
}

/// How much a civilization's vote counts: its population plus a
/// prestige bonus (spec REFACTOR: "Pop count + Prestige").
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoteWeight {
    /// Living population of the civilization.
    pub population: u32,
    /// Prestige of the civilization (negative prestige never helps).
    pub prestige: i32,
}

impl VoteWeight {
    /// Prestige points are worth ten population each.
    pub const PRESTIGE_POPULATION_VALUE: i32 = 10;

    /// Total ballot weight.
    pub fn weight(&self) -> u32 {
        let prestige_bonus = (self.prestige.max(0) * Self::PRESTIGE_POPULATION_VALUE) as u32;
        self.population.saturating_add(prestige_bonus)
    }
}

impl Default for VoteWeight {
    fn default() -> Self {
        Self {
            population: 1,
            prestige: 0,
        }
    }
}

/// Identifies a civilization as a member of the Galactic Council.
#[derive(Component, Clone, Debug)]
pub struct CouncilMember {
    /// Layer-3 faction id in [`FactionRelations`].
    pub faction_id: u32,
    /// True while the member is in breach of at least one *active*
    /// resolution (kept in sync by the breach systems/helpers).
    pub in_breach: bool,
    /// Resolutions this member is currently violating, active or not.
    pub breached: Vec<Resolution>,
    /// Resolutions this member votes in favour of on a ballot.
    pub supports: Vec<Resolution>,
    /// True after an explicit [`DefyCouncilEvent`]: sanctions harden
    /// and relations collapse.
    pub defied: bool,
}

impl CouncilMember {
    /// A compliant member that supports no resolutions yet.
    pub fn new(faction_id: u32) -> Self {
        Self {
            faction_id,
            in_breach: false,
            breached: Vec::new(),
            supports: Vec::new(),
            defied: false,
        }
    }

    /// A member already in breach of `resolution`.
    pub fn breaching(faction_id: u32, resolution: Resolution) -> Self {
        let mut member = Self::new(faction_id);
        member.breached.push(resolution);
        member.in_breach = true;
        member
    }

    /// Recomputes `in_breach` against the council's active law.
    pub fn refresh_breach(&mut self, council: &GalacticCouncil) {
        self.in_breach = self
            .breached
            .iter()
            .any(|r| council.active_resolutions.contains(r));
    }
}

impl Default for CouncilMember {
    fn default() -> Self {
        Self::new(PLAYER_FACTION_ID)
    }
}

/// An economic penalty applied to civilizations that defy the
/// [`GalacticCouncil`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct TradeSanctions {
    /// 1.0 is normal, 0.5 is a 50% penalty, 0.25 is defiance-grade.
    pub multiplier: f32,
}

/// Applies sanctions to a gross trade value: the multiplier seam the
/// Layer 2 trade processing multiplies exported cargo value by.
pub fn sanctioned_trade_value(base_value: f32, sanctions: Option<&TradeSanctions>) -> f32 {
    match sanctions {
        Some(s) => base_value * s.multiplier,
        None => base_value,
    }
}

/// The central legislative body for the galaxy: the set of binding
/// resolutions currently in force.
#[derive(Resource, Default, Clone, Debug)]
pub struct GalacticCouncil {
    /// Binding resolutions in force, in adoption order.
    pub active_resolutions: Vec<Resolution>,
}

impl GalacticCouncil {
    /// True while at least one binding resolution is in force (the
    /// pre-469 stub's flag, now derived from the real list).
    pub fn has_active_resolutions(&self) -> bool {
        !self.active_resolutions.is_empty()
    }

    /// True if `resolution` is currently binding law.
    pub fn is_active(&self, resolution: Resolution) -> bool {
        self.active_resolutions.contains(&resolution)
    }
}

/// Running ledger of council business, for the headless panel/STATS.
#[derive(Resource, Default, Clone, Debug)]
pub struct CouncilLedger {
    /// Ballots held, passed or rejected.
    pub ballots_held: u32,
    /// Ballots that passed.
    pub resolutions_passed: u32,
    /// Ballots that failed.
    pub resolutions_rejected: u32,
    /// Members currently under [`TradeSanctions`] (refreshed by the
    /// enforcement system, not cumulative).
    pub sanctioned_members: u32,
    /// Open defiances recorded.
    pub defiances: u32,
    /// Weighted votes for the most recent ballot.
    pub last_for: u32,
    /// Weighted votes against the most recent ballot.
    pub last_against: u32,
    /// A punitive fleet has been flagged inbound against a defier.
    pub punitive_fleet_inbound: bool,
}

/// Put `resolution` to a weighted vote of all council members.
#[derive(Event, Debug, Clone, Copy)]
pub struct ProposeResolutionEvent {
    /// The resolution on the ballot.
    pub resolution: Resolution,
}

/// Report that `faction_id` is violating `resolution` (Layer 1
/// conduct seam feeding the enforcement system).
#[derive(Event, Debug, Clone, Copy)]
pub struct CouncilBreachEvent {
    /// The violating faction.
    pub faction_id: u32,
    /// The resolution being violated.
    pub resolution: Resolution,
}

/// Report that `faction_id` is no longer violating `resolution`.
#[derive(Event, Debug, Clone, Copy)]
pub struct CouncilComplianceEvent {
    /// The faction back in compliance.
    pub faction_id: u32,
    /// The resolution no longer being violated.
    pub resolution: Resolution,
}

/// A member openly defies the Council (spec REFACTOR "Defiance").
#[derive(Event, Debug, Clone, Copy)]
pub struct DefyCouncilEvent {
    /// The defying faction.
    pub faction_id: u32,
}

/// One civilization's vote on a ballot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BallotVote {
    /// The voter's weight (population + prestige).
    pub weight: VoteWeight,
    /// True votes to adopt the resolution.
    pub support: bool,
}

/// Tallies a ballot: returns (weight for, weight against, passed).
/// A resolution passes only on a strict weighted majority.
pub fn tally_ballot(votes: &[BallotVote]) -> (u32, u32, bool) {
    let mut weight_for = 0u32;
    let mut weight_against = 0u32;
    for vote in votes {
        if vote.support {
            weight_for = weight_for.saturating_add(vote.weight.weight());
        } else {
            weight_against = weight_against.saturating_add(vote.weight.weight());
        }
    }
    (weight_for, weight_against, weight_for > weight_against)
}

/// Applies a tallied ballot to the council and ledger. Returns true
/// if the resolution is law after the ballot.
fn apply_ballot(
    council: &mut GalacticCouncil,
    ledger: &mut CouncilLedger,
    resolution: Resolution,
    weight_for: u32,
    weight_against: u32,
    passed: bool,
) -> bool {
    ledger.ballots_held += 1;
    ledger.last_for = weight_for;
    ledger.last_against = weight_against;
    if passed {
        ledger.resolutions_passed += 1;
        if !council.active_resolutions.contains(&resolution) {
            council.active_resolutions.push(resolution);
        }
        true
    } else {
        ledger.resolutions_rejected += 1;
        council.active_resolutions.contains(&resolution)
    }
}

/// Ballot system: every [`ProposeResolutionEvent`] is voted on by all
/// members — a member votes for the resolutions in its `supports`
/// list, weighted by its [`VoteWeight`].
pub fn council_ballot_system(
    mut proposals: EventReader<ProposeResolutionEvent>,
    mut council: ResMut<GalacticCouncil>,
    mut ledger: ResMut<CouncilLedger>,
    members: Query<(&CouncilMember, &VoteWeight)>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    for proposal in proposals.read() {
        let votes: Vec<BallotVote> = members
            .iter()
            .map(|(member, weight)| BallotVote {
                weight: *weight,
                support: member.supports.contains(&proposal.resolution),
            })
            .collect();
        let (weight_for, weight_against, passed) = tally_ballot(&votes);
        let is_law = apply_ballot(
            &mut council,
            &mut ledger,
            proposal.resolution,
            weight_for,
            weight_against,
            passed,
        );
        chronicle.send(AddChronicleEvent {
            text: format!(
                "Galactic Council: '{}' {} ({} for, {} against).",
                proposal.resolution.name(),
                if is_law && passed {
                    "adopted as binding law"
                } else if passed {
                    "re-affirmed"
                } else {
                    "rejected"
                },
                weight_for,
                weight_against
            ),
            importance: EventImportance::Major,
        });
    }
}

/// Breach/compliance system: folds [`CouncilBreachEvent`] and
/// [`CouncilComplianceEvent`] reports into each member's breach list
/// and refreshes `in_breach` against active law.
pub fn council_breach_system(
    mut breaches: EventReader<CouncilBreachEvent>,
    mut compliances: EventReader<CouncilComplianceEvent>,
    council: Res<GalacticCouncil>,
    mut members: Query<&mut CouncilMember>,
) {
    for event in breaches.read() {
        for mut member in members.iter_mut() {
            if member.faction_id == event.faction_id && !member.breached.contains(&event.resolution)
            {
                member.breached.push(event.resolution);
                member.refresh_breach(&council);
            }
        }
    }
    for event in compliances.read() {
        for mut member in members.iter_mut() {
            if member.faction_id == event.faction_id {
                member.breached.retain(|r| *r != event.resolution);
                member.refresh_breach(&council);
            }
        }
    }
}

/// Defiance system: an open defiance marks the member, collapses
/// every [`FactionRelations`] score to -100 (Hostile), and flags a
/// punitive fleet inbound in the ledger.
pub fn defy_council_system(
    mut events: EventReader<DefyCouncilEvent>,
    mut members: Query<&mut CouncilMember>,
    mut relations: ResMut<FactionRelations>,
    mut ledger: ResMut<CouncilLedger>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    for event in events.read() {
        let mut marked = false;
        let mut others: Vec<u32> = Vec::new();
        for mut member in members.iter_mut() {
            if member.faction_id == event.faction_id {
                member.defied = true;
                marked = true;
            } else {
                others.push(member.faction_id);
            }
        }
        if !marked {
            continue;
        }
        for faction in others {
            relations.scores.insert(faction, -100);
        }
        // The defier's standing with the Council itself collapses too.
        relations.scores.insert(event.faction_id, -100);
        ledger.defiances += 1;
        ledger.punitive_fleet_inbound = true;
        chronicle.send(AddChronicleEvent {
            text: format!(
                "DEFIANCE: faction {} has defied the Galactic Council — all relations collapse, sanctions harden, and a punitive fleet is flagged inbound.",
                event.faction_id
            ),
            importance: EventImportance::Major,
        });
    }
}

/// Enforces council resolutions by applying or removing
/// [`TradeSanctions`] on members.
///
/// If the [`GalacticCouncil`] has active resolutions and a
/// [`CouncilMember`] is `in_breach`, a [`TradeSanctions`] component
/// is added to them (0.5x, or 0.25x for an open defier). If they
/// become compliant, the sanctions are removed.
///
/// # Examples
/// ```
/// use bevy::prelude::*;
/// use scale::layer3::council::{CouncilMember, GalacticCouncil, Resolution, TradeSanctions, enforce_resolutions_system};
///
/// let mut app = App::new();
/// app.insert_resource(GalacticCouncil { active_resolutions: vec![Resolution::BanStripMining] });
/// app.add_systems(Update, enforce_resolutions_system);
///
/// let violator = app.world_mut().spawn(CouncilMember::breaching(0, Resolution::BanStripMining)).id();
/// app.update();
///
/// assert!(app.world().get::<TradeSanctions>(violator).is_some());
/// ```
pub fn enforce_resolutions_system(
    council: Res<GalacticCouncil>,
    mut commands: Commands,
    mut members: Query<(Entity, &CouncilMember, Option<&mut TradeSanctions>)>,
    ledger: Option<ResMut<CouncilLedger>>,
) {
    let mut sanctioned = 0u32;
    for (entity, member, sanctions_opt) in members.iter_mut() {
        if member.in_breach && council.has_active_resolutions() {
            sanctioned += 1;
            let target = if member.defied {
                DEFIANCE_MULTIPLIER
            } else {
                SANCTION_MULTIPLIER
            };
            if let Some(mut sanctions) = sanctions_opt {
                sanctions.multiplier = target;
            } else {
                commands
                    .entity(entity)
                    .insert(TradeSanctions { multiplier: target });
            }
        } else if sanctions_opt.is_some() {
            commands.entity(entity).remove::<TradeSanctions>();
        }
    }
    if let Some(mut ledger) = ledger {
        ledger.sanctioned_members = sanctioned;
    }
}

// ---------------------------------------------------------------------------
// World-level helpers (headless console seam, following the
// escape_velocity `escape_stats` pattern: thin headless handlers,
// real logic here).
// ---------------------------------------------------------------------------

/// Ensures a demo council roster exists: the player's colony
/// (faction 0, weight from the live pop count) plus two original
/// civilizations — the Velani Compact (supports both resolutions)
/// and the Krell Foundries (supports neither). Refreshes the player
/// member's population on every call. Returns the roster size.
pub fn ensure_council_roster(world: &mut World) -> usize {
    world.init_resource::<GalacticCouncil>();
    world.init_resource::<CouncilLedger>();
    let population = {
        let mut query = world.query::<&crate::layer1::pop::Pop>();
        query.iter(world).count() as u32
    };
    let mut existing: Vec<(Entity, u32)> = Vec::new();
    {
        let mut query = world.query::<(Entity, &CouncilMember)>();
        for (entity, member) in query.iter(world) {
            existing.push((entity, member.faction_id));
        }
    }
    let spawn_member = |world: &mut World, member: CouncilMember, weight: VoteWeight| {
        world.spawn((member, weight));
    };
    if !existing.iter().any(|(_, f)| *f == PLAYER_FACTION_ID) {
        let mut player = CouncilMember::new(PLAYER_FACTION_ID);
        player.supports = vec![Resolution::BanStripMining, Resolution::UniversalRights];
        spawn_member(
            world,
            player,
            VoteWeight {
                population,
                prestige: 2,
            },
        );
    } else if let Some((entity, _)) = existing
        .iter()
        .find(|(_, f)| *f == PLAYER_FACTION_ID)
        .copied()
    {
        if let Some(mut weight) = world.get_mut::<VoteWeight>(entity) {
            weight.population = population;
        }
    }
    if !existing.iter().any(|(_, f)| *f == VELANI_FACTION_ID) {
        let mut velani = CouncilMember::new(VELANI_FACTION_ID);
        velani.supports = vec![Resolution::BanStripMining, Resolution::UniversalRights];
        spawn_member(
            world,
            velani,
            VoteWeight {
                population: 40,
                prestige: 3,
            },
        );
    }
    if !existing.iter().any(|(_, f)| *f == KRELL_FACTION_ID) {
        spawn_member(
            world,
            CouncilMember::new(KRELL_FACTION_ID),
            VoteWeight {
                population: 30,
                prestige: 1,
            },
        );
    }
    existing.len().max(3)
}

/// Runs a ballot synchronously over the current roster (same tally
/// logic as [`council_ballot_system`]). Returns true if the
/// resolution is law after the vote.
pub fn run_council_ballot(world: &mut World, resolution: Resolution) -> bool {
    ensure_council_roster(world);
    let votes: Vec<BallotVote> = {
        let mut query = world.query::<(&CouncilMember, &VoteWeight)>();
        query
            .iter(world)
            .map(|(member, weight)| BallotVote {
                weight: *weight,
                support: member.supports.contains(&resolution),
            })
            .collect()
    };
    let (weight_for, weight_against, passed) = tally_ballot(&votes);
    let mut council = world.resource::<GalacticCouncil>().clone();
    let mut ledger = world.resource::<CouncilLedger>().clone();
    let is_law = apply_ballot(
        &mut council,
        &mut ledger,
        resolution,
        weight_for,
        weight_against,
        passed,
    );
    *world.resource_mut::<GalacticCouncil>() = council;
    *world.resource_mut::<CouncilLedger>() = ledger;
    is_law
}

/// Marks (or clears) a faction's breach of a resolution and
/// refreshes its `in_breach` flag against active law.
pub fn mark_council_breach(
    world: &mut World,
    faction_id: u32,
    resolution: Resolution,
    breaching: bool,
) {
    world.init_resource::<GalacticCouncil>();
    ensure_council_roster(world);
    let council = world.resource::<GalacticCouncil>().clone();
    let mut query = world.query::<&mut CouncilMember>();
    for mut member in query.iter_mut(world) {
        if member.faction_id == faction_id {
            if breaching {
                if !member.breached.contains(&resolution) {
                    member.breached.push(resolution);
                }
            } else {
                member.breached.retain(|r| *r != resolution);
            }
            member.refresh_breach(&council);
        }
    }
}

/// Openly defies the Council on behalf of a faction: same effects as
/// [`defy_council_system`], applied synchronously.
pub fn defy_council(world: &mut World, faction_id: u32) {
    ensure_council_roster(world);
    world.init_resource::<FactionRelations>();
    let mut others: Vec<u32> = Vec::new();
    {
        let mut query = world.query::<&mut CouncilMember>();
        for mut member in query.iter_mut(world) {
            if member.faction_id == faction_id {
                member.defied = true;
            } else {
                others.push(member.faction_id);
            }
        }
    }
    {
        let mut relations = world.resource_mut::<FactionRelations>();
        for faction in others {
            relations.scores.insert(faction, -100);
        }
        relations.scores.insert(faction_id, -100);
    }
    let mut ledger = world.resource_mut::<CouncilLedger>();
    ledger.defiances += 1;
    ledger.punitive_fleet_inbound = true;
}

/// STATS census for the council: (active resolutions, ballots held,
/// members currently sanctioned).
pub fn council_stats(world: &mut World) -> (usize, u32, u32) {
    world.init_resource::<GalacticCouncil>();
    world.init_resource::<CouncilLedger>();
    let active = world.resource::<GalacticCouncil>().active_resolutions.len();
    let ledger = world.resource::<CouncilLedger>();
    (active, ledger.ballots_held, ledger.sanctioned_members)
}

/// One-line status for the headless `council` panel.
pub fn council_status_label(world: &mut World) -> String {
    ensure_council_roster(world);
    let active: Vec<String> = world
        .resource::<GalacticCouncil>()
        .active_resolutions
        .iter()
        .map(|r| r.name().to_string())
        .collect();
    let ledger = world.resource::<CouncilLedger>().clone();
    let (ballots, passed, rejected, sanctioned, defiances, last_for, last_against, punitive) = (
        ledger.ballots_held,
        ledger.resolutions_passed,
        ledger.resolutions_rejected,
        ledger.sanctioned_members,
        ledger.defiances,
        ledger.last_for,
        ledger.last_against,
        ledger.punitive_fleet_inbound,
    );
    let mut members_label = String::new();
    {
        let mut query = world.query::<(&CouncilMember, &VoteWeight, Option<&TradeSanctions>)>();
        for (member, weight, sanctions) in query.iter(world) {
            members_label.push_str(&format!(
                "\n  faction {}: weight {} (pop {}, prestige {}), breach={:?}, defied={}, sanctions={}",
                member.faction_id,
                weight.weight(),
                weight.population,
                weight.prestige,
                member.breached.iter().map(|r| r.name()).collect::<Vec<_>>(),
                member.defied,
                sanctions
                    .map(|s| format!("{:.2}x", s.multiplier))
                    .unwrap_or_else(|| "none".to_string()),
            ));
        }
    }
    format!(
        "Galactic Council — active law: [{}]; ballots {} ({} passed, {} rejected, last {} for / {} against); sanctioned members {}; defiances {}; punitive fleet inbound: {}{}",
        if active.is_empty() {
            "none".to_string()
        } else {
            active.join(", ")
        },
        ballots,
        passed,
        rejected,
        last_for,
        last_against,
        sanctioned,
        defiances,
        punitive,
        members_label,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn council_with(resolutions: Vec<Resolution>) -> GalacticCouncil {
        GalacticCouncil {
            active_resolutions: resolutions,
        }
    }

    #[test]
    fn test_in_breach_member_gets_trade_sanctions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![Resolution::BanStripMining]));
        app.init_resource::<CouncilLedger>();
        let violator = app
            .world_mut()
            .spawn(CouncilMember::breaching(
                PLAYER_FACTION_ID,
                Resolution::BanStripMining,
            ))
            .id();
        app.add_systems(Update, enforce_resolutions_system);
        app.update();
        let sanctions = app.world().get::<TradeSanctions>(violator);
        assert!(
            sanctions.is_some(),
            "Violating member should receive TradeSanctions"
        );
        assert_eq!(sanctions.expect("sanctions").multiplier, 0.5);
        assert_eq!(
            app.world().resource::<CouncilLedger>().sanctioned_members,
            1
        );
    }

    #[test]
    fn test_compliant_member_no_sanctions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![Resolution::BanStripMining]));
        let compliant = app
            .world_mut()
            .spawn(CouncilMember::new(PLAYER_FACTION_ID))
            .id();
        let formerly = app
            .world_mut()
            .spawn((
                CouncilMember::new(VELANI_FACTION_ID),
                TradeSanctions { multiplier: 0.5 },
            ))
            .id();
        app.add_systems(Update, enforce_resolutions_system);
        app.update();
        assert!(app.world().get::<TradeSanctions>(compliant).is_none());
        assert!(
            app.world().get::<TradeSanctions>(formerly).is_none(),
            "Sanctions should be removed after compliance"
        );
    }

    #[test]
    fn test_in_breach_member_already_has_sanctions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![Resolution::BanStripMining]));
        let violator = app
            .world_mut()
            .spawn((
                CouncilMember::breaching(PLAYER_FACTION_ID, Resolution::BanStripMining),
                TradeSanctions { multiplier: 1.0 },
            ))
            .id();
        app.add_systems(Update, enforce_resolutions_system);
        app.update();
        assert_eq!(
            app.world()
                .get::<TradeSanctions>(violator)
                .expect("sanctions")
                .multiplier,
            0.5,
            "Multiplier should be updated to 0.5"
        );
    }

    #[test]
    fn test_in_breach_member_no_active_resolutions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![]));
        let violator = app
            .world_mut()
            .spawn(CouncilMember::breaching(
                PLAYER_FACTION_ID,
                Resolution::BanStripMining,
            ))
            .id();
        app.add_systems(Update, enforce_resolutions_system);
        app.update();
        assert!(app.world().get::<TradeSanctions>(violator).is_none());
    }

    #[test]
    fn test_vote_weight_is_population_plus_prestige() {
        assert_eq!(
            VoteWeight {
                population: 10,
                prestige: 0
            }
            .weight(),
            10
        );
        assert_eq!(
            VoteWeight {
                population: 10,
                prestige: 3
            }
            .weight(),
            40
        );
        // Negative prestige never subtracts from population.
        assert_eq!(
            VoteWeight {
                population: 10,
                prestige: -5
            }
            .weight(),
            10
        );
    }

    #[test]
    fn test_tally_ballot_weighted_majority() {
        let votes = vec![
            BallotVote {
                weight: VoteWeight {
                    population: 40,
                    prestige: 3,
                },
                support: true,
            }, // 70
            BallotVote {
                weight: VoteWeight {
                    population: 30,
                    prestige: 1,
                },
                support: false,
            }, // 40
        ];
        assert_eq!(tally_ballot(&votes), (70, 40, true));
        // A tie is not a majority.
        let tied = vec![
            BallotVote {
                weight: VoteWeight {
                    population: 10,
                    prestige: 0,
                },
                support: true,
            },
            BallotVote {
                weight: VoteWeight {
                    population: 10,
                    prestige: 0,
                },
                support: false,
            },
        ];
        assert_eq!(tally_ballot(&tied), (10, 10, false));
    }

    #[test]
    fn test_ballot_system_adopts_supported_resolution() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![]));
        app.init_resource::<CouncilLedger>();
        app.add_event::<ProposeResolutionEvent>();
        app.add_event::<AddChronicleEvent>();
        let mut supporter = CouncilMember::new(VELANI_FACTION_ID);
        supporter.supports = vec![Resolution::UniversalRights];
        app.world_mut().spawn((
            supporter,
            VoteWeight {
                population: 40,
                prestige: 3,
            },
        ));
        app.world_mut().spawn((
            CouncilMember::new(KRELL_FACTION_ID),
            VoteWeight {
                population: 30,
                prestige: 1,
            },
        ));
        app.add_systems(Update, council_ballot_system);
        app.world_mut().send_event(ProposeResolutionEvent {
            resolution: Resolution::UniversalRights,
        });
        app.update();
        assert!(app
            .world()
            .resource::<GalacticCouncil>()
            .is_active(Resolution::UniversalRights));
        let ledger = app.world().resource::<CouncilLedger>();
        assert_eq!(ledger.ballots_held, 1);
        assert_eq!(ledger.resolutions_passed, 1);
        assert_eq!((ledger.last_for, ledger.last_against), (70, 40));
    }

    #[test]
    fn test_ballot_system_rejects_outvoted_resolution() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![]));
        app.init_resource::<CouncilLedger>();
        app.add_event::<ProposeResolutionEvent>();
        app.add_event::<AddChronicleEvent>();
        let mut supporter = CouncilMember::new(VELANI_FACTION_ID);
        supporter.supports = vec![Resolution::BanStripMining];
        app.world_mut().spawn((
            supporter,
            VoteWeight {
                population: 5,
                prestige: 0,
            },
        ));
        app.world_mut().spawn((
            CouncilMember::new(KRELL_FACTION_ID),
            VoteWeight {
                population: 90,
                prestige: 0,
            },
        ));
        app.add_systems(Update, council_ballot_system);
        app.world_mut().send_event(ProposeResolutionEvent {
            resolution: Resolution::BanStripMining,
        });
        app.update();
        assert!(!app
            .world()
            .resource::<GalacticCouncil>()
            .has_active_resolutions());
        assert_eq!(
            app.world().resource::<CouncilLedger>().resolutions_rejected,
            1
        );
    }

    #[test]
    fn test_breach_event_only_binds_active_resolutions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![Resolution::BanStripMining]));
        app.add_event::<CouncilBreachEvent>();
        app.add_event::<CouncilComplianceEvent>();
        let member = app
            .world_mut()
            .spawn(CouncilMember::new(PLAYER_FACTION_ID))
            .id();
        app.add_systems(Update, council_breach_system);
        // Breach of a resolution that is not law yet: recorded, not binding.
        app.world_mut().send_event(CouncilBreachEvent {
            faction_id: PLAYER_FACTION_ID,
            resolution: Resolution::UniversalRights,
        });
        app.update();
        assert!(
            !app.world()
                .get::<CouncilMember>(member)
                .expect("member")
                .in_breach
        );
        // Breach of active law binds.
        app.world_mut().send_event(CouncilBreachEvent {
            faction_id: PLAYER_FACTION_ID,
            resolution: Resolution::BanStripMining,
        });
        app.update();
        assert!(
            app.world()
                .get::<CouncilMember>(member)
                .expect("member")
                .in_breach
        );
        // Compliance clears it.
        app.world_mut().send_event(CouncilComplianceEvent {
            faction_id: PLAYER_FACTION_ID,
            resolution: Resolution::BanStripMining,
        });
        app.update();
        let member = app.world().get::<CouncilMember>(member).expect("member");
        assert!(!member.in_breach);
        assert!(member.breached.contains(&Resolution::UniversalRights));
    }

    #[test]
    fn test_defiance_collapses_relations_and_hardens_sanctions() {
        let mut app = App::new();
        app.insert_resource(council_with(vec![Resolution::BanStripMining]));
        app.init_resource::<CouncilLedger>();
        let mut relations = FactionRelations::default();
        relations.scores.insert(VELANI_FACTION_ID, 60);
        relations.scores.insert(KRELL_FACTION_ID, 20);
        app.insert_resource(relations);
        app.add_event::<DefyCouncilEvent>();
        app.add_event::<AddChronicleEvent>();
        let defier = app
            .world_mut()
            .spawn(CouncilMember::breaching(
                PLAYER_FACTION_ID,
                Resolution::BanStripMining,
            ))
            .id();
        app.world_mut().spawn(CouncilMember::new(VELANI_FACTION_ID));
        app.add_systems(
            Update,
            (defy_council_system, enforce_resolutions_system).chain(),
        );
        app.world_mut().send_event(DefyCouncilEvent {
            faction_id: PLAYER_FACTION_ID,
        });
        app.update();
        let relations = app.world().resource::<FactionRelations>();
        assert_eq!(relations.scores[&VELANI_FACTION_ID], -100);
        assert_eq!(relations.scores[&PLAYER_FACTION_ID], -100);
        assert!(
            app.world()
                .resource::<CouncilLedger>()
                .punitive_fleet_inbound
        );
        assert_eq!(
            app.world()
                .get::<TradeSanctions>(defier)
                .expect("sanctions")
                .multiplier,
            DEFIANCE_MULTIPLIER
        );
    }

    #[test]
    fn test_sanctioned_trade_value_applies_multiplier() {
        assert_eq!(sanctioned_trade_value(200.0, None), 200.0);
        assert_eq!(
            sanctioned_trade_value(200.0, Some(&TradeSanctions { multiplier: 0.5 })),
            100.0
        );
    }

    #[test]
    fn test_resolution_parse_roundtrip() {
        for resolution in Resolution::all() {
            assert_eq!(Resolution::parse(resolution.name()), Some(resolution));
        }
        assert_eq!(
            Resolution::parse("banstripmining"),
            Some(Resolution::BanStripMining)
        );
        assert_eq!(Resolution::parse("nonsense"), None);
    }

    #[test]
    fn test_ip_guard_no_distinctive_terms() {
        // Concept-only: council text must stay original, with no
        // distinctive terms lifted from any existing franchise.
        let banned = [
            "senate",
            "federation",
            "imperium",
            "jedi",
            "vulcan",
            "klingon",
        ];
        for resolution in Resolution::all() {
            let text = format!("{} {}", resolution.name(), resolution.description()).to_lowercase();
            for term in banned {
                assert!(
                    !text.contains(term),
                    "resolution text contains banned term {term}"
                );
            }
        }
    }

    #[test]
    fn test_world_helpers_ballot_breach_and_stats() {
        let mut world = World::new();
        world.init_resource::<Events<AddChronicleEvent>>();
        assert!(run_council_ballot(&mut world, Resolution::BanStripMining));
        assert!(world
            .resource::<GalacticCouncil>()
            .is_active(Resolution::BanStripMining));
        mark_council_breach(
            &mut world,
            PLAYER_FACTION_ID,
            Resolution::BanStripMining,
            true,
        );
        let (active, ballots, _) = council_stats(&mut world);
        assert_eq!((active, ballots), (1, 1));
        let label = council_status_label(&mut world);
        assert!(label.contains("Ban Strip Mining"), "label: {label}");
    }
}
