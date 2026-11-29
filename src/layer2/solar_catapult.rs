//! Spec 440: Solar Sail Catapults — orbital catchers use solar
//! weather to receive cargo pods for free (no fuel), skipping normal
//! trade costs. A spike in solar weather makes a pod miss the catcher
//! and strike Layer 1 as a kinetic bombardment.
//!
//! Grounding audit (spec sketch types are mocks until proven):
//! * Spec mocks `TradeShipArrivalEvent { cargo_value, fuel_cost }` —
//!   the REAL event ([`crate::layer2::trade::blockade`], Spec 436) is
//!   `{ cargo_value, faction }`: `cargo_value` is the credit value of
//!   the ship's hold. A successful catch therefore pays into the real
//!   `ColonyResources::credits` via `add_credits` (the food ledger
//!   clamps at `max_food` = 50 and cannot hold a 5,000-value pod).
//!   "Free" is real: the catch path never touches `ColonyResources::
//!   fuel` (asserted by test).
//! * Spec mocks `SolarFlareEvent { intensity }` — the REAL flare
//!   ([`crate::layer1::nature::solar_flare_lottery::SolarFlareEvent`])
//!   is a unit struct. The intensity-carrying real companion is
//!   [`StellarWindFlare`] (Spec 425, scale 0..=100+). This module's
//!   [`SolarWeather`] resource is fed by both: a measured flare sets
//!   the intensity directly; a bare flare counts as
//!   [`BARE_FLARE_INTENSITY`]. Weather decays per tick, so a spike is
//!   a window of danger, not a permanent state.
//! * Spec mocks `TerrainGridTile { integrity }` + `Transform` — no
//!   such tile type exists. The REAL surface is pops ([`Health`]) and
//!   buildings ([`Structure`]) at [`GridPosition`], damaged by the
//!   REAL [`ExplosionEvent`] pipeline (`handle_explosion_system`,
//!   Chebyshev radius, Spec 427 trait scaling, death attribution).
//!   Per the spec's Technical Guidance, a missed pod therefore emits
//!   a real `ExplosionEvent` — buildings and pops are hit, not just
//!   terrain. [`KineticBombardmentEvent`] carries a real
//!   [`GridPosition`] (adapting the sketch's `Vec3` target).
//! * Spec 213 (Solar Cycles) seam: the REAL [`SolarCycleState`]
//!   ([`crate::layer1::solar`]) — at Solar Maximum the background
//!   solar weather floor rises to [`SOLAR_MAXIMUM_FLOOR`], below the
//!   miss threshold on its own but close enough that a modest flare
//!   spike pushes pods into misses.
//! * REFACTOR leg: the impact tile is randomized deterministically
//!   (splitmix over the arrival index, the Spec 435/438 pattern — no
//!   RNG resource); a severe chronicle warning fires when a flare
//!   spikes while a catcher stands active (pods in transit are at
//!   risk); the catcher itself is the player's launch-mode choice —
//!   `active = false` is "Standard Launch" (safe, the catapult
//!   ignores arrivals), `active = true` is "Catapult Launch" (free
//!   but flare-risky), toggled from headless (`sailcatcher on|off`).
//! * Name collisions avoided: `sailfleet`/`windsurf` exist (Spec
//!   425), so headless is `sailcatcher`/`sailpod` and STATS keys are
//!   `sails=`/`sailgot=`/`sailmiss=`/`sailbomb=`/`solarwx=`.
//! * ZERO balance retunes: no existing constant is touched.

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::environment::volatile::ExplosionEvent;
use crate::layer1::map::GridPosition;
use crate::layer1::nature::solar_flare_lottery::SolarFlareEvent;
use crate::layer1::resources::ColonyResources;
use crate::layer1::solar::{SolarCycle, SolarCycleState};
use crate::layer2::navigation::wind_surfing::StellarWindFlare;
use crate::layer2::trade::blockade::TradeShipArrivalEvent;
use bevy_ecs::prelude::*;

/// Solar weather intensity above which an incoming pod misses.
/// On the [`StellarWindFlare`] scale (bare flare = 100, headless
/// `flare` default = 100). New constant, Spec 440.
pub const FLARE_MISS_THRESHOLD: f32 = 50.0;
/// Intensity counted for a bare [`SolarFlareEvent`] (no measurement).
pub const BARE_FLARE_INTENSITY: f32 = 100.0;
/// Solar weather decay per tick (a spike is a closing window).
pub const SOLAR_WEATHER_DECAY_PER_TICK: f32 = 25.0;
/// Background solar weather floor during Solar Maximum (Spec 213).
pub const SOLAR_MAXIMUM_FLOOR: f32 = 30.0;
/// Explosion radius (tiles, Chebyshev) of a missed pod's impact.
pub const BOMBARDMENT_RADIUS: u32 = 3;
/// Fraction of a pod's cargo value converted to explosion damage.
pub const BOMBARDMENT_DAMAGE_FRACTION: f32 = 0.02;
/// Minimum explosion damage of a missed pod.
pub const BOMBARDMENT_DAMAGE_MIN: f32 = 5.0;
/// Maximum explosion damage of a missed pod.
pub const BOMBARDMENT_DAMAGE_MAX: f32 = 100.0;
/// Colony grid width (setup generates 80x50 terrain).
pub const GRID_WIDTH: i32 = 80;
/// Colony grid height.
pub const GRID_HEIGHT: i32 = 50;

/// Chronicle text when a pod is caught.
pub const CATCH_TEXT: &str =
    "A cargo pod rides the solar wind into the catapult catcher. No fuel burned, no toll paid.";
/// Chronicle text when a pod misses under a flare spike.
pub const MISS_TEXT: &str =
    "Solar weather throws a cargo pod wide of the catcher. It is coming down on the colony.";
/// Chronicle warning when a flare spikes with a catcher active.
pub const FLARE_WARNING_TEXT: &str =
    "SEVERE SOLAR WEATHER: a flare spike boils the sail lanes — any pod in transit may miss the catcher and fall on the colony.";
/// Chronicle text when a missed pod impacts.
pub const IMPACT_TEXT: &str =
    "A missed cargo pod strikes the colony as a kinetic bombardment.";

/// An orbital solar-sail catapult catcher. `active = true` selects
/// Catapult Launch for incoming pods (free, flare-risky);
/// `active = false` is Standard Launch (the catapult stands down).
#[derive(Component, Debug, Clone, Copy)]
pub struct SolarCatapultCatcher {
    /// Whether the catcher is taking pods.
    pub active: bool,
}

impl Default for SolarCatapultCatcher {
    fn default() -> Self {
        Self { active: true }
    }
}

/// Current solar weather: the intensity of the latest flare spike,
/// decaying per tick toward the solar-cycle floor.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct SolarWeather {
    /// Current intensity (0 = calm).
    pub intensity: f32,
}

/// Emitted when a pod misses the catcher: it will strike Layer 1 at
/// `position` as a kinetic bombardment.
#[derive(Event, Debug, Clone, Copy)]
pub struct KineticBombardmentEvent {
    /// Cargo value of the missed pod (its kinetic magnitude).
    pub magnitude: f32,
    /// Impact tile on the colony grid.
    pub position: GridPosition,
}

/// Bookkeeping for the catapult lane.
#[derive(Resource, Debug, Default)]
pub struct CatapultState {
    /// Pods successfully caught, all time.
    pub pods_received: u32,
    /// Total cargo value caught, all time.
    pub cargo_received: f32,
    /// Pods missed under flare spikes, all time.
    pub pods_missed: u32,
    /// Kinetic bombardments delivered, all time.
    pub bombardments: u32,
    /// Arrivals observed by an active catcher (impact-roll index).
    pub arrivals_seen: u64,
}

/// True when `intensity` is high enough to throw a pod wide.
#[must_use]
pub fn flare_causes_miss(intensity: f32) -> bool {
    intensity > FLARE_MISS_THRESHOLD
}

/// Explosion damage for a missed pod of `magnitude` cargo value.
#[must_use]
pub fn bombardment_damage(magnitude: f32) -> f32 {
    (magnitude * BOMBARDMENT_DAMAGE_FRACTION).clamp(BOMBARDMENT_DAMAGE_MIN, BOMBARDMENT_DAMAGE_MAX)
}

/// Deterministic splitmix roll in `[0.0, 1.0)` for `index`
/// (the Spec 435 pattern: no RNG resource, fully reproducible).
#[must_use]
pub fn impact_roll(index: u64, salt: u64) -> f32 {
    let mut h = index
        .wrapping_add(salt)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    #[allow(clippy::cast_precision_loss)]
    let v = (h % 10_000) as f32 / 10_000.0;
    v
}

/// Deterministic impact tile for the `index`-th arrival: randomized
/// across the colony grid (REFACTOR leg).
#[must_use]
pub fn impact_position(index: u64) -> GridPosition {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let x = (impact_roll(index, 0xA5A5) * GRID_WIDTH as f32) as i32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let y = (impact_roll(index, 0x5A5A) * GRID_HEIGHT as f32) as i32;
    GridPosition {
        x: x.clamp(0, GRID_WIDTH - 1),
        y: y.clamp(0, GRID_HEIGHT - 1),
    }
}

/// Census of standing catchers (active or not).
#[must_use]
pub fn catcher_census(world: &mut World) -> usize {
    let mut q = world.query::<&SolarCatapultCatcher>();
    q.iter(world).count()
}

/// Live stats for STATS/headless: (catchers, pods received, cargo
/// received, pods missed, bombardments, solar weather intensity).
#[must_use]
pub fn catapult_stats(world: &mut World) -> (usize, u32, f32, u32, u32, f32) {
    let catchers = catcher_census(world);
    let (received, cargo, missed, bombed) = world.get_resource::<CatapultState>().map_or(
        (0, 0.0, 0, 0),
        |s| {
            (
                s.pods_received,
                s.cargo_received,
                s.pods_missed,
                s.bombardments,
            )
        },
    );
    let wx = world
        .get_resource::<SolarWeather>()
        .map_or(0.0, |w| w.intensity);
    (catchers, received, cargo, missed, bombed, wx)
}

/// Solar weather: decay the current intensity toward the solar-cycle
/// floor, then let fresh flares raise it. A flare spike while a
/// catcher stands active fires the severe warning chronicle
/// (REFACTOR leg: pods in transit are at risk).
pub fn solar_weather_system(
    cycle: Option<Res<SolarCycleState>>,
    mut weather: Option<ResMut<SolarWeather>>,
    mut measured: EventReader<StellarWindFlare>,
    mut bare: EventReader<SolarFlareEvent>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    catchers: Query<&SolarCatapultCatcher>,
) {
    let Some(weather) = weather.as_mut() else {
        for _ in measured.read() {}
        for _ in bare.read() {}
        return;
    };
    let floor = if cycle.is_some_and(|c| c.current_cycle == SolarCycle::Maximum) {
        SOLAR_MAXIMUM_FLOOR
    } else {
        0.0
    };
    weather.intensity = (weather.intensity - SOLAR_WEATHER_DECAY_PER_TICK).max(floor);
    let mut spiked = false;
    for flare in measured.read() {
        weather.intensity = weather.intensity.max(flare.intensity);
        spiked = true;
    }
    for _ in bare.read() {
        weather.intensity = weather.intensity.max(BARE_FLARE_INTENSITY);
        spiked = true;
    }
    if spiked && flare_causes_miss(weather.intensity) && catchers.iter().any(|c| c.active) {
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: FLARE_WARNING_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// The catch: an active catcher receives each incoming pod for free
/// (credits in, fuel untouched). Under a flare spike the pod misses
/// instead — a [`KineticBombardmentEvent`] at a randomized tile and
/// a Major chronicle line. With no active catcher the catapult
/// ignores arrivals entirely (Standard Launch is handled elsewhere).
pub fn solar_catapult_system(
    weather: Option<Res<SolarWeather>>,
    mut state: Option<ResMut<CatapultState>>,
    mut resources: Option<ResMut<ColonyResources>>,
    mut arrivals: EventReader<TradeShipArrivalEvent>,
    mut bombardment: Option<ResMut<Events<KineticBombardmentEvent>>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    catchers: Query<&SolarCatapultCatcher>,
) {
    let has_active_catcher = catchers.iter().any(|c| c.active);
    if !has_active_catcher {
        for _ in arrivals.read() {}
        return;
    }
    let intensity = weather.map_or(0.0, |w| w.intensity);
    for arrival in arrivals.read() {
        let index = {
            let Some(s) = state.as_mut() else {
                continue;
            };
            s.arrivals_seen += 1;
            s.arrivals_seen
        };
        if flare_causes_miss(intensity) {
            if let Some(s) = state.as_mut() {
                s.pods_missed += 1;
            }
            if let Some(events) = bombardment.as_mut() {
                events.send(KineticBombardmentEvent {
                    magnitude: arrival.cargo_value,
                    position: impact_position(index),
                });
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: MISS_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
        } else {
            if let Some(r) = resources.as_mut() {
                r.add_credits(arrival.cargo_value);
            }
            if let Some(s) = state.as_mut() {
                s.pods_received += 1;
                s.cargo_received += arrival.cargo_value;
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: CATCH_TEXT.to_string(),
                    importance: EventImportance::Minor,
                });
            }
        }
    }
}

/// Bombardment consumer: a missed pod strikes through the REAL
/// [`ExplosionEvent`] pipeline (buildings and pops take damage via
/// `handle_explosion_system`), with a Major impact chronicle.
pub fn kinetic_bombardment_system(
    mut events_in: EventReader<KineticBombardmentEvent>,
    mut state: Option<ResMut<CatapultState>>,
    mut explosions: Option<ResMut<Events<ExplosionEvent>>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
) {
    for event in events_in.read() {
        if let Some(s) = state.as_mut() {
            s.bombardments += 1;
        }
        if let Some(events) = explosions.as_mut() {
            events.send(ExplosionEvent {
                center: event.position,
                damage: bombardment_damage(event.magnitude),
                radius: BOMBARDMENT_RADIUS,
            });
        }
        if let Some(events) = chronicle.as_mut() {
            events.send(AddChronicleEvent {
                text: IMPACT_TEXT.to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// Toggle every catcher on/off (the player's launch-mode choice).
/// Returns how many catchers were toggled. Headless/debug seam.
pub fn set_catchers_active(world: &mut World, active: bool) -> usize {
    let entities: Vec<Entity> = {
        let mut q = world.query::<(Entity, &SolarCatapultCatcher)>();
        q.iter(world).map(|(e, _)| e).collect()
    };
    let count = entities.len();
    for entity in entities {
        if let Some(mut catcher) = world.get_mut::<SolarCatapultCatcher>(entity) {
            catcher.active = active;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::environment::volatile::handle_explosion_system;
    use crate::layer1::health::Health;
    use crate::layer1::structure::Structure;
    use bevy_ecs::system::RunSystemOnce;

    fn base_world() -> World {
        let mut w = World::new();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.init_resource::<Events<KineticBombardmentEvent>>();
        w.init_resource::<Events<ExplosionEvent>>();
        w.init_resource::<Events<TradeShipArrivalEvent>>();
        w.init_resource::<Events<StellarWindFlare>>();
        w.init_resource::<Events<SolarFlareEvent>>();
        w.insert_resource(CatapultState::default());
        w.insert_resource(SolarWeather::default());
        w.insert_resource(ColonyResources::default());
        w.insert_resource(SolarCycleState::default());
        w
    }

    fn send_arrival(world: &mut World, cargo_value: f32) {
        world
            .resource_mut::<Events<TradeShipArrivalEvent>>()
            .send(TradeShipArrivalEvent {
                cargo_value,
                faction: "Independent".to_string(),
            });
    }

    fn count_events<T: Event>(world: &World) -> usize {
        let events = world.resource::<Events<T>>();
        let mut reader = events.get_cursor();
        reader.read(events).count()
    }

    #[test]
    fn test_catapult_receives_free_cargo() {
        // Spec RED test 1, adapted: real TradeShipArrivalEvent
        // {cargo_value, faction}; the catch pays the hold's credit
        // value into real ColonyResources and burns NO fuel.
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: true });
        let fuel_before = world.resource::<ColonyResources>().fuel;
        let credits_before = world.resource::<ColonyResources>().credits;
        send_arrival(&mut world, 5000.0);
        world.run_system_once(solar_catapult_system).unwrap();
        let resources = world.resource::<ColonyResources>();
        assert_eq!(resources.credits - credits_before, 5000.0);
        assert_eq!(resources.fuel, fuel_before, "catapult catch is free");
        assert_eq!(world.resource::<CatapultState>().pods_received, 1);
    }

    #[test]
    fn test_no_catcher_no_catch() {
        let mut world = base_world();
        let credits_before = world.resource::<ColonyResources>().credits;
        send_arrival(&mut world, 5000.0);
        world.run_system_once(solar_catapult_system).unwrap();
        assert_eq!(world.resource::<ColonyResources>().credits, credits_before);
    }

    #[test]
    fn test_inactive_catcher_is_standard_launch() {
        // REFACTOR leg: active=false stands the catapult down.
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: false });
        send_arrival(&mut world, 5000.0);
        world.run_system_once(solar_catapult_system).unwrap();
        assert_eq!(world.resource::<CatapultState>().pods_received, 0);
        assert_eq!(count_events::<KineticBombardmentEvent>(&world), 0);
    }

    #[test]
    fn test_solar_flare_causes_miss() {
        // Spec RED test 2, adapted: the intensity-carrying real
        // flare is StellarWindFlare (the real SolarFlareEvent is a
        // unit struct); intensity 100 > threshold 50.
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: true });
        world
            .resource_mut::<Events<StellarWindFlare>>()
            .send(StellarWindFlare { intensity: 100.0 });
        world.run_system_once(solar_weather_system).unwrap();
        send_arrival(&mut world, 5000.0);
        world.run_system_once(solar_catapult_system).unwrap();
        assert_eq!(
            count_events::<KineticBombardmentEvent>(&world),
            1,
            "A spike in solar weather should cause the pod to miss"
        );
        assert_eq!(world.resource::<CatapultState>().pods_received, 0);
        assert_eq!(world.resource::<CatapultState>().pods_missed, 1);
    }

    #[test]
    fn test_bare_flare_event_also_causes_miss() {
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: true });
        world
            .resource_mut::<Events<SolarFlareEvent>>()
            .send(SolarFlareEvent);
        world.run_system_once(solar_weather_system).unwrap();
        assert!(flare_causes_miss(
            world.resource::<SolarWeather>().intensity
        ));
    }

    #[test]
    fn test_weak_flare_still_catches() {
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: true });
        world
            .resource_mut::<Events<StellarWindFlare>>()
            .send(StellarWindFlare { intensity: 20.0 });
        world.run_system_once(solar_weather_system).unwrap();
        send_arrival(&mut world, 500.0);
        world.run_system_once(solar_catapult_system).unwrap();
        assert_eq!(world.resource::<CatapultState>().pods_received, 1);
        assert_eq!(count_events::<KineticBombardmentEvent>(&world), 0);
    }

    #[test]
    fn test_solar_weather_decays() {
        let mut world = base_world();
        world.insert_resource(SolarWeather { intensity: 100.0 });
        world.run_system_once(solar_weather_system).unwrap();
        assert_eq!(world.resource::<SolarWeather>().intensity, 75.0);
    }

    #[test]
    fn test_solar_maximum_floor() {
        let mut world = base_world();
        world.insert_resource(SolarCycleState {
            current_cycle: SolarCycle::Maximum,
        });
        world.run_system_once(solar_weather_system).unwrap();
        assert_eq!(
            world.resource::<SolarWeather>().intensity,
            SOLAR_MAXIMUM_FLOOR
        );
        assert!(!flare_causes_miss(SOLAR_MAXIMUM_FLOOR));
    }

    #[test]
    fn test_flare_warning_chronicle() {
        let mut world = base_world();
        world.spawn(SolarCatapultCatcher { active: true });
        world
            .resource_mut::<Events<StellarWindFlare>>()
            .send(StellarWindFlare { intensity: 100.0 });
        world.run_system_once(solar_weather_system).unwrap();
        assert_eq!(count_events::<AddChronicleEvent>(&world), 1);
    }

    #[test]
    fn test_missed_pod_destroys_colony_tiles() {
        // Spec RED test 3, adapted: no TerrainGridTile exists — the
        // real surface is Structure + Health at GridPosition, hit
        // through the real ExplosionEvent pipeline.
        let mut world = base_world();
        let target = GridPosition { x: 10, y: 10 };
        let building = world
            .spawn((
                Structure {
                    current_hp: 100.0,
                    max_hp: 100.0,
                },
                target,
            ))
            .id();
        let pop = world
            .spawn((
                Health {
                    current: 100.0,
                    max: 100.0,
                    ..Default::default()
                },
                target,
            ))
            .id();
        let far = world
            .spawn((
                Health {
                    current: 100.0,
                    max: 100.0,
                    ..Default::default()
                },
                GridPosition { x: 40, y: 40 },
            ))
            .id();
        world
            .resource_mut::<Events<KineticBombardmentEvent>>()
            .send(KineticBombardmentEvent {
                magnitude: 5000.0,
                position: target,
            });
        world.run_system_once(kinetic_bombardment_system).unwrap();
        assert_eq!(world.resource::<CatapultState>().bombardments, 1);
        assert_eq!(count_events::<ExplosionEvent>(&world), 1);
        world.run_system_once(handle_explosion_system).unwrap();
        assert!(
            world.get::<Structure>(building).unwrap().current_hp < 100.0,
            "Kinetic bombardment should severely damage the colony surface"
        );
        assert!(world.get::<Health>(pop).unwrap().current < 100.0);
        assert_eq!(world.get::<Health>(far).unwrap().current, 100.0);
    }

    #[test]
    fn test_bombardment_damage_scaling() {
        assert_eq!(bombardment_damage(0.0), BOMBARDMENT_DAMAGE_MIN);
        assert_eq!(bombardment_damage(5000.0), BOMBARDMENT_DAMAGE_MAX);
        assert_eq!(bombardment_damage(1000.0), 20.0);
    }

    #[test]
    fn test_impact_position_on_grid_and_varies() {
        let a = impact_position(1);
        let b = impact_position(2);
        for p in [a, b] {
            assert!((0..GRID_WIDTH).contains(&p.x));
            assert!((0..GRID_HEIGHT).contains(&p.y));
        }
        assert_ne!(a, b, "impact tiles are randomized per arrival");
        assert_eq!(impact_position(7), impact_position(7), "deterministic");
    }

    #[test]
    fn test_ip_guard_no_banned_terms() {
        // IP rule: concept-only, original names. Player-facing
        // strings must not lift named IP.
        let banned = [
            "Star Wars",
            "Star Trek",
            "Dune",
            "Warhammer",
            "Battlestar",
            "mass driver license",
        ];
        for text in [CATCH_TEXT, MISS_TEXT, FLARE_WARNING_TEXT, IMPACT_TEXT] {
            for term in banned {
                assert!(!text.contains(term), "banned term {term} in: {text}");
            }
        }
    }
}
