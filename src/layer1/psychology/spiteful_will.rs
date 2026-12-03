//! The Spiteful Will (Spec 451) — completed in place.
//!
//! The pre-existing sketch in this file only *announced* an inheritance:
//! a spiteful pop died, an [`InheritanceEvent`] fired, and nothing ever
//! moved. This completion makes the will real, on the codebase's real
//! types (adaptations from the spec's mock RED tests):
//!
//! - Mock `Trait` (single component) -> real [`Traits`] set; the will
//!   fires for `Trait::Spiteful` pops, as before.
//! - Mock `DeathEvent` -> the real death lane already used here: the
//!   [`Dead`] marker component (`Added<Dead>`), as before.
//! - Mock `Inventory { items: Vec<String> }` -> real [`Inventory`] /
//!   `InventoryItem`s, plus the deceased's [`PrivateStash`] resources.
//! - Mock `Morale`/`MoodModifier` in `layer1::morale` -> the real types
//!   (re-exported through `crate::layer1::morale`), as before.
//! - "Rivals" -> the real [`Relationships`] affinity map: the pop the
//!   deceased hated most (affinity <= -20, the Relationships Rival line)
//!   is named in the will and *denied* — cut out, with a lasting grudge.
//! - "The colony pet" -> the real [`Pet`] component on a fauna entity:
//!   the deceased's own pet inherits first; any colony pet otherwise.
//!   With no pet at all the estate sits in escrow under the condition.
//! - Absurd conditions are original to this game: the heir must sing
//!   for the estate, wear the yellow hat, never speak the name, or
//!   feed the pet first — picked deterministically from the deceased.
//!
//! Effects, all through systems that already exist:
//! - The beneficiary actually receives the items (the deceased's
//!   inventory is emptied) and the stash (a [`PrivateStash`] is placed
//!   on the beneficiary, or the goods are counted into escrow).
//! - The denied rival is snubbed: "Cut Out of the Will" (-0.30, 1000
//!   ticks) and a [`WillGrudge`] that counts down in public.
//! - The deceased's friends (affinity > 20 toward the deceased, the
//!   Relationships Friend line) are warmed that a will was honoured:
//!   "A Will Honoured" (+0.10, 500 ticks) — respecting last wishes is
//!   good for tradition, exactly the spec's tension.
//! - The player can confiscate instead: [`OverrideWillEvent`] marks
//!   the latest executed will overridden, claws the bequeathed items
//!   back out of the beneficiary's inventory, and applies the existing
//!   "Will Overridden" morale hit (-0.20, 100 ticks) to every affected
//!   pop (the INT-451 chronicle bridge downstream is untouched).
//! - Every execution writes a Major chronicle entry naming the
//!   deceased, the beneficiary, the denied rival, and the condition,
//!   and lands in the [`WillLedger`] behind STATS / `wills`.

use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::health::Dead;
use crate::layer1::inventory::{Inventory, InventoryItem};
use crate::layer1::morale::{MoodModifier, Morale};
use crate::layer1::pop::{Pop, PopName};
use crate::layer1::private_stash::PrivateStash;
use crate::layer1::resources::ResourceType;
use crate::layer1::social::pets::Pet;
use crate::layer1::social::Relationships;
use crate::layer1::traits::{Trait, Traits};
use bevy_ecs::prelude::*;
use std::collections::HashMap;

/// Morale label applied to the rival a spiteful will cuts out.
pub const SNUB_LABEL: &str = "Cut Out of the Will";
/// Morale value of being cut out of a will.
pub const SNUB_VALUE: f32 = -0.30;
/// Duration of the snub, in ticks.
pub const SNUB_DURATION: u32 = 1000;
/// Morale label applied to the deceased's friends when a will is honoured.
pub const HONOURED_LABEL: &str = "A Will Honoured";
/// Morale value of seeing a last will honoured.
pub const HONOURED_VALUE: f32 = 0.10;
/// Duration of the honoured glow, in ticks.
pub const HONOURED_DURATION: u32 = 500;
/// Morale label applied when the player overrides a will (pre-existing).
pub const OVERRIDE_LABEL: &str = "Will Overridden";
/// Morale value of an overridden will (pre-existing).
pub const OVERRIDE_VALUE: f32 = -0.20;
/// Duration of the override unrest, in ticks (pre-existing).
pub const OVERRIDE_DURATION: u32 = 100;
/// Affinity at or below which a pop counts as the deceased's rival
/// (the Relationships scale calls <-20 Rival).
pub const RIVAL_AFFINITY: f32 = -20.0;
/// Affinity above which a pop counts as the deceased's friend
/// (the Relationships scale calls >20 Friend).
pub const FRIEND_AFFINITY: f32 = 20.0;

/// Who a spiteful will gives everything to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WillBeneficiary {
    /// The colony pet — the deceased's own pet if they had one, else
    /// any pet in the colony. The classic spiteful move.
    ColonyPet(Entity),
    /// No pet could be found: the estate waits in escrow until the
    /// will's condition is (somehow, someday) satisfied.
    EstateEscrow,
}

impl WillBeneficiary {
    /// Short label for panels and chronicle text.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::ColonyPet(_) => "the colony pet".to_string(),
            Self::EstateEscrow => "the estate escrow".to_string(),
        }
    }

    /// The beneficiary entity, when the beneficiary is an entity.
    #[must_use]
    pub fn entity(&self) -> Option<Entity> {
        match self {
            Self::ColonyPet(e) => Some(*e),
            Self::EstateEscrow => None,
        }
    }
}

/// The ridiculous condition a spiteful will attaches to the inheritance.
/// Original names only — the conditions are this game's own nonsense.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WillCondition {
    /// The heir must sing for the estate before touching any of it.
    SingForTheEstate,
    /// The heir must wear the yellow hat for a full season.
    WearTheYellowHat,
    /// Nobody may speak the deceased's name until the estate settles.
    NeverSpeakTheName,
    /// The pet eats first. Every day. Before anyone.
    FeedThePetFirst,
}

impl WillCondition {
    /// All conditions, in deterministic selection order.
    pub const ALL: [Self; 4] = [
        Self::SingForTheEstate,
        Self::WearTheYellowHat,
        Self::NeverSpeakTheName,
        Self::FeedThePetFirst,
    ];

    /// Deterministic condition for a deceased pop (by entity index, so
    /// the same death always writes the same will).
    #[must_use]
    pub fn for_deceased(deceased: Entity) -> Self {
        Self::ALL[(deceased.index() as usize) % Self::ALL.len()]
    }

    /// Human-readable condition text for chronicle / panels.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::SingForTheEstate => "the heir must sing for the estate",
            Self::WearTheYellowHat => "the heir must wear the yellow hat for a season",
            Self::NeverSpeakTheName => "no one may speak the deceased's name",
            Self::FeedThePetFirst => "the pet eats first, every day, before anyone",
        }
    }
}

/// One executed will, kept in the [`WillLedger`] for panels, STATS,
/// and a later player override.
#[derive(Clone, Debug)]
pub struct ExecutedWill {
    /// The spiteful deceased.
    pub deceased: Entity,
    /// The deceased's name at death (pops are despawned; names are not).
    pub deceased_name: String,
    /// Who got everything.
    pub beneficiary: WillBeneficiary,
    /// The rival the will explicitly denied, if the deceased had one.
    pub denied_rival: Option<Entity>,
    /// The deceased's friends at execution (honoured, then outraged
    /// alongside everyone else if the will is overridden).
    pub friends: Vec<Entity>,
    /// The bequeathed items (kept so an override can claw them back).
    pub items: Vec<InventoryItem>,
    /// Total private-stash goods bequeathed (all resource types).
    pub stash_total: f32,
    /// The absurd condition attached to the inheritance.
    pub condition: WillCondition,
    /// True once the player has overridden (confiscated) this will.
    pub overridden: bool,
}

/// Colony ledger of spiteful wills, for STATS / the `wills` panel.
#[derive(Resource, Default, Clone, Debug)]
pub struct WillLedger {
    /// Wills executed (spiteful deaths with anything to leave).
    pub wills_executed: u32,
    /// Wills the player overrode.
    pub wills_overridden: u32,
    /// Items actually bequeathed to beneficiaries.
    pub items_bequeathed: u32,
    /// Items clawed back by overrides.
    pub items_confiscated: u32,
    /// Every executed will, in order.
    pub records: Vec<ExecutedWill>,
}

/// A denied rival's grudge: they were cut out of a will in public and
/// they are not over it. Counts down, then is removed.
#[derive(Component, Clone, Debug)]
pub struct WillGrudge {
    /// Ticks until the grudge fades.
    pub remaining: u32,
    /// The deceased whose will cut this pop out.
    pub deceased: Entity,
}

/// Event: a spiteful pop's will has executed — these belongings move.
#[derive(Event)]
pub struct InheritanceEvent {
    /// The deceased pop.
    pub deceased: Entity,
    /// The bequeathed inventory items.
    pub items: Vec<InventoryItem>,
    /// Who receives them.
    pub beneficiary: WillBeneficiary,
    /// The rival explicitly denied, if any.
    pub denied_rival: Option<Entity>,
    /// The absurd condition attached.
    pub condition: WillCondition,
}

/// Event: the player overrides a will and confiscates the estate.
/// `affected_pops` receive the "Will Overridden" morale hit.
#[derive(Event)]
pub struct OverrideWillEvent {
    /// Pops upset by the override.
    pub affected_pops: Vec<Entity>,
}

type DeceasedQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Traits,
        &'static mut Inventory,
        Option<&'static mut PrivateStash>,
        Option<&'static Relationships>,
        Option<&'static PopName>,
    ),
    (With<Pop>, Added<Dead>),
>;
type InventoryQuery<'w, 's> = Query<'w, 's, &'static mut Inventory>;
type SocialQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static Relationships>, Option<&'static mut Morale>),
    With<Pop>,
>;
type PetQuery<'w, 's> = Query<'w, 's, (Entity, &'static Pet)>;
type StashQuery<'w, 's> = Query<'w, 's, &'static mut PrivateStash>;

/// Core system (Consumption set, after `handle_pop_death_system` and
/// before `despawn_dead_entities_system` — see consumption.rs): a
/// spiteful pop dies (`Added<Dead>`) holding anything —
/// inventory items or private-stash goods — and the will executes in
/// the same tick: beneficiary chosen (own pet, else any colony pet,
/// else escrow), rival denied, items and stash actually transferred,
/// friends honoured, chronicle written, ledger updated, and an
/// [`InheritanceEvent`] emitted for downstream consumers.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn process_spiteful_will_system(
    mut queries: ParamSet<(
        DeceasedQuery,
        InventoryQuery,
        SocialQuery,
        PetQuery,
        StashQuery,
    )>,
    mut inheritance_events: EventWriter<InheritanceEvent>,
    mut chronicle: EventWriter<AddChronicleEvent>,
    mut ledger: Option<ResMut<WillLedger>>,
    mut commands: Commands,
) {
    // Phase 1: collect the wills to execute (and empty the deceased).
    struct Pending {
        deceased: Entity,
        name: String,
        items: Vec<InventoryItem>,
        stash: HashMap<ResourceType, f32>,
        denied_rival: Option<Entity>,
    }
    let mut pending: Vec<Pending> = Vec::new();
    for (entity, traits, mut inventory, stash, relationships, name) in queries.p0().iter_mut() {
        if !traits.has(Trait::Spiteful) {
            continue;
        }
        let stash_total: f32 = stash.as_deref().map_or(0.0, PrivateStash::total);
        if inventory.items.is_empty() && stash_total <= 0.0 {
            continue;
        }
        let denied_rival = relationships.and_then(|rels| {
            rels.affinities
                .iter()
                .filter(|(_, affinity)| **affinity <= RIVAL_AFFINITY)
                .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(target, _)| *target)
        });
        let stash_goods = stash.map_or_else(HashMap::new, |mut s| s.take_all());
        pending.push(Pending {
            deceased: entity,
            name: name.map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone()),
            items: std::mem::take(&mut inventory.items),
            stash: stash_goods,
            denied_rival,
        });
    }
    if pending.is_empty() {
        return;
    }

    // Phase 2: who is the pet, and who were the deceased's friends?
    let pets: Vec<(Entity, Entity)> = queries
        .p3()
        .iter()
        .map(|(pet_entity, pet)| (pet_entity, pet.owner_entity))
        .collect();
    let mut friends_of: HashMap<Entity, Vec<Entity>> = HashMap::new();
    {
        let social = queries.p2();
        let mut affinities: Vec<(Entity, Vec<(Entity, f32)>)> = Vec::new();
        for (pop, rels, _) in social.iter() {
            if let Some(rels) = rels {
                affinities.push((
                    pop,
                    rels.affinities
                        .iter()
                        .map(|(target, affinity)| (*target, *affinity))
                        .collect(),
                ));
            }
        }
        for pending_will in &pending {
            let mut friends: Vec<Entity> = affinities
                .iter()
                .filter(|(pop, _)| *pop != pending_will.deceased)
                .filter(|(_, rels)| {
                    rels.iter().any(|(target, affinity)| {
                        *target == pending_will.deceased && *affinity > FRIEND_AFFINITY
                    })
                })
                .map(|(pop, _)| *pop)
                .collect();
            friends.sort_by_key(|e| e.index());
            friends_of.insert(pending_will.deceased, friends);
        }
    }

    // Phase 3: execute each will.
    for will in pending {
        let beneficiary = pets
            .iter()
            .find(|(_, owner)| *owner == will.deceased)
            .or_else(|| pets.first())
            .map_or(WillBeneficiary::EstateEscrow, |(pet_entity, _)| {
                WillBeneficiary::ColonyPet(*pet_entity)
            });
        let condition = WillCondition::for_deceased(will.deceased);
        let stash_total: f32 = will.stash.values().sum();
        let friends = friends_of.get(&will.deceased).cloned().unwrap_or_default();

        // Transfer the stash: onto the beneficiary if it is an entity
        // (inserting a stash if it has none), else into escrow counts.
        if !will.stash.is_empty() {
            if let Some(beneficiary_entity) = beneficiary.entity() {
                let mut merged = false;
                if let Ok(mut stash) = queries.p4().get_mut(beneficiary_entity) {
                    for (res, amount) in &will.stash {
                        stash.add(*res, *amount);
                    }
                    merged = true;
                }
                if !merged {
                    commands.entity(beneficiary_entity).insert(PrivateStash {
                        owner: Some(beneficiary_entity),
                        inventory: will.stash.clone(),
                    });
                }
            }
        }
        // Transfer the items: into the beneficiary's inventory
        // (inserting one on a pet, which never asked for any of this).
        if let Some(beneficiary_entity) = beneficiary.entity() {
            let mut moved = false;
            if let Ok(mut inventory) = queries.p1().get_mut(beneficiary_entity) {
                for item in &will.items {
                    inventory.add(item.clone());
                }
                moved = true;
            }
            if !moved {
                commands.entity(beneficiary_entity).insert(Inventory {
                    items: will.items.clone(),
                    capacity: 20,
                });
            }
        }

        // Morale: rival snubbed (+ grudge), friends honoured.
        {
            let mut social = queries.p2();
            if let Some(rival) = will.denied_rival {
                if let Ok((_, _, Some(mut morale))) = social.get_mut(rival) {
                    morale.modifiers.push(MoodModifier {
                        label: SNUB_LABEL.to_string(),
                        value: SNUB_VALUE,
                        duration: SNUB_DURATION,
                    });
                }
                commands.entity(rival).insert(WillGrudge {
                    remaining: SNUB_DURATION,
                    deceased: will.deceased,
                });
            }
            for friend in &friends {
                if let Ok((_, _, Some(mut morale))) = social.get_mut(*friend) {
                    morale.modifiers.push(MoodModifier {
                        label: HONOURED_LABEL.to_string(),
                        value: HONOURED_VALUE,
                        duration: HONOURED_DURATION,
                    });
                }
            }
        }

        let rival_clause = will
            .denied_rival
            .map_or_else(String::new, |rival| {
                format!(" Pop #{} gets nothing, and is named in the will as getting nothing.", rival.index())
            });
        chronicle.send(AddChronicleEvent {
            text: format!(
                "THE SPITEFUL WILL: {} has died and left {} item(s) and {:.0} stashed goods to {}.{}{} The condition: {}.",
                will.name,
                will.items.len(),
                stash_total,
                beneficiary.label(),
                rival_clause,
                if beneficiary == WillBeneficiary::EstateEscrow {
                    " The estate waits in escrow."
                } else {
                    ""
                },
                condition.label()
            ),
            importance: EventImportance::Major,
        });
        inheritance_events.send(InheritanceEvent {
            deceased: will.deceased,
            items: will.items.clone(),
            beneficiary: beneficiary.clone(),
            denied_rival: will.denied_rival,
            condition,
        });
        if let Some(ledger) = ledger.as_deref_mut() {
            ledger.wills_executed += 1;
            ledger.items_bequeathed += will.items.len() as u32;
            ledger.records.push(ExecutedWill {
                deceased: will.deceased,
                deceased_name: will.name.clone(),
                beneficiary,
                denied_rival: will.denied_rival,
                friends,
                items: will.items,
                stash_total,
                condition,
                overridden: false,
            });
        }
    }
}

/// Player override: confiscate the latest un-overridden will — claw
/// its items back out of the beneficiary's inventory, mark it
/// overridden in the ledger — and upset every affected pop with the
/// "Will Overridden" morale hit (the spec's RED-test behaviour, kept).
#[allow(clippy::type_complexity)]
pub fn process_override_will_system(
    mut override_events: EventReader<OverrideWillEvent>,
    mut queries: ParamSet<(
        Query<&mut Morale, With<Pop>>,
        InventoryQuery,
    )>,
    mut ledger: Option<ResMut<WillLedger>>,
) {
    for event in override_events.read() {
        // Confiscate the most recent live will, if there is one.
        let confiscation = ledger.as_deref_mut().and_then(|ledger| {
            let record = ledger.records.iter_mut().rev().find(|r| !r.overridden)?;
            record.overridden = true;
            ledger.wills_overridden += 1;
            Some((
                record.beneficiary.entity(),
                std::mem::take(&mut record.items),
            ))
        });
        if let Some((Some(beneficiary_entity), items)) = confiscation {
            if !items.is_empty() {
                let mut confiscated = 0u32;
                if let Ok(mut inventory) = queries.p1().get_mut(beneficiary_entity) {
                    for item in &items {
                        if let Some(pos) = inventory.items.iter().position(|held| held == item) {
                            inventory.items.remove(pos);
                            confiscated += 1;
                        }
                    }
                }
                if let Some(ledger) = ledger.as_deref_mut() {
                    ledger.items_confiscated += confiscated;
                }
            }
        }
        // The unrest: every affected pop resents the confiscation.
        for entity in &event.affected_pops {
            if let Ok(mut morale) = queries.p0().get_mut(*entity) {
                morale.modifiers.push(MoodModifier {
                    label: OVERRIDE_LABEL.to_string(),
                    value: OVERRIDE_VALUE,
                    duration: OVERRIDE_DURATION,
                });
            }
        }
    }
}

/// Counts down [`WillGrudge`]s and removes them when they fade
/// (the pets module's `GrievingPet` countdown pattern).
pub fn will_grudge_decay_system(
    mut commands: Commands,
    mut query: Query<(Entity, &mut WillGrudge)>,
) {
    for (entity, mut grudge) in query.iter_mut() {
        grudge.remaining = grudge.remaining.saturating_sub(1);
        if grudge.remaining == 0 {
            commands.entity(entity).remove::<WillGrudge>();
        }
    }
}

/// Census for STATS / panels: (wills executed, wills overridden,
/// items bequeathed, active grudges).
pub fn will_census(world: &mut World) -> (u32, u32, u32, u32) {
    let (executed, overridden, items) = world
        .get_resource::<WillLedger>()
        .map_or((0, 0, 0), |l| {
            (l.wills_executed, l.wills_overridden, l.items_bequeathed)
        });
    let mut query = world.query::<&WillGrudge>();
    let grudges = query.iter(world).count() as u32;
    (executed, overridden, items, grudges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::fauna::Fauna;
    use crate::layer1::health::Dead;
    use crate::layer1::inventory::{Inventory, InventoryItem};
    use crate::layer1::items::ItemType;
    use crate::layer1::morale::Morale;
    use crate::layer1::pop::Pop;
    use crate::layer1::traits::{Trait, Traits};
    use bevy::prelude::*;

    fn spiteful() -> Traits {
        let mut t = Traits::default();
        t.add(Trait::Spiteful);
        t
    }

    fn tool() -> InventoryItem {
        InventoryItem {
            item_type: ItemType::Tool,
            entity: None,
        }
    }

    fn setup_app() -> App {
        let mut app = App::new();
        app.add_event::<InheritanceEvent>();
        app.add_event::<OverrideWillEvent>();
        app.add_event::<AddChronicleEvent>();
        app.insert_resource(WillLedger::default());
        app.add_systems(
            Update,
            (
                process_spiteful_will_system,
                process_override_will_system,
                will_grudge_decay_system,
            ),
        );
        app
    }

    fn spawn_dead_spiteful(app: &mut App) -> Entity {
        let dead_pop = app
            .world_mut()
            .spawn((
                Pop,
                spiteful(),
                Inventory {
                    items: vec![tool()],
                    capacity: 20,
                },
            ))
            .id();
        app.world_mut().entity_mut(dead_pop).insert(Dead);
        dead_pop
    }

    #[test]
    fn test_spiteful_will_triggers_on_death() {
        let mut app = setup_app();
        let dead_pop = spawn_dead_spiteful(&mut app);
        app.update();
        let events = app.world().resource::<Events<InheritanceEvent>>();
        let mut reader = events.get_cursor();
        let sent: Vec<_> = reader.read(events).collect();
        assert_eq!(sent.len(), 1, "Inheritance event should be triggered for spiteful pop");
        assert_eq!(sent[0].deceased, dead_pop);
        assert_eq!(sent[0].items.len(), 1);
        // No pet in this world: the estate goes to escrow, conditioned.
        assert_eq!(sent[0].beneficiary, WillBeneficiary::EstateEscrow);
        let ledger = app.world().resource::<WillLedger>();
        assert_eq!(ledger.wills_executed, 1);
        assert_eq!(ledger.items_bequeathed, 1);
        // The deceased's inventory was emptied by the execution.
        assert!(app.world().get::<Inventory>(dead_pop).unwrap().items.is_empty());
    }

    #[test]
    fn test_pet_inherits_and_rival_is_cut_out() {
        let mut app = setup_app();
        let dead_pop = spawn_dead_spiteful(&mut app);
        // The deceased's own pet, and a rival the deceased hated.
        let pet = app
            .world_mut()
            .spawn((Fauna::default(), Pet { owner_entity: dead_pop }))
            .id();
        let rival = app.world_mut().spawn((Pop, Morale::default())).id();
        let friend = app.world_mut().spawn((Pop, Morale::default())).id();
        app.world_mut()
            .entity_mut(dead_pop)
            .insert(Relationships::with_affinity(rival, -90.0));
        app.world_mut()
            .entity_mut(friend)
            .insert(Relationships::with_affinity(dead_pop, 50.0));

        app.update();

        // The pet holds the tool now.
        let pet_inv = app.world().get::<Inventory>(pet).expect("pet should hold the inheritance");
        assert_eq!(pet_inv.items, vec![tool()]);
        // The rival is snubbed and grudging; the friend is honoured.
        let rival_morale = app.world().get::<Morale>(rival).unwrap();
        assert!(rival_morale.modifiers.iter().any(|m| m.label == SNUB_LABEL && m.value < 0.0));
        assert!(app.world().get::<WillGrudge>(rival).is_some());
        let friend_morale = app.world().get::<Morale>(friend).unwrap();
        assert!(friend_morale.modifiers.iter().any(|m| m.label == HONOURED_LABEL && m.value > 0.0));
        // Chronicle + ledger recorded the will.
        let chronicle = app.world().resource::<Events<AddChronicleEvent>>();
        let mut reader = chronicle.get_cursor();
        assert_eq!(reader.read(chronicle).count(), 1);
        let ledger = app.world().resource::<WillLedger>();
        assert_eq!(ledger.records[0].beneficiary, WillBeneficiary::ColonyPet(pet));
        assert_eq!(ledger.records[0].denied_rival, Some(rival));
    }

    #[test]
    fn test_stash_only_will_executes_and_moves_goods() {
        let mut app = setup_app();
        let dead_pop = app
            .world_mut()
            .spawn((
                Pop,
                spiteful(),
                Inventory::default(),
                PrivateStash {
                    owner: None,
                    inventory: HashMap::from([(ResourceType::Food, 3.0)]),
                },
            ))
            .id();
        let pet = app
            .world_mut()
            .spawn((Fauna::default(), Pet { owner_entity: dead_pop }))
            .id();
        app.world_mut().entity_mut(dead_pop).insert(Dead);
        app.update();
        assert_eq!(app.world().resource::<WillLedger>().wills_executed, 1);
        assert!(app.world().get::<PrivateStash>(dead_pop).unwrap().is_empty());
        let pet_stash = app.world().get::<PrivateStash>(pet).expect("pet should hold the stash");
        assert!((pet_stash.get(ResourceType::Food) - 3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_non_spiteful_and_empty_estates_write_no_will() {
        let mut app = setup_app();
        let plain = app
            .world_mut()
            .spawn((Pop, Traits::default(), Inventory { items: vec![tool()], capacity: 20 }))
            .id();
        app.world_mut().entity_mut(plain).insert(Dead);
        let broke_spiteful = app
            .world_mut()
            .spawn((Pop, spiteful(), Inventory::default()))
            .id();
        app.world_mut().entity_mut(broke_spiteful).insert(Dead);
        app.update();
        assert_eq!(app.world().resource::<WillLedger>().wills_executed, 0);
        let events = app.world().resource::<Events<InheritanceEvent>>();
        let mut reader = events.get_cursor();
        assert_eq!(reader.read(events).count(), 0);
    }

    #[test]
    fn test_confiscating_loot_causes_unrest() {
        let mut app = setup_app();
        let heir = app.world_mut().spawn((Pop, Morale::default())).id();
        app.world_mut()
            .resource_mut::<Events<OverrideWillEvent>>()
            .send(OverrideWillEvent { affected_pops: vec![heir] });
        app.update();
        let morale = app.world().get::<Morale>(heir).unwrap();
        assert!(
            morale.modifiers.iter().any(|m| m.label == "Will Overridden"),
            "Heir should be upset by override"
        );
    }

    #[test]
    fn test_override_confiscates_from_the_pet() {
        let mut app = setup_app();
        let dead_pop = spawn_dead_spiteful(&mut app);
        let pet = app
            .world_mut()
            .spawn((Fauna::default(), Pet { owner_entity: dead_pop }))
            .id();
        let friend = app.world_mut().spawn((Pop, Morale::default())).id();
        app.world_mut()
            .entity_mut(friend)
            .insert(Relationships::with_affinity(dead_pop, 50.0));
        app.update();
        assert_eq!(app.world().get::<Inventory>(pet).unwrap().items.len(), 1);

        app.world_mut()
            .resource_mut::<Events<OverrideWillEvent>>()
            .send(OverrideWillEvent { affected_pops: vec![friend] });
        app.update();

        assert!(app.world().get::<Inventory>(pet).unwrap().items.is_empty());
        let ledger = app.world().resource::<WillLedger>();
        assert_eq!(ledger.wills_overridden, 1);
        assert_eq!(ledger.items_confiscated, 1);
        assert!(ledger.records[0].overridden);
        let morale = app.world().get::<Morale>(friend).unwrap();
        assert!(morale.modifiers.iter().any(|m| m.label == OVERRIDE_LABEL));
        // A second override has no live will left to confiscate.
        app.world_mut()
            .resource_mut::<Events<OverrideWillEvent>>()
            .send(OverrideWillEvent { affected_pops: vec![friend] });
        app.update();
        assert_eq!(app.world().resource::<WillLedger>().wills_overridden, 1);
    }

    #[test]
    fn test_condition_is_deterministic_and_grudge_decays() {
        let a = WillCondition::for_deceased(Entity::from_raw(7));
        let b = WillCondition::for_deceased(Entity::from_raw(7));
        assert_eq!(a, b);
        assert!(WillCondition::ALL.contains(&a));

        let mut app = setup_app();
        let rival = app
            .world_mut()
            .spawn((Pop, WillGrudge { remaining: 1, deceased: Entity::PLACEHOLDER }))
            .id();
        app.update();
        assert!(app.world().get::<WillGrudge>(rival).is_none());
    }

    #[test]
    fn test_will_executes_in_real_death_schedule_order() {
        // Regression for the live-playtest failure: the will system was
        // registered in Observation, after despawn_dead_entities_system
        // in Consumption had already removed the dead pop, so
        // Added<Dead> was never seen live (unit tests ran it alone).
        // This app reproduces the production ordering: death handler,
        // then will, then despawn — all in one schedule.
        use crate::layer1::biology::health::despawn_dead_entities_system;
        use crate::layer1::entities::pop::{handle_pop_death_system, PopDied};
        let mut app = App::new();
        app.add_event::<InheritanceEvent>();
        app.add_event::<OverrideWillEvent>();
        app.add_event::<AddChronicleEvent>();
        app.add_event::<PopDied>();
        app.insert_resource(WillLedger::default());
        app.add_systems(
            Update,
            (
                handle_pop_death_system,
                process_spiteful_will_system
                    .after(handle_pop_death_system)
                    .before(despawn_dead_entities_system),
                despawn_dead_entities_system.after(handle_pop_death_system),
            ),
        );
        let dead_pop = spawn_dead_spiteful(&mut app);
        let pet = app
            .world_mut()
            .spawn((Fauna::default(), Pet { owner_entity: dead_pop }))
            .id();
        let rival = app.world_mut().spawn((Pop, Morale::default())).id();
        app.world_mut()
            .entity_mut(dead_pop)
            .insert(Relationships::with_affinity(rival, -90.0));
        app.update();
        // The corpse is despawned by the schedule, yet the will fired.
        assert!(app.world().get::<Pop>(dead_pop).is_none());
        let ledger = app.world().resource::<WillLedger>();
        assert_eq!(ledger.wills_executed, 1, "will must execute before despawn");
        assert_eq!(ledger.items_bequeathed, 1);
        assert!(app.world().get::<WillGrudge>(rival).is_some());
        let pet_inv = app.world().get::<Inventory>(pet).expect("pet inherits");
        assert_eq!(pet_inv.items.len(), 1);
    }

    #[test]
    fn test_ip_guard_original_names_only() {
        // Concept-only: the will's public strings are this game's own
        // words — no lifted names, characters, or franchise terms.
        let banned = [
            "hitchhiker", "arthur dent", "skywalker", "hogwarts", "gandalf",
            "dune", "arrakis", " lightsaber", "middle-earth", "winterfell",
        ];
        let mut public_strings = vec![
            SNUB_LABEL.to_string(),
            HONOURED_LABEL.to_string(),
            OVERRIDE_LABEL.to_string(),
            WillBeneficiary::EstateEscrow.label(),
        ];
        for condition in WillCondition::ALL {
            public_strings.push(condition.label().to_string());
        }
        for text in &public_strings {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term.trim()), "public string {text:?} lifts {term:?}");
            }
        }
    }
}
