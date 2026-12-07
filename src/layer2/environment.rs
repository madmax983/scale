//! Layer 2 psychic background radiation (spec 467).
//!
//! Space is not silent. The colony planet periodically drifts through a
//! psychic nebula, and while it does the background radiation swells:
//! Layer 1 pops sleep thin, accumulate stress, and break more often
//! (see `crate::layer1::psychic`). Outside a passage the background is
//! quiet and the colony is exactly as it was before this spec.
//!
//! The driver is a pure function of the tick — no RNG — so passages are
//! deterministic and reproducible in tests and headless playtests.

use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use bevy_ecs::prelude::*;

/// Intensity outside a nebula passage (spec scale: 0.0 = normal).
pub const PSYCHIC_BASELINE: f32 = 0.0;
/// Intensity at the heart of a nebula passage.
pub const PSYCHIC_PASSAGE_PEAK: f32 = 0.85;
/// Full driver cycle length, in ticks.
pub const PSYCHIC_CYCLE_TICKS: u64 = 4000;
/// Tick within the cycle at which a nebula passage begins.
pub const PSYCHIC_PASSAGE_START: u64 = 3000;
/// Tick within the cycle at which a nebula passage ends.
pub const PSYCHIC_PASSAGE_END: u64 = 3600;
/// Ticks spent ramping into and out of a passage.
pub const PSYCHIC_RAMP_TICKS: u64 = 100;
/// Fraction of housing rest restoration lost at intensity 1.0
/// (sleep efficiency floor: even in the loudest sky, sleep still
/// restores at half rate).
pub const PSYCHIC_SLEEP_PENALTY_MAX: f32 = 0.5;

/// Chronicle line sent when a nebula passage begins.
pub const PSYCHIC_PASSAGE_ENTER_TEXT: &str = "The planet drifts into a psychic nebula. The background swells to a scream \u{2014} sleep comes thin, and dreams come loud.";
/// Chronicle line sent when a nebula passage ends.
pub const PSYCHIC_PASSAGE_EXIT_TEXT: &str =
    "The planet emerges from the psychic nebula. The background fades, and the colony sleeps deeply again.";

/// The Layer 2 psychic background level, driven once per simulation
/// tick by [`psychic_background_driver_system`].
#[derive(Resource)]
pub struct PsychicBackground {
    /// Current intensity: 0.0 (normal) to 1.0 (screaming void).
    pub intensity: f32,
    /// Driver tick counter (one increment per simulation tick).
    pub tick: u64,
    /// Whether the driver tick is currently inside a nebula passage.
    pub in_passage: bool,
    /// Headless/debug override: while set, the driver holds this
    /// intensity instead of the cycle value.
    pub override_intensity: Option<f32>,
}

impl Default for PsychicBackground {
    fn default() -> Self {
        Self {
            intensity: PSYCHIC_BASELINE,
            tick: 0,
            in_passage: false,
            override_intensity: None,
        }
    }
}

/// Whether `tick` falls inside a nebula passage.
pub fn psychic_in_passage(tick: u64) -> bool {
    let t = tick % PSYCHIC_CYCLE_TICKS;
    (PSYCHIC_PASSAGE_START..PSYCHIC_PASSAGE_END).contains(&t)
}

/// The deterministic background intensity at `tick`: baseline outside
/// a passage, ramping up over [`PSYCHIC_RAMP_TICKS`], holding at
/// [`PSYCHIC_PASSAGE_PEAK`], then ramping back down.
pub fn psychic_intensity_at(tick: u64) -> f32 {
    if !psychic_in_passage(tick) {
        return PSYCHIC_BASELINE;
    }
    let t = tick % PSYCHIC_CYCLE_TICKS;
    let into = t - PSYCHIC_PASSAGE_START;
    let span = PSYCHIC_PASSAGE_END - PSYCHIC_PASSAGE_START;
    let ramp = if into < PSYCHIC_RAMP_TICKS {
        into as f32 / PSYCHIC_RAMP_TICKS as f32
    } else if into + PSYCHIC_RAMP_TICKS >= span {
        (span - into) as f32 / PSYCHIC_RAMP_TICKS as f32
    } else {
        1.0
    };
    PSYCHIC_BASELINE + (PSYCHIC_PASSAGE_PEAK - PSYCHIC_BASELINE) * ramp
}

/// Sleep efficiency multiplier for a given background intensity:
/// 1.0 in quiet space, down to `1.0 - PSYCHIC_SLEEP_PENALTY_MAX`
/// when the sky is screaming.
pub fn psychic_sleep_efficiency(intensity: f32) -> f32 {
    1.0 - intensity.clamp(0.0, 1.0) * PSYCHIC_SLEEP_PENALTY_MAX
}

/// Layer 2 driver: advance the background one tick. Fires a Major
/// chronicle when a passage begins and a Minor one when it ends.
pub fn psychic_background_driver_system(
    mut background: ResMut<PsychicBackground>,
    mut chronicle: EventWriter<AddChronicleEvent>,
) {
    background.tick += 1;
    let passage = psychic_in_passage(background.tick);
    if passage && !background.in_passage {
        chronicle.send(AddChronicleEvent {
            importance: EventImportance::Major,
            text: PSYCHIC_PASSAGE_ENTER_TEXT.to_string(),
        });
    } else if !passage && background.in_passage {
        chronicle.send(AddChronicleEvent {
            importance: EventImportance::Minor,
            text: PSYCHIC_PASSAGE_EXIT_TEXT.to_string(),
        });
    }
    background.in_passage = passage;
    background.intensity = background
        .override_intensity
        .unwrap_or_else(|| psychic_intensity_at(background.tick));
}

/// Player-facing strings introduced by this spec (IP guard test).
pub fn psychic_public_strings() -> Vec<&'static str> {
    vec![
        PSYCHIC_PASSAGE_ENTER_TEXT,
        PSYCHIC_PASSAGE_EXIT_TEXT,
        "psychic nebula",
        "psychic background radiation",
    ]
}

/// Headless census: `(intensity, in_passage as 0/1)`.
pub fn psychic_stats(world: &mut World) -> (f32, u8) {
    world.init_resource::<PsychicBackground>();
    let bg = world.resource::<PsychicBackground>();
    (bg.intensity, u8::from(bg.in_passage))
}

/// One-line status for the headless `psychic` panel.
pub fn psychic_status_label(world: &mut World) -> String {
    world.init_resource::<PsychicBackground>();
    let bg = world.resource::<PsychicBackground>();
    let phase = if bg.in_passage {
        "inside a psychic nebula passage"
    } else {
        "quiet space"
    };
    let override_note = match bg.override_intensity {
        Some(v) => format!(" (override held at {v:.2})"),
        None => String::new(),
    };
    format!(
        "intensity {:.2} at tick {} \u{2014} {}{}",
        bg.intensity, bg.tick, phase, override_note
    )
}

/// Headless `psychic set/clear`: hold (or release) a manual intensity.
pub fn set_psychic_override(world: &mut World, value: Option<f32>) {
    world.init_resource::<PsychicBackground>();
    let mut bg = world.resource_mut::<PsychicBackground>();
    bg.override_intensity = value.map(|v| v.clamp(0.0, 1.0));
    bg.intensity = bg
        .override_intensity
        .unwrap_or_else(|| psychic_intensity_at(bg.tick));
}

/// Headless `psychic nebula`: jump the driver so the next tick enters
/// a nebula passage.
pub fn force_psychic_passage(world: &mut World) {
    world.init_resource::<PsychicBackground>();
    let mut bg = world.resource_mut::<PsychicBackground>();
    bg.override_intensity = None;
    let cycle_base = bg.tick - (bg.tick % PSYCHIC_CYCLE_TICKS);
    let mut target = cycle_base + PSYCHIC_PASSAGE_START - 1;
    if target < bg.tick {
        target += PSYCHIC_CYCLE_TICKS;
    }
    bg.tick = target;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn driver_world(start_tick: u64) -> (World, Schedule) {
        let mut world = World::new();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(PsychicBackground {
            intensity: psychic_intensity_at(start_tick),
            tick: start_tick,
            in_passage: psychic_in_passage(start_tick),
            override_intensity: None,
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(psychic_background_driver_system);
        (world, schedule)
    }

    fn chronicle_events(world: &World) -> Vec<(EventImportance, String)> {
        let events = world.resource::<Events<AddChronicleEvent>>();
        let mut reader = events.get_cursor();
        reader
            .read(events)
            .map(|e| (e.importance, e.text.clone()))
            .collect()
    }

    #[test]
    fn test_intensity_baseline_outside_passage() {
        for tick in [0, 100, 2999, 3600, 3999, 4000, 6999] {
            assert_eq!(psychic_intensity_at(tick), PSYCHIC_BASELINE, "tick {tick}");
            assert!(!psychic_in_passage(tick), "tick {tick}");
        }
    }

    #[test]
    fn test_intensity_peak_and_ramps() {
        // Hold plateau.
        assert_eq!(psychic_intensity_at(3200), PSYCHIC_PASSAGE_PEAK);
        assert_eq!(psychic_intensity_at(3400), PSYCHIC_PASSAGE_PEAK);
        // Mid-ramp up and down are symmetric at half peak.
        let half = PSYCHIC_BASELINE + (PSYCHIC_PASSAGE_PEAK - PSYCHIC_BASELINE) * 0.5;
        assert!((psychic_intensity_at(3050) - half).abs() < 1e-6);
        assert!((psychic_intensity_at(3550) - half).abs() < 1e-6);
        // Passage edges.
        assert!(psychic_in_passage(3000));
        assert!(psychic_in_passage(3599));
        // Cycle wraps.
        assert_eq!(psychic_intensity_at(7200), PSYCHIC_PASSAGE_PEAK);
    }

    #[test]
    fn test_sleep_efficiency_curve() {
        assert_eq!(psychic_sleep_efficiency(0.0), 1.0);
        assert_eq!(psychic_sleep_efficiency(1.0), 0.5);
        assert!((psychic_sleep_efficiency(0.85) - 0.575).abs() < 1e-6);
        // Out-of-range intensities clamp.
        assert_eq!(psychic_sleep_efficiency(2.0), 0.5);
        assert_eq!(psychic_sleep_efficiency(-1.0), 1.0);
    }

    #[test]
    fn test_driver_chronicles_passage_entry_and_exit() {
        let (mut world, mut schedule) = driver_world(PSYCHIC_PASSAGE_START - 1);
        schedule.run(&mut world);
        {
            let bg = world.resource::<PsychicBackground>();
            assert!(bg.in_passage);
            assert_eq!(bg.tick, PSYCHIC_PASSAGE_START);
        }
        let events = chronicle_events(&world);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, EventImportance::Major);
        assert_eq!(events[0].1, PSYCHIC_PASSAGE_ENTER_TEXT);

        // Fast-forward to the last passage tick; one more run exits.
        world.resource_mut::<PsychicBackground>().tick = PSYCHIC_PASSAGE_END - 1;
        schedule.run(&mut world);
        let bg = world.resource::<PsychicBackground>();
        assert!(!bg.in_passage);
        assert_eq!(bg.intensity, PSYCHIC_BASELINE);
        // A fresh cursor re-reads retained events: entry + exit.
        let events = chronicle_events(&world);
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].0, EventImportance::Minor);
        assert_eq!(events[1].1, PSYCHIC_PASSAGE_EXIT_TEXT);
    }

    #[test]
    fn test_driver_override_holds_intensity() {
        let (mut world, mut schedule) = driver_world(100);
        set_psychic_override(&mut world, Some(0.3));
        schedule.run(&mut world);
        assert_eq!(world.resource::<PsychicBackground>().intensity, 0.3);
        set_psychic_override(&mut world, None);
        assert_eq!(
            world.resource::<PsychicBackground>().intensity,
            PSYCHIC_BASELINE
        );
    }

    #[test]
    fn test_force_passage_enters_on_next_tick() {
        let mut world = World::new();
        world.init_resource::<Events<AddChronicleEvent>>();
        world.insert_resource(PsychicBackground::default());
        force_psychic_passage(&mut world);
        let mut schedule = Schedule::default();
        schedule.add_systems(psychic_background_driver_system);
        schedule.run(&mut world);
        let bg = world.resource::<PsychicBackground>();
        assert!(bg.in_passage);
        assert_eq!(bg.tick % PSYCHIC_CYCLE_TICKS, PSYCHIC_PASSAGE_START);
    }

    #[test]
    fn test_ip_guard_no_borrowed_terms() {
        let banned = [
            "warhammer",
            "the warp",
            "40k",
            "dune",
            "star trek",
            "star wars",
            "the force",
            "jedi",
            "cthulhu",
            "lovecraft",
            "babylon 5",
            "wh40k",
        ];
        for text in psychic_public_strings() {
            let lower = text.to_ascii_lowercase();
            for term in banned {
                assert!(
                    !lower.contains(term),
                    "{text} contains banned term {term}"
                );
            }
        }
    }
}
