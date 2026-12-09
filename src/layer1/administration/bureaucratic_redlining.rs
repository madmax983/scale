//! Spec 473: Bureaucratic Redlining.
//!
//! Dezoning a sector (`ZoneType::Dezoned` on the global [`ZoneGrid`])
//! cuts it off from the colony grid: power consumers inside stop
//! drawing upkeep, and resident pops become **Stateless** — they leave
//! their guild faction, stop receiving wages through the economy tick
//! (`pay_wage` refuses Stateless pops, so no tax base flows from them),
//! and the dezoned area probabilistically creeps into adjacent zoned
//! tiles. Squatter raids and `Squalor` visuals are the cheap REFACTOR
//! hooks from the spec.
//!
//! Grounding audit (spec sketch vs. real codebase):
//! * The sketch's `Zone` component / `HomeZone` / `PowerGridNode` /
//!   `ColonySecurity` do not exist. Zones are the global [`ZoneGrid`]
//!   resource (Spec 056); the grid node is the real `PowerConsumer`
//!   component (Spec 042); residence is a pop's `GridPosition` tile.
//! * The sketch's `Faction::Colony` maps to the real guild factions;
//!   the Architect directed `FactionId::Stateless` (which already
//!   existed in Spec 068's faction table) for converted residents.
//! * There is no per-tile water-upkeep component in Layer 1, so grid
//!   disconnection targets `PowerConsumer` — the only upkeep consumer.
//! * "Low security" (the sketch's `ColonySecurity`) maps to the real
//!   edict lane: active `Policy::MartialLaw` halves the spread rate
//!   (see [`stateless_spread_chance`]).
//!
//! [`ZoneGrid`]: crate::layer1::administration::zone::ZoneGrid

use crate::layer1::administration::zone::{ZoneGrid, ZoneType};
use crate::layer1::energy::PowerConsumer;
use crate::layer1::entities::pop::Pop;
use crate::layer1::map::GridPosition;
use crate::layer1::social::factions::{FactionId, FactionMember};
use bevy_ecs::prelude::*;

pub fn bureaucratic_redlining_system(
    mut commands: Commands,
    zone_grid: Res<ZoneGrid>,
    mut power_consumers: Query<(&GridPosition, &mut PowerConsumer)>,
    mut pops: Query<(Entity, &GridPosition, &mut FactionMember), With<Pop>>,
) {
    // Disable power consumers in Dezoned areas
    for (pos, mut consumer) in power_consumers.iter_mut() {
        if zone_grid.get(pos.x, pos.y) == ZoneType::Dezoned {
            consumer.active = false;
        }
    }

    // Convert pops in Dezoned areas to Stateless faction
    for (entity, pos, mut faction_member) in pops.iter_mut() {
        if zone_grid.get(pos.x, pos.y) == ZoneType::Dezoned {
            faction_member.faction_id = Some(FactionId::Stateless);
            commands.entity(entity).insert(Stateless);
        }
    }
}

pub fn stateless_squatter_raid_system(
    mut commands: Commands,
    zone_grid: Res<ZoneGrid>,
    pops: Query<(Entity, &GridPosition, &FactionMember), With<Pop>>,
) {
    let mut rng = rand::thread_rng();
    use rand::Rng;

    // Low chance to spawn a raid per tick
    if rng.gen::<f32>() > 0.05 {
        return;
    }

    // Find a stateless pop to initiate the raid
    let mut stateless_pops = Vec::new();
    for (entity, pos, faction_member) in pops.iter() {
        if faction_member.faction_id == Some(FactionId::Stateless) {
            stateless_pops.push((entity, *pos));
        }
    }

    if stateless_pops.is_empty() {
        return;
    }

    use rand::seq::SliceRandom;
    if let Some(&(pop_entity, pos)) = stateless_pops.choose(&mut rng) {
        // Find adjacent non-dezoned zones
        let mut valid_targets = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = pos.x + dx;
                let ny = pos.y + dy;

                if nx >= 0
                    && ny >= 0
                    && zone_grid.get(nx, ny) != ZoneType::Dezoned
                    && zone_grid.get(nx, ny) != ZoneType::None
                {
                    valid_targets.push((nx, ny));
                }
            }
        }

        if !valid_targets.is_empty() {
            // Draft the pop to simulate a raid hook
            commands
                .entity(pop_entity)
                .insert(crate::layer1::combat::Drafted);
        }
    }
}

#[derive(Component)]
pub struct Squalor;

pub fn apply_squatter_visuals_system(
    mut commands: Commands,
    zone_grid: Res<ZoneGrid>,
    query: Query<(Entity, &GridPosition, Option<&Squalor>)>,
) {
    for (entity, pos, squalor) in query.iter() {
        if zone_grid.get(pos.x, pos.y) == ZoneType::Dezoned {
            if squalor.is_none() {
                commands.entity(entity).insert(Squalor);
            }
        } else {
            if squalor.is_some() {
                commands.entity(entity).remove::<Squalor>();
            }
        }
    }
}

pub fn stateless_expansion_system(
    mut zone_grid: ResMut<ZoneGrid>,
    security: Option<Res<crate::layer1::edicts::ColonyPolicies>>,
) {
    let mut to_dezone = Vec::new();
    let width = zone_grid.width;
    let height = zone_grid.height;

    let spread_chance = stateless_spread_chance(security.as_deref());

    // Simple probability approach (as instructed by GREEN phase but adapted for resource)
    for y in 0..height {
        for x in 0..width {
            if zone_grid.get(x as i32, y as i32) == ZoneType::Dezoned {
                // Check neighbors
                let neighbors = [
                    (x as i32 + 1, y as i32),
                    (x as i32 - 1, y as i32),
                    (x as i32, y as i32 + 1),
                    (x as i32, y as i32 - 1),
                ];

                for (nx, ny) in neighbors {
                    if zone_grid.get(nx, ny) != ZoneType::Dezoned
                        && zone_grid.get(nx, ny) != ZoneType::None
                        && rand::random::<f32>() < spread_chance
                    {
                        to_dezone.push((nx, ny));
                    }
                }
            }
        }
    }

    for (x, y) in to_dezone {
        zone_grid.set(x, y, ZoneType::Dezoned);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer1::administration::zone::{ZoneGrid, ZoneType};
    use crate::layer1::energy::PowerConsumer;
    use crate::layer1::entities::pop::Pop;
    use crate::layer1::map::GridPosition;
    use crate::layer1::social::factions::{FactionId, FactionMember};

    #[test]
    fn test_dezoning_disables_grid_and_creates_stateless_faction() {
        let mut world = World::new();

        let mut zone_grid = ZoneGrid::new(10, 10);
        zone_grid.set(5, 5, ZoneType::Dezoned);
        world.insert_resource(zone_grid);

        let node_entity = world
            .spawn((
                PowerConsumer {
                    active: true,
                    demand: 10.0,
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id();

        let pop_entity = world
            .spawn((
                Pop,
                FactionMember {
                    faction_id: Some(FactionId::MinersGuild),
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id();

        let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
            &mut world,
            bureaucratic_redlining_system,
        );

        let consumer = world.get::<PowerConsumer>(node_entity).unwrap();
        assert!(
            !consumer.active,
            "PowerConsumer should be disabled in dezoned zone"
        );

        let faction = world.get::<FactionMember>(pop_entity).unwrap();
        assert_eq!(
            faction.faction_id,
            Some(FactionId::Stateless),
            "Pop faction should be 'Stateless'"
        );
    }

    #[test]
    fn test_apply_squatter_visuals_system() {
        let mut world = World::new();

        let mut zone_grid = ZoneGrid::new(10, 10);
        zone_grid.set(5, 5, ZoneType::Dezoned); // Redlined zone
        world.insert_resource(zone_grid);

        let entity = world.spawn((GridPosition { x: 5, y: 5 },)).id();

        let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
            &mut world,
            apply_squatter_visuals_system,
        );

        assert!(
            world.get::<Squalor>(entity).is_some(),
            "Entities in dezoned areas should get Squalor component"
        );

        // Now change it to normal zone and verify removal
        let mut zone_grid2 = world.resource_mut::<ZoneGrid>();
        zone_grid2.set(5, 5, ZoneType::None);

        let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
            &mut world,
            apply_squatter_visuals_system,
        );

        assert!(
            world.get::<Squalor>(entity).is_none(),
            "Entities in normal areas should lose Squalor component"
        );
    }

    #[test]
    fn test_stateless_squatter_raid_system() {
        let mut world = World::new();

        let mut zone_grid = ZoneGrid::new(10, 10);
        zone_grid.set(5, 5, ZoneType::Dezoned); // Redlined zone
        zone_grid.set(6, 5, ZoneType::Bedroom); // Adjacent normal zone
        world.insert_resource(zone_grid);

        let pop_entity = world
            .spawn((
                Pop,
                FactionMember {
                    faction_id: Some(FactionId::Stateless),
                },
                GridPosition { x: 5, y: 5 },
            ))
            .id();

        // Run the system enough times to overcome RNG
        let mut drafted = false;
        for _ in 0..1000 {
            let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
                &mut world,
                stateless_squatter_raid_system,
            );
            if world
                .get::<crate::layer1::combat::Drafted>(pop_entity)
                .is_some()
            {
                drafted = true;
                break;
            }
        }

        assert!(
            drafted,
            "Stateless pop should eventually be drafted for a raid"
        );
    }

    #[test]
    fn test_stateless_faction_spreads_to_adjacent_zones() {
        let mut world = World::new();

        let mut zone_grid = ZoneGrid::new(10, 10);
        zone_grid.set(5, 5, ZoneType::Dezoned); // Redlined zone
        zone_grid.set(6, 5, ZoneType::Bedroom); // Adjacent normal zone
        world.insert_resource(zone_grid);

        // We use a high probability via mocking or simply run the system multiple times to trigger the spread.
        // For testing, we mock RNG or just test the logic that the system executes.
        // As rand::random is used, we can't easily mock it without rewriting the system, so we will run it
        // many times to practically guarantee a spread, or just acknowledge it's stochastic.

        // Actually, to make it deterministic, we could inject a seed or just trust the logic.
        // Let's run it 1000 times. The chance of not spreading is (0.99)^1000 = 4.3e-5, which is low.
        // But the spread system just looks for adjacent Non-Dezoned, Non-None zones.

        let mut spread = false;
        for _ in 0..1000 {
            let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
                &mut world,
                stateless_expansion_system,
            );
            let grid = world.resource::<ZoneGrid>();
            if grid.get(6, 5) == ZoneType::Dezoned {
                spread = true;
                break;
            }
        }

        assert!(
            spread,
            "Stateless faction should have spread to adjacent zone"
        );
    }
}

// ---------------------------------------------------------------------------
// Spec 473 MVP completion: explicit redline action, Stateless marker,
// spread-rate seam, and census helpers (headless / STATS).
// ---------------------------------------------------------------------------

/// Notice printed when a sector is redlined (original wording only).
pub const REDLINE_NOTICE: &str =
    "Sector dezoned by administrative order. Grid upkeep severed; residents are Stateless now.";

/// Marker: this pop lives in a dezoned sector and belongs to the
/// Stateless faction. Stateless pops are excluded from the economy
/// tick (see `pay_wage`) and from normal faction satisfaction.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Stateless;

/// Player / director action: redline (dezone) a rectangle of tiles.
/// Carries grid coordinates because zones live on the global
/// [`ZoneGrid`], not on entities (Architect's adaptation note).
#[derive(Event, Debug, Clone, Copy)]
pub struct RedlineZoneEvent {
    /// West edge (tile x).
    pub x: i32,
    /// North edge (tile y).
    pub y: i32,
    /// Width in tiles.
    pub w: i32,
    /// Height in tiles.
    pub h: i32,
}

/// Dezone a rectangle on the grid. Returns tiles changed.
pub fn redline_rect(zone_grid: &mut ZoneGrid, x: i32, y: i32, w: i32, h: i32) -> usize {
    let mut changed = 0;
    for dy in 0..h.max(0) {
        for dx in 0..w.max(0) {
            let (tx, ty) = (x + dx, y + dy);
            if zone_grid.get(tx, ty) != ZoneType::Dezoned {
                zone_grid.set(tx, ty, ZoneType::Dezoned);
                changed += 1;
            }
        }
    }
    changed
}

/// Per-tile, per-tick probability that a dezoned tile's Stateless
/// area spreads into one adjacent zoned tile. Base 1%; active
/// Martial Law (the real "security" lane) halves it.
#[must_use]
pub fn stateless_spread_chance(policies: Option<&crate::layer1::edicts::ColonyPolicies>) -> f32 {
    match policies {
        Some(p) if p.is_active(crate::layer1::edicts::Policy::MartialLaw) => 0.005,
        _ => 0.01,
    }
}

/// Handle [`RedlineZoneEvent`]s: dezone the rect. Power/wage/faction
/// consequences land on the same tick via `bureaucratic_redlining_system`.
pub fn execute_redlining_system(
    mut events: EventReader<RedlineZoneEvent>,
    mut zone_grid: ResMut<ZoneGrid>,
) {
    for event in events.read() {
        redline_rect(&mut zone_grid, event.x, event.y, event.w, event.h);
    }
}

/// Census for headless / STATS: (dezoned tiles, stateless pops).
#[must_use]
pub fn redlining_census(world: &mut World) -> (usize, usize) {
    let tiles = world
        .get_resource::<ZoneGrid>()
        .map(|g| g.grid.iter().filter(|z| **z == ZoneType::Dezoned).count())
        .unwrap_or(0);
    let pops = world
        .query::<&FactionMember>()
        .iter(world)
        .filter(|m| m.faction_id == Some(FactionId::Stateless))
        .count();
    (tiles, pops)
}

#[cfg(test)]
mod tests473 {
    use super::*;
    use crate::layer1::economy::Wallet;

    #[test]
    fn test_redline_event_removes_upkeep_and_creates_stateless() {
        // Spec 473 RED test 1, adapted: Zone component -> ZoneGrid rect,
        // PowerGridNode -> PowerConsumer, HomeZone -> GridPosition tile,
        // Faction::Colony -> a real guild faction.
        let mut world = World::new();
        world.insert_resource(ZoneGrid::new(10, 10));
        world.init_resource::<Events<RedlineZoneEvent>>();
        let node = world
            .spawn((
                PowerConsumer { active: true, demand: 50.0 },
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        let pop = world
            .spawn((
                Pop,
                FactionMember { faction_id: Some(FactionId::MinersGuild) },
                GridPosition { x: 5, y: 5 },
            ))
            .id();
        world
            .resource_mut::<Events<RedlineZoneEvent>>()
            .send(RedlineZoneEvent { x: 5, y: 5, w: 1, h: 1 });
        let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
            &mut world,
            execute_redlining_system,
        );
        assert_eq!(world.resource::<ZoneGrid>().get(5, 5), ZoneType::Dezoned);
        let _ = bevy_ecs::system::RunSystemOnce::run_system_once(
            &mut world,
            bureaucratic_redlining_system,
        );
        assert!(
            !world.get::<PowerConsumer>(node).unwrap().active,
            "redlining must sever power upkeep"
        );
        assert_eq!(
            world.get::<FactionMember>(pop).unwrap().faction_id,
            Some(FactionId::Stateless)
        );
        assert!(world.get::<Stateless>(pop).is_some());
    }

    #[test]
    fn test_stateless_pops_are_excluded_from_economy_tick() {
        // REFACTOR taxation hook: pay_wage is the real economy tick
        // seam; Stateless pops receive nothing (no wages, no tax base).
        let mut world = World::new();
        let stateless = world
            .spawn((
                Wallet { credits: 10.0 },
                FactionMember { faction_id: Some(FactionId::Stateless) },
                Stateless,
            ))
            .id();
        let citizen = world
            .spawn((
                Wallet { credits: 10.0 },
                FactionMember { faction_id: Some(FactionId::MinersGuild) },
            ))
            .id();
        crate::layer1::economy::pay_wage(&mut world, stateless, 5.0);
        crate::layer1::economy::pay_wage(&mut world, citizen, 5.0);
        assert_eq!(world.get::<Wallet>(stateless).unwrap().credits, 10.0);
        assert_eq!(world.get::<Wallet>(citizen).unwrap().credits, 15.0);
    }

    #[test]
    fn test_spread_chance_halved_under_martial_law() {
        assert!((stateless_spread_chance(None) - 0.01).abs() < f32::EPSILON);
        let mut policies = crate::layer1::edicts::ColonyPolicies::default();
        assert!((stateless_spread_chance(Some(&policies)) - 0.01).abs() < f32::EPSILON);
        policies.enable(crate::layer1::edicts::Policy::MartialLaw);
        assert!((stateless_spread_chance(Some(&policies)) - 0.005).abs() < f32::EPSILON);
    }

    #[test]
    fn test_ip_guard_no_borrowed_names() {
        for banned in [
            "HOLC",
            "Home Owners",
            "Federal Housing",
            "apartheid",
            "ghetto",
            "redlining district",
        ] {
            assert!(
                !REDLINE_NOTICE.contains(banned),
                "banned term {banned} in redline notice"
            );
        }
    }
}
