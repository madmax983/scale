//! Spec 476: Jury-Rigged Cybernetics — a scrap-limb fitted in a hurry
//! restores a maimed pop to full work, at a price the scrap chooses.
//!
//! # Grounding audit (spec §8 adaptation pattern)
//!
//! The spec's sketch types were audited against the real codebase first:
//!
//! * `MissingLimb { location: Limb::Leg }` — **MOCK shape.** The real
//!   [`crate::layer1::biology::cybernetics::MissingLimb`] is
//!   `{ severity: f32 }` (0.5 = one limb) in `biology::cybernetics`,
//!   alongside the safe, expensive bionic lane (`Prosthetic`,
//!   `PendingSurgery`, `surgery_system`). This module is the fast,
//!   cheap, dangerous sibling of that lane: fitting is instant, costs
//!   2 Scrap, and never removes `MissingLimb` — the restoration systems
//!   offset its penalty while the scrap-limb is attached.
//! * `Mobility { value }` — **MOCK.** The real mobility seam is
//!   [`crate::layer1::pop::Speed`] `{ base, current, accumulator }`.
//!   Restoration sets `current = base` (full mobility).
//! * `WorkSpeed` — **MOCK as a standalone component.** The real seam is
//!   [`crate::layer1::gastronomy::WorkSpeedBuff`] `{ multiplier,
//!   duration }`, consumed by work execution (the same seam penal labor
//!   and martyrdom use). Restoration pins the multiplier to 1.0 while
//!   the buff is present; the pure helper [`jury_efficiency`] mirrors
//!   `cybernetics::get_efficiency_bonus` with the jury offset applied.
//! * `Stress { value: 90.0 }` — **MOCK.** The real stress proxy is
//!   [`crate::layer1::morale::Morale`] `value` (0.0–1.0, low = stressed).
//!   [`is_stressed`] treats `morale.value <= 0.2` as the spec's
//!   "stress > 80" trigger.
//! * `EnergyReserves { value: 100.0 }` — **MOCK.** The real personal
//!   energy reserve is [`crate::layer1::needs::Needs`] `rest` (0.0–1.0).
//!   `HighEnergyDrain` drains 0.10 rest/tick — the spec's "10+ of 100
//!   per tick", rescaled — versus the ~0.001 baseline needs decay.
//! * `OnFire` — **did not exist.** Fire in the real sim is tile/event
//!   based (`environment::ignition::ExplosionEvent` etc.). This module
//!   defines the pop-level [`OnFire`] marker the spec names, with a
//!   burn system that damages [`crate::layer1::health::Health`] and
//!   self-extinguishes, so insertion cannot loop forever (spec §7).
//! * Side-effect accident (§7 guidance): the combustible trigger sends
//!   a chronicle entry via the real `AddChronicleEvent` event lane and
//!   inserts `OnFire` once (guarded by `Without<OnFire>`), rather than
//!   re-inserting every tick.
//! * `Loud` — wired to the real [`crate::layer1::acoustic::NoiseMap`]:
//!   a clanking scrap-limb adds noise at the pop's tile every tick,
//!   which flows through the existing noise → leisure → morale drain.
//! * Scrap — **REAL** via `ResourceType::Scrap` in `ColonyResources`;
//!   [`fit_jury_rigged`] consumes [`SCRAP_COST`] and fails closed when
//!   the stockpile cannot pay.
//! * Lexicon (§5 REFACTOR): chronicle/log strings say "scrap-limb" and
//!   "welded-flesh" — original in-world terms, concept-only, no
//!   borrowed IP (guard test below).

use crate::layer1::acoustic::NoiseMap;
use crate::layer1::biology::cybernetics::MissingLimb;
use crate::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::economy::resources::{ColonyResources, ResourceType};
use crate::layer1::gastronomy::WorkSpeedBuff;
use crate::layer1::health::Health;
use crate::layer1::map::GridPosition;
use crate::layer1::morale::Morale;
use crate::layer1::needs::Needs;
use crate::layer1::pop::{Pop, Speed};
use bevy_ecs::prelude::*;
use rand::Rng;

/// Scrap consumed to fit one jury-rigged prosthetic.
pub const SCRAP_COST: f32 = 2.0;
/// Rest drained per tick by a `HighEnergyDrain` scrap-limb (spec: 10+
/// of a 100-point reserve per tick, rescaled to the 0.0–1.0 Needs lane).
pub const ENERGY_DRAIN_PER_TICK: f32 = 0.11;
/// Noise added per tick at a `Loud` scrap-limb's tile.
pub const LOUD_NOISE_PER_TICK: f32 = 0.3;
/// Health damage per tick while a pop is [`OnFire`].
pub const BURN_DAMAGE_PER_TICK: f32 = 2.0;
/// Ticks a combustible accident burns before it is beaten out.
pub const BURN_DURATION_TICKS: u32 = 10;
/// Morale at or below this counts as stressed (spec's "stress > 80").
pub const STRESS_MORALE_THRESHOLD: f32 = 0.2;

/// Which limb a jury-rigged prosthetic replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JuryLimb {
    /// Leg replacement: restores mobility.
    Leg,
    /// Arm replacement: restores work speed.
    Arm,
}

/// The dangerous quirk the scrap brought with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SideEffect {
    /// Catches fire under high stress.
    Combustible,
    /// Clanks: adds noise at the pop's tile.
    Loud,
    /// Drains the wearer's rest far faster than baseline.
    HighEnergyDrain,
}

impl SideEffect {
    /// Display label (original strings only).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            SideEffect::Combustible => "combustible",
            SideEffect::Loud => "loud",
            SideEffect::HighEnergyDrain => "high energy drain",
        }
    }

    /// Randomized assignment on fitting (spec §5 REFACTOR), weighted by
    /// scrap kind: oily scrap leans combustible, loose scrap leans loud,
    /// wired scrap leans energy drain. `scrap_kind`: 0 = mixed (uniform),
    /// 1 = oily, 2 = loose, 3 = wired.
    pub fn random_weighted(rng: &mut impl Rng, scrap_kind: u8) -> Self {
        let roll: f32 = rng.gen();
        match scrap_kind {
            1 if roll < 0.6 => SideEffect::Combustible,
            2 if roll < 0.6 => SideEffect::Loud,
            3 if roll < 0.6 => SideEffect::HighEnergyDrain,
            _ => match roll {
                r if r < 1.0 / 3.0 => SideEffect::Combustible,
                r if r < 2.0 / 3.0 => SideEffect::Loud,
                _ => SideEffect::HighEnergyDrain,
            },
        }
    }
}

/// A prosthetic welded together from scrap components and welded-flesh.
/// Restores full mobility / work speed; carries one dangerous quirk.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct JuryRiggedProsthetic {
    /// The limb this scrap-limb replaces.
    pub limb: JuryLimb,
    /// The scrap-chosen side effect.
    pub side_effect: SideEffect,
}

impl JuryRiggedProsthetic {
    /// Fit with a uniformly random side effect.
    pub fn random(limb: JuryLimb, rng: &mut impl Rng) -> Self {
        Self {
            limb,
            side_effect: SideEffect::random_weighted(rng, 0),
        }
    }
}

/// Marker: this pop is on fire (Spec 476). Burns for a fixed duration
/// via [`burn_system`], then is removed — it never loops forever.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnFire {
    /// Ticks of burning remaining.
    pub ticks_remaining: u32,
}

impl Default for OnFire {
    fn default() -> Self {
        Self {
            ticks_remaining: BURN_DURATION_TICKS,
        }
    }
}

/// True when a pop's morale marks them stressed (spec's stress > 80).
#[must_use]
pub fn is_stressed(morale: &Morale) -> bool {
    morale.value <= STRESS_MORALE_THRESHOLD
}

/// Net efficiency for a pop, mirroring `cybernetics::get_efficiency_bonus`:
/// a jury-rigged limb cancels the `MissingLimb` severity penalty.
#[must_use]
pub fn jury_efficiency(world: &World, pop: Entity) -> f32 {
    let mut total = crate::layer1::biology::cybernetics::get_efficiency_bonus(world, pop);
    if world.get::<JuryRiggedProsthetic>(pop).is_some() {
        if let Some(missing) = world.get::<MissingLimb>(pop) {
            total += missing.severity;
        }
    }
    total
}

/// Fit a jury-rigged prosthetic from the colony scrap stockpile.
/// Fails closed (returns `false`, nothing consumed or inserted) when
/// the stockpile holds less than [`SCRAP_COST`].
pub fn fit_jury_rigged(
    world: &mut World,
    pop: Entity,
    limb: JuryLimb,
    side_effect: SideEffect,
) -> bool {
    let affordable = world
        .get_resource::<ColonyResources>()
        .is_some_and(|stock| stock.get_amount(ResourceType::Scrap) >= SCRAP_COST);
    if !affordable {
        return false;
    }
    if let Some(mut stock) = world.get_resource_mut::<ColonyResources>() {
        stock.consume(ResourceType::Scrap, SCRAP_COST);
    }
    world.entity_mut(pop).insert(JuryRiggedProsthetic {
        limb,
        side_effect,
    });
    if let Some(mut events) = world
        .get_resource_mut::<Events<AddChronicleEvent>>()
    {
        events.send(AddChronicleEvent {
            text: format!(
                "A scrap-limb of welded-flesh was fitted in a hurry — it works, after a fashion ({}).",
                side_effect.label()
            ),
            importance: EventImportance::Standard,
        });
    }
    true
}

/// Restoration (spec RED test 1, adapted): a fitted leg scrap-limb
/// restores `Speed.current` to `Speed.base`; any jury limb pins a
/// present `WorkSpeedBuff` back to full (multiplier 1.0).
pub fn prosthetic_restoration_system(
    mut query: Query<(
        Option<&mut Speed>,
        Option<&mut WorkSpeedBuff>,
        &JuryRiggedProsthetic,
    )>,
) {
    for (speed, buff, prosthetic) in &mut query {
        if prosthetic.limb == JuryLimb::Leg {
            if let Some(mut speed) = speed {
                speed.current = speed.base;
            }
        }
        if let Some(mut buff) = buff {
            buff.multiplier = 1.0;
        }
    }
}

/// Side effects (spec RED tests 2–3, adapted), in `Layer1SystemSet::
/// Execution` via simulation registration:
/// * Combustible + stressed → catch fire once + chronicle.
/// * HighEnergyDrain → drain `Needs.rest` by [`ENERGY_DRAIN_PER_TICK`].
/// * Loud → add noise at the pop's tile.
#[allow(clippy::type_complexity)]
pub fn prosthetic_side_effect_system(
    mut commands: Commands,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut noise_map: Option<ResMut<NoiseMap>>,
    mut query: Query<
        (
            Entity,
            &JuryRiggedProsthetic,
            Option<&Morale>,
            Option<&mut Needs>,
            Option<&GridPosition>,
            Has<OnFire>,
        ),
        With<Pop>,
    >,
) {
    for (entity, prosthetic, morale, needs, pos, on_fire) in &mut query {
        match prosthetic.side_effect {
            SideEffect::Combustible => {
                if !on_fire && morale.is_some_and(is_stressed) {
                    commands.entity(entity).insert(OnFire::default());
                    if let Some(events) = chronicle.as_deref_mut() {
                        events.send(AddChronicleEvent {
                            text: "A combustible scrap-limb caught fire under stress — welded-flesh smoulders.".to_string(),
                            importance: EventImportance::Standard,
                        });
                    }
                }
            }
            SideEffect::HighEnergyDrain => {
                if let Some(mut needs) = needs {
                    needs.rest = (needs.rest - ENERGY_DRAIN_PER_TICK).max(0.0);
                }
            }
            SideEffect::Loud => {
                if let (Some(map), Some(pos)) = (noise_map.as_deref_mut(), pos) {
                    let current = map.get(pos.x, pos.y);
                    map.set(pos.x, pos.y, (current + LOUD_NOISE_PER_TICK).min(1.0));
                }
            }
        }
    }
}

/// Burning pops take damage and the fire burns itself out.
pub fn burn_system(
    mut commands: Commands,
    mut query: Query<(Entity, &mut OnFire, Option<&mut Health>)>,
) {
    for (entity, mut fire, health) in &mut query {
        if let Some(mut health) = health {
            health.take_damage(BURN_DAMAGE_PER_TICK);
        }
        fire.ticks_remaining = fire.ticks_remaining.saturating_sub(1);
        if fire.ticks_remaining == 0 {
            commands.entity(entity).remove::<OnFire>();
        }
    }
}

/// Census for STATS / the headless `juryrig` panel:
/// (fitted, combustible, loud, drain, on_fire).
#[must_use]
pub fn jury_stats(world: &mut World) -> (u32, u32, u32, u32, u32) {
    let mut fitted = 0;
    let mut combustible = 0;
    let mut loud = 0;
    let mut drain = 0;
    let mut query = world.query::<&JuryRiggedProsthetic>();
    for prosthetic in query.iter(world) {
        fitted += 1;
        match prosthetic.side_effect {
            SideEffect::Combustible => combustible += 1,
            SideEffect::Loud => loud += 1,
            SideEffect::HighEnergyDrain => drain += 1,
        }
    }
    let mut q = world.query::<&OnFire>();
    let on_fire = q.iter(world).count() as u32;
    (fitted, combustible, loud, drain, on_fire)
}

/// One-line STATS label: `fitted/combustible/loud/drain/burning`.
#[must_use]
pub fn jury_stats_label(world: &mut World) -> String {
    let (f, c, l, d, b) = jury_stats(world);
    format!("{f}/{c}/{l}/{d}/{b}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, Update};
    use rand::rngs::StdRng;
    use rand::SeedableRng;
    type ChaCha8Rng = StdRng;

    fn app_with() -> App {
        let mut app = App::new();
        app.add_systems(
            Update,
            (
                prosthetic_restoration_system,
                prosthetic_side_effect_system,
                burn_system,
            )
                .chain(),
        );
        app.init_resource::<Events<AddChronicleEvent>>();
        app
    }

    // Spec RED test 1, adapted: Mobility{value:0.5} -> Speed{current:0.5},
    // MissingLimb{location} -> MissingLimb{severity:0.5}.
    #[test]
    fn test_jury_rigged_prosthetic_restores_mobility() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                MissingLimb { severity: 0.5 },
                Speed {
                    base: 1.0,
                    current: 0.5,
                    accumulator: 0.0,
                },
                JuryRiggedProsthetic {
                    limb: JuryLimb::Leg,
                    side_effect: SideEffect::Loud,
                },
            ))
            .id();
        app.update();
        let speed = app.world().get::<Speed>(pop).unwrap();
        assert_eq!(speed.current, 1.0);
    }

    #[test]
    fn test_jury_rigged_restores_work_speed_and_efficiency() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                MissingLimb { severity: 0.5 },
                WorkSpeedBuff {
                    multiplier: 0.5,
                    duration: 999,
                },
                JuryRiggedProsthetic {
                    limb: JuryLimb::Arm,
                    side_effect: SideEffect::Loud,
                },
            ))
            .id();
        // Without the jury offset the missing limb costs 0.5 efficiency.
        assert!((jury_efficiency(app.world(), pop) - 0.0).abs() < 1e-6);
        app.update();
        let buff = app.world().get::<WorkSpeedBuff>(pop).unwrap();
        assert_eq!(buff.multiplier, 1.0);
    }

    // Spec RED test 2, adapted: Stress{value:90} -> Morale{value:0.1}.
    #[test]
    fn test_combustible_prosthetic_side_effect() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                JuryRiggedProsthetic {
                    limb: JuryLimb::Leg,
                    side_effect: SideEffect::Combustible,
                },
                Morale {
                    value: 0.1,
                    modifiers: Vec::new(),
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<OnFire>(pop).is_some());
    }

    #[test]
    fn test_combustible_calm_pop_does_not_catch_fire() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                JuryRiggedProsthetic {
                    limb: JuryLimb::Leg,
                    side_effect: SideEffect::Combustible,
                },
                Morale {
                    value: 0.9,
                    modifiers: Vec::new(),
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<OnFire>(pop).is_none());
    }

    #[test]
    fn test_fire_burns_out_and_damages() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((Pop, OnFire::default(), Health::default()))
            .id();
        for _ in 0..BURN_DURATION_TICKS {
            app.update();
        }
        assert!(app.world().get::<OnFire>(pop).is_none());
        let health = app.world().get::<Health>(pop).unwrap();
        assert_eq!(
            health.current,
            100.0 - BURN_DAMAGE_PER_TICK * BURN_DURATION_TICKS as f32
        );
    }

    // Spec RED test 3, adapted: EnergyReserves{value:100} -> Needs{rest:1.0},
    // assert <90 -> rest < 0.9 after one tick.
    #[test]
    fn test_energy_drain_prosthetic_side_effect() {
        let mut app = app_with();
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                JuryRiggedProsthetic {
                    limb: JuryLimb::Arm,
                    side_effect: SideEffect::HighEnergyDrain,
                },
                Needs {
                    hunger: 0.8,
                    rest: 1.0,
                    leisure: 0.8,
                    hygiene: 0.8,
                },
            ))
            .id();
        app.update();
        let needs = app.world().get::<Needs>(pop).unwrap();
        assert!(needs.rest < 0.9, "rest was {}", needs.rest);
    }

    #[test]
    fn test_loud_prosthetic_adds_noise() {
        let mut app = app_with();
        app.insert_resource(NoiseMap::new(10, 10));
        let pop = app
            .world_mut()
            .spawn((
                Pop,
                JuryRiggedProsthetic {
                    limb: JuryLimb::Leg,
                    side_effect: SideEffect::Loud,
                },
                GridPosition { x: 3, y: 3 },
            ))
            .id();
        let _ = pop;
        app.update();
        let map = app.world().resource::<NoiseMap>();
        assert!(map.get(3, 3) >= LOUD_NOISE_PER_TICK);
    }

    #[test]
    fn test_fit_consumes_scrap_and_fails_closed() {
        let mut world = World::new();
        world.init_resource::<Events<AddChronicleEvent>>();
        let mut stock = ColonyResources::default();
        stock.add_resource(&ResourceType::Scrap, 5.0);
        world.insert_resource(stock);
        let pop = world.spawn((Pop, MissingLimb { severity: 0.5 })).id();
        assert!(fit_jury_rigged(
            &mut world,
            pop,
            JuryLimb::Leg,
            SideEffect::Loud
        ));
        assert!(world.get::<JuryRiggedProsthetic>(pop).is_some());
        assert_eq!(
            world
                .resource::<ColonyResources>()
                .get_amount(ResourceType::Scrap),
            3.0
        );
        // Drain the stockpile: fitting now fails closed.
        world
            .resource_mut::<ColonyResources>()
            .consume(ResourceType::Scrap, 3.0);
        let pop2 = world.spawn(Pop).id();
        assert!(!fit_jury_rigged(
            &mut world,
            pop2,
            JuryLimb::Arm,
            SideEffect::Combustible
        ));
        assert!(world.get::<JuryRiggedProsthetic>(pop2).is_none());
    }

    #[test]
    fn test_random_side_effects_cover_all_variants() {
        let mut rng = ChaCha8Rng::seed_from_u64(476);
        let mut seen = [false; 3];
        for _ in 0..200 {
            match SideEffect::random_weighted(&mut rng, 0) {
                SideEffect::Combustible => seen[0] = true,
                SideEffect::Loud => seen[1] = true,
                SideEffect::HighEnergyDrain => seen[2] = true,
            }
        }
        assert!(seen.iter().all(|s| *s));
        // Weighted lanes lean toward their scrap kind.
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let oily = (0..200)
            .filter(|_| SideEffect::random_weighted(&mut rng, 1) == SideEffect::Combustible)
            .count();
        assert!(oily > 80, "oily scrap should lean combustible, got {oily}/200");
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = ["warhammer", "wh40k", "servitor", "mechadendrite", "orks", "gretchin"];
        let mut texts = vec![
            SideEffect::Combustible.label().to_string(),
            SideEffect::Loud.label().to_string(),
            SideEffect::HighEnergyDrain.label().to_string(),
            "scrap-limb welded-flesh".to_string(),
        ];
        texts.push(format!("{:?}", JuryLimb::Leg));
        for text in &texts {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "banned term {term} in {text}");
            }
        }
    }
}
