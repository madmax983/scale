// src/layer1/environment/artificial_sunspots.rs
//! Spec 478: Artificial Sunspots.
//!
//! A hostile Layer-3 empire uses a megastructure to induce artificial
//! sunspots on the colony's star. Solar output collapses, and unshielded
//! pops caught outdoors take radiation damage until the spot decays.
//!
//! ## Mechanics
//! * [`ArtificialSunspotEvent`] (the Layer-3 trigger seam) or the
//!   `sunspot` headless command calls [`ArtificialSunspot::trigger`],
//!   which sets a peak intensity and a duration in ticks.
//! * [`update_sunspot_lifecycle_system`] ramps intensity toward its
//!   target by [`SUNSPOT_RAMP_PER_TICK`] per tick (gradual onset per
//!   spec §5, not an instant on/off boolean), counts the duration
//!   down, then ramps back to zero.
//! * [`apply_sunspot_effects_system`] scales solar output by
//!   `(1 - intensity)` — at full intensity solar power is exactly 0.
//! * [`apply_sunspot_radiation_system`] deals
//!   [`RADIATION_DAMAGE_PER_TICK`] * intensity to pops carrying
//!   [`OutdoorExposure`], reduced by any [`RadiationShield`].
//!   [`update_outdoor_exposure_system`] maintains `OutdoorExposure`
//!   from the real [`RoofGrid`]: roofed pops are indoors and safe.
//! * [`track_sunspot_chronicle_system`] writes Major chronicle entries
//!   on onset and dissipation.
//!
//! ## Spec adaptations (grounded in the real codebase)
//! * The spec sketch's `ArtificialSunspotActive(bool)` became the
//!   `ArtificialSunspot` resource with an `f32` intensity, exactly as
//!   spec §5's REFACTOR phase directs.
//! * The sketch's mock `SolarPanel { base_output }` component does not
//!   exist. Real solar buildings are `BuildingType::SolarPanel` plus a
//!   [`PowerSource`], and their output is recomputed every tick by
//!   `update_solar_output_system` (Economy set) from the real
//!   `SolarPower::base_output`, day/night, cycle, eclipse, quirks, and
//!   Kessler modifiers. Environment runs *after* Economy, so this
//!   module's effect system *multiplies* the already-computed output
//!   by `(1 - intensity)` instead of assigning an absolute value: at
//!   intensity 0 it leaves output untouched (a panel at night stays
//!   dark), and at intensity 1 the result is 0 regardless of the
//!   composed modifiers — the spec's acceptance criterion. The prior
//!   stub assigned a hardcoded 100.0, which resurrected panels at
//!   night and ignored their real base output; that is fixed here.
//! * The sketch's `Health` is the real
//!   [`Health`][crate::layer1::health::Health] (with `has_rust_lung`);
//!   radiation damage clamps at 0 so the normal death pipeline
//!   (`Dead` marking at `current <= 0`) can take over.
//! * Shielding (spec §5): [`RadiationShield`] carries a `reduction`
//!   fraction (0.0 = none, 1.0 = fully shielded) instead of relying
//!   solely on the indoor/outdoor marker.
//! * The resource and its event bus are initialized in
//!   `simulation.rs` (first-tick pattern — the stub was never
//!   initialized, so the mechanic could never fire in a real game),
//!   and the lifecycle/event systems are registered alongside the
//!   pre-existing effect systems in `systems/environment.rs`.
//! * All names are original and generic (see the IP-guard test).

use crate::layer1::building::{Building, BuildingType};
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::energy::PowerSource;
use crate::layer1::health::Health;
use crate::layer1::map::GridPosition;
use crate::layer1::structural_integrity::RoofGrid;
use bevy_ecs::prelude::*;

/// Radiation damage per tick at full (1.0) sunspot intensity.
pub const RADIATION_DAMAGE_PER_TICK: f32 = 5.0;
/// Intensity change per tick while ramping toward the target.
pub const SUNSPOT_RAMP_PER_TICK: f32 = 0.1;
/// Default peak intensity for a triggered sunspot.
pub const DEFAULT_SUNSPOT_PEAK: f32 = 1.0;
/// Default duration (ticks) for a triggered sunspot.
pub const DEFAULT_SUNSPOT_DURATION: u32 = 200;

/// Chronicle text written when a sunspot takes hold.
pub const SUNSPOT_ONSET_CHRONICLE: &str = "A hostile Layer 3 megastructure has induced an artificial sunspot! Solar energy plummeted and deadly radiation covers the surface.";
/// Chronicle text written when a sunspot dissipates.
pub const SUNSPOT_END_CHRONICLE: &str =
    "The artificial sunspot has dissipated. The star's light returns to normal.";

/// Live state of the artificial-sunspot crisis.
#[derive(Resource, Default, Debug, Clone)]
pub struct ArtificialSunspot {
    /// Current intensity, 0.0 (inactive) to 1.0 (full effect).
    pub intensity: f32,
    /// Intensity the lifecycle is ramping toward.
    pub target_intensity: f32,
    /// Ticks remaining at the target before decay begins.
    pub ticks_remaining: u32,
    /// Chronicle edge latch (true while an onset has been announced).
    pub was_active: bool,
    /// Lifetime count of triggered sunspots.
    pub events_triggered: u32,
}

impl ArtificialSunspot {
    /// Starts (or refreshes) a sunspot at `peak` intensity for
    /// `duration_ticks`. Intensity ramps up gradually.
    pub fn trigger(&mut self, peak: f32, duration_ticks: u32) {
        self.target_intensity = peak.clamp(0.0, 1.0);
        self.ticks_remaining = duration_ticks.max(1);
        self.events_triggered += 1;
    }

    /// Ends the sunspot now; intensity ramps back down.
    pub fn clear(&mut self) {
        self.target_intensity = 0.0;
        self.ticks_remaining = 0;
    }

    /// True while any sunspot effect is live.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.intensity > 0.0 || self.target_intensity > 0.0
    }
}

/// Layer-3 trigger: a hostile empire induces a sunspot.
#[derive(Event, Debug, Clone, Copy)]
pub struct ArtificialSunspotEvent {
    /// Peak intensity (clamped to 0.0..=1.0 on trigger).
    pub peak_intensity: f32,
    /// Duration in ticks at peak.
    pub duration_ticks: u32,
}

impl Default for ArtificialSunspotEvent {
    fn default() -> Self {
        Self {
            peak_intensity: DEFAULT_SUNSPOT_PEAK,
            duration_ticks: DEFAULT_SUNSPOT_DURATION,
        }
    }
}

/// Marker: this pop is currently outdoors (maintained from the roof grid).
#[derive(Component, Debug, Clone, Copy)]
pub struct OutdoorExposure;

/// Radiation shielding carried/worn by a pop. `reduction` is the
/// fraction of sunspot radiation blocked (0.0..=1.0).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct RadiationShield {
    /// Fraction of radiation damage blocked.
    pub reduction: f32,
}

/// Consumes [`ArtificialSunspotEvent`]s and triggers the resource.
pub fn process_sunspot_event_system(
    mut events: EventReader<ArtificialSunspotEvent>,
    sunspot: Option<ResMut<ArtificialSunspot>>,
) {
    let Some(mut sunspot) = sunspot else {
        // Drain so a missing resource never wedges the event queue.
        for _ in events.read() {}
        return;
    };
    for ev in events.read() {
        sunspot.trigger(ev.peak_intensity, ev.duration_ticks);
    }
}

/// Ramps intensity toward its target and counts down the duration;
/// when the duration expires the target drops to zero (decay).
pub fn update_sunspot_lifecycle_system(sunspot: Option<ResMut<ArtificialSunspot>>) {
    let Some(mut sunspot) = sunspot else { return };
    if sunspot.ticks_remaining > 0 {
        sunspot.ticks_remaining -= 1;
        if sunspot.ticks_remaining == 0 {
            sunspot.target_intensity = 0.0;
        }
    }
    let target = sunspot.target_intensity;
    if sunspot.intensity < target {
        sunspot.intensity = (sunspot.intensity + SUNSPOT_RAMP_PER_TICK).min(target);
    } else if sunspot.intensity > target {
        sunspot.intensity = (sunspot.intensity - SUNSPOT_RAMP_PER_TICK).max(target);
    }
}

/// Scales solar output by `(1 - intensity)`. Non-solar sources are
/// untouched — fallback generators keep working, which is the whole
/// strategic point of the mechanic.
pub fn apply_sunspot_effects_system(
    sunspot: Option<Res<ArtificialSunspot>>,
    mut solar_panels: Query<(&Building, &mut PowerSource)>,
) {
    let intensity = sunspot.map_or(0.0, |s| s.intensity).clamp(0.0, 1.0);
    if intensity <= 0.0 {
        return;
    }
    let factor = 1.0 - intensity;
    for (building, mut power) in solar_panels.iter_mut() {
        if building.building_type == BuildingType::SolarPanel {
            power.output *= factor;
        }
    }
}

/// Radiation damage to exposed pops, reduced by shielding, clamped
/// at zero health so the death pipeline can take over.
pub fn apply_sunspot_radiation_system(
    sunspot: Option<Res<ArtificialSunspot>>,
    mut exposed_pops: Query<(&mut Health, Option<&RadiationShield>), With<OutdoorExposure>>,
) {
    let intensity = sunspot.map_or(0.0, |s| s.intensity).clamp(0.0, 1.0);
    if intensity <= 0.0 {
        return;
    }
    for (mut health, shield) in exposed_pops.iter_mut() {
        let reduction = shield.map_or(0.0, |s| s.reduction.clamp(0.0, 1.0));
        let damage = RADIATION_DAMAGE_PER_TICK * intensity * (1.0 - reduction);
        health.current = (health.current - damage).max(0.0);
    }
}

pub fn update_outdoor_exposure_system(
    mut commands: Commands,
    roof_grid: Option<Res<RoofGrid>>,
    pops: Query<(Entity, &GridPosition), With<crate::layer1::pop::Pop>>,
) {
    let Some(roof) = roof_grid else { return };

    for (entity, pos) in &pops {
        if roof.has_roof(pos.x, pos.y) {
            commands.entity(entity).remove::<OutdoorExposure>();
        } else {
            // Out of bounds or no roof counts as outdoors
            commands.entity(entity).insert(OutdoorExposure);
        }
    }
}

pub fn track_sunspot_chronicle_system(
    sunspot_opt: Option<ResMut<ArtificialSunspot>>,
    mut chronicle_events: EventWriter<AddChronicleEvent>,
) {
    if let Some(mut sunspot) = sunspot_opt {
        let is_active = sunspot.intensity > 0.0;

        if is_active && !sunspot.was_active {
            sunspot.was_active = true;
            chronicle_events.send(AddChronicleEvent {
                text: SUNSPOT_ONSET_CHRONICLE.to_string(),
                importance: EventImportance::Major,
            });
        } else if !is_active && sunspot.was_active {
            sunspot.was_active = false;
            chronicle_events.send(AddChronicleEvent {
                text: SUNSPOT_END_CHRONICLE.to_string(),
                importance: EventImportance::Major,
            });
        }
    }
}

/// Compact STATS label (the STATS line prefixes it with `sunspot=`):
/// `{intensity:.2}/{ticks_remaining}t/{events_triggered}`.
#[must_use]
pub fn sunspot_stats_label(world: &World) -> String {
    world.get_resource::<ArtificialSunspot>().map_or_else(
        || "0.00/0t/0".to_string(),
        |s| {
            format!(
                "{:.2}/{}t/{}",
                s.intensity, s.ticks_remaining, s.events_triggered
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::pop::PopBundle;

    fn active(peak: f32) -> ArtificialSunspot {
        ArtificialSunspot {
            intensity: peak,
            target_intensity: peak,
            ..Default::default()
        }
    }

    fn solar(world: &mut World, output: f32) -> Entity {
        world
            .spawn((
                Building {
                    building_type: BuildingType::SolarPanel,
                },
                PowerSource {
                    output,
                    active: true,
                },
            ))
            .id()
    }

    fn pop_with_health(world: &mut World, hp: f32) -> Entity {
        let mut rng = rand::thread_rng();
        let mut bundle = PopBundle::random(0, 0, &mut rng);
        bundle.health = Health {
            current: hp,
            max: 100.0,
            has_rust_lung: false,
        };
        world.spawn(bundle).id()
    }

    // --- Spec RED tests, adapted to real types ---

    #[test]
    fn test_artificial_sunspot_drops_solar_power_to_zero() {
        let mut world = World::new();
        let panel = solar(&mut world, 100.0);
        world.insert_resource(active(1.0));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_effects_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<PowerSource>(panel).unwrap().output, 0.0);
    }

    #[test]
    fn test_artificial_sunspot_causes_radiation_damage_outdoors() {
        let mut world = World::new();
        let pop = pop_with_health(&mut world, 100.0);
        world.entity_mut(pop).insert(OutdoorExposure);
        world.insert_resource(active(1.0));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_radiation_system);
        schedule.run(&mut world);
        assert!(world.get::<Health>(pop).unwrap().current < 100.0);
    }

    #[test]
    fn test_artificial_sunspot_no_damage_indoors() {
        let mut world = World::new();
        let pop = pop_with_health(&mut world, 100.0);
        world.insert_resource(active(1.0));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_radiation_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<Health>(pop).unwrap().current, 100.0);
    }

    // --- GREEN/refactor coverage ---

    #[test]
    fn partial_intensity_scales_solar_and_spares_fallback_generators() {
        let mut world = World::new();
        let panel = solar(&mut world, 100.0);
        let generator = world
            .spawn((
                Building {
                    building_type: BuildingType::Generator,
                },
                PowerSource {
                    output: 50.0,
                    active: true,
                },
            ))
            .id();
        world.insert_resource(active(0.5));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_effects_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<PowerSource>(panel).unwrap().output, 50.0);
        assert_eq!(world.get::<PowerSource>(generator).unwrap().output, 50.0);
    }

    #[test]
    fn inactive_sunspot_leaves_solar_output_untouched() {
        // Night panels must stay dark: at intensity 0 the system is a no-op.
        let mut world = World::new();
        let panel = solar(&mut world, 0.0);
        world.insert_resource(ArtificialSunspot::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_effects_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<PowerSource>(panel).unwrap().output, 0.0);
    }

    #[test]
    fn full_shield_blocks_radiation_and_partial_shield_halves_it() {
        let mut world = World::new();
        let shielded = pop_with_health(&mut world, 100.0);
        world
            .entity_mut(shielded)
            .insert((OutdoorExposure, RadiationShield { reduction: 1.0 }));
        let half = pop_with_health(&mut world, 100.0);
        world
            .entity_mut(half)
            .insert((OutdoorExposure, RadiationShield { reduction: 0.5 }));
        world.insert_resource(active(1.0));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_radiation_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<Health>(shielded).unwrap().current, 100.0);
        assert_eq!(world.get::<Health>(half).unwrap().current, 97.5);
    }

    #[test]
    fn radiation_damage_clamps_at_zero() {
        let mut world = World::new();
        let pop = pop_with_health(&mut world, 3.0);
        world.entity_mut(pop).insert(OutdoorExposure);
        world.insert_resource(active(1.0));
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_sunspot_radiation_system);
        schedule.run(&mut world);
        assert_eq!(world.get::<Health>(pop).unwrap().current, 0.0);
    }

    #[test]
    fn lifecycle_ramps_up_counts_down_and_decays() {
        let mut world = World::new();
        let mut state = ArtificialSunspot::default();
        state.trigger(1.0, 3);
        assert_eq!(state.events_triggered, 1);
        world.insert_resource(state);
        let mut schedule = Schedule::default();
        schedule.add_systems(update_sunspot_lifecycle_system);
        schedule.run(&mut world);
        let s = world.resource::<ArtificialSunspot>();
        assert!((s.intensity - SUNSPOT_RAMP_PER_TICK).abs() < 1e-6);
        assert_eq!(s.ticks_remaining, 2);
        // Burn the remaining duration, then intensity must decay to 0.
        for _ in 0..30 {
            schedule.run(&mut world);
        }
        let s = world.resource::<ArtificialSunspot>();
        assert_eq!(s.ticks_remaining, 0);
        assert_eq!(s.target_intensity, 0.0);
        assert_eq!(s.intensity, 0.0);
        assert!(!s.is_active());
    }

    #[test]
    fn sunspot_event_triggers_the_resource() {
        let mut world = World::new();
        world.init_resource::<Events<ArtificialSunspotEvent>>();
        world.insert_resource(ArtificialSunspot::default());
        world.send_event(ArtificialSunspotEvent {
            peak_intensity: 0.8,
            duration_ticks: 50,
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(process_sunspot_event_system);
        schedule.run(&mut world);
        let s = world.resource::<ArtificialSunspot>();
        assert_eq!(s.target_intensity, 0.8);
        assert_eq!(s.ticks_remaining, 50);
        assert_eq!(s.events_triggered, 1);
    }

    #[test]
    fn test_update_outdoor_exposure_system() {
        use crate::layer1::map::GridPosition;
        use crate::layer1::pop::Pop;
        use crate::layer1::structural_integrity::RoofGrid;

        let mut world = World::new();
        let mut roof = RoofGrid::new(10, 10);
        roof.set(5, 5, true);
        world.insert_resource(roof);

        let pop_indoors = world
            .spawn((Pop, GridPosition { x: 5, y: 5 }, OutdoorExposure))
            .id();
        let pop_outdoors = world.spawn((Pop, GridPosition { x: 1, y: 1 })).id();

        let mut schedule = Schedule::default();
        schedule.add_systems(update_outdoor_exposure_system);
        schedule.run(&mut world);

        assert!(world.get::<OutdoorExposure>(pop_indoors).is_none());
        assert!(world.get::<OutdoorExposure>(pop_outdoors).is_some());
    }

    #[test]
    fn test_track_sunspot_chronicle_system() {
        use crate::layer1::chronicle::AddChronicleEvent;

        let mut world = World::new();
        world.insert_resource(active(1.0));
        world.init_resource::<Events<AddChronicleEvent>>();

        let mut schedule = Schedule::default();
        schedule.add_systems(track_sunspot_chronicle_system);
        schedule.run(&mut world);

        let events = world.resource::<Events<AddChronicleEvent>>();
        let mut reader = events.get_cursor();
        let texts: Vec<String> = reader.read(events).map(|ev| ev.text.clone()).collect();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains("megastructure"));
        assert!(world.resource::<ArtificialSunspot>().was_active);

        world.resource_mut::<ArtificialSunspot>().intensity = 0.0;
        schedule.run(&mut world);
        let events = world.resource::<Events<AddChronicleEvent>>();
        let mut reader = events.get_cursor();
        let texts: Vec<String> = reader.read(events).map(|ev| ev.text.clone()).collect();
        assert!(texts.iter().any(|t| t.contains("dissipated")));
    }

    #[test]
    fn ip_guard_no_borrowed_names_in_public_strings() {
        // Concept-only: generic stellar terms are fine; no named
        // characters, places, or franchises from any source work.
        const BANNED: &[&str] = &[
            "coruscant",
            "tatooine",
            "death star",
            "star wars",
            "star trek",
            "dune",
            "arrakis",
            "foundation",
            "trantor",
            "solaria",
        ];
        for text in [SUNSPOT_ONSET_CHRONICLE, SUNSPOT_END_CHRONICLE] {
            let lower = text.to_lowercase();
            for banned in BANNED {
                assert!(
                    !lower.contains(banned),
                    "public string contains banned term {banned}: {text}"
                );
            }
        }
    }
}
