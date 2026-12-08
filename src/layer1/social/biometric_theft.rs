//! Spec 470: Biometric Identity Theft.
//!
//! When colony security is low, a criminal pop can lift the biometric
//! signature of a high-status pop and spend it like a key: bypassing a
//! [`BiometricLock`] (Spec 142's access-control seam, extended here with
//! signature locks) and looting a victim's [`PrivateStash`] (Spec 103).
//! Discovery rides the real Justice seam (Spec 072): a security sweep
//! that finds a stolen identity marks the thief [`Wanted`], so wardens
//! can arrest them through the existing arrest pipeline.
//!
//! Real seams reused, not reinvented:
//! * signatures live beside [`crate::layer1::security::BiometricProfile`]
//!   (Spec 244 drift) — a signature is the stable id a profile presents;
//! * locks are checked through [`crate::layer1::access_control::check_access`]
//!   semantics via [`can_bypass_biometric_lock`] / [`check_access_with_identity`];
//! * loot moves through [`PrivateStash::remove`] / [`PrivateStash::add`];
//! * punishment is [`crate::layer1::law::justice::Wanted`].
//!
//! Adaptations from the spec's mock sketches: there is no `Job::Governor`
//! / `Job::ChiefEngineer` or `Trait::Criminal` in the real codebase, and
//! `PopBundle` is not `Default`. High status is therefore a signature's
//! `clearance` (>= [`HIGH_STATUS_CLEARANCE`]: governor / chief-engineer
//! grade), criminality is the new [`Trait::Criminal`] (plus the
//! pre-existing `Pirate` / `Hacker` traits, which also qualify), and
//! tests spawn `(Pop, Traits, BiometricSignature)` directly.
//!
//! Theft is deterministic below the security threshold rather than a
//! per-tick coin flip: the spec's RED tests run the system once and
//! expect a theft at security 0.1 and none at 0.9. The tension the spec
//! wants is preserved by the threshold, the identity's expiry
//! ([`STOLEN_IDENTITY_TTL_TICKS`]), and sweeps: raise security and
//! stolen identities are discovered and their holders marked Wanted.
//!
//! Headless-first: the `biometric` console panel and the
//! `biometric steal|sweep|security <level>|loot` debug commands drive
//! the world-level helpers at the bottom of this module, which share
//! the same logic as the scheduled systems. All names are original;
//! the mechanic is concept-only.

use crate::layer1::access_control::{check_access, AccessControl};
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::law::justice::Wanted;
use crate::layer1::pop::Pop;
use crate::layer1::private_stash::PrivateStash;
use crate::layer1::resources::ResourceType;
use crate::layer1::traits::{Trait, Traits};
use crate::shared::time::SimulationTime;
use bevy_ecs::prelude::*;

/// Security level at or above which biometric theft cannot happen.
pub const THEFT_SECURITY_THRESHOLD: f32 = 0.5;
/// Security level at or above which sweeps discover stolen identities.
pub const SWEEP_SECURITY_THRESHOLD: f32 = 0.7;
/// Clearance at or above which a signature counts as high-status.
pub const HIGH_STATUS_CLEARANCE: u8 = 2;
/// Ticks a stolen identity stays usable before signatures are cycled.
pub const STOLEN_IDENTITY_TTL_TICKS: u64 = 500;
/// Wanted severity applied when a stolen identity is discovered.
pub const DISCOVERY_WANTED_SEVERITY: f32 = 0.8;

/// A pop's biometric signature: the stable id their
/// [`crate::layer1::security::BiometricProfile`] presents to locks.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct BiometricSignature {
    /// Stable signature id (e.g. `"sig-alpha"`).
    pub id: String,
    /// Clearance grade; >= [`HIGH_STATUS_CLEARANCE`] is high-status.
    pub clearance: u8,
}

impl BiometricSignature {
    /// Creates a signature with the given id and clearance.
    pub fn new(id: impl Into<String>, clearance: u8) -> Self {
        Self { id: id.into(), clearance }
    }
    /// True for governor / chief-engineer grade signatures.
    #[must_use]
    pub fn is_high_status(&self) -> bool {
        self.clearance >= HIGH_STATUS_CLEARANCE
    }
}

/// Colony-wide security posture (0.0 = none, 1.0 = total surveillance).
#[derive(Resource, Debug, Clone, Copy)]
pub struct ColonySecurity {
    /// Security level, clamped to 0.0..=1.0 by construction helpers.
    pub level: f32,
}

impl Default for ColonySecurity {
    fn default() -> Self {
        Self { level: 0.35 }
    }
}

impl ColonySecurity {
    /// Creates a security posture, clamping the level into range.
    pub fn new(level: f32) -> Self {
        Self { level: level.clamp(0.0, 1.0) }
    }
}

/// A biometric signature lifted from `target`, held by a criminal pop.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct StolenIdentity {
    /// The victim pop whose signature was stolen.
    pub target: Entity,
    /// The stolen signature id.
    pub signature: String,
    /// Tick at which the signature is cycled and this copy dies.
    pub expires_tick: u64,
    /// Vault/stash entities already looted with this identity.
    pub looted: Vec<Entity>,
}

/// A signature lock on a door, vault, or stash entity (Spec 142 seam).
#[derive(Component, Debug, Clone, Default)]
pub struct BiometricLock {
    /// Signature ids allowed through this lock.
    pub allowed_signatures: Vec<String>,
}

impl BiometricLock {
    /// Creates a lock admitting the given signature ids.
    pub fn new(allowed_signatures: Vec<String>) -> Self {
        Self { allowed_signatures }
    }
    /// True when `signature` is on this lock's allow list.
    #[must_use]
    pub fn admits(&self, signature: &str) -> bool {
        self.allowed_signatures.iter().any(|s| s == signature)
    }
}

/// Fired when a stolen identity is used against a locked target.
#[derive(Event, Debug, Clone, PartialEq, Eq)]
pub struct TheftEvent {
    /// The criminal pop using the stolen identity.
    pub thief: Entity,
    /// The locked entity that was accessed.
    pub target: Entity,
    /// The signature that was presented.
    pub signature: String,
}

/// Running ledger of identity-theft business, for headless STATS.
#[derive(Resource, Debug, Clone, Default)]
pub struct IdentityTheftLedger {
    /// Signatures stolen.
    pub thefts: u32,
    /// Locked targets accessed with a stolen identity.
    pub accesses: u32,
    /// Stolen identities discovered by security sweeps.
    pub discoveries: u32,
    /// Stolen identities that expired unused / cycled out.
    pub expiries: u32,
    /// Total resources looted through stolen identities.
    pub looted_total: f32,
}

/// True when a pop counts as a criminal for identity theft: the new
/// `Criminal` trait, or the pre-existing `Pirate` / `Hacker` traits.
#[must_use]
pub fn is_criminal(traits: &Traits) -> bool {
    traits.has(Trait::Criminal) || traits.has(Trait::Pirate) || traits.has(Trait::Hacker)
}

/// True when `pop` may pass `lock` only because of a stolen identity.
#[must_use]
pub fn can_bypass_biometric_lock(world: &World, pop: Entity, lock_entity: Entity) -> bool {
    let Some(lock) = world.get::<BiometricLock>(lock_entity) else {
        return false;
    };
    // The pop's own signature passing is legitimate access, not bypass.
    if let Some(own) = world.get::<BiometricSignature>(pop) {
        if lock.admits(&own.id) {
            return false;
        }
    }
    world
        .get::<StolenIdentity>(pop)
        .is_some_and(|stolen| lock.admits(&stolen.signature))
}

/// Access check extending Spec 142's [`check_access`]: a pop whose own
/// access fails passes a signature-locked target when they hold a
/// stolen identity the lock admits.
#[must_use]
pub fn check_access_with_identity(world: &World, target: Entity, pop: Entity) -> bool {
    if world.get::<AccessControl>(target).is_some() && check_access(world, target, pop) {
        return true;
    }
    if world.get::<BiometricLock>(target).is_some() {
        if let Some(own) = world.get::<BiometricSignature>(pop) {
            if world.get::<BiometricLock>(target).is_some_and(|l| l.admits(&own.id)) {
                return true;
            }
        }
        return can_bypass_biometric_lock(world, pop, target);
    }
    check_access(world, target, pop)
}

fn current_tick(world: &World) -> u64 {
    world.get_resource::<SimulationTime>().map_or(0, |t| t.tick)
}

/// Steals the best high-status signature for one criminal, if any.
/// Returns the victim entity on success.
fn steal_for(world: &mut World, criminal: Entity, tick: u64) -> Option<Entity> {
    let mut victims: Vec<(Entity, BiometricSignature)> = Vec::new();
    {
        let mut q = world.query::<(Entity, &BiometricSignature)>();
        for (e, sig) in q.iter(world) {
            if e != criminal && sig.is_high_status() {
                victims.push((e, sig.clone()));
            }
        }
    }
    victims.sort_by_key(|(_, sig)| std::cmp::Reverse(sig.clearance));
    let (victim, sig) = victims.into_iter().next()?;
    world.entity_mut(criminal).insert(StolenIdentity {
        target: victim,
        signature: sig.id,
        expires_tick: tick + STOLEN_IDENTITY_TTL_TICKS,
        looted: Vec::new(),
    });
    if let Some(mut ledger) = world.get_resource_mut::<IdentityTheftLedger>() {
        ledger.thefts += 1;
    }
    Some(victim)
}

/// World helper: run one theft pass at the world's current security.
/// Returns how many signatures were stolen. Used by headless + tests.
pub fn run_biometric_theft(world: &mut World) -> usize {
    world.init_resource::<ColonySecurity>();
    world.init_resource::<IdentityTheftLedger>();
    if world.resource::<ColonySecurity>().level >= THEFT_SECURITY_THRESHOLD {
        return 0;
    }
    let tick = current_tick(world);
    let mut criminals: Vec<Entity> = Vec::new();
    {
        let mut q = world.query_filtered::<(Entity, &Traits), (With<Pop>, Without<StolenIdentity>)>();
        for (e, traits) in q.iter(world) {
            if is_criminal(traits) {
                criminals.push(e);
            }
        }
    }
    let mut stolen = 0;
    for criminal in criminals {
        if steal_for(world, criminal, tick).is_some() {
            stolen += 1;
        }
    }
    stolen
}

/// Theft system (scheduled form of [`run_biometric_theft`]).
pub fn biometric_theft_system(world: &mut World) {
    let _ = run_biometric_theft(world);
}

/// Uses every held stolen identity against every unlooted lock it
/// admits: fires a [`TheftEvent`], loots that target's [`PrivateStash`]
/// (Spec 103) into the thief's own stash, and records the access.
/// Returns how many accesses happened. Used by headless + tests.
pub fn run_unauthorized_access(world: &mut World) -> usize {
    world.init_resource::<IdentityTheftLedger>();
    world.init_resource::<Events<TheftEvent>>();
    let mut pairs: Vec<(Entity, Entity, String)> = Vec::new();
    {
        let mut q = world.query::<(Entity, &StolenIdentity)>();
        let held: Vec<(Entity, StolenIdentity)> = q.iter(world).map(|(e, s)| (e, s.clone())).collect();
        let mut locks = world.query::<(Entity, &BiometricLock)>();
        let lock_list: Vec<(Entity, BiometricLock)> =
            locks.iter(world).map(|(e, l)| (e, l.clone())).collect();
        for (thief, stolen) in held {
            for (target, lock) in &lock_list {
                if lock.admits(&stolen.signature) && !stolen.looted.contains(target) {
                    pairs.push((thief, *target, stolen.signature.clone()));
                }
            }
        }
    }
    let mut accesses = 0;
    for (thief, target, signature) in pairs {
        // Loot the target's stash (standalone stash entity or one
        // carried on the target entity) into the thief's stash.
        let loot = world.get_mut::<PrivateStash>(target).map(|mut s| s.take_all());
        if let Some(loot) = loot {
            let total: f32 = loot.values().sum();
            if total > 0.0 {
                let mut thief_stash = world
                    .get::<PrivateStash>(thief)
                    .cloned()
                    .unwrap_or_default();
                for (res, amt) in loot {
                    thief_stash.add(res, amt);
                }
                world.entity_mut(thief).insert(thief_stash);
                if let Some(mut ledger) = world.get_resource_mut::<IdentityTheftLedger>() {
                    ledger.looted_total += total;
                }
            }
        }
        if let Some(mut stolen) = world.get_mut::<StolenIdentity>(thief) {
            stolen.looted.push(target);
        }
        world.resource_mut::<Events<TheftEvent>>().send(TheftEvent {
            thief,
            target,
            signature,
        });
        if let Some(mut ledger) = world.get_resource_mut::<IdentityTheftLedger>() {
            ledger.accesses += 1;
        }
        accesses += 1;
    }
    accesses
}

/// Access system (scheduled form of [`run_unauthorized_access`]).
pub fn unauthorized_access_system(world: &mut World) {
    let _ = run_unauthorized_access(world);
}

/// Security sweep: at high security, every stolen identity is
/// discovered — removed, ledgered, chronicled, and its holder marked
/// [`Wanted`] for the Justice system. Returns discoveries made.
pub fn run_security_sweep(world: &mut World) -> usize {
    world.init_resource::<ColonySecurity>();
    world.init_resource::<IdentityTheftLedger>();
    if world.resource::<ColonySecurity>().level < SWEEP_SECURITY_THRESHOLD {
        return 0;
    }
    let mut holders: Vec<Entity> = Vec::new();
    {
        let mut q = world.query_filtered::<Entity, With<StolenIdentity>>();
        holders.extend(q.iter(world));
    }
    let mut found = 0;
    for holder in holders {
        world.entity_mut(holder).remove::<StolenIdentity>();
        world.entity_mut(holder).insert(Wanted { severity: DISCOVERY_WANTED_SEVERITY });
        if let Some(mut ledger) = world.get_resource_mut::<IdentityTheftLedger>() {
            ledger.discoveries += 1;
        }
        found += 1;
    }
    if found > 0 {
        world.init_resource::<Events<AddChronicleEvent>>();
        world.resource_mut::<Events<AddChronicleEvent>>().send(AddChronicleEvent {
            text: format!(
                "A security sweep uncovered {found} stolen biometric signature(s). The holders are wanted — the witch hunt begins."
            ),
            importance: EventImportance::Major,
        });
    }
    found
}

/// Sweep system (scheduled form of [`run_security_sweep`]).
pub fn security_sweep_system(world: &mut World) {
    let _ = run_security_sweep(world);
}

/// Expires stolen identities whose signatures have been cycled.
pub fn stolen_identity_expiry_system(world: &mut World) {
    let tick = current_tick(world);
    let mut expired: Vec<Entity> = Vec::new();
    {
        let mut q = world.query::<(Entity, &StolenIdentity)>();
        for (e, s) in q.iter(world) {
            if tick >= s.expires_tick {
                expired.push(e);
            }
        }
    }
    for e in expired {
        world.entity_mut(e).remove::<StolenIdentity>();
        if let Some(mut ledger) = world.get_resource_mut::<IdentityTheftLedger>() {
            ledger.expiries += 1;
        }
    }
}

/// Ensures the headless demo cast exists: one high-status signature on
/// one pop and one criminal pop. Returns (victim, criminal) if present.
pub fn ensure_biometric_demo(world: &mut World) -> Option<(Entity, Entity)> {
    world.init_resource::<ColonySecurity>();
    world.init_resource::<IdentityTheftLedger>();
    let mut pops: Vec<Entity> = Vec::new();
    {
        let mut q = world.query_filtered::<Entity, With<Pop>>();
        pops.extend(q.iter(world));
    }
    if pops.len() < 2 {
        return None;
    }
    let victim = pops[0];
    if world.get::<BiometricSignature>(victim).is_none() {
        world.entity_mut(victim).insert(BiometricSignature::new("sig-alpha", HIGH_STATUS_CLEARANCE + 1));
    }
    // Criminal: first pop (after the victim) without a signature.
    let criminal = *pops.iter().find(|e| **e != victim)?;
    let needs_trait = world.get::<Traits>(criminal).is_none_or(|t| !is_criminal(t));
    if needs_trait {
        let mut traits = world.get::<Traits>(criminal).cloned().unwrap_or_default();
        traits.add(Trait::Criminal);
        world.entity_mut(criminal).insert(traits);
    }
    // A locked vault stash for the demo, admitted by the victim's sig.
    let has_lock = {
        let mut q = world.query::<&BiometricLock>();
        q.iter(world).next().is_some()
    };
    if !has_lock {
        let mut stash = PrivateStash::default();
        stash.add(ResourceType::Metal, 3.0);
        world.spawn((BiometricLock::new(vec!["sig-alpha".to_string()]), stash));
    }
    Some((victim, criminal))
}

/// STATS census: (held stolen identities, thefts, accesses, discoveries).
pub fn biometric_stats(world: &mut World) -> (usize, u32, u32, u32) {
    world.init_resource::<IdentityTheftLedger>();
    let held = {
        let mut q = world.query::<&StolenIdentity>();
        q.iter(world).count()
    };
    let ledger = world.resource::<IdentityTheftLedger>();
    (held, ledger.thefts, ledger.accesses, ledger.discoveries)
}

/// One-line status for the headless `biometric` panel.
pub fn biometric_status_label(world: &mut World) -> String {
    world.init_resource::<ColonySecurity>();
    let level = world.resource::<ColonySecurity>().level;
    let (held, thefts, accesses, discoveries) = biometric_stats(world);
    format!(
        "Biometric identity theft: security={level:.2} held_stolen={held} thefts={thefts} accesses={accesses} discoveries={discoveries}. Low security (<{THEFT_SECURITY_THRESHOLD:.2}) lets criminals lift high-status signatures; sweeps at >={SWEEP_SECURITY_THRESHOLD:.2} discover them and mark holders Wanted."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::resources::ResourceType as RT;

    fn traits_with(t: Trait) -> Traits {
        let mut traits = Traits::default();
        traits.add(t);
        traits
    }

    fn world_with_security(level: f32) -> World {
        let mut world = World::new();
        world.insert_resource(ColonySecurity::new(level));
        world.init_resource::<IdentityTheftLedger>();
        world.init_resource::<Events<TheftEvent>>();
        world
    }

    #[test]
    fn test_criminal_steals_biometric_signature() {
        let mut world = world_with_security(0.1);
        let victim = world
            .spawn((Pop, BiometricSignature::new("governor_sig", 3)))
            .id();
        let criminal = world.spawn((Pop, traits_with(Trait::Criminal))).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(biometric_theft_system);
        schedule.run(&mut world);
        let stolen = world.get::<StolenIdentity>(criminal).expect("criminal should hold a stolen identity");
        assert_eq!(stolen.target, victim);
        assert_eq!(stolen.signature, "governor_sig");
    }

    #[test]
    fn test_high_security_prevents_theft() {
        let mut world = world_with_security(0.9);
        world.spawn((Pop, BiometricSignature::new("engineer_sig", 3)));
        let criminal = world.spawn((Pop, traits_with(Trait::Criminal))).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(biometric_theft_system);
        schedule.run(&mut world);
        assert!(world.get::<StolenIdentity>(criminal).is_none());
    }

    #[test]
    fn test_low_status_signature_not_stolen() {
        let mut world = world_with_security(0.1);
        world.spawn((Pop, BiometricSignature::new("janitor_sig", 0)));
        let criminal = world.spawn((Pop, traits_with(Trait::Criminal))).id();
        assert_eq!(run_biometric_theft(&mut world), 0);
        assert!(world.get::<StolenIdentity>(criminal).is_none());
    }

    #[test]
    fn test_pirate_and_hacker_also_qualify_but_civilian_does_not() {
        for t in [Trait::Pirate, Trait::Hacker] {
            let mut world = world_with_security(0.1);
            world.spawn((Pop, BiometricSignature::new("vip_sig", 2)));
            let actor = world.spawn((Pop, traits_with(t))).id();
            assert_eq!(run_biometric_theft(&mut world), 1, "{t:?} should steal");
            assert!(world.get::<StolenIdentity>(actor).is_some());
        }
        let mut world = world_with_security(0.1);
        world.spawn((Pop, BiometricSignature::new("vip_sig", 2)));
        let civilian = world.spawn((Pop, Traits::default())).id();
        assert_eq!(run_biometric_theft(&mut world), 0);
        assert!(world.get::<StolenIdentity>(civilian).is_none());
    }

    #[test]
    fn test_criminal_accesses_restricted_resource() {
        let mut world = world_with_security(0.1);
        let victim = world.spawn((Pop, BiometricSignature::new("vip_sig", 3))).id();
        let criminal = world
            .spawn((
                Pop,
                traits_with(Trait::Criminal),
                StolenIdentity {
                    target: victim,
                    signature: "vip_sig".to_string(),
                    expires_tick: u64::MAX,
                    looted: Vec::new(),
                },
            ))
            .id();
        let mut stash = PrivateStash::default();
        stash.add(RT::Metal, 4.0);
        let vault = world
            .spawn((BiometricLock::new(vec!["vip_sig".to_string()]), stash))
            .id();
        let mut schedule = Schedule::default();
        schedule.add_systems(unauthorized_access_system);
        schedule.run(&mut world);
        // TheftEvent fired for thief -> vault.
        let events = world.resource::<Events<TheftEvent>>();
        let mut reader = events.get_reader();
        let fired: Vec<&TheftEvent> = reader.read(events).collect();
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].thief, criminal);
        assert_eq!(fired[0].target, vault);
        // Loot moved from the vault stash to the thief's stash.
        assert!(world.get::<PrivateStash>(vault).unwrap().is_empty());
        assert_eq!(world.get::<PrivateStash>(criminal).unwrap().get(RT::Metal), 4.0);
        // Second pass does not re-loot the same vault.
        assert_eq!(run_unauthorized_access(&mut world), 0);
    }

    #[test]
    fn test_bypass_requires_stolen_signature() {
        let mut world = World::new();
        let victim = world.spawn((Pop, BiometricSignature::new("vip_sig", 3))).id();
        let door = world.spawn(BiometricLock::new(vec!["vip_sig".to_string()])).id();
        let holder = world
            .spawn((
                Pop,
                StolenIdentity {
                    target: victim,
                    signature: "vip_sig".to_string(),
                    expires_tick: u64::MAX,
                    looted: Vec::new(),
                },
            ))
            .id();
        let stranger = world.spawn(Pop).id();
        assert!(can_bypass_biometric_lock(&world, holder, door));
        assert!(check_access_with_identity(&world, door, holder));
        assert!(!can_bypass_biometric_lock(&world, stranger, door));
        assert!(!check_access_with_identity(&world, door, stranger));
        // The victim's own access is legitimate, not a bypass.
        assert!(!can_bypass_biometric_lock(&world, victim, door));
        assert!(check_access_with_identity(&world, door, victim));
    }

    #[test]
    fn test_sweep_discovers_and_marks_wanted() {
        let mut world = world_with_security(0.9);
        let victim = world.spawn((Pop, BiometricSignature::new("vip_sig", 3))).id();
        let criminal = world
            .spawn((
                Pop,
                StolenIdentity {
                    target: victim,
                    signature: "vip_sig".to_string(),
                    expires_tick: u64::MAX,
                    looted: Vec::new(),
                },
            ))
            .id();
        assert_eq!(run_security_sweep(&mut world), 1);
        assert!(world.get::<StolenIdentity>(criminal).is_none());
        let wanted = world.get::<Wanted>(criminal).expect("discovered thief should be Wanted (Spec 072)");
        assert!((wanted.severity - DISCOVERY_WANTED_SEVERITY).abs() < f32::EPSILON);
        // Low security: sweeps find nothing.
        world.insert_resource(ColonySecurity::new(0.1));
        world.entity_mut(criminal).insert(StolenIdentity {
            target: victim,
            signature: "vip_sig".to_string(),
            expires_tick: u64::MAX,
            looted: Vec::new(),
        });
        assert_eq!(run_security_sweep(&mut world), 0);
        assert!(world.get::<StolenIdentity>(criminal).is_some());
    }

    #[test]
    fn test_stolen_identity_expires() {
        let mut world = World::new();
        world.insert_resource(SimulationTime {
            tick: 600,
            speed: crate::shared::time::SimSpeed::Normal,
        });
        world.init_resource::<IdentityTheftLedger>();
        let victim = world.spawn(Pop).id();
        let criminal = world
            .spawn((
                Pop,
                StolenIdentity {
                    target: victim,
                    signature: "old_sig".to_string(),
                    expires_tick: 500,
                    looted: Vec::new(),
                },
            ))
            .id();
        let mut schedule = Schedule::default();
        schedule.add_systems(stolen_identity_expiry_system);
        schedule.run(&mut world);
        assert!(world.get::<StolenIdentity>(criminal).is_none());
        assert_eq!(world.resource::<IdentityTheftLedger>().expiries, 1);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        // Concept-only: public labels must stay original, with no
        // distinctive terms lifted from any existing franchise.
        let mut world = world_with_security(0.1);
        let label = biometric_status_label(&mut world).to_lowercase();
        for banned in ["skywalker", "gondor", "weyland", "tyrell", "jedi", "vulcan"] {
            assert!(!label.contains(banned), "banned IP term present: {banned}");
        }
        assert!(label.contains("biometric identity theft"));
    }

    #[test]
    fn test_stats_and_demo_helpers() {
        let mut world = world_with_security(0.1);
        world.spawn(Pop);
        world.spawn(Pop);
        let _ = ensure_biometric_demo(&mut world);
        assert!(run_biometric_theft(&mut world) >= 1);
        let (held, thefts, _, _) = biometric_stats(&mut world);
        assert!(held >= 1 && thefts >= 1);
        assert!(run_unauthorized_access(&mut world) >= 1);
    }
}
