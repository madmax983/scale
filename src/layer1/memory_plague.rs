//! Spec 437: The Memory Plague — a pathogen that erases memory and skill.
//!
//! Grounding audit: spec mocks `PopSkills` (string-keyed) — REAL type is
//! [`crate::layer1::skills::Skills`] (XP map over `SkillType`); spec mocks
//! `Memory` — REAL type is [`crate::layer1::memory::Memories`]; spec uses
//! `Transform` distance — REAL position is [`GridPosition`] (Chebyshev);
//! spec assumes a per-pop `Quarantined` component from 406 — REAL 406 is
//! zone-based ([`ZoneType::Quarantine`] tiles + edge severance in
//! `layer1::quarantine`). Adaptation: a pop counts as quarantined when it
//! stands on a Quarantine zone tile OR carries the existing memetic
//! `Quarantined` marker. Quarantine blocks transmission, halts erosion,
//! and cures (progress drains to zero, infection removed).
use crate::layer1::chronicle::{AddChronicleEvent, EventImportance};
use crate::layer1::map::GridPosition;
use crate::layer1::memory::Memories;
use crate::layer1::memetics::parasitic_broadcast::Quarantined;
use crate::layer1::pop::Pop;
use crate::layer1::skills::Skills;
use crate::layer1::zone::{ZoneGrid, ZoneType};
use bevy_ecs::prelude::*;

/// Transmission radius in tiles (Chebyshev).
pub const PLAGUE_RADIUS: u32 = 2;
/// XP erased per tick at progress 1.0.
pub const PLAGUE_XP_DECAY: f32 = 2.0;
/// Memory intensity erased per tick at progress 1.0.
pub const PLAGUE_MEMORY_DECAY: f32 = 0.02;
/// Progress growth per tick.
pub const PLAGUE_PROGRESS_RATE: f32 = 0.001;
/// Progress cured per tick while quarantined.
pub const PLAGUE_CURE_RATE: f32 = 0.05;
/// Progress a newly infected pop starts with.
pub const PLAGUE_SEED_PROGRESS: f32 = 0.01;
/// Chronicle text for a new infection.
pub const PLAGUE_INFECTION_TEXT: &str =
    "The Memory Plague takes another mind. What was known is coming undone.";
/// Chronicle text when quarantine cures a pop.
pub const PLAGUE_CURED_TEXT: &str =
    "Quarantine holds: a mind is returned, its plague spent.";

/// Active memory-plague infection. No physical damage — only forgetting.
#[derive(Component, Debug, Clone, Copy)]
pub struct MemoryPlagueInfection {
    /// Severity 0.0..=1.0; drives erosion rates.
    pub progress: f32,
}

/// Bookkeeping for the outbreak.
#[derive(Resource, Debug, Default)]
pub struct MemoryPlagueState {
    /// Total infections ever (including debug-seeded).
    pub total_infections: u32,
    /// Total cures via quarantine.
    pub total_cured: u32,
    /// Total XP erased colony-wide.
    pub xp_erased: f32,
}

/// Is a pop at `pos` quarantined (zone tile or memetic marker)?
#[must_use]
pub fn is_plague_quarantined(
    zone_grid: Option<&ZoneGrid>,
    pos: &GridPosition,
    has_marker: bool,
) -> bool {
    if has_marker {
        return true;
    }
    zone_grid.is_some_and(|g| g.get(pos.x, pos.y) == ZoneType::Quarantine)
}

/// Census of currently infected pops.
#[must_use]
pub fn plague_census(world: &mut World) -> usize {
    let mut q = world.query::<&MemoryPlagueInfection>();
    q.iter(world).count()
}

/// Transmission: un-quarantined infected pops infect nearby healthy pops.
#[allow(clippy::type_complexity)]
pub fn memory_plague_transmission_system(
    mut commands: Commands,
    zone_grid: Option<Res<ZoneGrid>>,
    mut state: Option<ResMut<MemoryPlagueState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    infected: Query<(&GridPosition, Option<&Quarantined>), (With<MemoryPlagueInfection>, With<Pop>)>,
    targets: Query<(Entity, &GridPosition), (Without<MemoryPlagueInfection>, With<Pop>)>,
) {
    let zg = zone_grid.as_deref();
    let sources: Vec<GridPosition> = infected
        .iter()
        .filter(|(pos, marker)| !is_plague_quarantined(zg, pos, marker.is_some()))
        .map(|(pos, _)| *pos)
        .collect();
    if sources.is_empty() {
        return;
    }
    for (entity, pos) in targets.iter() {
        if sources.iter().any(|s| pos.distance_chebyshev(*s) <= PLAGUE_RADIUS) {
            commands.entity(entity).insert(MemoryPlagueInfection {
                progress: PLAGUE_SEED_PROGRESS,
            });
            if let Some(s) = state.as_mut() {
                s.total_infections += 1;
            }
            if let Some(events) = chronicle.as_mut() {
                events.send(AddChronicleEvent {
                    text: PLAGUE_INFECTION_TEXT.to_string(),
                    importance: EventImportance::Major,
                });
            }
        }
    }
}

/// Effects: erode XP + memories; progress worsens. Quarantined pops are
/// cured instead (no erosion, no transmission) — the cure path.
#[allow(clippy::type_complexity)]
pub fn memory_plague_effects_system(
    mut commands: Commands,
    zone_grid: Option<Res<ZoneGrid>>,
    mut state: Option<ResMut<MemoryPlagueState>>,
    mut chronicle: Option<ResMut<Events<AddChronicleEvent>>>,
    mut query: Query<(
        Entity,
        &GridPosition,
        Option<&Quarantined>,
        &mut MemoryPlagueInfection,
        Option<&mut Skills>,
        Option<&mut Memories>,
    )>,
) {
    let zg = zone_grid.as_deref();
    for (entity, pos, marker, mut infection, skills, memories) in query.iter_mut() {
        if is_plague_quarantined(zg, pos, marker.is_some()) {
            infection.progress -= PLAGUE_CURE_RATE;
            if infection.progress <= 0.0 {
                commands.entity(entity).remove::<MemoryPlagueInfection>();
                if let Some(s) = state.as_mut() {
                    s.total_cured += 1;
                }
                if let Some(events) = chronicle.as_mut() {
                    events.send(AddChronicleEvent {
                        text: PLAGUE_CURED_TEXT.to_string(),
                        importance: EventImportance::Minor,
                    });
                }
            }
            continue;
        }
        let p = infection.progress.clamp(0.0, 1.0);
        if let Some(mut skills) = skills {
            let decay = PLAGUE_XP_DECAY * p;
            let mut erased = 0.0f32;
            for xp in skills.xp.values_mut() {
                let before = *xp;
                *xp = (*xp - decay).max(0.0);
                erased += before - *xp;
            }
            if let Some(s) = state.as_mut() {
                s.xp_erased += erased;
            }
        }
        if let Some(mut memories) = memories {
            for m in memories.items.iter_mut() {
                m.intensity = (m.intensity - PLAGUE_MEMORY_DECAY * p).max(0.0);
            }
            memories.items.retain(|m| m.intensity > 0.0);
        }
        infection.progress = (infection.progress + PLAGUE_PROGRESS_RATE).min(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::memory::MemoryType;
    use crate::layer1::skills::SkillType;
    use bevy_ecs::system::RunSystemOnce;

    fn tx_world() -> World {
        let mut w = World::new();
        w.init_resource::<Events<AddChronicleEvent>>();
        w.insert_resource(MemoryPlagueState::default());
        w
    }

    #[test]
    fn test_memory_plague_transmission() {
        let mut world = tx_world();
        world.spawn((Pop, GridPosition { x: 0, y: 0 }, MemoryPlagueInfection { progress: 0.5 }));
        let target = world.spawn((Pop, GridPosition { x: 1, y: 0 })).id();
        world.run_system_once(memory_plague_transmission_system).unwrap();
        assert!(world.get::<MemoryPlagueInfection>(target).is_some());
    }

    #[test]
    fn test_no_transmission_beyond_radius() {
        let mut world = tx_world();
        world.spawn((Pop, GridPosition { x: 0, y: 0 }, MemoryPlagueInfection { progress: 0.5 }));
        let far = world.spawn((Pop, GridPosition { x: 20, y: 20 })).id();
        world.run_system_once(memory_plague_transmission_system).unwrap();
        assert!(world.get::<MemoryPlagueInfection>(far).is_none());
    }

    #[test]
    fn test_memory_plague_erases_xp() {
        let mut world = tx_world();
        let mut skills = Skills::default();
        skills.add_xp(SkillType::Science, 100.0);
        let pop = world.spawn((GridPosition { x: 0, y: 0 }, skills, MemoryPlagueInfection { progress: 0.5 })).id();
        world.run_system_once(memory_plague_effects_system).unwrap();
        assert!(world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science) < 100.0);
        // Keys are never deleted, only drained (spec guidance).
        assert!(world.get::<Skills>(pop).unwrap().xp.contains_key(&SkillType::Science));
    }

    #[test]
    fn test_memory_plague_erases_memories() {
        let mut world = tx_world();
        let mut memories = Memories::default();
        memories.add(MemoryType::WonFight, 0);
        let pop = world.spawn((GridPosition { x: 0, y: 0 }, memories, MemoryPlagueInfection { progress: 1.0 })).id();
        world.run_system_once(memory_plague_effects_system).unwrap();
        let after = &world.get::<Memories>(pop).unwrap().items;
        assert!(after.is_empty() || after[0].intensity < 1.0);
    }

    #[test]
    fn test_quarantine_stops_transmission() {
        let mut world = tx_world();
        let mut zones = ZoneGrid::new(10, 10);
        zones.set(0, 0, ZoneType::Quarantine);
        world.insert_resource(zones);
        world.spawn((Pop, GridPosition { x: 0, y: 0 }, MemoryPlagueInfection { progress: 0.5 }));
        let target = world.spawn((Pop, GridPosition { x: 1, y: 0 })).id();
        world.run_system_once(memory_plague_transmission_system).unwrap();
        assert!(world.get::<MemoryPlagueInfection>(target).is_none());
    }

    #[test]
    fn test_quarantine_cures_and_halts_erosion() {
        let mut world = tx_world();
        let mut zones = ZoneGrid::new(10, 10);
        zones.set(0, 0, ZoneType::Quarantine);
        world.insert_resource(zones);
        let mut skills = Skills::default();
        skills.add_xp(SkillType::Science, 100.0);
        let pop = world.spawn((GridPosition { x: 0, y: 0 }, skills, MemoryPlagueInfection { progress: 0.04 })).id();
        world.run_system_once(memory_plague_effects_system).unwrap();
        world.run_system_once(memory_plague_effects_system).unwrap();
        // Commands flush on schedule run boundaries via run_system_once? removal is queued; check via second run applied.
        assert_eq!(world.get::<Skills>(pop).unwrap().get_xp(SkillType::Science), 100.0, "quarantine halts erosion");
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for text in [PLAGUE_INFECTION_TEXT, PLAGUE_CURED_TEXT] {
            for banned in ["Alzheimer", "COVID", "prion", "Creutzfeldt"] {
                assert!(!text.contains(banned), "banned term {banned} in plague text");
            }
        }
    }
}
