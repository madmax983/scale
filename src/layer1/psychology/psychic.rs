//! Psychic background radiation effects on pops (spec 467).
//!
//! The Layer 2 [`PsychicBackground`] level presses on Layer 1 minds:
//! rest erodes faster (nightmares — and housing sleep restores less,
//! via `psychic_sleep_efficiency` in the housing system), and stress
//! accumulates into the real [`StressTracker`], so sustained exposure
//! raises mental-break chance through the colony's existing breakdown
//! machinery rather than a parallel one.
//!
//! The trunk sketch this completes scaled its effects off a 0–100
//! needs range with wall-clock `Time`; the real `Needs` are 0.0–1.0
//! and Layer 1 runs per-tick, so the effects here are per-tick and
//! calibrated against the real constants (base rest decay is
//! 0.001/tick; low-morale stress accrual is 1.0/tick toward the
//! 100-tick breakdown threshold).

use crate::layer1::needs::Needs;
use crate::layer1::stress::StressTracker;
use crate::layer1::traits::{Trait, Traits};
use crate::layer2::environment::PsychicBackground;
use bevy_ecs::prelude::*;

/// Stress added per tick at intensity 1.0. At full intensity this
/// exactly cancels the −1.0/tick recovery a contented pop gets from
/// the breakdown system, and doubles a low-morale pop's accrual.
pub const PSYCHIC_STRESS_PER_TICK: f32 = 1.0;
/// Extra rest drained per tick at intensity 1.0 (nightmares):
/// twice the base rest decay of 0.001/tick.
pub const PSYCHIC_RESTLESS_PER_TICK: f32 = 0.002;
/// Void-Touched pops hear the background louder: their psychic
/// stress accrues at this multiple of the normal rate.
pub const VOID_TOUCHED_STRESS_MULTIPLIER: f32 = 2.0;

/// Applies psychic background radiation effects to pop needs and
/// stress. No-ops when the resource is absent or intensity is 0.
pub fn apply_psychic_radiation_system(
    background: Option<Res<PsychicBackground>>,
    mut query: Query<(&mut Needs, &mut StressTracker, Option<&Traits>)>,
) {
    let Some(bg) = background else {
        return;
    };
    if bg.intensity <= 0.0 {
        return;
    }

    let rest_drain = bg.intensity * PSYCHIC_RESTLESS_PER_TICK;
    for (mut needs, mut stress, traits) in query.iter_mut() {
        needs.rest = (needs.rest - rest_drain).max(0.0);

        let mut rate = PSYCHIC_STRESS_PER_TICK;
        if traits.is_some_and(|t| t.has(Trait::VoidTouched)) {
            rate *= VOID_TOUCHED_STRESS_MULTIPLIER;
        }
        stress.accumulated_stress += bg.intensity * rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::stress::check_stress_breakdown_system;
    use bevy_ecs::system::RunSystemOnce;

    fn app_with_background(intensity: f32) -> bevy_app::App {
        let mut app = bevy_app::App::new();
        app.insert_resource(PsychicBackground {
            intensity,
            ..Default::default()
        });
        app
    }

    fn spawn_pop(app: &mut bevy_app::App, rest: f32, stress: f32) -> Entity {
        app.world_mut()
            .spawn((
                Needs {
                    rest,
                    ..Default::default()
                },
                StressTracker {
                    accumulated_stress: stress,
                },
            ))
            .id()
    }

    #[test]
    fn test_high_psychic_background_increases_stress_and_rest_decay() {
        let mut app = app_with_background(0.8);
        let pop = spawn_pop(&mut app, 0.8, 0.0);
        app.add_systems(bevy_app::Update, apply_psychic_radiation_system);
        app.update();

        let needs = app.world().get::<Needs>(pop).unwrap();
        let stress = app.world().get::<StressTracker>(pop).unwrap();
        assert!(
            needs.rest < 0.8,
            "Rest should decrease due to psychic radiation"
        );
        assert!(
            (needs.rest - (0.8 - 0.8 * PSYCHIC_RESTLESS_PER_TICK)).abs() < 1e-6,
            "Rest drain should be intensity-scaled, got {}",
            needs.rest
        );
        assert!(
            stress.accumulated_stress > 0.0,
            "Stress should increase due to psychic radiation"
        );
        assert!((stress.accumulated_stress - 0.8).abs() < 1e-6);
    }

    #[test]
    fn test_zero_psychic_background_no_effect() {
        let mut app = app_with_background(0.0);
        let pop = spawn_pop(&mut app, 0.8, 0.0);
        app.add_systems(bevy_app::Update, apply_psychic_radiation_system);
        app.update();

        let needs = app.world().get::<Needs>(pop).unwrap();
        let stress = app.world().get::<StressTracker>(pop).unwrap();
        assert_eq!(needs.rest, 0.8, "Rest should not decrease when background is 0");
        assert_eq!(
            stress.accumulated_stress, 0.0,
            "Stress should not increase when background is 0"
        );
    }

    #[test]
    fn test_missing_background_resource_no_effect() {
        let mut app = bevy_app::App::new();
        let pop = spawn_pop(&mut app, 0.8, 0.0);
        app.add_systems(bevy_app::Update, apply_psychic_radiation_system);
        app.update();

        assert_eq!(app.world().get::<Needs>(pop).unwrap().rest, 0.8);
        assert_eq!(
            app.world().get::<StressTracker>(pop).unwrap().accumulated_stress,
            0.0
        );
    }

    #[test]
    fn test_rest_never_drains_below_zero() {
        let mut app = app_with_background(1.0);
        let pop = spawn_pop(&mut app, 0.001, 0.0);
        app.add_systems(bevy_app::Update, apply_psychic_radiation_system);
        app.update();
        assert_eq!(app.world().get::<Needs>(pop).unwrap().rest, 0.0);
    }

    #[test]
    fn test_void_touched_pops_accrue_stress_faster() {
        let mut app = app_with_background(0.5);
        let plain = spawn_pop(&mut app, 0.8, 0.0);
        let mut traits = Traits::default();
        traits.add(Trait::VoidTouched);
        let touched = app
            .world_mut()
            .spawn((
                Needs::default(),
                StressTracker {
                    accumulated_stress: 0.0,
                },
                traits,
            ))
            .id();
        app.add_systems(bevy_app::Update, apply_psychic_radiation_system);
        app.update();

        let plain_stress = app
            .world()
            .get::<StressTracker>(plain)
            .unwrap()
            .accumulated_stress;
        let touched_stress = app
            .world()
            .get::<StressTracker>(touched)
            .unwrap()
            .accumulated_stress;
        assert!((plain_stress - 0.5).abs() < 1e-6);
        assert!(
            (touched_stress - plain_stress * VOID_TOUCHED_STRESS_MULTIPLIER).abs() < 1e-6,
            "Void-Touched stress {touched_stress} should be {VOID_TOUCHED_STRESS_MULTIPLIER}x plain {plain_stress}"
        );
    }

    #[test]
    fn test_psychic_stress_tips_pop_into_real_breakdown() {
        // A low-morale pop at 98.5 accumulated stress gains +1.0/tick
        // from the breakdown system itself: 99.5, no break. Under a
        // full-intensity background the psychic system adds +1.0
        // more, crossing the 100 threshold through the REAL
        // breakdown machinery.
        let build = |intensity: f32| {
            let mut app = app_with_background(intensity);
            let pop = app
                .world_mut()
                .spawn((
                    Needs {
                        hunger: 0.1,
                        rest: 0.1,
                        leisure: 0.1,
                        hygiene: 0.1,
                    },
                    StressTracker {
                        accumulated_stress: 98.5,
                    },
                ))
                .id();
            app.world_mut()
                .run_system_once(apply_psychic_radiation_system)
                .unwrap();
            app.add_systems(bevy_app::Update, check_stress_breakdown_system);
            app.update();
            app.world()
                .get::<crate::layer1::stress::Breakdown>(pop)
                .is_some()
        };

        assert!(build(1.0), "psychic stress should tip the pop into a breakdown");
        assert!(!build(0.0), "control pop should stay below the threshold");
    }
}
