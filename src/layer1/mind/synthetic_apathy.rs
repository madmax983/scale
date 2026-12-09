//! # Synthetic Apathy (Spec 472)
//!
//! Basic Synth pops ([`Trait::Synth`]) work at full efficiency and carry
//! no morale needs, but they are *apathetic*: they rigidly execute their
//! assigned tasks and completely ignore adjacent emergencies — fires,
//! injured colonists, reasons to flee — unless explicitly ordered.
//!
//! ## Seams (all real, no AI rewrite)
//!
//! * **Apathy gate**: [`ActionType::is_emergency`] is a property of the
//!   action type itself (Spec 472 REFACTOR note). The utility
//!   evaluator zeroes emergency utility for an apathetic pop — and the
//!   zeroing is final: no bonus or taboo adjustment can resurrect a
//!   zeroed emergency.
//! * **Explicit override**: a [`DirectCommand`] component is an explicit
//!   order (the Direct Link pattern, short of full possession —
//!   `Possessed` pops are excluded from AI gather entirely). A commanded
//!   action bypasses the apathy penalty, wins the evaluation, and the
//!   order is consumed when the evaluation is applied.
//! * **Awakening**: a Synth carrying the Machine Awakening marker
//!   (`Awakened`, Spec 411) has lost its apathy — it evaluates
//!   emergencies normally. Awakening here is read from the real
//!   `Awakened` component, not the Bot-scoped `is_awakened_bot` flag:
//!   a synth pop is not a constructed Bot, but the awakening moment is
//!   the same component.
//! * **Metabolism**: `Trait::Synth` zeroes leisure (morale-axis) decay
//!   via `get_trait_leisure_decay_modifier`; the decay-system test in
//!   `needs` pins that a synth's leisure does not move.

use crate::layer1::traits::{Trait, Traits};
use crate::layer1::utility_types::ActionType;
use bevy_ecs::prelude::*;

/// An explicit order issued to a single pop (Spec 472 Direct Command).
///
/// While present, the commanded action bypasses Synthetic Apathy and
/// wins the pop's next utility evaluation; the order is consumed when
/// that evaluation is applied. This is the lightweight sibling of the
/// Direct Link's `Possessed` marker: possession removes a pop from the
/// AI entirely, a direct command steers one decision.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct DirectCommand {
    /// The action the pop was explicitly ordered to perform.
    pub action: ActionType,
    /// The target entity for the ordered action, if any.
    pub target: Option<Entity>,
}

/// Utility granted to an explicitly commanded action. Far above any
/// routine utility (~1.0) so the order wins, below the existential
/// crisis override (100.0) so a pop in crisis is not orderable out of it.
pub const DIRECT_COMMAND_UTILITY: f32 = 50.0;

/// Whether a pop is a Synth: carries [`Trait::Synth`].
#[must_use]
pub fn is_synth(traits: Option<&Traits>) -> bool {
    traits.is_some_and(|t| t.has(Trait::Synth))
}

/// The pure apathy seam (Spec 472): a Synth is apathetic unless it has
/// Awakened (Spec 411). Direct commands are handled separately — they
/// bypass the penalty for the commanded action only, they do not cure
/// apathy.
#[must_use]
pub const fn synth_is_apathetic(is_synth: bool, awakened: bool) -> bool {
    is_synth && !awakened
}

/// Whether an apathetic pop may still take `action` because it was
/// explicitly ordered to.
#[must_use]
pub fn direct_command_bypasses(command: Option<DirectCommand>, action: ActionType) -> bool {
    match command {
        Some(cmd) => cmd.action == action,
        None => false,
    }
}

/// Census for headless STATS / the `synths` panel:
/// `(synth pops, apathetic synths, awakened synths)`.
pub fn synthetic_apathy_stats(world: &mut World) -> (usize, usize, usize) {
    let mut query = world.query::<(
        &Traits,
        Option<&crate::layer1::tech::machine_awakening::Awakened>,
    )>();
    let mut synths = 0usize;
    let mut apathetic = 0usize;
    let mut awakened = 0usize;
    for (traits, awakened_marker) in query.iter(world) {
        if !traits.has(Trait::Synth) {
            continue;
        }
        synths += 1;
        if awakened_marker.is_some() {
            awakened += 1;
        } else {
            apathetic += 1;
        }
    }
    (synths, apathetic, awakened)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apathy_seam_truth_table() {
        assert!(synth_is_apathetic(true, false), "plain synth is apathetic");
        assert!(
            !synth_is_apathetic(true, true),
            "awakened synth loses apathy (Spec 411)"
        );
        assert!(
            !synth_is_apathetic(false, false),
            "organic pops are never apathetic"
        );
        assert!(!synth_is_apathetic(false, true));
    }

    #[test]
    fn test_is_synth_reads_real_trait() {
        let mut traits = Traits::default();
        assert!(!is_synth(Some(&traits)));
        assert!(!is_synth(None));
        traits.add(Trait::Synth);
        assert!(is_synth(Some(&traits)));
    }

    #[test]
    fn test_direct_command_bypasses_only_the_commanded_action() {
        let cmd = DirectCommand {
            action: ActionType::ExtinguishFire,
            target: None,
        };
        assert!(direct_command_bypasses(
            Some(cmd),
            ActionType::ExtinguishFire
        ));
        assert!(!direct_command_bypasses(Some(cmd), ActionType::TreatWounds));
        assert!(!direct_command_bypasses(None, ActionType::ExtinguishFire));
    }

    #[test]
    fn test_emergency_is_a_property_of_the_action_type() {
        assert!(ActionType::ExtinguishFire.is_emergency());
        assert!(ActionType::TreatWounds.is_emergency());
        assert!(ActionType::Flee.is_emergency());
        assert!(!ActionType::Haul.is_emergency());
        assert!(!ActionType::Work.is_emergency());
        assert!(!ActionType::Idle.is_emergency());
    }

    #[test]
    fn test_stats_census_counts_synths_by_awakening() {
        let mut world = World::new();
        let mut synth_traits = Traits::default();
        synth_traits.add(Trait::Synth);
        world.spawn(synth_traits.clone());
        world.spawn((
            synth_traits,
            crate::layer1::tech::machine_awakening::Awakened,
        ));
        world.spawn(Traits::default());
        assert_eq!(synthetic_apathy_stats(&mut world), (2, 1, 1));
    }

    #[test]
    fn test_ip_guard_no_borrowed_franchise_terms() {
        // Player-visible strings introduced by this spec are original.
        let visible = ["Synthetic Apathy", "Direct Command"];
        let banned = ["android", "replicant", "terminator", "skynet", "positronic"];
        for text in visible {
            let lower = text.to_lowercase();
            for term in banned {
                assert!(!lower.contains(term), "banned term {term} in {text}");
            }
        }
    }
}
