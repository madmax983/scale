//! Spec 471: The Organ Trade.
//!
//! The cross-layer (Layer 1 -> Layer 3) surface the spec actually adds
//! on top of what already exists in the tree:
//!
//! * Spec 054 edicts already provide [`Policy::MandatoryOrganHarvesting`]
//!   on the real [`ColonyPolicies`] resource — this module keys off it,
//!   it does not invent a parallel `Edicts`/`EdictType` type.
//! * Spec 270 ([`super::organ_market`]) already handles the Biomass
//!   Extractor: corpse harvests *while an extractor building stands*,
//!   organ stockpiles, spoilage, transplants, and the decaying
//!   "Harvest Horror" mood modifier. This module does not duplicate it.
//! * Spec 399's penal overlay already processes `Dead` pops into a
//!   mock `ColonyInventory` of `ItemType::VitalOrgans`. This module
//!   does not duplicate that either.
//!
//! What Spec 471 adds, and what lives here:
//!
//! 1. **Edict-driven processing without an extractor.** While the
//!    Mandatory Organ Harvesting edict stands, unburied corpses (the
//!    real [`Corpse`] entities the death pipeline leaves) are processed
//!    into the real [`ColonyResources`] organ stock — no building
//!    required, that is the edict's grim efficiency — and prisoners
//!    (the real justice system's [`Inmate`] state, Spec 072) can be
//!    processed on explicit request only. The game never auto-harvests
//!    the living, edict or not.
//! 2. **Permanent horror.** Extractor horror decays in 600 ticks; edict
//!    horror does not. Each edict harvest drops a non-psychopath pop's
//!    morale and refreshes a "Organ Trade Horror" mood modifier with an
//!    effectively permanent duration. Psychopaths are immune, through
//!    the real [`Traits`] seam, exactly as in Spec 270.
//! 3. **Layer 3 trade price.** `ItemType::VitalOrgans` trade at an
//!    astronomical premium on the Layer 3 market:
//!    [`VITAL_ORGAN_TRADE_PRICE_CREDITS`] per organ, far above the
//!    extractor's 120-credit local price. [`sell_vital_organs_system`]
//!    pays that price into the real [`EmpireResources`] ledger.
//! 4. **Pacifist embargo.** Enacting the edict emits
//!    [`OrganTradeEmbargoEvent`] (the spec's Technical Guidance: emit an
//!    event for diplomacy rather than tight-coupling the layers),
//!    tanks the pacifist empire's real [`FactionRelations`] score to
//!    hostile, and blocks pacifist merchants from docking/trading
//!    ([`can_trade_with_pacifists`]) for as long as the edict stands.
//!    Repealing the edict lifts the embargo; the relations scar remains.

use bevy_ecs::prelude::*;
use std::collections::HashSet;

use crate::layer1::administration::edicts::{ColonyPolicies, Policy};
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::economy::inflation::EmpireResources;
use crate::layer1::economy::resources::{ColonyResources, ResourceType};
use crate::layer1::funeral::Corpse;
use crate::layer1::law::justice::Inmate;
use crate::layer1::psychology::traits::{Trait, Traits};
use crate::layer1::social::morale::{MoodModifier, Morale};
use crate::layer3::diplomacy::system_sovereignty::FactionRelations;

/// Layer 3 trade price per vital organ, in credits. Deliberately
/// astronomical next to the extractor's local 120-credit price
/// (Spec 270): Layer 3 buyers pay for scarcity and deniability.
pub const VITAL_ORGAN_TRADE_PRICE_CREDITS: f32 = 500.0;
/// Morale damage per edict corpse harvest (Morale.value is 0.0..=1.0;
/// the spec sketch's -20 on its mock 0..100 scale).
pub const EDICT_CORPSE_HORROR: f32 = 0.20;
/// Morale damage per edict prisoner harvest.
pub const EDICT_PRISONER_HORROR: f32 = 0.40;
/// Mood-modifier label for the permanent edict horror.
pub const ORGAN_TRADE_HORROR_LABEL: &str = "Organ Trade Horror";
/// Duration of the edict horror modifier: effectively permanent.
/// The morale system decays modifiers a tick at a time; a million
/// ticks is forever at colony timescales, and repealing the edict
/// does not un-see what was done.
pub const ORGAN_TRADE_HORROR_DURATION: u32 = 1_000_000;
/// Max corpses the edict processes per tick (horror stays metered).
pub const EDICT_HARVEST_PER_TICK: usize = 2;
/// Layer-3 [`FactionRelations`] id of the pacifist empire that
/// embargoes the colony. Previously unused in the relations id space.
pub const PACIFIST_FACTION_ID: u32 = 471;
/// Relations score the pacifist empire is set to while embargoed.
pub const EMBARGO_RELATIONS_SCORE: i32 = -100;
/// Relations score the pacifist empire recovers to when the embargo
/// lifts: the trade resumes, the scar remains.
pub const POST_EMBARGO_RELATIONS_SCORE: i32 = -50;

/// Chronicle text written when the pacifist embargo falls.
pub const EMBARGO_CHRONICLE_TEXT: &str =
    "EMBARGO: The pacifist empires have embargoed the colony over mandatory organ harvesting. Their merchants will not dock here.";
/// Chronicle text written when the embargo lifts.
pub const EMBARGO_LIFTED_CHRONICLE_TEXT: &str =
    "The pacifist embargo has lifted with the repeal of mandatory organ harvesting. Relations remain scarred.";

/// An edict harvest happened (corpse or prisoner). Drives the
/// permanent-horror pass; distinct from Spec 270's extractor event so
/// the two horror lanes never double-count.
#[derive(Event, Debug, Clone)]
pub struct EdictOrganHarvestedEvent {
    /// Display name of the donor.
    pub donor: String,
    /// True if the donor was a living prisoner.
    pub living: bool,
}

/// Explicit request to process a detained pop under the edict.
/// The target MUST carry [`Inmate`] and the edict MUST stand.
#[derive(Event, Debug, Clone)]
pub struct HarvestPrisonerEvent {
    /// The inmate to process.
    pub target: Entity,
}

/// Sell banked organs on the Layer 3 market at the premium price.
#[derive(Event, Debug, Clone)]
pub struct SellVitalOrgansEvent {
    /// How many organs to sell.
    pub quantity: u32,
}

/// The pacifist embargo changed state. Emitted for the diplomacy
/// layer to consume, per the spec's Technical Guidance.
#[derive(Event, Debug, Clone)]
pub struct OrganTradeEmbargoEvent {
    /// The embargoing faction ([`PACIFIST_FACTION_ID`]).
    pub faction_id: u32,
    /// True when the embargo falls, false when it lifts.
    pub active: bool,
}

/// Ledger for the edict organ trade (Spec 471).
#[derive(Resource, Debug, Clone, Default)]
pub struct OrganTradeLedger {
    /// Total organs produced under the edict.
    pub total_harvested: u32,
    /// Corpses processed under the edict.
    pub dead_processed: u32,
    /// Living prisoners processed under the edict.
    pub prisoners_processed: u32,
    /// Organs sold on the Layer 3 market.
    pub total_sold: u32,
    /// Credits earned from Layer 3 organ sales.
    pub total_credits_earned: f32,
    /// Whether the pacifist embargo is currently in force.
    pub embargo_active: bool,
    /// Factions currently embargoing the colony.
    pub embargoed_factions: HashSet<u32>,
    /// Whether the edict stood last tick (transition detection).
    pub edict_was_active: bool,
    /// Times the permanent-horror pass has run.
    pub horror_applications: u32,
}

impl OrganTradeLedger {
    /// True while `faction_id` embargoes the colony.
    #[must_use]
    pub fn is_embargoed_by(&self, faction_id: u32) -> bool {
        self.embargoed_factions.contains(&faction_id)
    }
}

/// The Layer 3 price of one vital organ, in credits.
#[must_use]
pub fn vital_organ_trade_price() -> f32 {
    VITAL_ORGAN_TRADE_PRICE_CREDITS
}

/// Whether pacifist merchants may dock and trade: never while the
/// embargo stands.
#[must_use]
pub fn can_trade_with_pacifists(ledger: &OrganTradeLedger) -> bool {
    !ledger.embargo_active
}

/// Public-facing strings for the IP guard test.
#[must_use]
pub fn organ_trade_public_strings() -> Vec<String> {
    vec![
        ORGAN_TRADE_HORROR_LABEL.to_string(),
        EMBARGO_CHRONICLE_TEXT.to_string(),
        EMBARGO_LIFTED_CHRONICLE_TEXT.to_string(),
        "Mandatory Organ Harvesting".to_string(),
        "Vital Organs".to_string(),
    ]
}

fn edict_active(policies: Option<&ColonyPolicies>) -> bool {
    policies.is_some_and(|p| p.is_active(Policy::MandatoryOrganHarvesting))
}

/// Processes unburied corpses under the edict — no extractor required.
/// Each corpse yields 1 organ into the real [`ColonyResources`],
/// despawns, fires [`EdictOrganHarvestedEvent`], and is chronicled.
pub fn process_edict_corpse_organs_system(
    mut commands: Commands,
    policies: Option<Res<ColonyPolicies>>,
    corpses: Query<(Entity, &Corpse)>,
    resources: Option<ResMut<ColonyResources>>,
    mut ledger: ResMut<OrganTradeLedger>,
    mut harvest_events: EventWriter<EdictOrganHarvestedEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    if !edict_active(policies.as_deref()) {
        return;
    }
    let Some(mut stock) = resources else { return };
    for (entity, corpse) in corpses.iter().take(EDICT_HARVEST_PER_TICK) {
        stock.add_resource(&ResourceType::Organs, 1.0);
        commands.entity(entity).despawn();
        ledger.total_harvested += 1;
        ledger.dead_processed += 1;
        harvest_events.send(EdictOrganHarvestedEvent {
            donor: corpse.name.clone(),
            living: false,
        });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "Under the Mandatory Organ Harvesting edict, the remains of {} were processed into vital organs.",
                corpse.name
            ),
            importance: EventImportance::Standard,
        });
    }
}

/// Processes a living prisoner under the edict, on explicit request
/// only. Refuses non-inmates and refuses while the edict is repealed.
#[allow(clippy::too_many_arguments)]
pub fn process_prisoner_organs_system(
    mut commands: Commands,
    mut events: EventReader<HarvestPrisonerEvent>,
    policies: Option<Res<ColonyPolicies>>,
    inmates: Query<&Inmate>,
    names: Query<&crate::layer1::pop::PopName>,
    resources: Option<ResMut<ColonyResources>>,
    mut ledger: ResMut<OrganTradeLedger>,
    mut harvest_events: EventWriter<EdictOrganHarvestedEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let active = edict_active(policies.as_deref());
    let Some(mut stock) = resources else { return };
    for ev in events.read() {
        if !active {
            chronicle.send(AddChronicleEvent {
                text: "A prisoner organ harvest was refused: the Mandatory Organ Harvesting edict does not stand.".to_string(),
                importance: EventImportance::Minor,
            });
            continue;
        }
        if inmates.get(ev.target).is_err() {
            chronicle.send(AddChronicleEvent {
                text: "A prisoner organ harvest was refused: the target is not detained.".to_string(),
                importance: EventImportance::Minor,
            });
            continue;
        }
        let donor = names
            .get(ev.target)
            .map(|n| n.0.clone())
            .unwrap_or_else(|_| "an unnamed prisoner".to_string());
        stock.add_resource(&ResourceType::Organs, 1.0);
        commands.entity(ev.target).despawn();
        ledger.total_harvested += 1;
        ledger.prisoners_processed += 1;
        harvest_events.send(EdictOrganHarvestedEvent {
            donor: donor.clone(),
            living: true,
        });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "Under the Mandatory Organ Harvesting edict, the prisoner {donor} was processed into vital organs."
            ),
            importance: EventImportance::Major,
        });
    }
}

/// Applies the permanent horror for each edict harvest: morale damage
/// plus the effectively-permanent mood modifier. Psychopaths immune.
pub fn apply_edict_harvest_horror_system(
    mut events: EventReader<EdictOrganHarvestedEvent>,
    mut ledger: ResMut<OrganTradeLedger>,
    mut pops: Query<(&mut Morale, Option<&Traits>)>,
) {
    for ev in events.read() {
        let stress = if ev.living {
            EDICT_PRISONER_HORROR
        } else {
            EDICT_CORPSE_HORROR
        };
        ledger.horror_applications += 1;
        for (mut morale, traits_opt) in pops.iter_mut() {
            let is_psychopath =
                traits_opt.is_some_and(|t| t.0.contains(&Trait::Psychopath));
            if is_psychopath {
                continue;
            }
            morale.value = (morale.value - stress).max(0.0);
            morale
                .modifiers
                .retain(|m| m.label != ORGAN_TRADE_HORROR_LABEL);
            morale.add_modifier(MoodModifier {
                label: ORGAN_TRADE_HORROR_LABEL.to_string(),
                value: -stress,
                duration: ORGAN_TRADE_HORROR_DURATION,
            });
        }
    }
}

/// Watches the edict and drives the pacifist embargo: on enactment the
/// pacifist empire's relations crash to hostile and its merchants are
/// blocked; on repeal the embargo lifts but the scar remains.
pub fn organ_trade_embargo_system(
    policies: Option<Res<ColonyPolicies>>,
    mut ledger: ResMut<OrganTradeLedger>,
    relations: Option<ResMut<FactionRelations>>,
    mut embargo_events: EventWriter<OrganTradeEmbargoEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    let active = edict_active(policies.as_deref());
    if active == ledger.edict_was_active {
        return;
    }
    ledger.edict_was_active = active;
    if active {
        ledger.embargo_active = true;
        ledger.embargoed_factions.insert(PACIFIST_FACTION_ID);
        if let Some(mut rel) = relations {
            rel.scores
                .insert(PACIFIST_FACTION_ID, EMBARGO_RELATIONS_SCORE);
        }
        embargo_events.send(OrganTradeEmbargoEvent {
            faction_id: PACIFIST_FACTION_ID,
            active: true,
        });
        chronicle.send(AddChronicleEvent {
            text: EMBARGO_CHRONICLE_TEXT.to_string(),
            importance: EventImportance::Major,
        });
    } else {
        ledger.embargo_active = false;
        ledger.embargoed_factions.remove(&PACIFIST_FACTION_ID);
        if let Some(mut rel) = relations {
            let entry = rel
                .scores
                .entry(PACIFIST_FACTION_ID)
                .or_insert(POST_EMBARGO_RELATIONS_SCORE);
            if *entry < POST_EMBARGO_RELATIONS_SCORE {
                *entry = POST_EMBARGO_RELATIONS_SCORE;
            }
        }
        embargo_events.send(OrganTradeEmbargoEvent {
            faction_id: PACIFIST_FACTION_ID,
            active: false,
        });
        chronicle.send(AddChronicleEvent {
            text: EMBARGO_LIFTED_CHRONICLE_TEXT.to_string(),
            importance: EventImportance::Standard,
        });
    }
}

/// Sells banked organs on the Layer 3 market at the premium vital-organ
/// price. Pays only for stock actually on hand. Pacifist buyers refuse
/// while embargoed — the sale still clears through other buyers, and
/// the chronicle says so.
pub fn sell_vital_organs_system(
    mut events: EventReader<SellVitalOrgansEvent>,
    mut stockpile: Option<ResMut<ColonyResources>>,
    mut empires: Query<&mut EmpireResources>,
    mut ledger: ResMut<OrganTradeLedger>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    for ev in events.read() {
        let Some(stock) = stockpile.as_mut() else {
            continue;
        };
        let available = stock.get_amount(ResourceType::Organs).round().max(0.0) as u32;
        let sold = available.min(ev.quantity);
        if sold == 0 {
            continue;
        }
        stock.consume(ResourceType::Organs, sold as f32);
        let payout = sold as f32 * VITAL_ORGAN_TRADE_PRICE_CREDITS;
        for mut empire in empires.iter_mut() {
            empire.credits += payout;
        }
        ledger.total_sold += sold;
        ledger.total_credits_earned += payout;
        let note = if ledger.embargo_active {
            " Pacifist buyers refused the cargo; other buyers paid in full."
        } else {
            ""
        };
        chronicle.send(AddChronicleEvent {
            text: format!(
                "Sold {sold} vital organs on the Layer 3 market for {payout:.0} credits.{note}"
            ),
            importance: EventImportance::Minor,
        });
    }
}

/// Census for headless STATS: (total harvested, dead, prisoners,
/// embargo flag as 0/1, credits earned).
#[must_use]
pub fn organ_trade_stats(world: &mut World) -> (u32, u32, u32, u32, f32) {
    world
        .get_resource::<OrganTradeLedger>()
        .map(|l| {
            (
                l.total_harvested,
                l.dead_processed,
                l.prisoners_processed,
                u32::from(l.embargo_active),
                l.total_credits_earned,
            )
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::entities::pop::Pop;
    use bevy_ecs::system::RunSystemOnce;

    fn test_world() -> World {
        let mut world = World::new();
        world.init_resource::<ColonyResources>();
        world.init_resource::<OrganTradeLedger>();
        world.init_resource::<FactionRelations>();
        world.init_resource::<Events<EdictOrganHarvestedEvent>>();
        world.init_resource::<Events<HarvestPrisonerEvent>>();
        world.init_resource::<Events<SellVitalOrgansEvent>>();
        world.init_resource::<Events<OrganTradeEmbargoEvent>>();
        world.init_resource::<Events<AddChronicleEvent>>();
        world
    }

    fn enact(world: &mut World) {
        let mut policies = ColonyPolicies::default();
        policies.enable(Policy::MandatoryOrganHarvesting);
        world.insert_resource(policies);
    }

    fn spawn_pop(world: &mut World, morale: f32, psychopath: bool) -> Entity {
        let mut traits = Traits::default();
        if psychopath {
            traits.0.insert(Trait::Psychopath);
        }
        world
            .spawn((
                Pop,
                traits,
                Morale {
                    value: morale,
                    ..Default::default()
                },
            ))
            .id()
    }

    // Adapted RED test 1: the edict consumes dead pops (real Corpse
    // entities here) and produces organs in the real stockpile.
    #[test]
    fn test_organ_harvesting_edict_produces_organs() {
        let mut world = test_world();
        enact(&mut world);
        let corpse = world
            .spawn(Corpse {
                name: "Ada".to_string(),
                decay: 0.0,
            })
            .id();
        world
            .run_system_once(process_edict_corpse_organs_system)
            .unwrap();
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Organs),
            1.0
        );
        assert!(world.get_entity(corpse).is_err(), "corpse consumed");
        assert_eq!(world.resource::<OrganTradeLedger>().dead_processed, 1);
    }

    #[test]
    fn test_no_edict_no_processing() {
        let mut world = test_world();
        world.insert_resource(ColonyPolicies::default());
        let corpse = world
            .spawn(Corpse {
                name: "Ada".to_string(),
                decay: 0.0,
            })
            .id();
        world
            .run_system_once(process_edict_corpse_organs_system)
            .unwrap();
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Organs),
            0.0
        );
        assert!(world.get_entity(corpse).is_ok());
    }

    // Adapted RED test 2: horror hits non-psychopaths, psychopaths
    // immune — on the real 0.0..=1.0 morale scale.
    #[test]
    fn test_organ_harvesting_causes_horror() {
        let mut world = test_world();
        let normal = spawn_pop(&mut world, 1.0, false);
        let psycho = spawn_pop(&mut world, 1.0, true);
        world
            .resource_mut::<Events<EdictOrganHarvestedEvent>>()
            .send(EdictOrganHarvestedEvent {
                donor: "Ada".to_string(),
                living: false,
            });
        world
            .run_system_once(apply_edict_harvest_horror_system)
            .unwrap();
        let normal_morale = world.get::<Morale>(normal).unwrap();
        assert!(normal_morale.value < 1.0, "normal pop took horror");
        assert!(
            (normal_morale.value - (1.0 - EDICT_CORPSE_HORROR)).abs() < 1e-6
        );
        // Permanent: the modifier is effectively forever, not 600 ticks.
        let modifier = normal_morale
            .modifiers
            .iter()
            .find(|m| m.label == ORGAN_TRADE_HORROR_LABEL)
            .expect("permanent horror modifier present");
        assert_eq!(modifier.duration, ORGAN_TRADE_HORROR_DURATION);
        assert_eq!(world.get::<Morale>(psycho).unwrap().value, 1.0);
        assert!(world
            .get::<Morale>(psycho)
            .unwrap()
            .modifiers
            .is_empty());
    }

    #[test]
    fn test_prisoner_harvest_requires_inmate_and_edict() {
        let mut world = test_world();
        enact(&mut world);
        let free_pop = spawn_pop(&mut world, 0.8, false);
        world
            .resource_mut::<Events<HarvestPrisonerEvent>>()
            .send(HarvestPrisonerEvent { target: free_pop });
        world.run_system_once(process_prisoner_organs_system).unwrap();
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Organs),
            0.0,
            "free pops are never harvested"
        );
        assert!(world.get_entity(free_pop).is_ok());

        let inmate = world
            .spawn((Pop, Inmate { sentence_ticks: 100 }))
            .id();
        world
            .resource_mut::<Events<HarvestPrisonerEvent>>()
            .send(HarvestPrisonerEvent { target: inmate });
        world.run_system_once(process_prisoner_organs_system).unwrap();
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Organs),
            1.0
        );
        assert!(world.get_entity(inmate).is_err());
        assert_eq!(
            world.resource::<OrganTradeLedger>().prisoners_processed,
            1
        );
    }

    #[test]
    fn test_embargo_on_enact_and_scar_on_repeal() {
        let mut world = test_world();
        enact(&mut world);
        world.run_system_once(organ_trade_embargo_system).unwrap();
        let ledger = world.resource::<OrganTradeLedger>();
        assert!(ledger.embargo_active);
        assert!(ledger.is_embargoed_by(PACIFIST_FACTION_ID));
        assert!(!can_trade_with_pacifists(ledger));
        assert_eq!(
            world.resource::<FactionRelations>().scores[&PACIFIST_FACTION_ID],
            EMBARGO_RELATIONS_SCORE
        );
        // Idempotent while the edict stands.
        world.run_system_once(organ_trade_embargo_system).unwrap();
        assert!(world.resource::<OrganTradeLedger>().embargo_active);

        world.insert_resource(ColonyPolicies::default());
        world.run_system_once(organ_trade_embargo_system).unwrap();
        let ledger = world.resource::<OrganTradeLedger>();
        assert!(!ledger.embargo_active);
        assert!(can_trade_with_pacifists(ledger));
        assert_eq!(
            world.resource::<FactionRelations>().scores[&PACIFIST_FACTION_ID],
            POST_EMBARGO_RELATIONS_SCORE,
            "relations scar remains after the embargo lifts"
        );
    }

    #[test]
    fn test_layer3_sale_pays_premium_price() {
        assert!(VITAL_ORGAN_TRADE_PRICE_CREDITS > super::super::organ_market::ORGAN_PRICE_CREDITS);
        let mut world = test_world();
        world
            .resource_mut::<ColonyResources>()
            .add_resource(&ResourceType::Organs, 3.0);
        let empire = world
            .spawn(EmpireResources {
                credits: 0.0,
                alloys: 0,
            })
            .id();
        world
            .resource_mut::<Events<SellVitalOrgansEvent>>()
            .send(SellVitalOrgansEvent { quantity: 2 });
        world.run_system_once(sell_vital_organs_system).unwrap();
        assert_eq!(
            world.get::<EmpireResources>(empire).unwrap().credits,
            2.0 * VITAL_ORGAN_TRADE_PRICE_CREDITS
        );
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Organs),
            1.0
        );
        assert_eq!(world.resource::<OrganTradeLedger>().total_sold, 2);
    }

    #[test]
    fn test_sale_with_no_stock_is_noop() {
        let mut world = test_world();
        let empire = world
            .spawn(EmpireResources {
                credits: 10.0,
                alloys: 0,
            })
            .id();
        world
            .resource_mut::<Events<SellVitalOrgansEvent>>()
            .send(SellVitalOrgansEvent { quantity: 5 });
        world.run_system_once(sell_vital_organs_system).unwrap();
        assert_eq!(world.get::<EmpireResources>(empire).unwrap().credits, 10.0);
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = ["rimworld", "dwarf fortress", "stellaris"];
        for text in organ_trade_public_strings() {
            let lower = text.to_lowercase();
            for term in &banned {
                assert!(
                    !lower.contains(term),
                    "public string contains banned term {term:?}: {text}"
                );
            }
        }
    }
}
