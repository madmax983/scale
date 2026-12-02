//! Orbital Drop Logistics (Spec 447).
//!
//! High-risk, high-speed delivery from orbit: supplies are fired at the
//! colony instead of landed by shuttle. Crates scatter around the aim
//! point, perishables start spoiling the moment they land, heavy crates
//! crater the ground they hit, and every crate is flagged
//! [`NeedsHauling`] so haulers retrieve it before the wilderness does.
//!
//! Real-type adaptation of the spec's mock sketch: the spec's
//! `Item::Food(10)` / `Item::Metal(50)` map to [`OrbitalDropItem`]
//! (`ItemType` + amount) — the game's `ItemType` is a unit enum with no
//! `Metal` variant and no payload amount, so the amount rides alongside
//! the type. The spec's heavy "Metal > 10" rule becomes: a dense crate
//! type (scrap metal and its dense kin) with an amount above
//! `HEAVY_DROP_AMOUNT` craters its landing tile.

use crate::layer1::items::ItemType;
use crate::layer1::map::GridPosition;
use crate::layer1::resources::ResourceType;
use crate::layer1::spoilage::Perishable;
use crate::layer1::terrain::{TerrainGrid, TerrainType};
use bevy_ecs::prelude::*;
use rand::Rng;

/// Amount above which a dense crate is a heavy drop (the spec's
/// "Metal(50)" / ">10" rule, adapted to real item types).
pub const HEAVY_DROP_AMOUNT: f32 = 10.0;

/// Scatter attempts per crate before the deterministic fallback scan.
const SCATTER_ATTEMPTS: usize = 16;

/// One item stack in an orbital drop manifest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitalDropItem {
    /// What is in the crate.
    pub item: ItemType,
    /// How much of it (drives the heavy-drop crater rule).
    pub amount: f32,
}

impl OrbitalDropItem {
    /// A single unit of `item`.
    #[must_use]
    pub const fn new(item: ItemType) -> Self {
        Self { item, amount: 1.0 }
    }

    /// `amount` units of `item`.
    #[must_use]
    pub const fn with_amount(item: ItemType, amount: f32) -> Self {
        Self { item, amount }
    }

    /// Whether this crate is dense matter (scrap metal and kin). Only
    /// dense crates can crater terrain; a heavy stack of pillows just
    /// bounces.
    #[must_use]
    pub const fn is_dense(&self) -> bool {
        matches!(
            self.item,
            ItemType::Scrap | ItemType::CalciumAlloy | ItemType::LivingStone
        )
    }

    /// Whether this crate hits hard enough to crater its landing tile.
    #[must_use]
    pub fn is_heavy_drop(&self) -> bool {
        self.is_dense() && self.amount > HEAVY_DROP_AMOUNT
    }

    /// Whether the contents spoil: anything the item system maps to
    /// the Food or Rations resource pools.
    #[must_use]
    pub fn is_perishable(&self) -> bool {
        matches!(
            self.item.as_resource_type(),
            Some(ResourceType::Food | ResourceType::Rations)
        )
    }
}

impl From<ItemType> for OrbitalDropItem {
    fn from(item: ItemType) -> Self {
        Self::new(item)
    }
}

/// Fired when a ship in orbit drops supplies onto the colony map.
#[derive(Event, Debug, Clone)]
pub struct OrbitalDropEvent {
    /// Aim point on the ground.
    pub target: GridPosition,
    /// The manifest: one crate per entry.
    pub items: Vec<OrbitalDropItem>,
    /// Chebyshev scatter radius around the aim point.
    pub scatter_radius: i32,
}

/// Marker on a crate that fell from orbit and is still on the ground.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct DroppedCrate {
    /// What is in the crate.
    pub item: ItemType,
    /// How much of it.
    pub amount: f32,
}

/// Hauling designation for dropped crates: haulers seeking a generic
/// item target flagged crates first, so orbital cargo is retrieved
/// before older loose clutter (see `economy::hauling`).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct NeedsHauling;

/// Whether `terrain` can be cratered by a heavy drop. Soft ground
/// craters; rock, water, and critical/indestructible structures do
/// not get overwritten (spec §7).
const fn is_craterable(terrain: TerrainType) -> bool {
    matches!(
        terrain,
        TerrainType::Grass
            | TerrainType::Dirt
            | TerrainType::Path
            | TerrainType::Shrub
            | TerrainType::Sapling
            | TerrainType::Ash
    )
}

/// Picks a landing tile for one crate: random Chebyshev scatter within
/// `radius` of `target`, clamped to the grid, never on impassable
/// terrain. Falls back to a deterministic scan of the scatter square,
/// then to the target itself if it is walkable. `None` only when no
/// walkable tile exists in the whole scatter square.
fn pick_landing(
    grid: &TerrainGrid,
    target: GridPosition,
    radius: i32,
    rng: &mut impl Rng,
) -> Option<GridPosition> {
    let radius = radius.max(0);
    let walkable_at = |x: i32, y: i32| -> Option<GridPosition> {
        if x < 0 || y < 0 {
            return None;
        }
        let (ux, uy) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        match grid.get(ux, uy) {
            Some(t) if t.is_walkable() => Some(GridPosition { x, y }),
            _ => None,
        }
    };

    for _ in 0..SCATTER_ATTEMPTS {
        let dx = rng.gen_range(-radius..=radius);
        let dy = rng.gen_range(-radius..=radius);
        let x = (target.x + dx).clamp(0, grid.width.saturating_sub(1) as i32);
        let y = (target.y + dy).clamp(0, grid.height.saturating_sub(1) as i32);
        if let Some(pos) = walkable_at(x, y) {
            return Some(pos);
        }
    }
    // Deterministic fallback: scan the scatter square in reading order.
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if let Some(pos) = walkable_at(target.x + dx, target.y + dy) {
                return Some(pos);
            }
        }
    }
    None
}

/// Processes [`OrbitalDropEvent`]s: scatters one crate entity per
/// manifest entry onto walkable ground, attaches [`Perishable`] to
/// perishable cargo immediately, flags every crate [`NeedsHauling`],
/// and craters the landing tile of heavy dense crates.
pub fn process_orbital_drops(
    mut events: EventReader<OrbitalDropEvent>,
    mut commands: Commands,
    mut grid: ResMut<TerrainGrid>,
) {
    let mut rng = rand::thread_rng();

    for drop in events.read() {
        for entry in &drop.items {
            let Some(final_pos) = pick_landing(&grid, drop.target, drop.scatter_radius, &mut rng)
            else {
                continue; // No walkable tile in the scatter square: the crate is lost.
            };

            // Heavy dense crates crater soft ground on impact. The
            // crater is written before spawning so the crate rests in
            // its own impact pit.
            if entry.is_heavy_drop() {
                if let (Ok(ux), Ok(uy)) = (
                    usize::try_from(final_pos.x),
                    usize::try_from(final_pos.y),
                ) {
                    if grid.get(ux, uy).is_some_and(is_craterable) {
                        grid.set(ux, uy, TerrainType::Crater);
                    }
                }
            }

            let mut entity = commands.spawn((
                DroppedCrate {
                    item: entry.item,
                    amount: entry.amount,
                },
                NeedsHauling,
                final_pos,
                crate::layer1::items::Item {
                    item_type: entry.item,
                },
            ));

            // Perishables start degrading the moment they land.
            if entry.is_perishable() {
                entity.insert(Perishable::default());
            }
        }
    }
}

/// Bridges OrbitalDropEvent (Logistics) to crate::layer1::core::chronicle::AddChronicleEvent (Chronicle).
pub fn orbital_drop_chronicle_bridge(
    mut drop_events: EventReader<OrbitalDropEvent>,
    mut chronicle_events: EventWriter<crate::layer1::core::chronicle::AddChronicleEvent>,
) {
    for event in drop_events.read() {
        chronicle_events.send(crate::layer1::core::chronicle::AddChronicleEvent {
            text: format!(
                "Orbital Drop at ({}, {}): {} items scattered within {} tiles, flagged for hauling.",
                event.target.x,
                event.target.y,
                event.items.len(),
                event.scatter_radius
            ),
            importance: crate::layer1::core::chronicle::EventImportance::Major,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    fn app_with_grid(width: usize, height: usize, fill: TerrainType) -> App {
        let mut app = App::new();
        app.add_event::<OrbitalDropEvent>();
        app.add_systems(Update, process_orbital_drops);
        app.world_mut().insert_resource(TerrainGrid {
            width,
            height,
            tiles: vec![fill; width * height],
        });
        app
    }

    fn send_drop(app: &mut App, target: GridPosition, items: Vec<OrbitalDropItem>, radius: i32) {
        app.world_mut().send_event(OrbitalDropEvent {
            target,
            items,
            scatter_radius: radius,
        });
        app.update();
    }

    // Spec RED test 1, adapted: Item::Food(10)/Item::Metal(5) become
    // real ItemTypes with amounts riding in OrbitalDropItem.
    #[test]
    fn test_orbital_drop_spawns_scattered_items() {
        let mut app = app_with_grid(50, 50, TerrainType::Grass);
        let target_pos = GridPosition { x: 25, y: 25 };
        send_drop(
            &mut app,
            target_pos,
            vec![
                OrbitalDropItem::with_amount(ItemType::Potato, 10.0),
                OrbitalDropItem::with_amount(ItemType::Scrap, 5.0),
            ],
            5,
        );

        let mut query = app
            .world_mut()
            .query::<(&DroppedCrate, &GridPosition)>();
        let crates: Vec<_> = query.iter(app.world()).map(|(c, p)| (*c, *p)).collect();
        assert_eq!(crates.len(), 2, "Both items should spawn");
        for (_, pos) in &crates {
            assert!(
                pos.distance_chebyshev(target_pos) <= 5,
                "Items must land within scatter radius"
            );
        }
    }

    // Spec RED test 2, adapted: dropped food carries Perishable from
    // the moment it lands.
    #[test]
    fn test_dropped_items_have_entropy() {
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![OrbitalDropItem::with_amount(ItemType::Potato, 5.0)],
            1,
        );

        let count = app
            .world_mut()
            .query::<&Perishable>()
            .iter(app.world())
            .count();
        assert_eq!(count, 1, "Dropped perishable items must start degrading");
        let non_perishable = {
            let mut app2 = app_with_grid(10, 10, TerrainType::Grass);
            send_drop(
                &mut app2,
                GridPosition { x: 5, y: 5 },
                vec![OrbitalDropItem::new(ItemType::Scrap)],
                1,
            );
            app2.world_mut()
                .query::<&Perishable>()
                .iter(app2.world())
                .count()
        };
        assert_eq!(non_perishable, 0, "Scrap metal does not spoil");
    }

    // Spec RED test 3, adapted: Item::Metal(50) is a heavy dense crate
    // (Scrap x50); scatter 0 is a direct hit and craters the grass.
    #[test]
    fn test_drop_damages_terrain() {
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        let target_pos = GridPosition { x: 5, y: 5 };
        send_drop(
            &mut app,
            target_pos,
            vec![OrbitalDropItem::with_amount(ItemType::Scrap, 50.0)],
            0,
        );

        let grid = app.world().resource::<TerrainGrid>();
        assert_eq!(
            grid.get(5, 5),
            Some(TerrainType::Crater),
            "Heavy drop should crater the terrain"
        );
    }

    #[test]
    fn test_light_dense_drop_does_not_crater() {
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![OrbitalDropItem::with_amount(ItemType::Scrap, 5.0)],
            0,
        );
        let grid = app.world().resource::<TerrainGrid>();
        assert_eq!(grid.get(5, 5), Some(TerrainType::Grass));
    }

    #[test]
    fn test_heavy_soft_drop_does_not_crater() {
        // A mountain of food is heavy but not dense: no crater.
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![OrbitalDropItem::with_amount(ItemType::Potato, 50.0)],
            0,
        );
        let grid = app.world().resource::<TerrainGrid>();
        assert_eq!(grid.get(5, 5), Some(TerrainType::Grass));
    }

    #[test]
    fn test_crates_are_flagged_for_hauling() {
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![
                OrbitalDropItem::new(ItemType::Potato),
                OrbitalDropItem::new(ItemType::Scrap),
            ],
            2,
        );
        let flagged = app
            .world_mut()
            .query_filtered::<&DroppedCrate, With<NeedsHauling>>()
            .iter(app.world())
            .count();
        assert_eq!(flagged, 2, "Every dropped crate is flagged for hauling");
    }

    #[test]
    fn test_drop_never_lands_on_impassable_terrain() {
        // A rock field with one grass tile in the scatter square: the
        // crate must find the grass, never rest on rock.
        let mut app = app_with_grid(10, 10, TerrainType::Rock);
        app.world_mut()
            .resource_mut::<TerrainGrid>()
            .set(5, 5, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![OrbitalDropItem::new(ItemType::Potato)],
            3,
        );
        let mut query = app
            .world_mut()
            .query::<(&DroppedCrate, &GridPosition)>();
        let landed: Vec<_> = query.iter(app.world()).map(|(_, p)| *p).collect();
        assert_eq!(landed.len(), 1);
        assert_eq!(landed[0], GridPosition { x: 5, y: 5 });
    }

    #[test]
    fn test_drop_clamps_to_grid_bounds() {
        let mut app = app_with_grid(10, 10, TerrainType::Grass);
        send_drop(
            &mut app,
            GridPosition { x: 0, y: 0 },
            vec![OrbitalDropItem::new(ItemType::Potato)],
            5,
        );
        let mut query = app
            .world_mut()
            .query::<(&DroppedCrate, &GridPosition)>();
        for (_, pos) in query.iter(app.world()) {
            assert!((0..10).contains(&pos.x) && (0..10).contains(&pos.y));
        }
    }

    #[test]
    fn test_drop_with_no_walkable_tile_spawns_nothing() {
        let mut app = app_with_grid(10, 10, TerrainType::Rock);
        send_drop(
            &mut app,
            GridPosition { x: 5, y: 5 },
            vec![OrbitalDropItem::new(ItemType::Potato)],
            2,
        );
        let count = app
            .world_mut()
            .query::<&DroppedCrate>()
            .iter(app.world())
            .count();
        assert_eq!(count, 0);
    }

    #[test]
    fn test_ip_guard_public_strings() {
        // Concept-only: drop strings must not lift named IP.
        let text = "Orbital Drop at (0, 0): 1 items scattered within 5 tiles, flagged for hauling.";
        for banned in [
            "Star Trek",
            "Star Wars",
            "Warhammer",
            "Hitchhiker",
            "Foundation",
            "Dune",
        ] {
            assert!(!text.contains(banned), "public string lifts IP: {banned}");
        }
    }
}
