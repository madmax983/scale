//! Spec 474: Inherited Grudges — vendettas that outlive both parties.
//!
//! Grounding audit (adaptations from the spec sketch, documented per
//! the task brief):
//! * The spec's `Vendettas { targets: Vec<Entity> }` already exists in
//!   this codebase as [`GrudgeList`]/[`Grudge`] (with intensity and a
//!   free-text origin reason). Spec 474 is built ON that component —
//!   [`Vendettas`] is a type alias, not a parallel component.
//! * The spec's mock `ChildBornEvent { parent, child }` does not exist.
//!   The REAL birth paths are [`PopBorn`](crate::layer1::pop::PopBorn)
//!   (clone vat / spawn sources; parentage read through the real
//!   [`Lineage`] component, exactly as the pre-existing
//!   `inherit_grudges_on_birth_system` does) and
//!   [`ReproductionEvent`](crate::layer1::pop::ReproductionEvent)
//!   (`{ parent_a, parent_b, child }`, the breeding event
//!   `inherit_spite_system` already consumes). Vendettas inherit
//!   across BOTH paths, plus on death via the pre-existing
//!   `transfer_grudges_on_death_system`.
//! * What was missing and is new here: vendetta CREATION from a severe
//!   wrong ([`SevereWrongEvent`] — unjust imprisonment / starvation
//!   neglect, attributed to a specific perpetrator pop), DESCENDANT
//!   targeting (a grudge covers the transgressor's descendants, walked
//!   through [`Lineage`] chains), SABOTAGE of a shared workplace
//!   through the real [`Structure`](crate::layer1::architecture::Structure)
//!   damage pipeline (the same HP pool `sabotage_action_system`
//!   drains), and the REFACTOR-phase resolution: blood money
//!   ([`PayBloodMoneyEvent`]) paid from the real
//!   [`ColonyResources`](crate::layer1::economy::ColonyResources)
//!   credit ledger settles a vendetta.
//! * Work refusal hooks the real work-assignment component
//!   ([`AssignedTo`](crate::layer1::actions::AssignedTo)): a holder
//!   assigned to the same workplace as a covered target is
//!   unassigned — no parallel fake job system.
//!
//! Organic perpetrator attribution note: imprisonment in the live sim
//! is a status ([`Inmate`](crate::layer1::law::justice::Inmate)) with
//! no single warden entity, and starvation is a needs state, so the
//! canonical seam is [`SevereWrongEvent`] itself — any system (or the
//! headless `vendetta wrong` debug command) that knows the
//! perpetrator sends it. No fake auto-attribution is invented.

use bevy_ecs::prelude::*;

/// Spec-name alias for the pre-existing grudge ledger component.
pub type Vendettas = GrudgeList;

#[derive(Component, Debug, Clone)]
pub struct Grudge {
    pub target_entity: Entity,
    pub intensity: f32,
    pub origin_reason: String,
}

#[derive(Component, Clone, Default)]
pub struct GrudgeList(pub Vec<Grudge>);

#[derive(Component)]
pub struct Lineage {
    pub parent_entity: Option<Entity>,
}

/// Why a vendetta was born (Spec 474: the severe wrongs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WrongReason {
    /// Locked up without just cause, at a specific pop's hand/order.
    UnjustImprisonment,
    /// Left to starve while a specific pop controlled the food.
    StarvationNeglect,
}

impl WrongReason {
    /// Grudge intensity a fresh wrong of this kind creates.
    #[must_use]
    pub const fn intensity(self) -> f32 {
        match self {
            Self::UnjustImprisonment => 80.0,
            Self::StarvationNeglect => 60.0,
        }
    }

    /// Original, IP-clean label stored as the grudge's origin reason.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::UnjustImprisonment => "Unjust imprisonment",
            Self::StarvationNeglect => "Starvation neglect",
        }
    }
}

/// A severe wrong suffered by `victim` at `perpetrator`'s hand.
/// Sending this is how a vendetta is born (Spec 474 RED test 1).
#[derive(Event, Debug, Clone)]
pub struct SevereWrongEvent {
    pub victim: Entity,
    pub perpetrator: Entity,
    pub reason: WrongReason,
}

/// Blood money (Spec 474 REFACTOR resolution): pay `credits` from the
/// colony ledger to settle `holder`'s vendetta against `target`.
/// Settles only when the payment at least matches the grudge's
/// intensity (the price of the wrong) and the ledger can cover it.
#[derive(Event, Debug, Clone)]
pub struct PayBloodMoneyEvent {
    pub holder: Entity,
    pub target: Entity,
    pub credits: f32,
}

/// Lifetime vendetta ledger for STATS / the headless panel.
#[derive(Resource, Debug, Default)]
pub struct VendettaState {
    pub wrongs_suffered: u32,
    pub work_refusals: u32,
    pub sabotages: u32,
    pub settled: u32,
}

/// Intensity at or above which a holder escalates from refusal to
/// sabotage of the shared workplace.
pub const VENDETTA_SABOTAGE_THRESHOLD: f32 = 50.0;
/// Structure HP drained per vendetta sabotage (matches
/// `sabotage_action_system`'s 10 HP per strike).
pub const VENDETTA_SABOTAGE_DAMAGE: f32 = 10.0;
/// Chronicle text for a vendetta's birth (original wording only).
pub const VENDETTA_CHRONICLE_TEXT: &str =
    "A wrong is remembered: a vendetta takes root, and the telling of it will outlive them both.";
/// Chronicle text for the first vendetta sabotage.
pub const VENDETTA_SABOTAGE_TEXT: &str =
    "Old scores, new damage: a workplace suffers for a wrong done to a parent.";

fn upsert_vendetta(list: &mut GrudgeList, target: Entity, intensity: f32, reason: &str) {
    for grudge in &mut list.0 {
        if grudge.target_entity == target {
            grudge.intensity += intensity;
            return;
        }
    }
    list.0.push(Grudge {
        target_entity: target,
        intensity,
        origin_reason: reason.to_string(),
    });
}

/// Vendetta creation: a severe wrong gives the victim a [`GrudgeList`]
/// entry against the perpetrator (inserting the component if needed).
pub fn handle_severe_wrongs_system(
    mut commands: Commands,
    mut events: EventReader<SevereWrongEvent>,
    mut query: Query<&mut GrudgeList>,
    state: Option<ResMut<VendettaState>>,
    mut chronicle: EventWriter<crate::layer1::chronicle::AddChronicleEvent>,
) {
    let mut state = state;
    // Pending inserts, so two wrongs against one component-less victim
    // in one tick merge instead of overwriting (grievance-bridge pattern).
    let mut pending: std::collections::HashMap<Entity, GrudgeList> = std::collections::HashMap::new();
    for event in events.read() {
        if let Some(state) = state.as_deref_mut() {
            state.wrongs_suffered += 1;
        }
        chronicle.send(crate::layer1::chronicle::AddChronicleEvent {
            text: VENDETTA_CHRONICLE_TEXT.to_string(),
            importance: crate::layer1::chronicle::EventImportance::Major,
        });
        if let Ok(mut list) = query.get_mut(event.victim) {
            upsert_vendetta(
                &mut list,
                event.perpetrator,
                event.reason.intensity(),
                event.reason.label(),
            );
        } else {
            let list = pending.entry(event.victim).or_default();
            upsert_vendetta(
                list,
                event.perpetrator,
                event.reason.intensity(),
                event.reason.label(),
            );
        }
    }
    for (entity, list) in pending {
        commands.entity(entity).insert(list);
    }
}

/// Whether `candidate` is `ancestor`'s descendant, walked through the
/// real [`Lineage`] parent chain (bounded; cycles fail closed).
#[must_use]
pub fn is_descendant_of(
    candidate: Entity,
    ancestor: Entity,
    lineage_of: &std::collections::HashMap<Entity, Option<Entity>>,
) -> bool {
    let mut current = candidate;
    for _ in 0..32 {
        match lineage_of.get(&current).copied().flatten() {
            Some(parent) if parent == ancestor => return true,
            Some(parent) => current = parent,
            None => return false,
        }
    }
    false
}

/// Whether any grudge in `list` covers `candidate`: the candidate IS
/// the original transgressor or descends from them.
#[must_use]
pub fn grudge_covers(
    list: &GrudgeList,
    candidate: Entity,
    lineage_of: &std::collections::HashMap<Entity, Option<Entity>>,
) -> bool {
    list.0.iter().any(|grudge| {
        grudge.target_entity == candidate || is_descendant_of(candidate, grudge.target_entity, lineage_of)
    })
}

fn lineage_map(
    query: &Query<(Entity, Option<&Lineage>)>,
) -> std::collections::HashMap<Entity, Option<Entity>> {
    query
        .iter()
        .map(|(entity, lineage)| (entity, lineage.and_then(|l| l.parent_entity)))
        .collect()
}

#[allow(clippy::type_complexity)]
pub fn inherit_grudges_on_birth_system(
    mut commands: Commands,
    mut events: EventReader<crate::layer1::pop::PopBorn>,
    mut queries: ParamSet<(Query<&Lineage>, Query<&GrudgeList>)>,
) {
    // Collect first (parent grudges + child's existing grudges), then
    // insert the merged list — a newborn from PopBundle has NO
    // GrudgeList yet, so the old get_mut-only path silently dropped
    // inheritance for exactly the pops the spec cares about.
    let mut merges: Vec<(Entity, GrudgeList)> = Vec::new();
    for event in events.read() {
        let parent = queries
            .p0()
            .get(event.entity)
            .ok()
            .and_then(|lineage| lineage.parent_entity);
        let Some(parent) = parent else { continue };
        let parent_grudges = match queries.p1().get(parent) {
            Ok(g) => g.0.clone(),
            Err(_) => continue,
        };
        if parent_grudges.is_empty() {
            continue;
        }
        let mut merged = queries
            .p1()
            .get(event.entity)
            .map(|g| g.0.clone())
            .unwrap_or_default();
        for grudge in parent_grudges {
            if !merged.iter().any(|g| g.target_entity == grudge.target_entity) {
                merged.push(grudge);
            }
        }
        merges.push((event.entity, GrudgeList(merged)));
    }
    for (child, list) in merges {
        commands.entity(child).insert(list);
    }
}

/// Inheritance, breeding path: a [`ReproductionEvent`] child inherits
/// the vendettas of either parent (Spec 474's mock `ChildBornEvent`,
/// adapted to the real breeding event).
pub fn inherit_vendettas_repro_system(
    mut commands: Commands,
    mut events: EventReader<crate::layer1::pop::ReproductionEvent>,
    query: Query<&GrudgeList>,
) {
    for event in events.read() {
        let mut merged = query
            .get(event.child)
            .map(|g| g.0.clone())
            .unwrap_or_default();
        let before = merged.len();
        for parent in [event.parent_a, event.parent_b] {
            if let Ok(parent_grudges) = query.get(parent) {
                for grudge in &parent_grudges.0 {
                    if !merged.iter().any(|g| g.target_entity == grudge.target_entity) {
                        merged.push(grudge.clone());
                    }
                }
            }
        }
        if merged.len() > before {
            commands.entity(event.child).insert(GrudgeList(merged));
        }
    }
}

/// Work refusal (descendant-aware): a holder assigned to the same
/// workplace as a pop their vendetta covers — the transgressor OR any
/// descendant of the transgressor — is unassigned.
#[allow(clippy::type_complexity)]
pub fn prevent_grudge_work_system(
    mut commands: Commands,
    holders: Query<(Entity, &GrudgeList, &crate::layer1::actions::AssignedTo)>,
    pops: Query<(
        Entity,
        &crate::layer1::actions::AssignedTo,
        Option<&Lineage>,
    )>,
    lineage_query: Query<(Entity, Option<&Lineage>)>,
    state: Option<ResMut<VendettaState>>,
) {
    let lineage_of = lineage_map(&lineage_query);
    let mut state = state;
    for (entity, grudges, assigned_to) in holders.iter() {
        if grudges.0.is_empty() {
            continue;
        }
        let shares_with_target = pops.iter().any(|(other, other_assigned, _)| {
            other != entity
                && other_assigned.entity == assigned_to.entity
                && grudge_covers(grudges, other, &lineage_of)
        });
        if shares_with_target {
            commands
                .entity(entity)
                .remove::<crate::layer1::actions::AssignedTo>();
            if let Some(state) = state.as_deref_mut() {
                state.work_refusals += 1;
            }
        }
    }
}

/// Sabotage escalation: a holder whose vendetta is intense
/// (>= [`VENDETTA_SABOTAGE_THRESHOLD`]) and who shares a workplace
/// with a covered target damages that workplace's real
/// [`Structure`](crate::layer1::architecture::Structure) HP (the pool
/// `sabotage_action_system` drains) and walks off the job. Register
/// BEFORE `prevent_grudge_work_system` so the strike lands before
/// the refusal unassigns the holder.
#[allow(clippy::type_complexity)]
pub fn vendetta_sabotage_system(
    mut commands: Commands,
    holders: Query<(Entity, &GrudgeList, &crate::layer1::actions::AssignedTo)>,
    pops: Query<(
        Entity,
        &crate::layer1::actions::AssignedTo,
        Option<&Lineage>,
    )>,
    lineage_query: Query<(Entity, Option<&Lineage>)>,
    mut structures: Query<&mut crate::layer1::architecture::Structure>,
    state: Option<ResMut<VendettaState>>,
    mut chronicle: EventWriter<crate::layer1::chronicle::AddChronicleEvent>,
) {
    let lineage_of = lineage_map(&lineage_query);
    let mut state = state;
    for (entity, grudges, assigned_to) in holders.iter() {
        let intense = grudges
            .0
            .iter()
            .any(|g| g.intensity >= VENDETTA_SABOTAGE_THRESHOLD);
        if !intense {
            continue;
        }
        let shares_with_target = pops.iter().any(|(other, other_assigned, _)| {
            other != entity
                && other_assigned.entity == assigned_to.entity
                && grudge_covers(grudges, other, &lineage_of)
        });
        if !shares_with_target {
            continue;
        }
        if let Ok(mut structure) = structures.get_mut(assigned_to.entity) {
            structure.current_hp = (structure.current_hp - VENDETTA_SABOTAGE_DAMAGE).max(0.0);
            if let Some(state) = state.as_deref_mut() {
                state.sabotages += 1;
            }
            chronicle.send(crate::layer1::chronicle::AddChronicleEvent {
                text: VENDETTA_SABOTAGE_TEXT.to_string(),
                importance: crate::layer1::chronicle::EventImportance::Major,
            });
        }
        commands
            .entity(entity)
            .remove::<crate::layer1::actions::AssignedTo>();
    }
}

/// Blood money: settle a vendetta for credits from the real colony
/// ledger. Fails closed — insufficient payment or funds leaves the
/// vendetta (and the credits) untouched.
pub fn pay_blood_money_system(
    mut events: EventReader<PayBloodMoneyEvent>,
    mut query: Query<&mut GrudgeList>,
    ledger: Option<ResMut<crate::layer1::economy::ColonyResources>>,
    state: Option<ResMut<VendettaState>>,
) {
    let mut ledger = ledger;
    let mut state = state;
    for event in events.read() {
        let Ok(mut list) = query.get_mut(event.holder) else {
            continue;
        };
        let Some(index) = list
            .0
            .iter()
            .position(|g| g.target_entity == event.target)
        else {
            continue;
        };
        let price = list.0[index].intensity;
        if event.credits < price {
            continue;
        }
        let Some(ledger) = ledger.as_deref_mut() else {
            continue;
        };
        if ledger.credits < event.credits {
            continue;
        }
        ledger.credits -= event.credits;
        list.0.remove(index);
        if let Some(state) = state.as_deref_mut() {
            state.settled += 1;
        }
    }
}

#[allow(clippy::type_complexity)]
pub fn transfer_grudges_on_death_system(
    mut events: EventReader<crate::layer1::pop::PopDied>,
    mut queries: ParamSet<(Query<&GrudgeList>, Query<(&Lineage, &mut GrudgeList)>)>,
) {
    for event in events.read() {
        let dead_grudges_clone = if let Ok(dead_grudges) = queries.p0().get(event.entity) {
            dead_grudges.0.clone()
        } else {
            continue;
        };

        if dead_grudges_clone.is_empty() {
            continue;
        }

        let dead_entity = event.entity;
        for (lineage, mut child_grudges) in queries.p1().iter_mut() {
            if lineage.parent_entity == Some(dead_entity) {
                for grudge in &dead_grudges_clone {
                    let mut found = false;
                    for existing_grudge in &mut child_grudges.0 {
                        if existing_grudge.target_entity == grudge.target_entity {
                            existing_grudge.intensity += grudge.intensity * 0.5;
                            found = true;
                            break;
                        }
                    }

                    if !found {
                        let mut inherited_grudge = grudge.clone();
                        inherited_grudge.intensity *= 1.2;
                        child_grudges.0.push(inherited_grudge);
                    }
                }
            }
        }
    }
}

/// Census for STATS / headless: (holders, total vendettas, intense vendettas).
#[must_use]
pub fn vendetta_census(world: &mut World) -> (usize, usize, usize) {
    let mut query = world.query::<&GrudgeList>();
    let mut holders = 0usize;
    let mut total = 0usize;
    let mut intense = 0usize;
    for list in query.iter(world) {
        if list.0.is_empty() {
            continue;
        }
        holders += 1;
        total += list.0.len();
        intense += list
            .0
            .iter()
            .filter(|g| g.intensity >= VENDETTA_SABOTAGE_THRESHOLD)
            .count();
    }
    (holders, total, intense)
}

/// World seam for the headless `vendetta wrong` debug command:
/// record a severe wrong directly (same upsert the event system uses).
pub fn record_severe_wrong(world: &mut World, victim: Entity, perpetrator: Entity, reason: WrongReason) -> bool {
    if world.get::<GrudgeList>(victim).is_none() {
        world.entity_mut(victim).insert(GrudgeList::default());
    }
    if let Some(mut list) = world.get_mut::<GrudgeList>(victim) {
        upsert_vendetta(&mut list, perpetrator, reason.intensity(), reason.label());
        if let Some(mut state) = world.get_resource_mut::<VendettaState>() {
            state.wrongs_suffered += 1;
        }
        true
    } else {
        false
    }
}

/// World seam for the headless `vendetta settle` debug command:
/// settle the first vendetta in the world at its intensity price.
/// Returns the price paid, if any vendetta was settled.
pub fn settle_first_vendetta(world: &mut World) -> Option<f32> {
    let mut query = world.query::<(Entity, &GrudgeList)>();
    let found = query.iter(world).find_map(|(holder, list)| {
        list.0.first().map(|g| (holder, g.target_entity, g.intensity))
    });
    let (holder, target, price) = found?;
    world.resource_mut::<Events<PayBloodMoneyEvent>>().send(PayBloodMoneyEvent {
        holder,
        target,
        credits: price,
    });
    Some(price)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::pop::Pop;
    use crate::layer1::pop::{PopBorn, PopDied};

    #[test]
    fn test_child_inherits_parent_grudges() {
        let mut app = bevy::app::App::new();
        app.add_event::<PopBorn>();
        app.add_systems(bevy::app::Update, inherit_grudges_on_birth_system);

        let target_entity = Entity::from_raw(2);

        let parent = app
            .world_mut()
            .spawn((
                Pop,
                GrudgeList(vec![Grudge {
                    target_entity,
                    intensity: 50.0,
                    origin_reason: "Stole a ration".to_string(),
                }]),
            ))
            .id();

        let child = app
            .world_mut()
            .spawn((
                Pop,
                Lineage {
                    parent_entity: Some(parent),
                },
                GrudgeList(vec![]),
            ))
            .id();

        app.world_mut().send_event(PopBorn {
            entity: child,
            name: "Child".to_string(),
            tick: 0,
            source: "Birth".to_string(),
        });

        app.update();

        let child_grudges = app.world().get::<GrudgeList>(child).unwrap();
        assert_eq!(child_grudges.0.len(), 1);
        assert_eq!(child_grudges.0[0].target_entity, target_entity);
        assert_eq!(child_grudges.0[0].origin_reason, "Stole a ration");
    }

    use crate::layer1::actions::{AssignedTo, AssignmentType};

    #[test]
    fn test_grudge_work_refusal() {
        let mut app = bevy::app::App::new();
        app.add_systems(bevy::app::Update, prevent_grudge_work_system);

        let target = app.world_mut().spawn_empty().id();
        let workplace = app.world_mut().spawn_empty().id();

        app.world_mut().entity_mut(target).insert((
            Pop,
            AssignedTo {
                entity: workplace,
                assignment_type: AssignmentType::FarmWorker,
            },
        ));

        let pop = app
            .world_mut()
            .spawn((
                Pop,
                GrudgeList(vec![Grudge {
                    target_entity: target,
                    intensity: 1.0,
                    origin_reason: "Unknown".to_string(),
                }]),
                AssignedTo {
                    entity: workplace,
                    assignment_type: AssignmentType::FarmWorker,
                },
            ))
            .id();

        app.update();

        assert!(app.world().get::<AssignedTo>(pop).is_none());
    }

    #[test]
    fn test_grudge_transfers_on_death() {
        let mut app = bevy::app::App::new();
        app.add_event::<PopDied>();
        app.add_systems(bevy::app::Update, transfer_grudges_on_death_system);

        let target_entity = Entity::from_raw(2);

        let parent = app
            .world_mut()
            .spawn((
                Pop,
                GrudgeList(vec![Grudge {
                    target_entity,
                    intensity: 80.0,
                    origin_reason: "Killed my kin".to_string(),
                }]),
            ))
            .id();

        let child = app
            .world_mut()
            .spawn((
                Pop,
                Lineage {
                    parent_entity: Some(parent),
                },
                GrudgeList(vec![]),
            ))
            .id();

        app.world_mut().send_event(PopDied {
            entity: parent,
            name: "Parent".to_string(),
            tick: 0,
            reason: "Murder".to_string(),
        });

        app.update();

        let child_grudges = app.world().get::<GrudgeList>(child).unwrap();
        assert_eq!(child_grudges.0.len(), 1);
        assert_eq!(child_grudges.0[0].target_entity, target_entity);
        assert!(child_grudges.0[0].intensity >= 80.0);
    }

    #[test]
    fn test_severe_wrong_creates_vendetta() {
        let mut app = bevy::app::App::new();
        app.add_event::<SevereWrongEvent>();
        app.add_event::<crate::layer1::chronicle::AddChronicleEvent>();
        app.add_systems(bevy::app::Update, handle_severe_wrongs_system);
        let victim = app.world_mut().spawn(Pop).id();
        let perpetrator = app.world_mut().spawn(Pop).id();
        app.world_mut().resource_mut::<Events<SevereWrongEvent>>().send(SevereWrongEvent { victim, perpetrator, reason: WrongReason::UnjustImprisonment });
        app.update();
        let v = app.world().get::<GrudgeList>(victim).expect("vendetta created");
        assert_eq!(v.0.len(), 1);
        assert_eq!(v.0[0].target_entity, perpetrator);
        assert!(v.0[0].intensity >= 50.0);
        assert!(v.0[0].origin_reason.contains("Unjust imprisonment"));
    }

    #[test]
    fn test_vendetta_inherited_via_reproduction() {
        let mut app = bevy::app::App::new();
        app.add_event::<crate::layer1::pop::ReproductionEvent>();
        app.add_systems(bevy::app::Update, inherit_vendettas_repro_system);
        let target = app.world_mut().spawn(Pop).id();
        let parent = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: target, intensity: 60.0, origin_reason: "Starvation neglect".into()}]))).id();
        let other = app.world_mut().spawn(Pop).id();
        let child = app.world_mut().spawn(Pop).id();
        app.world_mut().resource_mut::<Events<crate::layer1::pop::ReproductionEvent>>().send(crate::layer1::pop::ReproductionEvent{parent_a: parent, parent_b: other, child});
        app.update();
        let c = app.world().get::<GrudgeList>(child).expect("child inherits");
        assert_eq!(c.0.len(), 1); assert_eq!(c.0[0].target_entity, target);
    }

    #[test]
    fn test_descendant_of_transgressor_is_refused_work() {
        let mut app = bevy::app::App::new();
        app.add_systems(bevy::app::Update, prevent_grudge_work_system);
        let workplace = app.world_mut().spawn_empty().id();
        let transgressor = app.world_mut().spawn(Pop).id();
        let _grandchild_of_transgressor = app.world_mut().spawn((Pop, Lineage{parent_entity: Some(transgressor)}, AssignedTo{entity: workplace, assignment_type: AssignmentType::FarmWorker})).id();
        let holder = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: transgressor, intensity: 60.0, origin_reason: "Unjust imprisonment".into()}]), AssignedTo{entity: workplace, assignment_type: AssignmentType::FarmWorker})).id();
        app.update();
        assert!(app.world().get::<AssignedTo>(holder).is_none(), "holder refuses to work with transgressor descendant");
    }

    #[test]
    fn test_vendetta_sabotage_damages_shared_workplace() {
        let mut app = bevy::app::App::new();
        app.add_event::<crate::layer1::chronicle::AddChronicleEvent>();
        app.add_systems(bevy::app::Update, vendetta_sabotage_system);
        let workplace = app.world_mut().spawn(crate::layer1::architecture::Structure{current_hp: 50.0, max_hp: 100.0}).id();
        let transgressor = app.world_mut().spawn(Pop).id();
        let _desc = app.world_mut().spawn((Pop, Lineage{parent_entity: Some(transgressor)}, AssignedTo{entity: workplace, assignment_type: AssignmentType::FarmWorker})).id();
        let _holder = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: transgressor, intensity: 80.0, origin_reason: "Unjust imprisonment".into()}]), AssignedTo{entity: workplace, assignment_type: AssignmentType::FarmWorker})).id();
        app.update();
        assert_eq!(app.world().get::<crate::layer1::architecture::Structure>(workplace).unwrap().current_hp, 40.0);
    }

    #[test]
    fn test_blood_money_settles_vendetta() {
        let mut app = bevy::app::App::new();
        app.add_event::<PayBloodMoneyEvent>();
        app.insert_resource(crate::layer1::economy::ColonyResources{ credits: 500.0, ..Default::default() });
        app.add_systems(bevy::app::Update, pay_blood_money_system);
        let target = app.world_mut().spawn(Pop).id();
        let holder = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: target, intensity: 80.0, origin_reason: "Unjust imprisonment".into()}]))).id();
        app.world_mut().resource_mut::<Events<PayBloodMoneyEvent>>().send(PayBloodMoneyEvent{holder, target, credits: 100.0});
        app.update();
        assert!(app.world().get::<GrudgeList>(holder).unwrap().0.is_empty());
    }

    #[test]
    fn test_blood_money_fails_closed_when_underpaid() {
        let mut app = bevy::app::App::new();
        app.add_event::<PayBloodMoneyEvent>();
        app.insert_resource(crate::layer1::economy::ColonyResources{ credits: 500.0, ..Default::default() });
        app.add_systems(bevy::app::Update, pay_blood_money_system);
        let target = app.world_mut().spawn(Pop).id();
        let holder = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: target, intensity: 80.0, origin_reason: "Unjust imprisonment".into()}]))).id();
        app.world_mut().resource_mut::<Events<PayBloodMoneyEvent>>().send(PayBloodMoneyEvent{holder, target, credits: 10.0});
        app.update();
        assert_eq!(app.world().get::<GrudgeList>(holder).unwrap().0.len(), 1);
        assert_eq!(app.world().resource::<crate::layer1::economy::ColonyResources>().credits, 500.0);
    }

    #[test]
    fn test_birth_inheritance_inserts_missing_grudge_list() {
        // A PopBundle newborn has no GrudgeList; inheritance must
        // insert one, not silently drop the vendetta.
        let mut app = bevy::app::App::new();
        app.add_event::<PopBorn>();
        app.add_systems(bevy::app::Update, inherit_grudges_on_birth_system);
        let target = app.world_mut().spawn(Pop).id();
        let parent = app.world_mut().spawn((Pop, GrudgeList(vec![Grudge{target_entity: target, intensity: 70.0, origin_reason: "Starvation neglect".into()}]))).id();
        let child = app.world_mut().spawn((Pop, Lineage{parent_entity: Some(parent)})).id();
        app.world_mut().send_event(PopBorn{entity: child, name: "Newborn".into(), tick: 0, source: "Birth".into()});
        app.update();
        let c = app.world().get::<GrudgeList>(child).expect("inserted by inheritance");
        assert_eq!(c.0.len(), 1);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for s in [WrongReason::UnjustImprisonment.label(), WrongReason::StarvationNeglect.label(), VENDETTA_CHRONICLE_TEXT] {
            for banned in ["Hatfield", "McCoy", "Montague", "Capulet", "Atreides", "Harkonnen", "Romeo", "Juliet"] {
                assert!(!s.contains(banned), "borrowed IP name in: {s}");
            }
        }
    }
}
