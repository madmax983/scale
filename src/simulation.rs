//! Shared simulation tick logic used by all entry points.
//!
//! Uses a Bevy `Schedule` to run all simulation systems. This enables:
//! - Typed system params (Bevy injects `Query`, `Res`, `ResMut` automatically)
//! - Automatic parallel execution of non-conflicting systems (with `multi_threaded`)
//! - `par_iter_mut` for intra-system parallelism on queries

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{IntoSystemConfigs, Schedule, ScheduleLabel};

#[cfg(not(target_arch = "wasm32"))]
use crate::gpu::evaluate::gpu_evaluate_actions;
// On wasm32 the GPU backend is unavailable; alias the CPU fallback so the
// schedule below compiles unchanged.
#[cfg(target_arch = "wasm32")]
use crate::layer1::mind::utility_ai::evaluate_actions_system as gpu_evaluate_actions;
use crate::layer1::building::{update_building_map_system, BuildingMap};
use crate::layer1::systems::{register_layer1_systems, update_event_buffer, Layer1SystemSet};
use crate::layer1::update_action_timer_system;
use crate::layer2::events::{DetectionEvent, LaunchEvent, ShipDestroyedEvent};
use crate::layer3::silence::{
    check_hostile_spawn_system, update_detection_risk_system, DetectionRisk, HostileSpawnEvent,
};
use crate::shared::time::SimulationTime;

/// Schedule label for the main simulation tick.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimulationSchedule;

/// Build the simulation schedule with all systems and ordering constraints.
///
/// Systems are organized into ordered groups matching the original sequential execution:
///
/// ```text
/// 1. AI Decision:     gpu_evaluate_actions → update_action_timer
/// 2. Execution:       cleanup_previous → process_start_plan → movement → arrival → work/haul
/// 3. Economy:         update_resource_caps, advance_season, produce_food, process_refining,
///                     process_research, restore_rest, restore_leisure (can run in parallel)
/// 4. Consumption:     consume_food → decay_needs → kill_starving → clean_dead_*
/// 5. Observation:     track_plan_outcomes, biography, dreams, milestones (can run in parallel)
/// 6. Tick increment:  (handled outside schedule)
/// ```
#[must_use]
pub fn build_simulation_schedule() -> Schedule {
    let mut schedule = Schedule::new(SimulationSchedule);
    schedule
        .add_systems((
            crate::layer1::social::faction_diet::assign_faction_diets,
            crate::layer1::social::faction_diet::process_food_consumption,
        ))
        .add_systems(crate::layer2::planetary_scarring::process_planetary_scars_system);
    register_simulation_core_systems(&mut schedule);
    register_simulation_extended_systems(&mut schedule);
    schedule.add_systems(
        (
            crate::layer2::pulsar::pulsar_rotation_system,
            crate::layer2::pulsar::pulsar_radiation_damage_system,
        )
            .chain(),
    );
    schedule.add_systems(crate::layer2::void_leviathan::update_leviathan_eclipse_system);
    schedule.add_systems(crate::layer2::propaganda_engine::update_propaganda_system);
    // Spec 378 Comms Relay: signal-noise coverage -> reveal -> chronicle.
    schedule.add_systems(
        (
            crate::layer2::comms::process_comms_coverage_system,
            crate::layer2::comms::process_building_comms_coverage_system,
            crate::layer2::comms::reveal_signal_contacts_system,
            crate::layer2::comms::comms_reveal_chronicle_bridge_system,
        )
            .chain(),
    );
    // Spec 379 Launch Windows: orbits drift first, then launch
    // commands are priced against the fresh positions and fuel-gated.
    schedule.add_systems(
        (
            crate::layer2::logistics::launch::advance_orbits_system,
            crate::layer2::logistics::launch::launch_command_system,
        )
            .chain(),
    );
    schedule.add_systems(
        crate::layer2::logistics::launch::transfer_completion_system
            .after(crate::layer2::fleet::fleet_movement_system),
    );
    // Spec 384 Orbital Synch: tag gated buildings at spawn, then gate
    // them on the colony planet's real Orbit angle (drifted above by
    // spec 379's advance_orbits_system, which runs earlier in the
    // schedule, so synch reads this tick's fresh angle).
    schedule.add_systems(
        (
            crate::layer2::logistics::orbital_synch::apply_orbital_synch_spawn_system,
            crate::layer2::logistics::orbital_synch::update_orbital_synch_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::logistics::orbital_synch::SynchChangedEvent,
    >,));
    // Spec 385 Terraforming Backlash: throttled velocity check over
    // the real PlanetaryAtmosphere, then dispatch through the real
    // weather / geology / fauna hazard systems.
    schedule.add_systems(
        (
            crate::layer2::terraforming_backlash::check_terraforming_backlash_system,
            crate::layer2::terraforming_backlash::handle_backlash_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::terraforming_backlash::BacklashEvent,
    >,));
    // Spec 382 Merchant Landings: land -> fluctuate -> trade -> depart.
    schedule.add_systems(
        (
            crate::layer2::trade::merchant_landings::spawn_merchant_ship_system,
            crate::layer2::trade::merchant_landings::fluctuate_merchant_prices_system,
            crate::layer2::trade::merchant_landings::process_trade_system,
            crate::layer2::trade::merchant_landings::merchant_departure_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::trade::merchant_landings::TradeEvent,
    >,));
    // Spec 400 Lagrange Point Hubs: upkeep rule (both legs) -> pirate
    // roots in empty points -> hub merchant traffic.
    schedule.add_systems(
        (
            crate::layer2::lagrange::calculate_station_upkeep_system,
            crate::layer2::lagrange::calculate_real_station_upkeep_system,
            crate::layer2::lagrange::pirate_l_point_spawn_system,
            crate::layer2::lagrange::lagrange_merchant_traffic_system,
        )
            .chain(),
    );
    // Spec 421 The Pirate Emissary: tribute clock (demand -> auto-pay
    // or grace -> breach) -> trade escort bonuses while protected.
    schedule.add_systems(
        (
            crate::layer2::privateers::privateer_tribute_system,
            crate::layer2::privateers::privateer_trade_escort_system,
        )
            .chain(),
    );
    // Spec 422 Reverse Terraforming: strippers degrade the real
    // PlanetaryAtmosphere and strip the real TerrainGrid, then the
    // acute toxicity leg damages unsealed pops through Health.
    schedule.add_systems(
        (
            crate::layer2::reverse_terraforming::reverse_terraforming_system,
            crate::layer2::reverse_terraforming::toxicity_damage_system,
        )
            .chain(),
    );
    // Spec 424 Subterranean Megafauna Migration: migrations carve
    // tunnels + tremors first, then live tunnels age and collapse.
    schedule.add_systems(
        (
            crate::layer1::nature::megafauna_migration::megafauna_migration_system,
            crate::layer1::nature::megafauna_migration::tunnel_collapse_system,
        )
            .chain(),
    );
    // Spec 401 Asteroid Redirect: redirect -> drift -> kinetic impact.
    schedule.add_systems(
        (
            crate::layer2::asteroid_redirect::process_asteroid_redirect_system,
            crate::layer2::asteroid_redirect::asteroid_movement_system,
            crate::layer2::asteroid_redirect::check_asteroid_impacts_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::asteroid_redirect::RedirectAsteroidEvent,
    >,));
    // Spec 402 Ideological Pressure: rival pressure erodes home-ethic
    // stubbornness, then dissent is scored on this tick's conversions.
    schedule.add_systems(
        (
            crate::layer1::social::ideological_pressure::apply_ideological_pressure_system,
            crate::layer1::social::ideological_pressure::calculate_ideological_dissent_system,
        )
            .chain(),
    );
    // Spec 428 Propaganda Black Market: dealers spawn under high
    // ideological control, then stressed pops buy Uncensored Data.
    schedule.add_systems(
        (
            crate::layer1::social::propaganda_black_market::truth_dealer_spawn_system,
            crate::layer1::social::propaganda_black_market::auto_purchase_system,
        )
            .chain(),
    );
    // Spec 403 Dysonian Swarms: power into the real EnergyGrid
    // ledger -> shadow/insolation state -> flare attrition.
    schedule.add_systems(
        (
            crate::layer2::dysonian::calculate_swarm_power_system,
            crate::layer2::dysonian::apply_swarm_shadow_system,
            crate::layer2::dysonian::swarm_flare_attrition_system,
        )
            .chain(),
    );
    // Spec 407 Planetary Rings: shadow ledger first (the real
    // temperature system reads it), then annulus attrition for both
    // fleet-position legs, then the ring mining bonus.
    schedule.add_systems(
        (
            crate::layer2::planetary_rings::update_ring_shadow_state_system,
            crate::layer2::planetary_rings::ring_attrition_system,
            crate::layer2::planetary_rings::apply_planetary_ring_effects_system,
            crate::layer2::planetary_rings::ring_mining_system,
        )
            .chain(),
    );
    // Spec 464 Albedo Mining: mining first, then the ledger mirror
    // the real temperature system reads.
    schedule.add_systems(
        (
            crate::layer2::albedo_mining::mine_ice_ring_system,
            crate::layer2::albedo_mining::update_albedo_state_system,
        )
            .chain(),
    );
    // Spec 467 Psychic Background Radiation: the Layer 2 driver
    // advances the background level (nebula-passage cycle) that the
    // Layer 1 psychic system and housing sleep efficiency read.
    schedule.add_systems(
        crate::layer2::environment::psychic_background_driver_system,
    );
    // Spec 383 Diplomatic Marriage: marry off a high-status / high-skill
    // pop to a foreign faction — the pop departs, the faction allies.
    schedule.add_systems(
        crate::layer3::diplomacy::diplomatic_marriage::process_marriage_system,
    );
    schedule.add_systems((
        update_event_buffer::<crate::layer3::diplomacy::diplomatic_marriage::MarryOffEvent>,
        update_event_buffer::<crate::layer3::diplomacy::diplomatic_marriage::MarriedOffEvent>,
        update_event_buffer::<crate::layer3::diplomacy::diplomatic_marriage::MarriageRefusedEvent>,
    ));
    // Spec 469 Galactic Council: ballot -> breach/compliance -> defiance,
    // chained so a resolution adopted this tick binds this tick's breach
    // reports, and defiance lands before enforcement (which runs later
    // in the Layer 3 tuple) hardens its sanctions.
    schedule.add_systems(
        (
            crate::layer3::council::council_ballot_system,
            crate::layer3::council::council_breach_system,
            crate::layer3::council::defy_council_system,
        )
            .chain(),
    );
    schedule.add_systems((
        update_event_buffer::<crate::layer3::council::ProposeResolutionEvent>,
        update_event_buffer::<crate::layer3::council::CouncilBreachEvent>,
        update_event_buffer::<crate::layer3::council::CouncilComplianceEvent>,
        update_event_buffer::<crate::layer3::council::DefyCouncilEvent>,
    ));
    // Spec 470 Biometric Identity Theft: theft -> access -> sweep ->
    // expiry, chained so a signature lifted this tick can be spent
    // this tick, and a sweep at high security catches holders before
    // their loot pass repeats.
    schedule.add_systems((
        crate::layer1::social::biometric_theft::biometric_theft_system,
        crate::layer1::social::biometric_theft::unauthorized_access_system,
        crate::layer1::social::biometric_theft::security_sweep_system,
        crate::layer1::social::biometric_theft::stolen_identity_expiry_system,
    ).chain());
    schedule.add_systems(
        update_event_buffer::<crate::layer1::social::biometric_theft::TheftEvent>,
    );
    // Spec 396 Trade Contracts: offer -> deliver -> deadline, chained
    // so a contract offered this tick can be delivered next tick and a
    // delivery on the deadline tick lands before the failure check.
    schedule.add_systems(
        (
            crate::layer3::diplomacy::trade_contracts::generate_contracts_system,
            crate::layer3::diplomacy::trade_contracts::fulfill_contract_system,
            crate::layer3::diplomacy::trade_contracts::check_contract_deadlines_system,
        )
            .chain(),
    );
    schedule.add_systems((
        update_event_buffer::<crate::layer3::diplomacy::trade_contracts::FulfillContractEvent>,
        update_event_buffer::<crate::layer3::diplomacy::trade_contracts::ContractFulfilledEvent>,
        update_event_buffer::<crate::layer3::diplomacy::trade_contracts::ContractFailedEvent>,
    ));
    // Spec 397 Nomadic Fleets: scheduled arrival -> bribe window ->
    // strip-mining -> departure, chained so a bribe lands before
    // that tick's mining and a fleet mined-out this tick departs
    // in the same pass.
    schedule.add_systems(
        (
            crate::layer3::nomadic_fleets::spawn_nomad_fleets_system,
            crate::layer3::nomadic_fleets::offer_nomadic_bribe_system,
            crate::layer3::nomadic_fleets::nomad_mining_system,
            crate::layer3::nomadic_fleets::evaluate_nomad_departure_system,
        )
            .chain(),
    );
    schedule.add_systems((
        update_event_buffer::<crate::layer3::nomadic_fleets::OfferNomadicBribeEvent>,
        update_event_buffer::<crate::layer3::nomadic_fleets::NomadicDepartedEvent>,
    ));
    // Spec 398 Planetary Migrations: seasonal spawn -> movement
    // -> collisions/disruption -> cull -> reroute accounting,
    // chained so a herd spawned this tick can already be moving
    // and a cull lands after that tick's collisions.
    schedule.add_systems(
        (
            crate::layer2::migrations::spawn_migration_herd_system,
            crate::layer2::migrations::update_migration_movement_system,
            crate::layer2::migrations::check_whale_collisions_system,
            crate::layer2::migrations::cull_herd_system,
            crate::layer2::migrations::migration_reroute_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::migrations::CullHerdEvent,
    >,));
    schedule.add_systems((
        crate::layer1::social::bureau_of_regrets::check_penitent_faction_formation_system,
        crate::layer1::core::integration::starvation_atrocity_bridge,
    ));

    schedule.add_systems((
        crate::layer1::social::blacksite::process_blacksite_payout_system,
        crate::layer1::social::blacksite::prisoner_radicalization_system,
        crate::layer1::social::blacksite::prison_break_system,
        crate::layer1::biology::chromotaxis::chromotaxis_attraction_system,
        crate::layer1::biology::chromotaxis::chromotaxis_aggro_system,
    ));
    schedule.add_systems((
        crate::layer3::guilt::process_guilt_generation_system,
        crate::layer3::guilt::apply_guilt_unrest_system,
    ));
    schedule.add_systems((
        crate::layer1::biology::symbiotic_insurgency::transmit_mind_spore_infection_system,
        crate::layer1::biology::symbiotic_insurgency::process_mind_spore_infection_system,
        crate::layer1::biology::symbiotic_insurgency::fight_off_spore_infection_system,
        crate::layer1::biology::symbiotic_insurgency::release_dead_spore_hosts_system,
        crate::layer1::biology::symbiotic_insurgency::trigger_symbiont_sabotage_system,
        crate::layer1::core::integration::reseal_sabotaged_airlocks_system,
    ));
    schedule.add_systems((
        crate::layer1::architecture::hostage_protocol::hostage_protocol_suppression_system,
        crate::layer1::architecture::hostage_protocol::hostage_protocol_malfunction_system,
        crate::layer1::architecture::hostage_protocol::defuse_countdown_system,
        crate::layer1::architecture::hostage_protocol::hostage_protocol_detonation_system,
    ));
    schedule.add_systems((
        crate::layer1::administration::bureaucratic_black_hole::check_bureaucratic_density_system,
        crate::layer1::administration::bureaucratic_black_hole::bureaucratic_resource_loss_system,
        crate::layer1::administration::bureaucratic_black_hole::bureaucratic_pop_reassignment_system,
    ));
    schedule.add_systems((
        crate::layer1::nature::subterranean_smog::process_subterranean_smog_system,
        crate::layer1::nature::subterranean_smog::apply_smog_penalties_system,
        crate::layer1::tech::teleporter::psychosis::handle_teleport_system,
        crate::layer1::tech::teleporter::psychosis::process_psychosis_system,
        crate::layer1::tech::teleporter::psychosis::hunger_decay_system,
    ));
    // Spec 432 Quantum Entanglement Commute: pad routing, jump costs,
    // dissociation trigger/timer, and TeleportCount decay. Chained so a
    // jump can trigger dissociation in the same tick it lands.
    schedule.add_systems(
        (
            crate::layer1::quantum_commute::quantum_commute_autonomous_system,
            crate::layer1::quantum_commute::quantum_commute_system,
            crate::layer1::quantum_commute::check_dissociation_system,
            crate::layer1::quantum_commute::temporal_dissociation_timer_system,
            crate::layer1::quantum_commute::teleport_count_decay_system,
        )
            .chain(),
    );
    schedule.add_systems((
        crate::layer1::biology::symbiotic_gear::symbiotic_hunger_modifier_system,
        crate::layer1::biology::symbiotic_gear::starving_symbiote_damage_system,
    ));
    // Spec 1370 Civilizational Compost: corpse decay -> soil enrichment.
    schedule.add_systems(
        (
            crate::layer1::agriculture::compost::tick_corpse_decay_system,
            crate::layer1::agriculture::compost::compost_decomposition_system,
            crate::layer1::agriculture::compost::apply_haunted_mood_system,
            crate::layer1::agriculture::compost::salvage_scrap_heap_system,
        )
            .chain(),
    );
    // Spec 1371 Panic Spirals: fear contagion — terrifying events panic pops,
    // panic spreads on contact, panicked pops flee and drop what they carry.
    schedule.add_systems(
        (
            crate::layer1::psychology::panic_spirals::trigger_panic_system,
            crate::layer1::psychology::panic_spirals::spread_panic_system,
            crate::layer1::psychology::panic_spirals::panic_timer_system,
            // Item 133: catharsis countdown — just-calmed pops are immune
            // to re-panic until the window expires (breaks the source-less
            // spread loop); and the colony-level majority-panic summary,
            // one Major chronicle per episode.
            crate::layer1::psychology::panic_spirals::panic_refractory_timer_system,
            crate::layer1::psychology::panic_spirals::majority_panic_chronicle_system,
            crate::layer1::psychology::panic_spirals::panic_flee_system,
            // Item 97: survival return — suffocating / low-air pops in
            // vacuum head back to pressure after panic flight resolves.
            crate::layer1::psychology::panic_spirals::vacuum_return_system,
            // Item 110 Gap 2: fire brigade — Douse designations draft the
            // nearest pop (panicked or not) and walk them to the fire, so
            // the fire response stays executable while the colony panics.
            // Runs last in the chain: brigade duty overrides this tick's
            // panic flight for the drafted pop only.
            crate::layer1::psychology::panic_spirals::fire_brigade_system,
        )
            .chain(),
    );
    // Spec 441 The Sleepwalkers Guild: productive somnambulism —
    // trigger, rest regen while working, wake-up, random item drops.
    schedule.add_systems(
        (
            crate::layer1::psychology::sleepwalkers_guild::check_sleepwalking_trigger,
            crate::layer1::psychology::sleepwalkers_guild::regenerate_rest_for_sleepwalkers,
            crate::layer1::psychology::sleepwalkers_guild::sleepwalking_wake_system,
            crate::layer1::psychology::sleepwalkers_guild::sleepwalker_drop_items,
        )
            .chain(),
    );
    // Spec 337 Symbiotic Pests: vermin spawn at unprotected food stockpiles,
    // drain food, spread fever, beetles hunt rats, spiders weave silk.
    // Chained for deterministic within-tick order (spawn -> drain -> hunt).
    schedule.add_systems(
        (
            crate::layer1::nature::symbiotic_pests::vermin_spawn_system,
            crate::layer1::nature::symbiotic_pests::vermin_food_drain_system,
            crate::layer1::nature::symbiotic_pests::vermin_predation_system,
            crate::layer1::nature::symbiotic_pests::vermin_weave_system,
            crate::layer1::nature::symbiotic_pests::vermin_disease_system,
        )
            .chain(),
    );
    // Spec 1373 Recalled Product: recall notices, 5% use-failure, stock returns.
    schedule.add_systems(
        (
            crate::layer1::economy::recall::process_recall_issuance_system,
            crate::layer1::economy::recall::process_item_usage_system,
            crate::layer1::economy::recall::process_item_return_system,
            crate::layer1::economy::recall::auto_recall_system,
        )
            .chain(),
    );
    // Spec 416 Cognitive Hazards: horror exposure -> insanity ->
    // hallucinations (false notifications through the real queue).
    schedule.add_systems(
        (
            crate::layer1::hazards::cognitive_hazards::ensure_insanity_system,
            crate::layer1::hazards::cognitive_hazards::exposure_system,
            crate::layer1::hazards::cognitive_hazards::hallucination_system,
        )
            .chain(),
    );
    // Spec 1372 Gravity-Fed Logistics: downhill chute flow is free,
    // level/uphill flow requires an active PowerConsumer (the pump).
    schedule.add_systems(
        crate::layer1::logistics::gravity::process_gravity_logistics_system,
    );
    // Spec 1375 Ship of Fools: pleasure-cruiser arrivals spawn zero-skill
    // Entitled passengers; the entitled grumble when food isn't abundant.
    schedule.add_systems((
        crate::layer1::social::ship_of_fools::process_ship_of_fools_arrival_system,
        crate::layer1::social::ship_of_fools::entitled_grumbling_system,
    ));
    // Spec 271 Subcontractor Factions: lease zones to megacorps (brutal law
    // override, rent in chunks, corporate rigs, security sweeps).
    schedule.add_systems(
        (
            crate::layer1::social::factions::subcontractor_factions::handle_leased_zones_system,
            crate::layer1::social::factions::subcontractor_factions::rent_collection_system,
            crate::layer1::social::factions::subcontractor_factions::megacorp_security_sweep_system,
            crate::layer1::social::factions::subcontractor_factions::auto_sweep_system,
        )
            .chain(),
    );
    // Spec 273 The Feral Outpost: frontier pops accumulate fringe exposure
    // far from the Command Center, cluster into named wild outposts, refuse
    // relocation outside their claimed territory, and go feral over time.
    schedule.add_systems(
        (
            crate::layer1::social::feral_outpost::update_cultural_drift_system,
            crate::layer1::social::feral_outpost::form_feral_outposts_system,
            crate::layer1::social::feral_outpost::develop_feral_traits_system,
        )
            .chain(),
    );
    // Spec 381 Room Zones: designated rooms re-evaluate on a throttled
    // cadence (dirty flag forces it), mood applies on the same cadence,
    // and legendary/barracks firsts are chronicled. Chained so a room
    // evaluated this tick can move moods and be chronicled this tick.
    schedule.add_systems(
        (
            crate::layer1::architecture::room_zones::evaluate_rooms_system,
            crate::layer1::architecture::room_zones::apply_room_mood_system,
            crate::layer1::architecture::room_zones::room_zone_chronicle_bridge_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer1::architecture::room_zones::RoomEvaluatedEvent,
    >,));
    // Spec 387 Workplace Hazards: building-level accidents. Process
    // rolls occupied buildings, injury applies the severity machinery;
    // chained so an accident is applied the tick it fires.
    schedule.add_systems(
        (
            crate::layer1::environment::workplace_hazards::process_workplace_hazards_system,
            crate::layer1::environment::workplace_hazards::workplace_accident_injury_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer1::environment::workplace_hazards::WorkplaceAccidentEvent,
    >,));
    // Spec 460 The Bureau of Redundancy: assign verifiers, derive
    // accident chances, then process critical jobs (chained in that
    // order so a job assigned a verifier this tick can progress).
    schedule.add_systems(
        (
            crate::layer1::bureau_of_redundancy::auto_assign_verifiers_system,
            crate::layer1::bureau_of_redundancy::calculate_accident_risk_system,
            crate::layer1::bureau_of_redundancy::process_critical_jobs_system,
        )
            .chain(),
    );
    // Spec 461 The Panopticon Morale: ensure components, apply the
    // work-speed boost, drain surveilled needs / accumulate hidden
    // stress, then convert hidden stress on camera power loss.
    schedule.add_systems(
        (
            crate::layer1::panopticon::ensure_panopticon_components_system,
            crate::layer1::panopticon::apply_panopticon_effect_system,
            crate::layer1::panopticon::drain_surveilled_needs_system,
            crate::layer1::panopticon::camera_power_loss_system,
        )
            .chain(),
    );
    // Spec 462 Zero-G Sports: the match system itself is registered
    // in layer1::systems::execution (Execution set); here the spectator
    // and chronicle lanes consume its match events. (Registering the
    // match system twice resolved every pair twice per tick.)
    schedule.add_systems(
        (
            crate::layer1::social::zero_g_sports::spectator_morale_system,
            crate::layer1::social::zero_g_sports::sports_chronicle_system,
        )
            .chain(),
    );
    // Spec 463 Biological Transit: train -> convey -> explicit
    // transfers -> disease spread, as its own add_systems call (the
    // Execution tuple in layer1::systems::execution is at the Bevy
    // 0.15 arity cap — the Spec 276 lesson).
    schedule.add_systems(
        (
            crate::layer1::logistics::biological_transit::train_network_system,
            crate::layer1::logistics::biological_transit::fungal_conveyor_system,
            crate::layer1::logistics::biological_transit::biological_transit_system,
            crate::layer1::logistics::biological_transit::disease_transmission_system,
        )
            .chain(),
    );
    // Spec 290 The Phantom Shift: Fringe pops work a secret night shift
    // repairing damaged structures off the books, growing a shadow economy
    // when the colony backlog is critical.
    schedule.add_systems(
        (
            crate::layer1::phantom_shift::update_inefficiency_tracker_system,
            crate::layer1::phantom_shift::phantom_work_execution_system,
        )
            .chain(),
    );
    // Spec 305 The Empathy Broadcast: a neighbouring empire's psychic
    // distress wave saturates every colony pop (unavoidable stress/tick)
    // and posts a DemandIntervention grievance.
    schedule.add_systems(
        (
            crate::layer1::social::empathy_broadcast::process_empathy_broadcast_system,
            crate::layer1::social::empathy_broadcast::update_broadcast_stress_system,
        )
            .chain(),
    );
    // Spec 1208 The Cadet Branch: Homeworld courier arrivals spawn Noble
    // Scion pops (zero skills, Noble trait, monthly family allowance).
    schedule.add_systems(
        crate::layer1::social::cadet::process_scion_arrival_system,
    );
    // Spec 423 Exiled Royals: arrival, reactive bonuses, suite demands,
    // cooldown assassination squads, assassin loot, royal death.
    schedule.add_systems(
        (
            crate::layer1::social::exiled_royals::process_royal_arrival_system,
            crate::layer1::social::exiled_royals::exile_bonus_system,
            crate::layer1::social::exiled_royals::royal_suite_system,
            crate::layer1::social::exiled_royals::assassination_raid_spawner,
            crate::layer1::social::exiled_royals::assassin_loot_system,
            crate::layer1::social::exiled_royals::royal_death_system,
        )
            .chain(),
    );
    // Spec 351 The Long-Haulers: temporary colonists arrive on a fixed
    // tour and depart permanently when a trade ship arrives at/after
    // their departure tick. Arrival first, departures second.
    schedule.add_systems((
        crate::layer1::social::long_haulers::process_traveler_arrival_system,
        crate::layer1::social::long_haulers::process_traveler_departures_system,
    ));
    // Spec 323 The Informant's Dilemma: the Citizen Informant edict pays
    // pops to report dissent — unrest drops, paranoia spreads, paranoid pops
    // stop socializing and level false treason accusations (justice consumes
    // them as Wanted markers). Dissent breeds from low morale so the edict
    // has something to act on in a live colony.
    schedule.add_systems(
        (
            crate::layer1::social::informants::ensure_informant_components_system,
            crate::layer1::social::informants::dissent_breeds_system,
            crate::layer1::social::informants::process_informant_reports,
            crate::layer1::social::informants::reward_informants,
            crate::layer1::social::informants::evaluate_social_action,
            crate::layer1::social::informants::generate_false_accusations,
            crate::layer1::social::informants::process_accusations_system,
            crate::layer1::social::informants::tick_accusation_cooldowns,
            crate::layer1::social::informants::decay_paranoia_system,
        )
            .chain(),
    );
    // Spec 325 Orbital Strike Blackmail: the Tollkeeper's orbital platform
    // demands tribute - pay and demands grow, defy and a kinetic strike hits
    // the colony heart, tether arrays can intercept, broken resolve departs.
    schedule.add_systems(
        (
            crate::layer1::diplomacy::blackmail::blackmailer_arrival_system,
            crate::layer1::diplomacy::blackmail::blackmailer_redemand_system,
            crate::layer1::diplomacy::blackmail::extortion_deadline_system,
            crate::layer1::diplomacy::blackmail::blackmailer_departure_system,
            crate::layer1::diplomacy::blackmail::blackmail_unrest_system,
        )
            .chain(),
    );
    // Spec 1376 Artifact Market: aging items are promoted to historical
    // artifacts, museums grant morale auras per housed artifact, and sales
    // pay credits at a colony-wide morale cost.
    schedule.add_systems(
        (
            crate::layer1::economy::artifact_market::item_aging_system,
            crate::layer1::economy::artifact_market::museum_aura_system,
            crate::layer1::economy::artifact_market::process_artifact_sale_system,
            crate::layer1::economy::artifact_market::process_museum_designation_system,
        )
            .chain(),
    );
    // Spec 364 Galactic Insurance Fraud: policy purchases, the
    // destruction watch + claim bridge, central claim processing
    // (accident/hostile pays, player scuttle/deconstruct voids),
    // investigator arrival through the Inspector seams, and the audit
    // (failed audit = fine + temporary TradeBlockade).
    schedule.add_systems(
        (
            crate::layer1::economy::insurance::purchase_insurance_system,
            crate::layer1::economy::insurance::insurance_destruction_watch_system,
            crate::layer1::economy::insurance::insurance_claim_bridge_system,
            crate::layer1::economy::insurance::insurance_processing_system,
            crate::layer1::economy::insurance::insurance_investigator_arrival_system,
            crate::layer1::economy::insurance::insurance_audit_system,
        )
            .chain(),
    );
    // Spec 365 The Mundane Cult: long menial tenure founds job cults,
    // cultists refuse reassignment away from the sacred job, active
    // cults demand parameterized CultShrine buildings, and hauling
    // drones provoke automation unrest.
    schedule.add_systems(
        (
            crate::layer1::social::mundane_cult::mundane_cult_ensure_tenure_system,
            crate::layer1::specialization::update_tenure_system,
            crate::layer1::social::mundane_cult::mundane_cult_formation_system,
            crate::layer1::social::mundane_cult::mundane_cult_refusal_system,
            crate::layer1::social::mundane_cult::mundane_cult_shrine_demand_system,
            crate::layer1::social::mundane_cult::mundane_cult_automation_unrest_system,
        )
            .chain(),
    );
    // Spec 366 The Bio-Acoustic Choir: pops tune sonic plants; the
    // plants glide toward their target frequency, sing healing or
    // discord to nearby pops, and startle fauna when discordant.
    schedule.add_systems(
        (
            crate::layer1::tech::bio_acoustic_choir::tune_plant_system,
            crate::layer1::tech::bio_acoustic_choir::gradual_tuning_system,
            crate::layer1::tech::bio_acoustic_choir::apply_choir_effects_system,
            crate::layer1::tech::bio_acoustic_choir::choir_fauna_startle_system,
        )
            .chain(),
    );
    // Spec 367 Gravity Inversion Mining: pops gain an orientation,
    // powered generator fields flip them to the ceiling, and a lost
    // field drops them for Z-scaled fall damage. Runs after the real
    // power grid so PowerConsumer.active is this tick's truth.
    schedule.add_systems(
        (
            crate::layer1::tech::gravity_inversion::ensure_gravity_orientation_system,
            crate::layer1::tech::gravity_inversion::gravity_inversion_system,
        )
            .chain()
            .after(crate::layer1::energy::power_grid_system),
    );
    // Spec 368 The Star-Eater's Wake: arrival starts the Long Dark,
    // the Dark pins the grid ambient every tick, departure sheds
    // Dark Motes, and stockpiled motes burn for heat. Runs after the
    // real temperature update so the ambient pin wins the tick (the
    // temperature system recomputes ambient from the season).
    schedule.add_systems(
        (
            crate::layer1::tech::star_eater::handle_star_eater_events,
            crate::layer1::tech::star_eater::long_dark_system,
            crate::layer1::tech::star_eater::burn_mote_system,
        )
            .chain()
            .after(crate::layer1::temperature::update_temperature_system),
    );
    // Spec 369 Neural Architecture: crafting cycles bridge to
    // building uses, uses imprint the gel, the gel then speeds or
    // stresses its users, idle gel decays, and paid scrubs reset it.
    schedule.add_systems(
        (
            crate::layer1::tech::neural_architecture::ensure_neural_architecture_system,
            crate::layer1::tech::neural_architecture::craft_building_use_bridge_system,
            crate::layer1::tech::neural_architecture::imprint_building_system,
            crate::layer1::tech::neural_architecture::apply_building_imprint_system,
            crate::layer1::tech::neural_architecture::imprint_decay_system,
            crate::layer1::tech::neural_architecture::scrub_imprint_system,
        )
            .chain(),
    );
    // Spec 370 The Fossilized Fleet: strip-mining fossil nodes
    // accumulates deterministic disturbance; at the threshold a
    // Ghost Drone wakes, bridges to a Layer 1 drop in the same
    // tick, and lands as a real fauna hostile. Completions certify
    // AncientTech into the colony ledger.
    schedule.add_systems(
        (
            crate::layer2::fossilized_fleet::process_fossilized_mining,
            crate::layer2::fossilized_fleet::handle_ghost_drone_drops,
            crate::layer2::fossilized_fleet::handle_enemy_drops_system,
            crate::layer2::fossilized_fleet::handle_mining_complete_system,
        )
            .chain(),
    );
    // Spec 373 The Void Nomad Fleet: random arrivals spawn the
    // fleet, it steers toward asteroid belts, strip-mines what it
    // overlaps (spec nodes and real MiningTargets alike).
    schedule.add_systems(
        (
            crate::layer2::entities::nomad_fleet::trigger_nomad_arrival_system,
            crate::layer2::entities::nomad_fleet::handle_nomad_arrival_system,
            crate::layer2::entities::nomad_fleet::nomad_movement_system,
            crate::layer2::entities::nomad_fleet::process_nomad_mining_system,
            crate::layer2::entities::nomad_fleet::process_nomad_orbit_mining_system,
        )
            .chain(),
    );
    // Spec 371 The Hive Mind Resurgence: staged spore progression in
    // Observation (per spec), proximity spread, Critical sabotage of
    // defenses, and the critical-mass rebellion transformation.
    schedule.add_systems(
        (
            crate::layer1::hive_contagion::hive_mind::process_hive_infection_system,
            crate::layer1::hive_contagion::hive_mind::spread_hive_infection_system,
            crate::layer1::hive_contagion::hive_mind::hive_sabotage_system,
            crate::layer1::hive_contagion::hive_mind::trigger_hive_rebellion_system,
            crate::layer1::hive_contagion::hive_mind::handle_hive_rebellion_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Observation),
    );
    // Spec 372 Stellar Megastructure Decay: scaffolding rots every
    // tick, stages degrade output, degraded frames shed debris, and
    // critical failure bridges into the Spec 277 deorbit pipeline.
    // Maintenance events walk decay back down (the counterplay).
    schedule.add_systems(
        (
            crate::layer2::megastructure_decay::ensure_megastructure_decay_system,
            crate::layer2::megastructure_decay::megastructure_decay_system,
            crate::layer2::megastructure_decay::megastructure_maintenance_system,
            crate::layer2::megastructure_decay::handle_megastructure_failure_system,
        )
            .chain(),
    );
    // Spec 372 (spec file) Ruins Hazard: stability-driven decay
    // events drop debris on the colony — damage + rubble — in the
    // Execution set, per the spec's Technical Guidance.
    schedule.add_systems(
        (
            crate::layer1::hazards::megastructure_decay::trigger_decay_event_system,
            crate::layer1::hazards::megastructure_decay::process_debris_fall_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Execution),
    );
    // Spec 270 The Organ Market: Biomass Extractor harvests organs from
    // corpses; organs sell for credits or cure critical injuries; harvests
    // spread colony-wide horror through the morale system.
    // Spec 406 Quarantine Protocols: designation stress spike, door
    // lockdown/restore on the real access seams, breach tagging.
    // Spec 408 Galactic Tourism: beauty attracts liners, arrivals pay
    // into the real credits ledger, tourists eat the shared stockpile.
    schedule.add_systems(
        (
            crate::layer1::tourism::evaluate_tourist_attraction_system,
            crate::layer1::tourism::spawn_tourist_system,
            crate::layer1::tourism::process_tourist_arrival_system,
            crate::layer1::tourism::tourist_consumption_system,
            crate::layer1::tourism::tourist_self_care_system,
            crate::layer1::tourism::tourist_departure_system,
        )
            .chain(),
    );
    schedule.add_systems((
        update_event_buffer::<crate::layer1::tech::machine_awakening::MachineAwakenedEvent>,
        update_event_buffer::<crate::layer1::tech::machine_awakening::BotRebellionEvent>,
    ));
    // Spec 411 Machine Awakening: tech-derived sentience, glitches,
    // awakening needs/traits, chronicle, suppression tension.
    // (process_bot_sentience + apply_awakened_needs already run in the
    // Execution set; the chronicle entry is the existing integration
    // bridge — registering any of those here would duplicate them.)
    schedule.add_systems(
        (
            crate::layer1::tech::machine_awakening::sync_global_sentience_system,
            crate::layer1::tech::machine_awakening::announce_awakening_system,
            crate::layer1::tech::machine_awakening::awakened_tension_system,
        )
            .chain(),
    );
    // Spec 412 Fluid Simulation: level-seeking flow, powered pumps,
    // and fluid hazards (deep water drowns, magma burns).
    schedule.add_systems(
        (
            crate::layer1::fluid_sim::fluid_flow_system,
            crate::layer1::fluid_sim::fluid_pump_system,
            crate::layer1::fluid_sim::fluid_hazard_system,
        )
            .chain(),
    );
    // Spec 410 The Inspector: dignitary tours, observes, files report.
    schedule.add_systems(
        (
            crate::layer1::inspector::spawn_dignitary_system,
            crate::layer1::inspector::inspector_tour_system,
            crate::layer1::inspector::inspector_mood_system,
            crate::layer1::inspector::process_inspector_departure_system,
        )
            .chain(),
    );
    schedule.add_systems(
        (
            crate::layer1::quarantine::quarantine_designation_system,
            crate::layer1::quarantine::enforce_quarantine_locks_system,
            crate::layer1::quarantine::quarantine_breach_system,
        )
            .chain(),
    );
    // Spec 475 Epidemic Denial: onset during an active outbreak, then
    // denier spread, recovery, and forced-quarantine unrest.
    schedule.add_systems(
        (
            crate::layer1::biology::epidemic_denial::epidemic_denial_system,
            crate::layer1::biology::epidemic_denial::denial_spread_system,
            crate::layer1::biology::epidemic_denial::denial_recovery_system,
            crate::layer1::biology::epidemic_denial::forced_quarantine_unrest_system,
        )
            .chain(),
    );
    // Spec 476 Jury-Rigged Cybernetics: restoration, then side effects, then burn-out.
    schedule.add_systems(
        (
            crate::layer1::biology::jury_rigged::prosthetic_restoration_system,
            crate::layer1::biology::jury_rigged::prosthetic_side_effect_system,
            crate::layer1::biology::jury_rigged::burn_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Execution),
    );
    // Spec 477 Ransom Broker: capture, rescue, and deadline expiration.
    // Separate add_systems call: the economy/observation tuples that hold
    // the original demand/decision/bridge systems are at Bevy's tuple
    // arity limit (famine note, spec 276).
    schedule.add_systems(
        (
            crate::layer1::ransom_broker::pirate_capture_system,
            crate::layer1::ransom_broker::process_rescue_system,
            crate::layer1::ransom_broker::ransom_expiration_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Execution),
    );
    schedule.add_systems(
        crate::layer1::ransom_broker::ransom_capture_chronicle_bridge
            .in_set(Layer1SystemSet::Observation),
    );
    // Spec 437 The Memory Plague: transmission then erosion/cure.
    schedule.add_systems(
        (
            crate::layer1::memory_plague::memory_plague_transmission_system,
            crate::layer1::memory_plague::memory_plague_effects_system,
        )
            .chain(),
    );
    // Spec 442 The Mimetic Plague: conversations feed the registered
    // transmission system; quarantine cures; outbreak watch chronicles.
    schedule.add_systems(
        (
            crate::layer1::mimetic_plague::mimetic_conversation_system,
            crate::layer1::mimetic_plague::mimetic_quarantine_cure_system,
            crate::layer1::mimetic_plague::mimetic_outbreak_watch_system,
        )
            .chain(),
    );
    // Spec 445 The Heirloom Virus: inheritance on both birth paths ->
    // dynamic trigger wakes the bloodline -> active carriers sabotage
    // critical systems.
    schedule.add_systems(
        (
            crate::layer1::biology::heirloom_virus::inherit_heirloom_virus_repro_system,
            crate::layer1::biology::heirloom_virus::inherit_heirloom_virus_birth_system,
            crate::layer1::biology::heirloom_virus::check_heirloom_virus_trigger_system,
            crate::layer1::biology::heirloom_virus::heirloom_sabotage_system,
        )
            .chain(),
    );
    // Spec 443 The Bureaucratic Schism: loyalty coverage -> galactic
    // decrees issue/lapse -> loyal pops freeze under a contradiction
    // -> the freeze accrues stress -> episode watch chronicles.
    schedule.add_systems(
        (
            crate::layer1::administration::bureaucratic_schism::ensure_loyalty_system,
            crate::layer1::administration::bureaucratic_schism::galactic_edict_issuer_system,
            crate::layer1::administration::bureaucratic_schism::apply_bureaucratic_paralysis_system,
            crate::layer1::administration::bureaucratic_schism::bureaucratic_paralysis_stress_system,
            crate::layer1::administration::bureaucratic_schism::bureaucratic_schism_watch_system,
        )
            .chain(),
    );
    // Spec 464 (alternate) The Bureaucratic Language: administration
    // grows with legislation -> High Speech activates at the threshold
    // -> incomprehending pops are delayed -> exposure teaches the
    // register -> the watch chronicles majority confusion.
    schedule.add_systems(
        (
            crate::layer1::administration::bureaucratic_language::administration_growth_system,
            crate::layer1::administration::bureaucratic_language::high_speech_activation_system,
            crate::layer1::administration::bureaucratic_language::translate_instruction_system,
            crate::layer1::administration::bureaucratic_language::work_delay_learning_system,
            crate::layer1::administration::bureaucratic_language::high_speech_watch_system,
        )
            .chain(),
    );
    // Spec 465 The Cult of the Forgotten Machine: maintenance
    // tracking -> neglect accrues debt -> quirks form -> nearby pops
    // convert -> cultists sabotage repairs -> offerings drain the
    // stockpile.
    schedule.add_systems(
        (
            crate::layer1::tech::forgotten_machine::attach_maintenance_system,
            crate::layer1::tech::forgotten_machine::machine_neglect_system,
            crate::layer1::tech::forgotten_machine::generate_machine_quirks_system,
            crate::layer1::tech::forgotten_machine::form_machine_cult_system,
            crate::layer1::tech::forgotten_machine::cult_sabotage_system,
            crate::layer1::tech::forgotten_machine::cult_offering_system,
        )
            .chain(),
    );
    // Spec 439 The Subterranean Sea: discovery -> flooding -> seep ->
    // pump sync/harvest -> predator emergence.
    schedule.add_systems(
        (
            crate::layer1::subterranean_sea::subterranean_sea_discovery_system,
            crate::layer1::subterranean_sea::subterranean_sea_flooding_system,
            crate::layer1::subterranean_sea::subterranean_sea_water_system,
            crate::layer1::subterranean_sea::subterranean_sea_pump_sync_system,
            crate::layer1::subterranean_sea::subterranean_sea_pump_system,
            crate::layer1::subterranean_sea::subterranean_sea_predator_system,
        )
            .chain(),
    );
    // Spec 438 Atmospheric Harvesting Tethers: harvest -> weather
    // damage (snaps emit kinetic events) -> kinetic damage applies ->
    // trade-ship obstruction rolls.
    schedule.add_systems(
        (
            crate::layer2::atmospheric_tethers::tether_harvest_system,
            crate::layer2::atmospheric_tethers::tether_weather_damage_system,
            crate::layer2::atmospheric_tethers::kinetic_damage_system,
            crate::layer2::atmospheric_tethers::tether_collision_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::atmospheric_tethers::KineticDamageEvent,
    >,));
    // Spec 440 Solar Sail Catapults: solar weather (flare spikes,
    // decay, warning) -> the catch (free cargo, or a miss under a
    // spike) -> missed pods bombard through the explosion pipeline.
    schedule.add_systems(
        (
            crate::layer2::solar_catapult::solar_weather_system,
            crate::layer2::solar_catapult::solar_catapult_system,
            crate::layer2::solar_catapult::kinetic_bombardment_system,
        )
            .chain(),
    );
    schedule.add_systems((update_event_buffer::<
        crate::layer2::solar_catapult::KineticBombardmentEvent,
    >,));
    // Spec 414 The Black Box: upload accrues -> collapse detection
    // fires Game Over -> the box is sealed -> inherited ruins spawn ->
    // decrypt restores. Chained so a collapse and its save land in the
    // same tick, in that order.
    schedule.add_systems((
        update_event_buffer::<crate::meta::archive::GameOverEvent>,
        update_event_buffer::<crate::meta::archive::DecryptArchiveEvent>,
    ));
    schedule.add_systems(
        (
            crate::meta::archive::archive_upload_system,
            crate::meta::archive::colony_collapse_detection_system,
            crate::meta::archive::save_black_box_system,
            crate::meta::archive::load_black_box_system,
            crate::meta::archive::spawn_ruined_archive_system,
        )
            .chain(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    schedule.add_systems(crate::meta::archive::flush_black_box_to_disk_system);
    schedule.add_systems(
        (
            crate::layer1::economy::organ_market::process_corpse_harvest_system,
            crate::layer1::economy::organ_market::process_living_harvest_system,
            crate::layer1::economy::organ_market::apply_harvest_horror_system,
            crate::layer1::economy::organ_market::process_organ_sale_system,
            crate::layer1::economy::organ_market::process_transplant_system,
            crate::layer1::economy::organ_market::organ_spoilage_system,
        )
            .chain(),
    );
    // Spec 471 The Organ Trade: edict-driven corpse/prisoner processing
    // (no extractor required), permanent horror, pacifist embargo, and
    // Layer 3 premium sales. Separate add_systems: tuple caps.
    schedule.add_systems(
        (
            crate::layer1::economy::organ_trade::process_edict_corpse_organs_system,
            crate::layer1::economy::organ_trade::process_prisoner_organs_system,
            crate::layer1::economy::organ_trade::apply_edict_harvest_horror_system,
            crate::layer1::economy::organ_trade::organ_trade_embargo_system,
            crate::layer1::economy::organ_trade::sell_vital_organs_system,
        )
            .chain(),
    );
    // Spec 426 The Archive of Regret: atrocities are recorded into the
    // Archive, the guilt aura is re-summed, Knowledge accrues from the
    // record, and the persistent "Guilty Conscience" modifier is
    // refreshed before the morale cache folds modifiers into values.
    schedule.add_systems((
        crate::layer1::social::archive_of_regret::update_archive_of_regret_system,
        crate::layer1::social::archive_of_regret::sync_guilt_aura_system
            .after(crate::layer1::social::archive_of_regret::update_archive_of_regret_system),
        crate::layer1::social::archive_of_regret::generate_archive_research_system,
        crate::layer1::social::archive_of_regret::apply_guilt_aura_system
            .after(crate::layer1::social::archive_of_regret::sync_guilt_aura_system)
            .before(crate::layer1::social::morale::update_morale_cache_system),
    ));

    schedule
}

/// Run one simulation tick: all game systems via schedule, then increment tick counter.
#[allow(clippy::too_many_lines)]
fn init_simulation_resources(world: &mut World) {
    // Item 127: thermal chronicle episode tracker (first-tick pattern —
    // the INT-1335 bridge reads/writes it from tick one).
    world.init_resource::<crate::layer1::core::integration::ThermalChronicleTracker>();
    // Item 133: majority-panic episode tracker (first-tick pattern —
    // the panic chain's summary system reads/writes it from tick one).
    world.init_resource::<crate::layer1::psychology::panic_spirals::MajorityPanicTracker>();
    world.init_resource::<Events<crate::layer1::psychology::sleepwalkers_guild::SleepwalkingStarted>>();
    world.init_resource::<Events<crate::layer1::administration::bureaucratic_redlining::RedlineZoneEvent>>();
    // Spec 474: vendetta creation / blood-money events + lifetime ledger.
    world.init_resource::<Events<crate::layer1::social::inherited_grudges::SevereWrongEvent>>();
    world.init_resource::<Events<crate::layer1::social::inherited_grudges::PayBloodMoneyEvent>>();
    world.init_resource::<crate::layer1::social::inherited_grudges::VendettaState>();
    world.insert_resource(crate::layer1::psychology::sleepwalkers_guild::SleepwalkerDropChance::default());
    // Spec 1384 EVA suits: status snapshot + scenario issue floor
    // (init only — never clobber a scenario-granted value).
    world.init_resource::<crate::layer1::eva_suit::ColonySuitStatus>();
    // Spec 420 Ephemeral Architecture: dissolution ledger (first-tick
    // pattern — the decay system increments it from tick one).
    world.init_resource::<crate::layer1::architecture::ephemeral::EphemeralLedger>();
    // Spec 406 Quarantine Protocols: designation/breach ledger
    // (first-tick pattern — the designation system reads it tick one).
    world.init_resource::<crate::layer1::quarantine::QuarantineState>();
    // Spec 475 Epidemic Denial: outbreak ledger + tuning (first-tick pattern).
    world.init_resource::<crate::layer1::biology::epidemic_denial::OutbreakState>();
    // Spec 478 Artificial Sunspots: crisis state + Layer-3 trigger event bus
    // (first-tick pattern — lifecycle/effect systems read both tick one).
    world.init_resource::<crate::layer1::environment::artificial_sunspots::ArtificialSunspot>();
    world.init_resource::<Events<crate::layer1::environment::artificial_sunspots::ArtificialSunspotEvent>>();
    world.init_resource::<crate::layer1::biology::epidemic_denial::EpidemicDenialConfig>();
    world.init_resource::<crate::layer1::memory_plague::MemoryPlagueState>();
    world.init_resource::<crate::layer1::mimetic_plague::MimeticPlagueState>();
    // Spec 452 The Commuter Tax: toll ledger (first-tick pattern).
    world.init_resource::<crate::layer1::infrastructure::commuter_tax::TollLedger>();
    // Spec 456 Helium-Vines: loss ledger + roof-detachment event bus
    // (first-tick pattern — the detachment chain reads both tick one).
    world.init_resource::<crate::layer1::helium_vine::HeliumVineTracker>();
    world.init_resource::<Events<crate::layer1::helium_vine::RoofDetachedEvent>>();
    // Spec 458 The Monumental Ego: edict registry, ledger, and the
    // refusal event bus (first-tick pattern).
    world.init_resource::<crate::layer1::monumental_ego::ActiveVanityEdicts>();
    world.init_resource::<crate::layer1::monumental_ego::MonumentalEgoState>();
    world.init_resource::<Events<crate::layer1::monumental_ego::EdictRefusedEvent>>();
    // Spec 459 Ghost Frequencies: ledger, seeded RNG, and both event
    // buses (first-tick pattern).
    world.init_resource::<crate::layer1::ghost_frequencies::GhostState>();
    world.init_resource::<crate::layer1::ghost_frequencies::GhostRng>();
    world.init_resource::<Events<crate::layer1::ghost_frequencies::QuantumBroadcastEvent>>();
    world.init_resource::<Events<crate::layer1::ghost_frequencies::DisasterWarningEvent>>();
    // Spec 460 The Bureau of Redundancy: ledger (first-tick pattern).
    world.init_resource::<crate::layer1::bureau_of_redundancy::BureauState>();
    // Spec 461 The Panopticon Morale: ledger (first-tick pattern).
    world.init_resource::<crate::layer1::panopticon::PanopticonState>();
    // Spec 462 Zero-G Sports: ledger + match event bus (first-tick pattern).
    world.init_resource::<crate::layer1::social::zero_g_sports::ZeroGSportsState>();
    world.init_resource::<Events<crate::layer1::social::zero_g_sports::SportsMatchEvent>>();
    // Spec 445 The Heirloom Virus: trigger + ledger/reveal state, and
    // the breeding event bus (first-tick pattern — the inheritance
    // system reads it from tick one).
    world.init_resource::<crate::layer1::biology::heirloom_virus::VirusTrigger>();
    world.init_resource::<crate::layer1::biology::heirloom_virus::HeirloomVirusState>();
    world.init_resource::<Events<crate::layer1::pop::ReproductionEvent>>();
    world.init_resource::<crate::layer1::administration::bureaucratic_schism::BureaucraticSchismState>();
    // Spec 464 (alternate) The Bureaucratic Language: level + derived
    // enable flag + ledger (first-tick pattern).
    world.init_resource::<crate::layer1::administration::bureaucratic_language::AdministrationLevel>();
    world.init_resource::<crate::layer1::administration::bureaucratic_language::HighSpeechEnabled>();
    world.init_resource::<crate::layer1::administration::bureaucratic_language::BureaucraticLanguageState>();
    // Spec 465 The Cult of the Forgotten Machine: ledger + sabotage bus.
    world.init_resource::<crate::layer1::tech::forgotten_machine::ForgottenMachineState>();
    world.init_resource::<Events<crate::layer1::tech::forgotten_machine::CultSabotageEvent>>();
    world.init_resource::<crate::layer1::subterranean_sea::SubterraneanSeaState>();
    // Spec 438 Atmospheric Harvesting Tethers: ledger + kinetic event bus.
    world.init_resource::<crate::layer2::atmospheric_tethers::TetherState>();
    world.init_resource::<Events<crate::layer2::atmospheric_tethers::KineticDamageEvent>>();
    // Spec 440 Solar Sail Catapults: ledger + solar weather + bombardment bus.
    world.init_resource::<crate::layer2::solar_catapult::CatapultState>();
    world.init_resource::<crate::layer2::solar_catapult::SolarWeather>();
    world.init_resource::<Events<crate::layer2::solar_catapult::KineticBombardmentEvent>>();
    // Spec 408 Galactic Tourism: ledger/policy + arrival event bus
    // (first-tick pattern).
    world.init_resource::<crate::layer1::tourism::TourismState>();
    world.init_resource::<Events<crate::layer1::tourism::TouristArrivalEvent>>();
    // Spec 410 The Inspector: ledger + spawn/depart event buses
    // (first-tick pattern).
    // Spec 414 The Black Box: saved legacy + lifecycle ledger + disk
    // sync + game-over/decrypt event buses (first-tick pattern).
    world.init_resource::<crate::meta::archive::BlackBoxData>();
    world.init_resource::<crate::meta::archive::BlackBoxState>();
    world.init_resource::<crate::meta::archive::BlackBoxDiskSync>();
    world.init_resource::<Events<crate::meta::archive::GameOverEvent>>();
    world.init_resource::<Events<crate::meta::archive::DecryptArchiveEvent>>();
    // Spec 414 §5 disk seed (native startup seam): a previous run's
    // black box becomes this run's discoverable legacy. Only seeds an
    // empty box; a corrupt/missing file means a fresh lineage.
    #[cfg(not(target_arch = "wasm32"))]
    if world.resource::<crate::meta::archive::BlackBoxData>().unlocked_techs.is_empty() {
        if let Some(data) = crate::meta::archive::read_black_box_from_path(
            &crate::meta::archive::black_box_file_path(),
        ) {
            if !data.unlocked_techs.is_empty() {
                world.insert_resource(data);
            }
        }
    }
    world.init_resource::<crate::layer1::inspector::InspectionState>();
    world.init_resource::<Events<crate::layer1::inspector::SpawnInspectorEvent>>();
    world.init_resource::<Events<crate::layer1::inspector::InspectorDepartEvent>>();
    // Spec 411 Machine Awakening: policy + sentience ledger + glitch /
    // awakening / rebellion event buses (first-tick pattern).
    world.init_resource::<crate::layer1::tech::machine_awakening::AwakeningPolicy>();
    world.init_resource::<crate::layer1::tech::machine_awakening::GlobalSentience>();
    world.init_resource::<Events<crate::layer1::tech::machine_awakening::BotGlitchEvent>>();
    world.init_resource::<Events<crate::layer1::tech::machine_awakening::MachineAwakenedEvent>>();
    world.init_resource::<Events<crate::layer1::tech::machine_awakening::BotRebellionEvent>>();
    // Spec 412 Fluid Simulation: volume grid + aquifer registry
    // (first-tick pattern; setup.rs inserts the sized grid, this
    // covers schedule-only worlds).
    world.init_resource::<crate::layer1::fluid_sim::FluidGrid>();
    world.init_resource::<crate::layer1::fluid_sim::AquiferMap>();
    world.init_resource::<crate::layer1::eva_suit::ScenarioSuitFloor>();
    // Spec 1387 The Grind: epoch wallet median, chronicle state, and the
    // dwell-filtered simmering display (first-tick pattern — the accrual
    // and bridge systems read/write these on tick one).
    // Spec 415 Company Scrip: the scrip ledger (first-tick pattern —
    // pay_wage and the luxury register write it on tick one).
    world.init_resource::<crate::layer1::economy::scrip::ScripSystem>();
    // Spec 416 Cognitive Hazards: ledger/cooldown + hallucination event
    // bus (first-tick pattern — the exposure/hallucination chain reads
    // and writes these from tick one).
    world.init_resource::<crate::layer1::hazards::cognitive_hazards::CognitiveHazardState>();
    world.init_resource::<Events<crate::layer1::hazards::cognitive_hazards::HallucinationEvent>>();
    world.init_resource::<crate::layer1::social::dissatisfaction::ColonyWalletMedian>();
    world.init_resource::<crate::layer1::social::dissatisfaction::GrindChronicleState>();
    world.init_resource::<crate::layer1::social::dissatisfaction::SimmeringDisplay>();
    // Spec 359 Shift Work: night-worker census (first-tick pattern —
    // the effects system writes it on tick one).
    world.init_resource::<crate::layer1::social::shift_work::NightShiftStats>();
    // Spec 361 The Posthumous Work Shift: ghost ledger (first-tick
    // pattern — the spawn/work systems write it on tick one).
    world.init_resource::<crate::layer1::tech::posthumous_work_shift::PosthumousStats>();
    world.init_resource::<crate::layer1::agriculture::compost::CompostSoil>();
    // Spec 345 Planetary Quirks: centralized global modifiers derived
    // from PlanetaryTraits (init only — never clobber a derived value).
    world.init_resource::<crate::layer1::quirks::GlobalModifiers>();
    // Spec 325 Orbital Strike Blackmail: colony stance toward the Tollkeeper.
    world.init_resource::<crate::layer1::diplomacy::blackmail::BlackmailStance>();
    // Spec 1373 Recalled Product: manufacturer recalls, failure chance, returns.
    world.init_resource::<crate::layer1::economy::recall::RecallManager>();
    world.init_resource::<crate::layer1::economy::recall::RecallConfig>();
    // Spec 387 Workplace Hazards: accident ledger + event channel
    // (first-tick pattern — the process/injury systems write from
    // tick one).
    world.init_resource::<crate::layer1::environment::workplace_hazards::AccidentLedger>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::environment::workplace_hazards::WorkplaceAccidentEvent>>();
    // Spec 386 Social Mimicry: tuning, change ledger, and the
    // preference-change event stream (first-tick pattern — the mimicry
    // system reads/writes these from tick one).
    world.init_resource::<crate::layer1::social::social_mimicry::MimicryConfig>();
    world.init_resource::<crate::layer1::social::social_mimicry::MimicryStats>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::social_mimicry::PreferenceChangedEvent>>();
    // Spec 388 Social Stratification: friction tuning + ledger (the
    // friction system reads/writes these from tick one; the chronicle
    // event channel it sends on is initialized in setup.rs).
    world.init_resource::<crate::layer1::social::social_stratification::StratificationConfig>();
    world.init_resource::<crate::layer1::social::social_stratification::StratificationStats>();
    // Spec 1375 Ship of Fools: its arrival-event resource was never initialized;
    // without this the first tick panics on a fresh world (pre-existing bug).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::ship_of_fools::ShipOfFoolsArrivalEvent>>();
    // Spec 381 Room Zones: evaluation events + throttle/chronicle state
    // (first-tick pattern — the evaluation system writes from tick one).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::architecture::room_zones::RoomEvaluatedEvent>>();
    world.init_resource::<crate::layer1::architecture::room_zones::RoomZoneState>();
    world.init_resource::<crate::layer1::architecture::room_zones::RoomChronicleState>();
    // Spec 271 Subcontractor Factions: lease + sweep events.
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent>>();
    // Spec 1208 The Cadet Branch: scion arrival events.
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::cadet::ScionArrivalEvent>>();
    // Spec 424 Subterranean Megafauna Migration: tunnel manager +
    // migration/tremor/collapse event buses (first-tick pattern).
    // NOTE: init_simulation_resources runs every tick — guard the
    // stateful manager so lifespans/counters are not reset per tick.
    if !world.contains_resource::<crate::layer1::nature::megafauna_migration::TunnelManager>() {
        world.insert_resource(crate::layer1::nature::megafauna_migration::TunnelManager::default());
    }
    world.init_resource::<Events<crate::layer1::nature::megafauna_migration::MegafaunaMigrationEvent>>();
    world.init_resource::<Events<crate::layer1::nature::megafauna_migration::TremorEvent>>();
    world.init_resource::<Events<crate::layer1::nature::megafauna_migration::TunnelCollapseEvent>>();
    // Spec 423 Exiled Royals: influence ledger, raid state, arrival event.
    // NOTE: init_simulation_resources runs every tick — guard stateful
    // resources so the raid cooldown/counters are not reset per tick.
    if !world.contains_resource::<crate::layer1::social::exiled_royals::AssassinationState>() {
        world.insert_resource(crate::layer1::social::exiled_royals::AssassinationState::default());
    }
    world.init_resource::<crate::layer1::social::exiled_royals::ExileInfluence>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::exiled_royals::RoyalArrivalEvent>>();
    // Spec 351 The Long-Haulers: arrival + departed events (first-tick
    // Events pattern: init before any system can read them).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::long_haulers::TravelerArrivalEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::long_haulers::TravelerDepartedEvent>>();
    // Spec 333 The Old Guard: seniority friction events + demographics
    // (first-tick Events pattern: init before any system can read them).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::seniority::SeniorityFrictionEvent>>();
    world.init_resource::<crate::layer1::social::seniority::SeniorityDemographics>();
    // Spec 305 The Empathy Broadcast: without this the first tick panics on
    // a fresh world (same first-tick Events pattern as 1375/1208).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::empathy_broadcast::EmpathyBroadcastEvent>>();
    // Spec 429 The Whispering Gallery: spoken/broadcast events, echo
    // state and ledger (first-tick Events pattern as above).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::whispering_gallery::RumorSpokenEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::whispering_gallery::BroadcastRumorEvent>>();
    world.init_resource::<crate::layer1::social::whispering_gallery::WhisperingGalleryState>();
    world.init_resource::<crate::layer1::social::whispering_gallery::WhisperingGalleryLedger>();
    // Spec 430 Gravitational Tides: tide resource + ledger + risk/drift
    // events (first-tick Events pattern as above).
    world.init_resource::<crate::layer1::nature::gravitational_tides::GravitationalTide>();
    world.init_resource::<crate::layer1::nature::gravitational_tides::GravitationalTideLedger>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::nature::gravitational_tides::FallDamageRiskEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::nature::gravitational_tides::ItemFloatedAwayEvent>>();
    // Spec 435 Orbital Solar Mirrors: director + ledger + disable events
    // (first-tick Events pattern as above).
    world.init_resource::<crate::layer2::orbital_mirrors::SolarMirrorDirector>();
    world.init_resource::<crate::layer2::orbital_mirrors::SolarMirrorLedger>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer2::orbital_mirrors::DisableMirrorEvent>>();
    // Spec 323 The Informant's Dilemma: accusation + report events (first-tick
    // Events pattern — systems write before any reader exists on a fresh world).
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::informants::AccusationEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::informants::InformantReportEvent>>();
    // Spec 1376 Artifact Market: market config, provenance registry, events.
    world.init_resource::<crate::layer1::economy::artifact_market::ArtifactMarketConfig>();
    world.init_resource::<crate::layer1::economy::artifact_market::ArtifactRegistry>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::artifact_market::SellArtifactEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::artifact_market::DesignateMuseumEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::recall::IssueRecallEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::recall::UseItemEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::recall::ReturnRecalledItemEvent>>();
    // Spec 270 The Organ Market: config + harvest/sale/transplant events.
    world.init_resource::<crate::layer1::economy::organ_market::OrganMarketConfig>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_market::OrganHarvestEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_market::HarvestLivingEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_market::SellOrgansEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_market::TransplantOrganEvent>>();
    // Spec 471 The Organ Trade: ledger + edict-harvest/prisoner/sale/embargo events.
    world.init_resource::<crate::layer1::economy::organ_trade::OrganTradeLedger>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_trade::EdictOrganHarvestedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_trade::HarvestPrisonerEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_trade::SellVitalOrgansEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::organ_trade::OrganTradeEmbargoEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::tech::temporal_smuggling::OpenRiftEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::tech::temporal_smuggling::PayTemporalDebtEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::tech::temporal_smuggling::ParadoxEvent>>();
    world.init_resource::<bevy_ecs::event::Events<
        crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent,
    >>();
    world.init_resource::<bevy_ecs::event::Events<
        crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
    >>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::shadow_ecosystems::ShortCircuitEvent>>();
    world
        .init_resource::<bevy_ecs::event::Events<crate::layer2::orbit::tether::AsteroidCrashEvent>>(
        );
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::spatial_compression::PocketCollapseEvent>>();
    // Fallen Sovereign (adventurer origin)
    world.init_resource::<crate::layer1::culture::sovereign::SovereignState>();
    world.init_resource::<crate::layer1::culture::sovereign::FarmProductionLedger>();
    world.init_resource::<crate::layer1::culture::sovereign::LaborFervor>();
    world.init_resource::<crate::layer1::culture::sovereign::SporeSuppression>();
    // The Corsair (adventurer origin)
    world.init_resource::<crate::layer1::culture::corsair::CorsairState>();
    // Item 84 death attribution: the colony's book of the dead.
    world.init_resource::<crate::layer1::biology::death_attribution::DeathLedger>();
    // Spec 272 The Martyrdom Effect: fervor state, enemy-strike ledger, casus belli.
    world.init_resource::<crate::layer1::social::martyrdom::Martyrdom>();
    world.init_resource::<crate::layer1::social::martyrdom::LastEnemyStrike>();
    world.init_resource::<crate::layer1::social::martyrdom::IdeologicalCasusBelli>();

    // Spec 426 The Archive of Regret: the guilt-aura ledger (init only —
    // setup.rs already inits the AtrocityEvent buffer for headless
    // worlds; init_resource here keeps bare simulation worlds safe).
    world.init_resource::<crate::layer1::social::archive_of_regret::GlobalAura>();
    world.init_resource::<Events<crate::layer1::social::slippery_slope::AtrocityEvent>>();
    // Spec 275 Architectural Sabotage: vetting policy, director, failure event.
    world.init_resource::<crate::layer1::architecture::construction_sabotage::VettingPolicy>();
    world.init_resource::<crate::layer1::architecture::construction_sabotage::SabotageDirector>();
    world.init_resource::<Events<crate::layer1::architecture::construction_sabotage::BuildingFailureEvent>>();
    // Spec 375 Planetary Core Tapping: stability resource + quake events
    // (first-tick pattern — the drill systems read/write these on tick one).
    world.init_resource::<crate::layer1::tech::core_tapping::PlanetaryStability>();
    // Spec 376 The Schism: threshold config, secession latch, event
    // (first-tick pattern — the schism systems read these on tick one).
    world.init_resource::<crate::layer1::social::schism::SchismConfig>();
    world.init_resource::<crate::layer1::social::schism::SchismState>();
    world.init_resource::<Events<crate::layer1::social::schism::SchismEvent>>();
    world.init_resource::<Events<crate::layer1::geology::GeologicalEvent>>();
    // Spec 389 Geological Instability: quake ledger + random director
    // (first-tick pattern — the apply/director systems read these on
    // tick one), plus the ruin pipeline's removal event.
    world.init_resource::<crate::layer1::geology::GeologicalStats>();
    world.init_resource::<crate::layer1::geology::GeologicalDirector>();
    world.init_resource::<Events<crate::layer1::core::events::BuildingRemovedEvent>>();
    // Spec 277 Orbital Megastructure Deorbiting: event, countdown state, director.
    world.init_resource::<Events<crate::layer1::disasters::deorbit::DeorbitEvent>>();
    world.init_resource::<crate::layer1::disasters::deorbit::DeorbitState>();
    world.init_resource::<crate::layer1::disasters::deorbit::DeorbitDirector>();
    world.init_resource::<Events<crate::layer3::phantom_debt::TriggerPhantomDebt>>();
    world.init_resource::<Events<crate::layer3::phantom_debt::PayPhantomDebtEvent>>();
    world.init_resource::<crate::layer3::phantom_debt::PhantomDebtEvent>();
    world.init_resource::<crate::layer3::phantom_debt::PhantomDebtDirector>();
    world.init_resource::<crate::layer3::phantom_debt::ColonySignatures>();
    // Spec 434 The Parasitic Habitation Block: housing conditions,
    // tuning, ledger, and the riot/demolition events (first-tick
    // pattern — the systems read these on tick one).
    world.init_resource::<crate::layer1::social::phantom_block::HousingStats>();
    world.init_resource::<crate::layer1::social::phantom_block::PhantomBlockDirector>();
    world.init_resource::<crate::layer1::social::phantom_block::PhantomBlockState>();
    world.init_resource::<Events<crate::layer1::social::phantom_block::RadicalRiotEvent>>();
    world.init_resource::<Events<crate::layer1::social::phantom_block::DemolishPhantomBlockEvent>>();
    // Spec 356 Orbital Crossfire: organic strike director + strike ledger.
    world.init_resource::<crate::layer1::environment::orbital_crossfire::CrossfireDirector>();
    world.init_resource::<crate::layer1::environment::orbital_crossfire::CrossfireStats>();
    // Spec 1388 The Director: threat-budget config + state/ledger.
    // (init_resource only: setup_world_with_config inserts the era-resolved
    // temperament first, and that insertion wins.)
    world.init_resource::<crate::layer1::director::DirectorConfig>();
    world.init_resource::<crate::layer1::director::DirectorState>();
    // Spec 347 Great Works: contribution events (first-tick Events pattern).
    world.init_resource::<Events<crate::layer1::construction::ContributeToGreatWorkEvent>>();
    // Spec 342 The Void Between: incident event + ledger.
    world.init_resource::<Events<crate::layer2::void_between::ShipIncidentEvent>>();
    world.init_resource::<crate::layer2::void_between::VoidLedger>();
    // Spec 330 Biome Aggression: encroachment event (fresh-world first-tick
    // panic guard — EventWriters need the resource initialized).
    world.init_resource::<Events<crate::layer1::nature::biome_aggression::BiomeEncroachmentEvent>>();
    // Spec 332 Architectural Eras: global era counter.
    world.init_resource::<crate::layer1::architecture::architectural_eras::GlobalEra>();
    // Spec 337 Symbiotic Pests: silk bank ledger.
    world.init_resource::<crate::layer1::nature::symbiotic_pests::SilkLedger>();
    // Spec 324 Kinetic Harpoons: launch/impact events, wanderer spawn director.
    world.init_resource::<Events<crate::layer1::tech::HarpoonLaunchEvent>>();
    world.init_resource::<Events<crate::layer1::tech::HarpoonImpactEvent>>();
    world.init_resource::<crate::layer1::tech::WandererDirector>();
    // The Planetary Governor (adventurer origin)
    world.init_resource::<crate::layer1::culture::governor::GovernorState>();
    world.init_resource::<crate::layer1::culture::governor::Treasury>();
    world.init_resource::<crate::layer1::culture::governor::QuotaOrder>();
    world.init_resource::<crate::layer1::culture::governor::RationOrder>();
    world.init_resource::<crate::layer1::culture::governor::WorksProgram>();
    world.init_resource::<crate::layer2::propaganda_engine::PropagandaEngine>();
    world.init_resource::<crate::layer2::propaganda_engine::DiplomaticWeight>();
    world.init_resource::<crate::layer2::propaganda_engine::InspectorEvent>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::core::chronicle::AddChronicleEvent>>();
    // Spec 390: eureka breakthrough ledger (handler accumulates here).
    world.init_resource::<crate::layer1::eureka::EurekaProgress>();
    world.init_resource::<crate::layer1::eureka::EurekaConfig>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::architecture::potemkin::PotemkinDestroyedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::accidental_terraforming::BiomeShiftEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::economy::biomass_dividend::RecycleEvent>>();
    world.init_resource::<bevy_ecs::event::Events<
        crate::layer1::administration::sentient_bureaucracy::TaskAdministrativelyOptimizedEvent,
    >>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::nature::temperature::ThermalDamageEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::cross_layer::generation_ship_mutiny::MutinyEvent>>();

    world.init_resource::<bevy_ecs::event::Events<crate::cross_layer::interplanetary_pollination::SporeReleaseEvent>>();

    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::blacksite::PrisonBreakEvent>>();
    world.init_resource::<Events<crate::layer1::cassandra_syndrome::DoomsdayWarningEvent>>();
    world.init_resource::<Events<crate::layer1::cassandra_syndrome::DisasterOccurredEvent>>();
    world.init_resource::<Events<crate::layer3::market::phantom_tax::HackSlushFundEvent>>();
    world.init_resource::<crate::layer3::market::phantom_tax::SlushFund>();

    world.init_resource::<bevy_ecs::event::Events<crate::layer1::physics::gravity_plating::PowerGridEvent>>();
    world.init_resource::<crate::layer1::physics::gravity_plating::GlobalGravity>();
    world.init_resource::<crate::layer1::social::bureau_of_regrets::AtrocityScore>();
    world
        .init_resource::<bevy_ecs::event::Events<crate::layer1::disasters::mega_event::MegaEvent>>(
        );
    world.init_resource::<Events<crate::layer3::diplomacy::open_source_science::PublishDiscoveryEvent>>();
    world.init_resource::<crate::layer2::void_leviathan::VoidLeviathan>();
    world.init_resource::<crate::layer2::void_leviathan::LeviathanEclipse>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer1::social::scrap_code_prophets::CultFormationEvent>>();

    #[cfg(feature = "nova")]
    world.init_resource::<crate::experimental::ghost_grid::GhostGrid>();
    world.init_resource::<crate::layer1::environment::atmosphere::GlobalAtmosphere>();
    world.init_resource::<Events<crate::layer1::economy::information_black_market::EarlyWarningEvent>>();
    world.init_resource::<Events<crate::layer1::economy::black_market::SmugglerArrivalEvent>>();
    world.init_resource::<Events<crate::layer1::economy::black_market::ShutdownDropNodeEvent>>();
    world.init_resource::<Events<crate::layer1::architecture::chrono_vault::SealVaultEvent>>();
    world.init_resource::<Events<crate::layer2::auction::VaultOpenedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer2::orbit::asteroid_claims::AttackColonyEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::open_source_science::PublishDiscoveryEvent>>();
    world.init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtInheritedEvent>>();
    world.init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtSocializedEvent>>();
    world.init_resource::<Events<crate::layer1::AcceptSponsorshipEvent>>();
    world.init_resource::<Events<crate::layer1::crafting::CraftEvent>>();
    world.init_resource::<Events<crate::layer1::biology::symbiotic_insurgency::SabotageEvent>>();
    world.insert_resource(crate::layer1::biology::symbiotic_insurgency::SymbiontFaction {
        members: 0,
        // INT-555: the trigger system escalates to critical (airlock) sabotage
        // at this size; the unit tests assume 40. A default of 0 made EVERY
        // sabotage event take the critical path.
        critical_mass: 40,
    });
    world.init_resource::<crate::layer1::biology::symbiotic_insurgency::InfectionConfig>();
    world
        .init_resource::<Events<crate::layer3::events::generational_debt::RepoFleetArrivalEvent>>();
    world.init_resource::<Events<crate::layer3::events::generational_debt::AttackRepoFleetEvent>>();
    world
        .init_resource::<Events<crate::layer1::psychology::memory_blackout::MemoryBlackoutEvent>>();
    world.init_resource::<Events<crate::layer1::RepairBuildingEvent>>();
    world.init_resource::<Events<crate::layer2::trade::routes::TradeRouteExecutedEvent>>();
    world
        .init_resource::<Events<crate::layer2::trade::feral_logistics::FeralDeliveryTriggerEvent>>(
        );
    world.init_resource::<Events<crate::layer2::ship::logistics::StrandedEvent>>();

    world.init_resource::<Events<crate::layer1::social::hedonic_treadmill::ConsumeItemEvent>>();
    world.init_resource::<Events<crate::layer1::architecture::sunk_cost_monument::CancelConstructionEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::DeclarationOfIndependenceEvent>>();
    world
        .init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::WarDeclarationEvent>>(
        );
    world
        .init_resource::<Events<crate::layer1::agriculture::zero_g_flora::DepressurizationEvent>>();
    world.init_resource::<Events<crate::layer1::anomalies::echo::SpawnEchoSourceEvent>>();
    world.init_resource::<Events<crate::layer1::anomalies::void_sirens::SirenSignalEvent>>();
    world.init_resource::<Events<crate::layer1::agriculture::pollination::GrowthCycleEvent>>();
    world.init_resource::<Events<crate::layer1::seasons::SeasonTransitionEvent>>();
    world.init_resource::<Events<crate::layer1::memetics::memetic_hazards::ConversationEvent>>();

    world.init_resource::<Events<crate::layer1::economy::black_market::SmugglerArrivalEvent>>();
    world.init_resource::<Events<crate::layer1::economy::black_market::ShutdownDropNodeEvent>>();
    world.init_resource::<Events<crate::layer1::economy::apex_diet::ConsumeFoodEvent>>();
    world.init_resource::<crate::layer1::economy::apex_diet::ApexMeatStores>();
    world.init_resource::<Events<crate::layer1::culture::nostalgia::RumorSpreadEvent>>();
    world.init_resource::<crate::layer1::biology::cybernetic_ascendancy::ColonyAverageUtility>();
    // Initialize schedule on first call (stored in World's Schedules resource)
    if !world.contains_resource::<Schedules>() {
        world.insert_resource(Schedules::default());
    }

    world.init_resource::<crate::layer1::social::old_guard::Demographics>();
    world.init_resource::<crate::layer1::skills::generational_atrophy::AutomationLevel>();

    world.init_resource::<crate::layer1::diplomacy::factions::rivals::TerritoryGrid>();

    world.init_resource::<BuildingMap>();

    world.init_resource::<crate::layer1::stress::TraumaTracker>();
    // Spec 362 The Nostalgia Plague: ledger/anchor state + infection
    // event (first-tick pattern — the exposure system writes both).
    world.init_resource::<crate::layer1::social::nostalgia_plague::NostalgiaPlagueState>();
    world.init_resource::<Events<crate::layer1::social::nostalgia_plague::NostalgiaInfectedEvent>>();
    // Spec 363 Architectural Spite: ledger/pacing state (the spite
    // driver reads and writes it every pass).
    world.init_resource::<crate::layer1::social::architectural_spite::SpiteState>();
    // Spec 364 Galactic Insurance Fraud: suspicion ledger + blockade
    // state and the policy/claim event channels (first-tick pattern —
    // the claim systems write all three from tick one).
    world.init_resource::<crate::layer1::economy::insurance::InsuranceManager>();
    world.init_resource::<crate::layer1::economy::insurance::TradeBlockade>();
    world.init_resource::<Events<crate::layer1::economy::insurance::PurchaseInsuranceEvent>>();
    world.init_resource::<Events<crate::layer1::economy::insurance::AssetDestroyedEvent>>();
    world.init_resource::<Events<crate::layer1::economy::insurance::InsuranceClaimEvent>>();
    // Spec 365 The Mundane Cult: cult ledger (the cult systems read
    // and write it from tick one — first-tick pattern).
    world.init_resource::<crate::layer1::social::mundane_cult::MundaneCultState>();
    // Spec 366: tune events are raised from tick one (first-tick pattern).
    world.init_resource::<Events<crate::layer1::tech::bio_acoustic_choir::TunePlantEvent>>();
    // Spec 367: fall ledger (the inversion systems write it from tick one).
    world.init_resource::<crate::layer1::tech::gravity_inversion::GravityInversionLedger>();
    // Spec 368: passage state + arrival/burn event channels (the
    // star-eater systems write all three from tick one).
    world.init_resource::<crate::layer1::tech::star_eater::StarEaterState>();
    world.init_resource::<Events<crate::layer1::tech::star_eater::StarEaterEvent>>();
    world.init_resource::<Events<crate::layer1::tech::star_eater::BurnMoteEvent>>();
    // Spec 369: gel ledger + use/scrub event channels (the neural
    // systems write all three from tick one — first-tick pattern).
    world.init_resource::<crate::layer1::tech::neural_architecture::NeuralArchitectureState>();
    world.init_resource::<Events<crate::layer1::tech::neural_architecture::BuildingUseEvent>>();
    world.init_resource::<Events<crate::layer1::tech::neural_architecture::ScrubImprintEvent>>();
    // Spec 370: fossil-fleet ledger + wake/drop/completion channels
    // (the fossil systems write all three from tick one).
    world.init_resource::<crate::layer1::hive_contagion::hive_mind::HiveMindState>();
    world.init_resource::<Events<crate::layer1::hive_contagion::hive_mind::HiveMindRebellionEvent>>();
    world.init_resource::<crate::layer2::fossilized_fleet::FossilizedFleetState>();
    // Spec 373: nomad arrival ledger + arrival channel (the nomad
    // systems write both from tick one — first-tick pattern).
    world.init_resource::<crate::layer2::entities::nomad_fleet::NomadArrivalState>();
    world.init_resource::<Events<crate::layer2::entities::nomad_fleet::NomadArrivalEvent>>();
    world.init_resource::<Events<crate::layer2::fossilized_fleet::GhostDroneSpawnEvent>>();
    world.init_resource::<Events<crate::layer2::fossilized_fleet::EnemyDropEvent>>();
    world.init_resource::<Events<crate::layer2::fossilized_fleet::MiningCompleteEvent>>();
    // Spec 372: decay ledger + maintenance/failure channels (the
    // decay systems write both from tick one — first-tick pattern).
    world.init_resource::<crate::layer2::megastructure_decay::MegastructureDecayState>();
    world.init_resource::<Events<crate::layer2::megastructure_decay::MaintainMegastructureEvent>>();
    world.init_resource::<Events<crate::layer2::megastructure_decay::MegastructureFailedEvent>>();
    // Spec 372 (spec file): ruins stability (inert at 1.0 until a
    // scenario/headless lowers it), ledger, and the decay-event
    // channel (systems write it from tick one — first-tick pattern).
    world.init_resource::<crate::layer1::hazards::megastructure_decay::MegastructureRuins>();
    world.init_resource::<crate::layer1::hazards::megastructure_decay::RuinsDecayLedger>();
    world.init_resource::<Events<crate::layer1::hazards::megastructure_decay::DecayEvent>>();
    // Spec 276 The Flesh Famine.
    world.init_resource::<crate::layer1::social::flesh_famine::FleshFamineState>();
    world.init_resource::<Events<crate::layer1::social::flesh_famine::PlantBlight>>();
    // Spec 377 Heirloom Seeds.
    world.init_resource::<crate::layer1::agriculture::heirloom::SeedStock>();
    world.init_resource::<crate::layer1::agriculture::heirloom::HeirloomSeedState>();
    world.init_resource::<crate::layer1::agriculture::heirloom::SeedReturnRng>();
    world.init_resource::<Events<crate::layer1::agriculture::heirloom::PlantCropEvent>>();
    world.init_resource::<Events<crate::layer1::agriculture::heirloom::HarvestCropEvent>>();
    world.init_resource::<Events<crate::layer1::agriculture::heirloom::SeedDisasterEvent>>();
    // Spec 378 Comms Relay.
    world.init_resource::<crate::layer2::comms::SignalNoiseMap>();
    world.init_resource::<crate::layer2::comms::CommsRevealState>();
    world.init_resource::<Events<crate::layer2::comms::EntityRevealedEvent>>();
    // Spec 379 Launch Windows: ledger + launch event buses (first-tick
    // Events pattern — the launch system reads/writes these on tick one).
    world.init_resource::<crate::layer2::logistics::launch::LaunchLedger>();
    world.init_resource::<Events<crate::layer2::logistics::launch::LaunchCommand>>();
    world.init_resource::<Events<crate::layer2::logistics::launch::LaunchedEvent>>();
    world.init_resource::<Events<crate::layer2::logistics::launch::LaunchRefusedEvent>>();
    // Spec 384 Orbital Synch: ledger + edge-event bus (first-tick
    // Events pattern — the synch system writes these on tick one).
    world.init_resource::<crate::layer2::logistics::orbital_synch::SynchLedger>();
    world.init_resource::<Events<crate::layer2::logistics::orbital_synch::SynchChangedEvent>>();
    // Spec 385 Terraforming Backlash: tracker + ledger + event bus
    // (first-tick pattern — the check system reads these on tick one).
    // Spec 395 Planetary Weather Fronts: colony anchor + L2->L1 bridge state.
    world.init_resource::<crate::layer2::weather_fronts::ColonyFrontAnchor>();
    world.init_resource::<crate::layer2::weather_fronts::WeatherFrontBridge>();
    world.init_resource::<crate::layer2::terraforming_backlash::BacklashTracker>();
    world.init_resource::<crate::layer2::terraforming_backlash::BacklashLedger>();
    world.init_resource::<Events<crate::layer2::terraforming_backlash::BacklashEvent>>();
    // Spec 382 Merchant Landings: landing ledger + trade event bus
    // (first-tick pattern — systems read/write these on tick one).
    world.init_resource::<crate::layer2::trade::merchant_landings::MerchantLandingState>();
    world.init_resource::<Events<crate::layer2::trade::merchant_landings::TradeEvent>>();
    // Spec 400 Lagrange Point Hubs: ledger + seed (first-tick pattern).
    world.init_resource::<crate::layer2::lagrange::LagrangeState>();
    // Spec 421 The Pirate Emissary: ledger + auto-pay standing order
    // (first-tick pattern — the tribute system and raid bridge read it
    // from tick one). init_resource would clobber the default with
    // auto_pay=false, so insert the policy-carrying default explicitly
    // only when absent.
    if world.get_resource::<crate::layer2::privateers::PrivateerState>().is_none() {
        world.insert_resource(crate::layer2::privateers::PrivateerState::new());
    }
    // Spec 422 Reverse Terraforming: ledger (first-tick pattern —
    // the degradation system reads it from tick one).
    world.init_resource::<crate::layer2::reverse_terraforming::ReverseTerraformState>();
    // Spec 403 Dysonian Swarms: ledger + seed (first-tick pattern).
    world.init_resource::<crate::layer2::dysonian::DysonianState>();
    // Spec 407 Planetary Rings: shadow ledger (first-tick pattern —
    // the temperature system and the shadow-state system read it).
    world.init_resource::<crate::layer2::planetary_rings::PlanetaryRingState>();
    // Spec 464 Albedo Mining: climate ledger + event bus (first-tick
    // pattern - the temperature system reads the ledger on tick one).
    world.init_resource::<crate::layer2::albedo_mining::AlbedoState>();
    world.init_resource::<Events<crate::layer2::albedo_mining::MineIceRingEvent>>();
    // Spec 467 Psychic Background Radiation: background level
    // (first-tick pattern — the Layer 1 psychic system and the
    // housing sleep-efficiency factor read it from tick one).
    world.init_resource::<crate::layer2::environment::PsychicBackground>();
    // Spec 401 Asteroid Redirect: ledger + director + event bus
    // (first-tick pattern — the redirect systems read these on tick one).
    world.init_resource::<crate::layer2::asteroid_redirect::AsteroidRedirectState>();
    world.init_resource::<crate::layer2::asteroid_redirect::AsteroidDirector>();
    world.init_resource::<Events<crate::layer2::asteroid_redirect::RedirectAsteroidEvent>>();
    // Spec 383 Diplomatic Marriage: ledger + event buses (first-tick
    // pattern — the marriage system reads/writes these on tick one).
    world.init_resource::<crate::layer3::diplomacy::system_sovereignty::FactionRelations>();
    world.init_resource::<crate::layer3::diplomacy::diplomatic_marriage::MarriageLedger>();
    world.init_resource::<Events<crate::layer3::diplomacy::diplomatic_marriage::MarryOffEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::diplomatic_marriage::MarriedOffEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::diplomatic_marriage::MarriageRefusedEvent>>();
    // Spec 396 Trade Contracts: director + ledger + event buses
    // (first-tick pattern — the contract systems read/write these on
    // tick one).
    world.init_resource::<crate::layer3::diplomacy::trade_contracts::ContractDirector>();
    world.init_resource::<crate::layer3::diplomacy::trade_contracts::ContractLedger>();
    world.init_resource::<Events<crate::layer3::diplomacy::trade_contracts::FulfillContractEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::trade_contracts::ContractFulfilledEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::trade_contracts::ContractFailedEvent>>();
    // Spec 397 Nomadic Fleets: director + ledger + bribe/departure
    // buses (first-tick pattern — the nomadic systems read/write
    // these on tick one).
    world.init_resource::<crate::layer3::nomadic_fleets::NomadicDirector>();
    world.init_resource::<crate::layer3::nomadic_fleets::NomadicLedger>();
    world.init_resource::<Events<crate::layer3::nomadic_fleets::OfferNomadicBribeEvent>>();
    world.init_resource::<Events<crate::layer3::nomadic_fleets::NomadicDepartedEvent>>();
    // Spec 398 Planetary Migrations: director + ledger + policy
    // + cull bus (first-tick pattern — the migration systems
    // read/write these on tick one).
    world.init_resource::<crate::layer2::migrations::MigrationDirector>();
    world.init_resource::<crate::layer2::migrations::MigrationLedger>();
    world.init_resource::<crate::layer2::migrations::MigrationPolicy>();
    world.init_resource::<Events<crate::layer2::migrations::CullHerdEvent>>();
    // Spec 380 The Great Filter: ledger + event buses (first-tick Events pattern).
    world.init_resource::<crate::layer3::events::great_filter::GreatFilterLedger>();
    world.init_resource::<Events<crate::layer3::tech::TechAdvanceEvent>>();
    world.init_resource::<Events<crate::layer3::events::great_filter::FilterEvent>>();
    world.init_resource::<Events<crate::layer3::events::great_filter::FilterSurvivedEvent>>();
    world.init_resource::<Events<crate::layer3::events::great_filter::CivilizationWipeEvent>>();
    world.init_resource::<crate::layer1::economy::deep_sleep_syndicates::ProductionModifier>();
    world
        .init_resource::<Events<crate::layer1::economy::deep_sleep_syndicates::ThawSyndicateEvent>>(
        );
    world.init_resource::<Events<crate::layer2::skyhooks::LaunchIntent>>();
    world.init_resource::<Events<crate::layer1::tech::rogue_automation_cults::MachineCultFormedEvent>>();
    world
        .init_resource::<Events<crate::layer3::diplomacy::fading_homeworld::CoreWorldDemandEvent>>(
        );
    world
        .init_resource::<Events<crate::layer3::diplomacy::fading_homeworld::PlayerDemandResponse>>(
        );
    world.init_resource::<Events<crate::layer1::heirloom_tool::EquipHeirloomEvent>>();
    world.init_resource::<Events<crate::layer1::infrastructure::ancient::ConduitSurgeEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::RansomDemandEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PayRansomEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::RefuseRansomEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopRansomedEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopLostToPiratesEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::RescueRansomEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopRescuedEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopCapturedEvent>>();
    world.init_resource::<crate::layer1::ransom_broker::RansomLedger>();

    world.init_resource::<crate::layer1::tech_envy::TechEnvyConfig>();

    world.init_resource::<crate::layer1::shadow_market::ShadowMarketCooldown>();

    world.init_resource::<crate::layer3::bureaucracy_of_vanity::ActiveDemands>();
    world.init_resource::<crate::layer1::administration::invasive_bureaucracy::EmpireStability>();

    // Spec 326 Invasive Biology: spore hitchhiker tuning.
    world.init_resource::<crate::layer1::biology::invasive::InvasiveConfig>();
    // Item 168: invasive-lane telegraph state (milestones / frontier
    // warning) + first-bloom-damage telegraph state.
    world.init_resource::<crate::layer1::biology::invasive::InvasiveTelegraph>();
    world.init_resource::<crate::layer1::environment::geomes::BloomDamageTelegraph>();
    // Spec 327 The Stowaway: hidden-pop agenda tuning.
    world.init_resource::<crate::layer1::social::ship_stowaway::StowawayConfig>();
    // Spec 328 Technological Regression: practical knowledge levels.
    world.init_resource::<crate::layer1::tech::tech_regression::TechKnowledge>();
    if !world.contains_resource::<crate::layer3::bureaucracy_of_vanity::ImperialStanding>() {
        world.insert_resource(crate::layer3::bureaucracy_of_vanity::ImperialStanding { value: 50 });
    }
    if !world.contains_resource::<crate::layer3::bureaucracy_of_vanity::GlobalEfficiency>() {
        world
            .insert_resource(crate::layer3::bureaucracy_of_vanity::GlobalEfficiency { value: 1.0 });
    }

    // Initialize Layer 2 Events
    world.init_resource::<Events<crate::layer1::geography::HistoricalEvent>>();
    world
        .init_resource::<Events<crate::layer1::social::ghost_shift_strike::GhostShiftStartedEvent>>(
        );
    world.init_resource::<Events<crate::layer3::fleets::ColonyFoundedEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::endless_draft::DraftOrderEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::endless_draft::DraftComplianceEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::endless_draft::DraftRefusalEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::endless_draft::VeteranReturnEvent>>();
    world.init_resource::<crate::layer1::diplomacy::factions::rivals::TerritoryGrid>();
    world.init_resource::<Events<crate::layer3::diplomacy::succession::SuccessionEvent>>();
    world
        .init_resource::<Events<crate::layer3::diplomacy::xenolinguistics::MessageResponseEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::succession::SuccessionCrisisEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::god_mind::GodMindEdict>>();
    world.init_resource::<Events<crate::layer3::diplomacy::god_mind::GodMindSchism>>();
    world.init_resource::<Events<crate::layer3::diplomacy::god_mind::GodMindWarDeclared>>();
    world.init_resource::<Events<crate::layer3::diplomacy::diplomatic_fashion::DiplomaticMeetingEvent>>();
    world.init_resource::<crate::layer1::mind::fugue::FugueEventTracker>();
    world.init_resource::<Events<crate::layer1::pop_memories::FamineEvent>>();
    // Spec 341 Pop Memory: witness events, episode state, colony identity.
    world.init_resource::<Events<crate::layer1::memory::WitnessEvent>>();
    world.init_resource::<crate::layer1::memory::PopMemoryState>();
    world.init_resource::<crate::layer1::memory::ColonyIdentity>();
    world.init_resource::<Events<crate::layer1::diplomacy::wards::WarDeclaredEvent>>();
    world.init_resource::<Events<crate::layer1::execution::mining::harmonic_mining::TriggerSonicDrillEvent>>();
    if !world.contains_resource::<crate::layer1::diplomacy::wards::DiplomaticStanding>() {
        world.insert_resource(crate::layer1::diplomacy::wards::DiplomaticStanding {
            faction_relations: std::collections::HashMap::new(),
        });
    }

    if !world.contains_resource::<crate::layer1::living_score::ColonyRenown>() {
        world.insert_resource(crate::layer1::living_score::ColonyRenown { score: 50.0 });
    }

    world.init_resource::<Events<LaunchEvent>>();
    world.init_resource::<Events<ShipDestroyedEvent>>();
    world.init_resource::<Events<DetectionEvent>>();
    world.init_resource::<Events<HostileSpawnEvent>>();
    world.init_resource::<DetectionRisk>();
    world.init_resource::<Events<crate::layer1::unrest::DenounceEvent>>();
    world.init_resource::<Events<crate::layer1::law::embassy::ArrestEvent>>();
    world.init_resource::<Events<crate::layer1::law::embassy::DiplomaticIncidentEvent>>();
    world.init_resource::<Events<crate::layer1::environment::volatile::ExplosionEvent>>();

    if !world
        .contains_resource::<Events<crate::layer1::administration::edicts::TogglePolicyEvent>>()
    {
        world.init_resource::<Events<crate::layer1::administration::edicts::TogglePolicyEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::AccessDeniedEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::HackCentralHubEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::RevokePolicyEvent>>();
    }
    world.init_resource::<Events<crate::layer1::geology::tectonic::MegaQuakeEvent>>();
    world.init_resource::<Events<crate::layer1::geology::tectonic::ReliefQuakeEvent>>();
    world.init_resource::<Events<crate::layer1::whispering_ore::MinedOreEvent>>();
    world.init_resource::<Events<crate::layer1::whispering_ore::MineSealedEvent>>();
    world.init_resource::<Events<crate::layer1::social::grievances::PostGrievanceEvent>>();
    world.init_resource::<Events<crate::layer1::deep_crust_resonance::ExcavationEvent>>();
    world.init_resource::<Events<crate::layer1::logistics::mycelial::ContaminationEvent>>();
    world.init_resource::<Events<crate::layer1::logistics::mycelial::MycelialTransportEvent>>();
    world.init_resource::<Events<crate::layer1::logistics::mycelial::ContagionEvent>>();
    // Spec 463 Biological Transit: ledger, nutrient staging, event bus (first-tick pattern).
    world.init_resource::<crate::layer1::logistics::biological_transit::BioTransitState>();
    world.init_resource::<crate::layer1::logistics::biological_transit::BioTransitNutrients>();
    world.init_resource::<Events<crate::layer1::logistics::biological_transit::BioTransitEvent>>();
    world.init_resource::<Events<crate::layer1::resources::MiningEvent>>();
    world.init_resource::<Events<crate::layer1::spiteful_will::InheritanceEvent>>();
    world.init_resource::<crate::layer1::spiteful_will::WillLedger>();
    if !world
        .contains_resource::<Events<crate::layer1::nature::biosphere_empathy::FloraDamagedEvent>>()
    {
        world
            .init_resource::<Events<crate::layer1::nature::biosphere_empathy::FloraDamagedEvent>>();
        world.init_resource::<Events<crate::layer1::blackout_bazaars::PlayerTradeEvent>>();
        world.init_resource::<Events<crate::layer1::nature::long_night::StartLongNightEvent>>();
    }
    world.init_resource::<crate::layer1::nature::biosphere_empathy::GlobalFloraHealth>();
    world.init_resource::<Events<crate::layer1::nature::long_night::StartLongNightEvent>>();
    world.init_resource::<crate::layer1::nature::long_night::LongNightEvent>();
    world.init_resource::<Events<crate::layer1::spiteful_will::OverrideWillEvent>>();
    world.init_resource::<crate::layer1::geology::tectonic::TectonicStress>();

    world.init_resource::<crate::layer1::unrest::Unrest>();
    // Spec 402 Ideological Pressure: home anchor + rival pressure
    // (defaults are inert — neighbor strength 0 — until configured).
    world.init_resource::<crate::layer1::social::ideological_pressure::ColonyEthicAnchor>();
    world.init_resource::<crate::layer1::social::ideological_pressure::NeighborPressure>();
    // Spec 428 Propaganda Black Market: control level + ledger
    // (defaults are inert — control 0 — until configured).
    world.init_resource::<crate::layer1::social::propaganda_black_market::IdeologicalControl>();
    world.init_resource::<crate::layer1::social::propaganda_black_market::PropagandaBlackMarketLedger>();
    world.init_resource::<crate::layer1::atmosphere::CorrosiveAtmosphere>();

    // Initialize Thermal Bloom Resource
    world.init_resource::<crate::layer2::thermal::ThermalSignature>();

    // Initialize Detection Risk
    world.init_resource::<DetectionRisk>();

    world.init_resource::<crate::layer2::phantom::EmpireAutomationState>();
    world.init_resource::<crate::layer2::phantom::PhantomState>();
    world.init_resource::<Events<crate::layer2::trade::blockade::TradeShipArrivalEvent>>();
    world.init_resource::<Events<crate::layer2::trade::routes::SentientTollDemandEvent>>();
    world.init_resource::<Events<crate::layer2::trade::routes::TradeRouteExecutedEvent>>();
    world.init_resource::<Events<crate::layer2::auction::BlindAuctionTriggeredEvent>>();
    world.init_resource::<Events<crate::layer2::auction::PlaceBidEvent>>();
    world.init_resource::<Events<crate::layer2::auction::VaultOpenedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<crate::layer2::orbit::asteroid_claims::AttackColonyEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::open_source_science::PublishDiscoveryEvent>>();
    world.init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtInheritedEvent>>();
    world.init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtSocializedEvent>>();
    world.init_resource::<Events<crate::layer2::auction::TemporalAnomalyEvent>>();
    if !world.contains_resource::<Events<crate::layer2::trade::escape_velocity::LaunchShipEvent>>()
    {
        world.init_resource::<Events<crate::layer2::trade::escape_velocity::LaunchShipEvent>>();
    }
    // Spec 468: launch ledger (launches / grounded / fuel spent) for STATS.
    world.init_resource::<crate::layer2::trade::escape_velocity::LaunchLedger>();
    world.init_resource::<Events<crate::layer3::events::debt_prison::BailoutOfferEvent>>();
    if !world.contains_resource::<Events<crate::layer3::events::debt_prison::AcceptBailoutEvent>>()
    {
        world.init_resource::<Events<crate::layer3::events::debt_prison::AcceptBailoutEvent>>();
    }
    if !world.contains_resource::<Events<crate::layer3::events::refugee_waves::RefugeeWaveEvent>>()
    {
        world.init_resource::<Events<crate::layer3::events::refugee_waves::RefugeeWaveEvent>>();
    }
    world.init_resource::<crate::layer3::diplomacy::galactic_games::FactionInfluences>();
    world.init_resource::<crate::layer3::diplomacy::galactic_games::GalacticGamesEvent>();
    world.init_resource::<crate::layer2::trade::blockade::ColonyDebt>();
    world.init_resource::<crate::layer2::trade::blockade::BlockadeLedger>();
    world.init_resource::<Events<crate::layer2::trade::blockade::TradeInterceptionEvent>>();

    world.init_resource::<Events<crate::layer2::phantom::SpawnGhostFleetEvent>>();
    world.init_resource::<Events<crate::layer2::silent_mutiny::SensorGlitchEvent>>();

    if !world
        .contains_resource::<Events<crate::layer1::nanite_fabrication::ContainmentBreachEvent>>()
    {
        world.init_resource::<Events<crate::layer1::nanite_fabrication::ContainmentBreachEvent>>();
    }

    world.init_resource::<Events<crate::layer1::social::sub_lithic::SabotageEvent>>();
    world.init_resource::<Events<crate::layer1::cryo_prison::SabotageEvent>>();

    if !world
        .contains_resource::<Events<crate::layer2::trade::penal_contracts::PrisonerDiedEvent>>()
    {
        world.init_resource::<Events<crate::layer1::genetics::GeneSplicingEvent>>();
        world.init_resource::<Events<crate::layer1::genetics::GeneSplicingResultEvent>>();
        world.init_resource::<Events<crate::layer2::trade::penal_contracts::PrisonerDiedEvent>>();
    }

    world.init_resource::<Events<crate::layer2::governance::RebellionEvent>>();

    world.init_resource::<Events<crate::layer1::environment::disasters::DisasterEvent>>();

    world.init_resource::<Events<crate::layer2::tourism::disaster_tourism::GriefTouristArrivalEvent>>();
    world.init_resource::<Events<crate::layer2::station::ShipConstructionCompletedEvent>>();

    if !world.contains_resource::<Events<crate::layer1::agony_extract::HarvestAgonyExtractEvent>>()
    {
        world.init_resource::<Events<crate::layer1::agony_extract::HarvestAgonyExtractEvent>>();
        world.init_resource::<crate::layer1::agony_extract::AgonyExtractConfig>();
    }

    world.init_resource::<Events<crate::layer2::moon_hermits::PopDesertedEvent>>();
    world.init_resource::<Events<crate::layer2::ftl::wakes::FtlJumpEvent>>();
    world.init_resource::<Events<crate::layer2::ftl::wakes::SubspaceWakeEvent>>();
    world.init_resource::<bevy::prelude::Events<crate::layer2::weather::StormImpactEvent>>();
    world.init_resource::<bevy::prelude::Events<crate::layer2::weather::StormImpactEvent>>();

    world.init_resource::<Events<crate::layer1::environment::disasters::DisasterEvent>>();

    world.init_resource::<Events<crate::layer2::trade::biomass_tariff::TradeDeal>>();
    world
        .init_resource::<Events<crate::layer2::trade::feral_logistics::FeralDeliveryTriggerEvent>>(
        );
    world.init_resource::<crate::layer2::trade::feral_logistics::FeralLogisticsNetwork>();
    world.init_resource::<Events<crate::layer1::geodetic::GolemFormedEvent>>();

    world.init_resource::<crate::layer3::market::GalacticMarket>();

    world
        .init_resource::<Events<crate::layer2::events_new::reverse_quarantine::RefugeeFleetEvent>>(
        );
    world.init_resource::<Events<crate::layer1::grafting::GraftBuildingEvent>>();
    world.init_resource::<Events<crate::layer2::refugees::fleet_arrival::RefugeeArrivalEvent>>();

    world.init_resource::<Events<crate::layer3::fleets::ColonyFoundedEvent>>();
    world.init_resource::<crate::layer1::diplomacy::factions::rivals::TerritoryGrid>();
    world.init_resource::<Events<crate::layer3::planet::black_market_terraforming::RogueTerraformEvent>>();
    world.init_resource::<Events<crate::layer3::market::quantum_famine::MarketPanicEvent>>();
    world.init_resource::<Events<crate::layer3::market::quantum_famine::ExportDumpEvent>>();
    world.init_resource::<Events<crate::layer2::exploration::void_whispers::FleetReturnedEvent>>();
    world.init_resource::<Events<crate::layer1::core::integration::PirateAmnestyEvent>>();
    world.init_resource::<Events<crate::layer1::social::pirates::PensionDefaultEvent>>();
    world.init_resource::<Events<crate::layer1::economy::resources::ResourceMinedEvent>>();
    world.init_resource::<crate::layer3::pirates::PirateThreatLevel>();
    world.init_resource::<crate::layer3::pirates::ResourceCurseSettings>();
    world.init_resource::<Events<crate::layer1::economy::resources::ResourceMinedEvent>>();
    world.init_resource::<crate::layer3::pirates::PirateThreatLevel>();
    world.init_resource::<crate::layer3::pirates::ResourceCurseSettings>();
    if !world
        .contains_resource::<Events<crate::layer2::navigation::stellar_weather::FleetDamagedEvent>>(
        )
    {
        world
            .init_resource::<Events<crate::layer2::navigation::stellar_weather::FleetDamagedEvent>>(
            );
        world
            .init_resource::<Events<crate::layer2::navigation::wind_surfing::StellarWindFlare>>();
        world.init_resource::<crate::layer2::navigation::wind_surfing::WindSurfLedger>();
    }
    // Spec 425: stellar wind surfing event channel + ledger.
    if !world
        .contains_resource::<Events<crate::layer2::navigation::wind_surfing::StellarWindFlare>>()
    {
        world
            .init_resource::<Events<crate::layer2::navigation::wind_surfing::StellarWindFlare>>();
    }
    world.init_resource::<crate::layer2::navigation::wind_surfing::WindSurfLedger>();

    world.init_resource::<Events<crate::layer1::environment::ignition::SparkEvent>>();
    world.init_resource::<Events<crate::layer1::environment::ignition::ExplosionEvent>>();

    world.init_resource::<Events<crate::layer1::environment::events::DebrisFallEvent>>();
    world.init_resource::<Events<crate::layer1::social::scrap_code_prophets::CultFormationEvent>>();

    world.init_resource::<crate::layer3::intellectual_property_wars::PatentRegistry>();

    world.init_resource::<Events<crate::layer3::intellectual_property_wars::TechDiscoveredEvent>>();

    world
        .init_resource::<Events<crate::layer3::intellectual_property_wars::EspionageSuccessEvent>>(
        );
    world.init_resource::<Events<crate::layer1::law::penal::OrganHarvestedEvent>>();
    world.init_resource::<crate::layer1::law::penal::ColonyInventory>();
    world.init_resource::<crate::layer1::law::penal::PenalLedger>();
    world.init_resource::<crate::layer3::council::GalacticCouncil>();
    // Spec 469: council ledger + ballot/breach/defiance event buses
    // (first-tick pattern — the council systems read these on tick one).
    world.init_resource::<crate::layer3::council::CouncilLedger>();
    world.init_resource::<Events<crate::layer3::council::ProposeResolutionEvent>>();
    world.init_resource::<Events<crate::layer3::council::CouncilBreachEvent>>();
    world.init_resource::<Events<crate::layer3::council::CouncilComplianceEvent>>();
    world.init_resource::<Events<crate::layer3::council::DefyCouncilEvent>>();
    // Spec 470: identity-theft ledger, security posture, theft bus
    // (first-tick pattern — the theft systems read these on tick one).
    world.init_resource::<crate::layer1::social::biometric_theft::ColonySecurity>();
    world.init_resource::<crate::layer1::social::biometric_theft::IdentityTheftLedger>();
    world.init_resource::<Events<crate::layer1::social::biometric_theft::TheftEvent>>();
    world.init_resource::<crate::layer2::syzygy::SyzygyCycle>();
    world.init_resource::<crate::layer2::syzygy::PlanetaryGravity>();
    world.init_resource::<crate::layer2::syzygy::TidalForce>();

    // Digital Detritus
    world.init_resource::<crate::layer3::digital_detritus::DataMiningQueue>();
    world.init_resource::<crate::layer3::digital_detritus::DiscoveredTechs>();
    world.init_resource::<Events<crate::layer3::digital_detritus::VirusEvent>>();
    world.init_resource::<Events<crate::layer1::architecture::living_architecture::PopConsumedEvent>>();
    world.init_resource::<Events<crate::layer1::architecture::embezzlement::EmbezzlementEvent>>();
    world.init_resource::<crate::layer3::digital_detritus::JunkDataFilter>();

    world.init_resource::<crate::layer1::mind::sleep_debt::SleepDebtConfig>();
    world.init_resource::<Events<crate::layer1::mind::sleep_debt::RepoManArrivalEvent>>();
    world.init_resource::<Events<crate::layer1::logistics::mass_driver::LaunchEvent>>();
    world.init_resource::<Events<crate::layer1::logistics::mass_driver::BombardmentEvent>>();
    world.init_resource::<Events<crate::layer2::bombardment::BombardmentEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::flesh_tax::FleshTaxPaymentEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy::flesh_tax::FleshTaxFailedEvent>>();

    world.init_resource::<crate::layer3::council::GalacticCouncil>();

    world.init_resource::<crate::layer2::syzygy::SyzygyCycle>();
    world.init_resource::<crate::layer2::syzygy::PlanetaryGravity>();
    world.init_resource::<crate::layer2::syzygy::TidalForce>();
    // Initialize Infinite Archive Resource (Spec 248)
    world.init_resource::<crate::layer1::tech::infinite_archive::Archive>();

    world.init_resource::<Events<HostileSpawnEvent>>();

    world.init_resource::<crate::layer3::map::MapData>();
    world.init_resource::<Events<crate::layer3::map::FleetArrivalEvent>>();
    world.init_resource::<Events<crate::layer1::diplomacy::TributeDemandEvent>>();
    world.init_resource::<Events<crate::layer3::galaxy::FleetTravelEvent>>();
    world.init_resource::<Events<crate::layer3::map::AnomalyDiscoveredEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy_reflection::EntityKilledEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy_reflection::FloraPlantedEvent>>();
    world.init_resource::<Events<crate::layer3::diplomacy_reflection::TraitChangedEvent>>();
    world.init_resource::<Events<crate::layer2::cascade::LogisticsStrainedEvent>>();
    world.init_resource::<crate::layer3::physics::relativity::SimulationTime>();
    world.init_resource::<Events<crate::layer1::void_sirens::SirenSignalEvent>>();
    world.init_resource::<crate::layer1::void_sirens::SirenConfig>();
    world.init_resource::<Events<crate::layer2::cascade::DefenseWeakenedEvent>>();
    // Add our schedule if not yet added
    {
        let schedules = world.resource::<Schedules>();
        if schedules.get(SimulationSchedule).is_none() {
            world.init_resource::<Events<crate::layer3::ghost_ships::EvaluateTransitEvent>>();
            world
                .init_resource::<Events<crate::layer3::ghost_ships::EvaluateLostShipReturnEvent>>();
            world.init_resource::<Events<crate::layer1::unseen_bureaucracy::PhantomShiftEvent>>();
            world.init_resource::<Events<crate::layer3::diplomacy::cultural_ransom::RaidEvent>>();
            world.init_resource::<Events<crate::layer2::planetary_spin_up::PlanetaryTorqueEvent>>();
            world.insert_resource(
                crate::layer1::environment::terminator_habitats::TerminatorLine {
                    x_coordinate: 50.0,
                },
            );
            world.insert_resource(
                crate::layer1::environment::terminator_habitats::LibrationCycle {
                    current_tick: 0.0,
                    amplitude: 5.0,
                    speed: 0.1,
                },
            );

            world.init_resource::<Events<crate::layer3::diplomacy::cultural_ransom::DiplomaticNegotiationEvent>>();
            world.init_resource::<crate::layer3::linguistic_drift::LinguisticNetwork>();
            world.init_resource::<Events<crate::layer3::linguistic_drift::CulturalSyncEvent>>();
            world.init_resource::<Events<crate::layer3::linguistic_drift::TradeEvent>>();
            world.init_resource::<Events<crate::layer1::logistics::beanstalk::BeanstalkEvent>>();
            world.init_resource::<Events<crate::layer3::treaty_cruisers::InspectionEvent>>();
            world.init_resource::<crate::layer3::treaty_cruisers::ActiveTreaties>();

            let mut schedule = build_simulation_schedule();
            schedule.add_systems(
                (
                    crate::layer1::environment::atmosphere::produce_smog_system,
                    crate::layer1::environment::atmosphere::absorb_smog_system,
                    crate::layer1::environment::atmosphere::apply_smog_effects_system,
                )
                    .chain(),
            );
            schedule.add_systems((
                crate::layer1::archaeological_contagion::archaeological_infection_system,
                crate::layer1::core::integration::archaeological_contagion_chronicle_bridge,
                crate::layer1::core::integration::orphaned_swarm_chronicle_bridge,
                crate::layer1::core::integration::cultural_vandalism_chronicle_bridge,
                crate::layer1::core::integration::invasive_xeno_aesthetics_chronicle_bridge,
                crate::layer1::archaeological_contagion::ancient_routine_observation_system,
                crate::layer1::archaeological_contagion::evaluate_ancient_routine,
            ));
            // Spec 326 Invasive Biology: spores hitchhike on trade ships, spread,
            // and burn out under quarantine orders.
            schedule.add_systems(
                (
                    crate::layer1::biology::invasive::spore_hitchhiker_system,
                    crate::layer1::biology::invasive::spore_spread_system,
                    // Item 165: player Burn designations become BurnOrders
                    // immediately before the burn system consumes them.
                    crate::layer1::biology::invasive::process_burn_designations_system,
                    crate::layer1::biology::invasive::quarantine_burn_system,
                )
                    .chain(),
            );
            // Spec 327 The Stowaway: unregistered pops slip off trade ships
            // with hidden agendas; muster sweeps expose them.
            schedule.add_systems(
                (
                    crate::layer1::social::ship_stowaway::stowaway_arrival_system,
                    crate::layer1::social::ship_stowaway::stowaway_agenda_system,
                )
                    .chain(),
            );
            // Spec 328 Technological Regression: use-it-or-lose-it knowledge;
            // disused fields decay yearly, black-boxing advanced buildings.
            schedule.add_systems(
                (
                    crate::layer1::tech::tech_regression::knowledge_practice_system,
                    crate::layer1::tech::tech_regression::knowledge_decay_system,
                )
                    .chain(),
            );
            schedule.add_systems((
                (
                    crate::layer2::planetary_spin_up::apply_planetary_torque_system,
                    crate::layer2::planetary_spin_up::calculate_effective_gravity_system,
                    crate::layer2::planetary_spin_up::trigger_coriolis_weather_system,
                )
                    .chain(),
                crate::layer2::signature::consume_spoofing_energy,
                crate::layer2::signature::apply_signature_spoofing
                    .after(crate::layer2::signature::consume_spoofing_energy),
                crate::layer1::anomalies::void_sirens::apply_siren_obsession,
                crate::layer1::anomalies::void_sirens::handle_obsessed_jobs,
                crate::layer1::logistics::beanstalk::beanstalk_morale_system,
                crate::layer1::logistics::beanstalk::beanstalk_collapse_system,
            ));
            world.add_schedule(schedule);
        }
    }
}

fn init_simulation_resources_more(world: &mut World) {
    if !world.contains_resource::<Events<crate::layer2::communications::signal_decay::RawCommsMessageEvent>>() {
        world.init_resource::<Events<crate::layer2::communications::signal_decay::RawCommsMessageEvent>>();
    }
    if !world.contains_resource::<Events<crate::layer2::communications::signal_decay::CommsMessageEvent>>() {
        world.init_resource::<Events<crate::layer2::communications::signal_decay::CommsMessageEvent>>();
            }
    if !world
        .contains_resource::<Events<crate::layer1::tech::teleporter::psychosis::TeleportEvent>>()
    {
        world.init_resource::<Events<crate::layer1::tech::teleporter::psychosis::TeleportEvent>>();
    }
    if !world.contains_resource::<crate::layer1::nature::atmosphere::SmogGrid>() {
        world.init_resource::<crate::layer1::nature::atmosphere::SmogGrid>();
    }
    // Spec 326 Invasive Biology: event buses for spore blooms / quarantine burns.
    if !world.contains_resource::<Events<crate::layer1::biology::invasive::SporeBloomEvent>>() {
        world.init_resource::<Events<crate::layer1::biology::invasive::SporeBloomEvent>>();
    }
    if !world.contains_resource::<Events<crate::layer1::biology::invasive::QuarantineBurnEvent>>() {
        world.init_resource::<Events<crate::layer1::biology::invasive::QuarantineBurnEvent>>();
    }
}

pub fn run_simulation_tick(world: &mut World) {
    init_simulation_resources(world);
    init_simulation_resources_more(world);
    world.run_schedule(SimulationSchedule);
    world.resource_mut::<SimulationTime>().tick += 1;
    world
        .resource_mut::<crate::layer3::physics::relativity::SimulationTime>()
        .tick += 1;
}

fn register_simulation_core_systems(schedule: &mut Schedule) {
    schedule.add_systems((
        crate::layer3::diplomacy::open_source_science::process_publication_system,
        crate::layer3::diplomacy::open_source_science::process_enemy_exploits_system,
    ));

    // --- Register Core Layer 1 Systems ---

    schedule.add_systems((
        crate::cross_layer::interplanetary_pollination::spore_escape_system,
        crate::cross_layer::interplanetary_pollination::spore_infection_system,
        crate::layer2::integration::interplanetary_pollination_chronicle_bridge,
        crate::layer3::tourism_integration::weaponized_tourism_chronicle_bridge,
    ));

    register_layer1_systems(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::engine_cultist_rituals::register(schedule);

    // Register orphaned swarm systems standalone here since we don't use App
    schedule.add_systems((
        crate::layer1::orphaned_swarm::check_for_derelict_arrival,
        crate::layer1::orphaned_swarm::apply_swarm_efficiency_boost,
        crate::layer1::orphaned_swarm::increase_swarm_corruption,
        crate::layer1::orphaned_swarm::trigger_swarm_hostility,
        crate::layer1::orphaned_swarm::apply_swarm_damage,
    ));

    // Black Market Terraforming

    schedule.add_systems(
        (
            crate::layer1::deep_crust_resonance::resonant_ore_exposure_system,
            crate::layer1::deep_crust_resonance::resonance_social_spread_system,
            crate::layer1::core::integration::deep_crust_resonance_chronicle_bridge,
            crate::layer1::core::integration::truth_outbreak_chronicle_bridge,
            crate::layer1::core::integration::thermal_damage_chronicle_bridge,
            crate::layer1::core::integration::siren_signal_chronicle_bridge,
        )
            .in_set(Layer1SystemSet::Economy),
    );

    schedule.add_systems(
        (
            crate::layer1::law::embassy::evaluate_diplomatic_crime_system,
            crate::layer1::psychology::memory_blackout::process_memory_blackout,
            crate::layer1::core::integration::memory_blackout_chronicle_bridge,
            crate::layer1::law::embassy::process_diplomatic_arrest_system,
            crate::layer1::diplomacy::factions::rivals::rival_colony_expansion_system,
            crate::layer1::diplomacy::factions::rivals::rival_resource_drain_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Economy),
    );

    schedule.add_systems(crate::layer1::physics::harpoon::process_harpoon_impact_system);

    schedule.add_systems((
        crate::layer2::memorial_fleet::generate_tragedy_scrap_system,
        crate::layer2::memorial_fleet::apply_memorial_aura_system,
        crate::layer2::memorial_fleet::handle_memorial_ship_destruction_system,
        crate::layer2::memorial_fleet::decay_shattered_legacy_system,
    ));

    schedule.add_systems((crate::layer2::weather::weather_movement_system,));
    // Spec 395: fronts move, then the bridge writes the winner into L1 WeatherState.
    schedule.add_systems((crate::layer2::weather_fronts::update_weather_fronts_l2, crate::layer2::weather_fronts::sync_weather_l2_to_l1).chain());
    schedule.add_systems((
        crate::layer1::nature::long_night::start_long_night,
        crate::layer1::nature::long_night::process_long_night_effects
            .after(crate::layer1::nature::solar::update_solar_output_system),
        crate::layer2::solar_sail_migration::check_sail_fleet_proximity,
        crate::layer2::solar_sail_migration::apply_solar_sail_effects
            .after(crate::layer1::nature::solar::update_solar_output_system),
    ));
    schedule.add_systems((
        crate::layer1::economy::apply_cultural_contraband_system,
        crate::layer3::planet::black_market_terraforming::trigger_rogue_terraforming,
        crate::layer3::planet::black_market_terraforming::apply_rogue_terraforming_events,
        crate::layer3::integration::black_market_terraforming_bridge,
        crate::layer2::station::process_megastructure_upkeep,
        crate::layer2::station::decommission_megastructure_system,
        crate::layer2::station::log_generous_gift_system,
        crate::layer2::station::process_deep_forges,
    ));

    // Whispering Ore
    schedule.add_systems((
        crate::layer1::psionics::latent_awakening_system,
        crate::layer1::psionics::pyrokinesis_power_activation_system,
        crate::layer1::whispering_ore::process_whispering_ore_system,
        crate::layer1::whispering_ore::handle_mine_sealing_system,
        crate::layer2::trade::phantom_limb_logistics::phantom_limb_logistics_system,
        crate::layer2::trade::phantom_limb_logistics::intercept_phantom_drop_system,
        crate::layer2::integration::phantom_limb_chronicle_bridge,
        crate::layer2::integration::phantom_trade_routes_chronicle_bridge,
    ));

    // Spec 374 Psionic Awakening: pops awaken at random (stress helps),
    // telekinetic work and soothing burn Sanity, rest restores it, and a
    // zero-sanity mind erupts as a real FireEvent (cooldown-bounded).
    // Execution set per the spec's Technical Guidance. FireEvent's Events
    // resource is already initialized in setup.rs alongside the older
    // psionics events, so no new first-tick init is needed.
    schedule.add_systems(
        (
            crate::layer1::psionics::ensure_psionic_components_system,
            crate::layer1::psionics::psionic_awakening_system,
            crate::layer1::psionics::process_psionic_actions_system,
            crate::layer1::psionics::process_psionic_soothing_system,
            // Breakdown BEFORE recovery: recovery would otherwise lift a
            // zeroed psion to 0.1 in the same tick and the gift would
            // never erupt in live play.
            crate::layer1::psionics::trigger_psionic_breakdown_system,
            crate::layer1::psionics::sanity_recovery_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Execution),
    );
}

#[allow(clippy::too_many_lines)]
fn register_simulation_extended_systems(schedule: &mut Schedule) {
    schedule.add_systems(crate::layer2::integration::sub_light_arrival_chronicle_bridge_system);
    #[cfg(feature = "nova")]
    schedule.add_systems(
        crate::experimental::photosynthetic_nourishment::photosynthetic_nourishment_system,
    );
    #[cfg(feature = "nova")]
    schedule.add_systems(crate::experimental::landfill_rummaging::landfill_rummaging_system);
    schedule.add_systems((
        crate::layer1::blackout_bazaars::spawn_blackout_bazaars_system,
        crate::layer1::blackout_bazaars::despawn_blackout_bazaars_system,
        crate::layer1::blackout_bazaars::bazaar_trading_system,
    ));
    schedule.add_systems((
        crate::layer1::psychology::doomsday::apply_doomsday_panic_effects,
        crate::layer1::psychology::doomsday::resolve_doomsday_event,
        crate::layer1::psychology::doomsday::cleanup_nihilism_debuffs,
    ));

    schedule.add_systems((
        crate::layer1::economy::bio_loom::apply_bio_suit_armor,
        crate::layer1::economy::bio_loom::process_bio_suit_parasitism,
    ));
    schedule.add_systems(
        (
            crate::experimental::the_weight_of_silence::track_colony_isolation_system,
            crate::experimental::the_weight_of_silence::process_isolation_needs_system,
            crate::experimental::the_weight_of_silence::spawn_silence_cult_system,
            crate::layer3::integration::reset_isolation_on_trade_system,
            crate::layer3::integration::silence_cult_chronicle_bridge,
            crate::layer2::integration::attack_colony_chronicle_bridge,
        )
            .after(Layer1SystemSet::Economy),
    );

    schedule.add_systems((
        crate::layer3::economy::biological_stock_market::biological_stock_market_bridge,
        crate::layer3::integration::pirate_republic_diplomacy_bridge,
        crate::layer1::process_sponsorship_acceptance,
        crate::layer2::leviathans::process_void_leviathan_hunger,
        crate::layer1::enforce_sponsorship_requirements,
        crate::layer1::handle_repair_requests,
        crate::layer3::diplomacy::system_sovereignty::process_sovereignty_declaration,
        crate::layer1::agriculture::zero_g_flora::handle_depressurization,
        crate::layer1::nature::solar_flare_lottery::solar_flare_emp_system,
        crate::layer1::nature::solar_flare_lottery::solar_flare_radiation_system,
        crate::layer3::diplomacy::dead_internet::automated_diplomat_system,
        crate::layer3::integration::dead_internet_chronicle_bridge,
        crate::layer1::nature::solar_flare_lottery::spawn_flare_isotopes_system,
        crate::layer1::nature::solar_flare_lottery::decay_flare_isotopes_system,
        crate::layer1::core::integration::solar_flare_chronicle_bridge,
        crate::layer1::core::integration::bio_rhythmic_commute_eclipse_bridge,
        crate::layer1::core::integration::bio_rhythmic_commute_flare_bridge,
    ));

    schedule.add_systems((
        crate::layer2::events_new::system_quarantine::apply_quarantine_effects,
        crate::layer2::events_new::system_quarantine::handle_quarantine_decay,
    ));
    // --- Spec 622 ---
    schedule.add_systems((
        crate::layer1::biology::cybernetic_ascendancy::cybernetic_integration_system,
        crate::layer1::biology::cybernetic_ascendancy::update_colony_average_utility_system,
        crate::layer1::biology::cybernetic_ascendancy::cybernetic_mind_merge_system.after(
            crate::layer1::biology::cybernetic_ascendancy::update_colony_average_utility_system,
        ),
    ));
    // --- AI Decision Chain (GPU compute) ---
    schedule.add_systems((
        update_building_map_system,
        gpu_evaluate_actions.after(update_building_map_system),
        crate::layer1::visitor::visitor_behavior_system,
        crate::layer1::drone::evaluate_drone_actions_system.after(update_building_map_system),
        crate::layer1::social::secret_societies::secret_society_formation_system,
        crate::layer1::social::secret_societies::society_action_system,
        crate::layer1::architecture::chrono_vault::handle_seal_vault,
        crate::layer1::architecture::chrono_vault::process_vault_timers,
        crate::layer1::architecture::potemkin::calculate_intimidation_system,
        crate::layer1::architecture::potemkin::destroy_potemkin_building_system,
        crate::layer1::core::integration::accidental_terraforming_chronicle_bridge,
        crate::layer1::core::integration::biomass_dividend_chronicle_bridge,
        crate::layer1::core::integration::potemkin_chronicle_bridge,
        crate::layer1::memetics::memory_smugglers::process_memory_smuggling_system,
        crate::layer1::memetics::memory_smugglers::process_job_execution_system,
        update_action_timer_system
            .after(gpu_evaluate_actions)
            .before(Layer1SystemSet::Execution),
    ));

    // --- Layer 3 Integration ---
    schedule.add_systems((
        (
            crate::layer2::cartographers_curse::process_telemetry_sale,
            crate::layer2::integration::cartographers_curse_chronicle_bridge,
            crate::layer2::bombardment::execute_bombardment_system,
            crate::layer2::integration::orbital_bombardment_chronicle_bridge,
            crate::layer3::diplomacy::flesh_tax::process_flesh_tax_payment,
            crate::layer3::diplomacy::flesh_tax::process_flesh_tax_failure,
            crate::layer2::integration::orbital_mirror_chronicle_bridge,
            crate::layer2::integration::signal_latency_fleet_bridge,
        )
            .chain(),
        crate::layer2::cartographers_curse::apply_drop_pod_accuracy,
        update_detection_risk_system.after(Layer1SystemSet::Economy),
        check_hostile_spawn_system.after(update_detection_risk_system),
        crate::layer3::integration::the_silence_chronicle_bridge.after(check_hostile_spawn_system),
        crate::layer3::market::ephemeral_market::spawn_ephemeral_market_system,
        crate::layer3::market::ephemeral_market::process_market_despawn_system,
        crate::layer3::market::ephemeral_market::fulfill_market_trade_system,
        crate::layer3::council::enforce_resolutions_system,
        crate::layer3::ghost_ships::evaluate_transit_system,
        crate::layer3::ghost_ships::evaluate_lost_ship_return_system,
        crate::layer3::treaty_cruisers::compliance_check_system,
        crate::layer3::intellectual_property_wars::register_patents_system,
        crate::layer3::intellectual_property_wars::process_licensing_fees_system,
        crate::layer3::intellectual_property_wars::detect_ip_piracy_system,
        crate::layer3::integration::ip_piracy_diplomacy_bridge,
        crate::layer3::intellectual_property_wars::process_espionage_system,
        crate::layer3::market::phantom_tax::accumulate_phantom_tax_system,
        crate::layer3::market::phantom_tax::execute_hack_system,
    ));

    // --- Layer 2 Integration ---
    schedule.add_systems((
        crate::layer2::integration::inauguration_system,
        crate::layer2::integration::asteroid_crash_chronicle_bridge,
    ));
    schedule.add_systems((
        crate::layer2::orbital_necropolis::apply_necropolis_bonus,
        crate::layer2::orbital_necropolis::handle_necropolis_destruction,
    ));
    schedule.add_systems((
        // Cleanup events
        update_event_buffer::<crate::layer1::blackout_bazaars::PlayerTradeEvent>,
        update_event_buffer::<crate::layer1::administration::edicts::TogglePolicyEvent>,
        update_event_buffer::<crate::layer1::administration::edicts::AccessDeniedEvent>,
        update_event_buffer::<crate::layer1::administration::edicts::HackCentralHubEvent>,
        update_event_buffer::<crate::layer1::administration::edicts::RevokePolicyEvent>,
        update_event_buffer::<crate::layer1::nature::solar_flare_lottery::SolarFlareEvent>,
        update_event_buffer::<crate::layer2::navigation::wind_surfing::StellarWindFlare>,
        update_event_buffer::<crate::layer1::nature::long_night::StartLongNightEvent>,
        update_event_buffer::<crate::layer1::tech::star_eater::StarEaterEvent>,
        update_event_buffer::<crate::layer1::tech::star_eater::BurnMoteEvent>,
        update_event_buffer::<crate::layer1::tech::neural_architecture::BuildingUseEvent>,
        update_event_buffer::<crate::layer1::tech::neural_architecture::ScrubImprintEvent>,
        update_event_buffer::<crate::layer1::hive_contagion::hive_mind::HiveMindRebellionEvent>,
        update_event_buffer::<crate::layer2::fossilized_fleet::GhostDroneSpawnEvent>,
        update_event_buffer::<crate::layer2::fossilized_fleet::EnemyDropEvent>,
        update_event_buffer::<crate::layer2::fossilized_fleet::MiningCompleteEvent>,
        update_event_buffer::<crate::layer2::megastructure_decay::MaintainMegastructureEvent>,
        update_event_buffer::<crate::layer2::megastructure_decay::MegastructureFailedEvent>,
        update_event_buffer::<crate::layer1::hazards::megastructure_decay::DecayEvent>,
    ));
    schedule.add_systems((
        // Cleanup Layer 2 events
        update_event_buffer::<LaunchEvent>,
        update_event_buffer::<crate::layer2::logistics::launch::LaunchCommand>,
        update_event_buffer::<crate::layer2::logistics::launch::LaunchedEvent>,
        update_event_buffer::<crate::layer2::logistics::launch::LaunchRefusedEvent>,
        update_event_buffer::<crate::layer3::tech::TechAdvanceEvent>,
        update_event_buffer::<crate::layer3::events::great_filter::FilterEvent>,
        update_event_buffer::<crate::layer3::events::great_filter::FilterSurvivedEvent>,
        update_event_buffer::<crate::layer3::events::great_filter::CivilizationWipeEvent>,
        update_event_buffer::<ShipDestroyedEvent>,
        update_event_buffer::<crate::layer2::orbital_necropolis::EntityDestroyedEvent>,
        update_event_buffer::<crate::layer2::dead_protocols::ViolationEvent>,
    ));
    schedule.add_systems((update_event_buffer::<DetectionEvent>,));
    schedule.add_systems((
        crate::layer1::tech::legacy_code::apply_latency_system,
        crate::layer1::tech::legacy_code::process_reformat_system,
    ));
    schedule.add_systems((
        crate::layer2::integration::predecessor_orbital_shield_bridge_system,
        crate::layer3::quarantine::enforce_quarantine_system,
        crate::layer2::fleet::fleet_order_system
            .after(crate::layer2::integration::predecessor_orbital_shield_bridge_system)
            .after(crate::layer3::quarantine::enforce_quarantine_system),
        crate::layer2::station::build_station_system,
        crate::layer2::station::process_drydock_construction_system,
        crate::layer2::dead_protocols::protocol_violation_system,
        crate::layer2::integration::dead_protocol_chronicle_bridge,
        crate::layer2::communications::signal_decay::calculate_signal_decay_system,
        crate::layer2::communications::radio_broadcasts::process_comms_broadcasts,
        crate::layer2::integration::radio_broadcasts_threat_bridge_system
            .after(crate::layer2::communications::radio_broadcasts::process_comms_broadcasts),
        crate::layer2::integration::signal_decay_chronicle_bridge
            .after(crate::layer2::communications::signal_decay::calculate_signal_decay_system),
        crate::layer2::integration::orbital_drydock_fleet_bridge_system
            .after(crate::layer2::station::process_drydock_construction_system),
        crate::layer2::station::zero_g_fermentation_system
            .after(crate::layer2::fleet::fleet_order_system)
            .after(crate::layer2::fleet::fleet_order_system),
        crate::layer2::derelict_stations::claim_station_system
            .after(crate::layer2::fleet::fleet_order_system),
        crate::layer2::gravitational_doldrums::doldrums_effects_system,
        crate::layer2::navigation::wind_surfing::stellar_wind_surfing_system
            .before(crate::layer2::fleet::fleet_movement_system),
        crate::layer2::fleet::fleet_movement_system
            .after(crate::layer2::fleet::fleet_order_system)
            .after(crate::layer2::gravitational_doldrums::doldrums_effects_system),
        crate::layer2::phantom_signal::process_phantom_signal_evasion_system,
        crate::layer2::phantom_signal::apply_sensor_probes_system,
        crate::layer2::mutiny::decay_fleet_morale,
    ));
    schedule.add_systems((
        crate::layer2::phantom_signal::process_phantom_signal_evasion_system,
        crate::layer2::phantom_signal::apply_sensor_probes_system,
        crate::layer2::mutiny::evaluate_fleet_mutiny,
        crate::layer2::integration::primitive_retaliation_chronicle_bridge,
        crate::layer2::integration::assign_sensors_to_player_fleets_system
            .after(crate::layer2::fleet::fleet_movement_system),
        crate::layer2::sensor_ambiguity::resolve_sensors_system
            .after(crate::layer2::integration::assign_sensors_to_player_fleets_system),
        crate::layer2::integration::ensure_player_fleets_identified_system
            .after(crate::layer2::sensor_ambiguity::resolve_sensors_system),
        crate::layer1::integration::fleet_unload_system
            .after(crate::layer2::fleet::fleet_movement_system),
        crate::layer2::fleet::ensure_fleet_health_system,
        crate::layer2::blind_jump::blind_jump_system
            .after(crate::layer2::combat::fleet_combat_system),
        crate::layer2::combat::fleet_combat_system
            .after(crate::layer2::fleet::fleet_movement_system),
        crate::layer2::barnacles::barnacle_accumulation_system,
        // Debris Systems
        crate::layer2::orbit::kessler_gambit::trigger_kessler_gambit_system,
        crate::layer2::debris::debris_accumulation_system
            .after(crate::layer2::combat::fleet_combat_system),
        // Spec 444: the same destruction events feed the colony ledger.
        crate::layer2::debris::accumulate_kessler_debris
            .after(crate::layer2::combat::fleet_combat_system),
        crate::layer2::debris::debris_attrition_system
            .after(crate::layer2::debris::debris_accumulation_system),
        crate::layer2::debris::debris_decay_system,
        // Propaganda Constellation Systems (spec 1380)
        crate::layer2::propaganda::update_constellation,
        crate::layer2::propaganda::apply_constellation_morale
            .after(crate::layer2::propaganda::update_constellation)
            .before(crate::layer1::social::morale::update_morale_cache_system),
        crate::layer2::propaganda::constellation_hack_system
            .after(crate::layer2::propaganda::update_constellation),
    ));
    // Spec 342 The Void Between: incident roll -> resolve -> lost-ship
    // drift, in its own block (fleet tuple above is near arity limits).
    schedule.add_systems((
        crate::layer2::void_between::ensure_travel_tracker_system,
        crate::layer2::void_between::process_travel_incidents,
        crate::layer2::void_between::resolve_ship_incident,
        crate::layer2::void_between::lost_ship_drift_system,
    ).chain());
    // Origin spawn director (adventurer origins).
    // Registered in their own block: the tuple above is at the
    // IntoSystemConfigs arity limit.
    //
    // Replaces the eight unconditional `spawn_*_once` entries
    // (Mark, 2026-10-06): the director finalizes the run's 3-origin
    // roster once (chosen origin at tick 0, two more trickling in), then
    // fires due spawns. It carries the explicit before-edges the lawbound
    // and chronostalker spawns used to hold: their sabotage/crisis
    // bridges read origin state resources that only exist after a
    // spawn/tick inserts them, and unordered systems panicked on the
    // missing resource when the build order reshuffled.
    schedule.add_systems((
        crate::layer1::culture::origins::origin_spawn_director
            .before(crate::layer1::culture::lawbound::sabotage_lawbound_bridge)
            .before(
                crate::layer1::culture::chronostalker::crisis_chronostalker_bridge,
            ),
        crate::layer1::culture::sovereign::sovereign_tick,
        crate::layer1::culture::sovereign::sabotage_melancholy_bridge.after(
            crate::layer1::biology::symbiotic_insurgency::trigger_symbiont_sabotage_system,
        ),
        crate::layer1::culture::sovereign::apply_sovereign_morale
            .before(crate::layer1::social::morale::update_morale_cache_system),
    ));
    // The Corsair systems (adventurer origin: the raider skiff).
    // The tick holds the skiff's pressure envelope, so it must run before
    // the pressure damage system suffocates the tethered crew.
    // (Origin spawning is handled by the origin spawn director above.)
    schedule.add_systems((
        crate::layer1::culture::corsair::corsair_tick.before(
            crate::layer1::physics::pressure::pressure_damage_system,
        ),
    ));
    // The Planetary Governor systems (adventurer origin: the appointment seal).
    // Own block: the tuple above sits near the IntoSystemConfigs arity limit.
    // (Origin spawning is handled by the origin spawn director above.)
    schedule.add_systems((
        crate::layer1::culture::governor::governor_tick,
        crate::layer1::culture::governor::apply_governor_morale
            .before(crate::layer1::social::morale::update_morale_cache_system),
    ));
    // The Salvager systems (adventurer origin: the derelict hulk).
    // The tick holds the hulk's pressure envelope (sealed cabin + patched
    // breaches) and drops open breaches to vacuum, so it must run before
    // the pressure damage system.
    // (Origin spawning is handled by the origin spawn director above.)
    schedule.add_systems((
        crate::layer1::culture::salvager::salvager_tick.before(
            crate::layer1::physics::pressure::pressure_damage_system,
        ),
    ));
    // The Improbable Pilot systems (adventurer origin: the Longshot Drive).
    // The tick holds a pressure envelope around the shuttle, so it must
    // run before the pressure damage system.
    // (Origin spawning is handled by the origin spawn director above.)
    schedule.add_systems((
        crate::layer1::culture::improbable::pilot_tick.before(
            crate::layer1::physics::pressure::pressure_damage_system,
        ),
    ));
    // The Lawbound systems (adventurer origin: the Three Statutes).
    // The sabotage bridge reads SabotageEvent, so it runs after the
    // symbiont sabotage trigger (same pattern as the sovereign bridge).
    // The spawn-before-bridge edge now lives on the origin spawn
    // director (see the sovereign block above).
    schedule.add_systems((
        crate::layer1::culture::lawbound::lawbound_tick,
        crate::layer1::culture::lawbound::sabotage_lawbound_bridge.after(
            crate::layer1::biology::symbiotic_insurgency::trigger_symbiont_sabotage_system,
        ),
    ));
    // The Chronostalker systems (adventurer origin: the Moment-Wound).
    // The crisis bridge reads SabotageEvent, PirateRaidEvent, and
    // DepressurizationEvent, so it runs after the symbiont sabotage
    // trigger (same pattern as the lawbound bridge). Same explicit
    // spawn-before-bridge edge as above, now carried by the origin
    // spawn director.
    schedule.add_systems((
        crate::layer1::culture::chronostalker::chronostalker_tick,
        crate::layer1::culture::chronostalker::crisis_chronostalker_bridge.after(
            crate::layer1::biology::symbiotic_insurgency::trigger_symbiont_sabotage_system,
        ),
    ));
    // The Bloom-Touched systems (adventurer origin: the bloom scar).
    // The tick holds the scar's expansion + entry-mutation passes; it has
    // no ordering constraints beyond the other origin ticks.
    // (Origin spawning is handled by the origin spawn director above.)
    schedule.add_systems((crate::layer1::culture::bloomtouched::bloomtouched_tick,));
    schedule.add_systems((
        crate::layer2::orbit::debris_cult::evaluate_debris_cult_formation_system,
        crate::layer2::orbit::debris_cult::apply_debris_cult_morale_system
            .after(crate::layer2::debris::debris_attrition_system),
        crate::layer2::orbit::secession::evaluate_orbital_secession_system,
        crate::layer2::integration::orbital_secession_chronicle_bridge,
    ));

    schedule.add_systems((
        // Thermal Bloom Systems
        crate::layer2::thermal::update_thermal_bloom_system.after(Layer1SystemSet::Economy),
        crate::layer2::thermal::detection_risk_system
            .after(crate::layer2::thermal::update_thermal_bloom_system),
        crate::layer2::orbital_mirrors::orbital_mirror_focus_system,
        // Spec 435 Orbital Solar Mirrors: hack -> process -> disable.
        crate::layer2::orbital_mirrors::mirror_hack_system,
        crate::layer2::orbital_mirrors::process_solar_mirrors_system
            .after(crate::layer2::orbital_mirrors::mirror_hack_system),
        crate::layer2::orbital_mirrors::disable_mirror_system
            .after(crate::layer2::orbital_mirrors::process_solar_mirrors_system),
        crate::layer2::integration::thermal_detection_handler_system
            .after(crate::layer2::thermal::detection_risk_system),
        crate::layer2::culture::founder_effect::found_colony_system,
        crate::layer2::culture::founder_effect::update_colony_culture_system,
    ));
    schedule.add_systems((update_event_buffer::<
        crate::layer2::orbital_mirrors::DisableMirrorEvent,
    >,));

    schedule.add_systems((
        crate::layer2::culture::cultural_drift::calculate_cultural_drift_system,
        crate::layer2::culture::cultural_drift::handle_independence_system,
        crate::layer2::integration::cultural_drift_independence_bridge
            .after(crate::layer2::culture::cultural_drift::handle_independence_system),
        crate::layer2::integration::founder_effect_bridge_system,
        crate::layer2::integration::escape_velocity_traits_bridge_system
            .before(crate::layer2::trade::escape_velocity::process_launch_system),
        crate::layer2::integration::celestial_cemeteries_trade_bridge_system
            .before(crate::layer2::trade::escape_velocity::process_launch_system),
        crate::layer2::integration::blind_auction_chronicle_bridge_system,
        crate::layer2::integration::refugee_arrival_bridge_system,
        crate::layer1::culture::celestial_cemeteries::process_corpses_system,
        crate::layer1::culture::celestial_cemeteries::calculate_launch_risk_system,
        crate::layer1::environment::thermal_camouflage::update_thermal_signatures,
        crate::layer1::environment::thermal_camouflage::predator_detection_system
            .after(crate::layer1::environment::thermal_camouflage::update_thermal_signatures),
        crate::layer1::culture::celestial_cemeteries::clear_cemetery_system,
        crate::layer1::culture::memorial_revolt::handle_pet_death_system,
        crate::layer1::culture::memorial_revolt::process_memorial_demand_system,
    ));

    schedule.add_systems((
        crate::layer2::mycelial_network::evaluate_ecological_damage_system,
        crate::layer2::integration::mycelial_network_immune_response_chronicle_bridge,
        crate::layer2::integration::observe_forge_crush_event.after(crate::layer2::station::process_deep_forges),
        crate::layer2::integration::celestial_library_chronicle_bridge,
        crate::layer2::cascade::evaluate_system_logistics,
        crate::layer2::cascade::update_sector_defenses
            .after(crate::layer2::cascade::evaluate_system_logistics),
        crate::layer2::cascade::calculate_invasion_threat
            .after(crate::layer2::cascade::update_sector_defenses),
        crate::layer2::integration::logistics_strained_chronicle_bridge
            .after(crate::layer2::cascade::evaluate_system_logistics),
        crate::layer2::integration::defense_weakened_chronicle_bridge
            .after(crate::layer2::cascade::update_sector_defenses),
    ));

    schedule.add_systems((
        crate::layer2::syzygy::update_syzygy_cycle_system,
        crate::layer2::integration::gravity_debt_to_planetary_gravity_system
            .before(crate::layer2::syzygy::apply_syzygy_effects_system),
        crate::layer2::syzygy::apply_syzygy_effects_system
            .after(crate::layer2::syzygy::update_syzygy_cycle_system),
        crate::layer2::integration::astrological_beliefs_bridge_system
            .after(crate::layer2::syzygy::update_syzygy_cycle_system),
        crate::layer2::trade::escape_velocity::process_launch_system
            .after(crate::layer2::syzygy::apply_syzygy_effects_system),
        crate::layer2::skyhooks::process_skyhook_launch
            .after(crate::layer2::syzygy::apply_syzygy_effects_system),
        crate::layer2::visibility::update_visibility_system.after(Layer1SystemSet::Economy),
        crate::layer2::visibility::enforce_view_mode_system
            .after(crate::layer2::visibility::update_visibility_system),
    ));

    schedule.add_systems((
        crate::layer2::orphan_fleet::hack_orphan_fleet_system,
        crate::layer2::orphan_fleet::orphan_fleet_defection_check_system,
        crate::layer2::orphan_fleet::process_orphan_defection_system
            .after(crate::layer2::orphan_fleet::orphan_fleet_defection_check_system),
    ));

    schedule.add_systems((
        crate::layer2::silent_mutiny::check_silent_mutiny_system,
        crate::layer2::silent_mutiny::process_mutiny_effects_system
            .after(crate::layer2::silent_mutiny::check_silent_mutiny_system),
        crate::layer2::integration::sensor_glitch_chronicle_bridge_system
            .after(crate::layer2::silent_mutiny::process_mutiny_effects_system),
        crate::layer2::integration::pre_trade_route_sync_system
            .before(crate::layer2::trade::routes::execute_trade_routes_system),
        crate::layer2::trade::routes::execute_trade_routes_system,
        crate::layer3::integration::language_drift_trade_bridge
            .after(crate::layer2::trade::routes::execute_trade_routes_system),
        crate::layer2::trade::routes::increase_route_complexity_system,
        crate::layer2::trade::routes::check_sentient_route_system,
        crate::layer2::integration::sentient_route_chronicle_bridge
            .after(crate::layer2::trade::routes::check_sentient_route_system),
        crate::layer2::integration::ideological_contraband_route_bridge
            .after(crate::layer2::trade::routes::execute_trade_routes_system),
        crate::layer2::integration::post_trade_route_sync_system
            .after(crate::layer2::trade::routes::execute_trade_routes_system),
        crate::layer3::integration::trade_route_market_bridge_system
            .after(crate::layer2::trade::routes::execute_trade_routes_system),
    ));
    schedule.add_systems((
        crate::layer2::trade::biomass_tariff::process_biomass_tariff_system
            .after(crate::layer2::integration::post_trade_route_sync_system),
        crate::layer2::trade::feral_logistics::process_feral_logistics,
        crate::layer2::trade::penal_contracts::process_penal_contracts_system,
        crate::layer2::trade::penal_contracts::check_prisoner_status_system,
        crate::layer2::integration::penal_funds_to_resources_system,
        crate::layer2::integration::prisoner_death_chronicle_bridge_system,
        crate::layer2::trade::blockade::debt_blockade_system,
        crate::layer2::trade::blockade::blockade_interception_system
            .after(crate::layer2::trade::blockade::debt_blockade_system),
        crate::layer2::trade::blockade::blockade_unrest_system
            .after(crate::layer2::trade::blockade::blockade_interception_system),
        crate::layer3::events::debt_prison::check_bailout_condition_system
            .after(crate::layer2::trade::blockade::blockade_interception_system),
        crate::layer3::events::debt_prison::process_bailout_acceptance_system
            .after(crate::layer3::events::debt_prison::check_bailout_condition_system),
        crate::layer3::market::update_market_prices_system,
        crate::layer3::diplomacy::diplomatic_negotiation_system,
        crate::layer3::diplomacy_reflection::aggregate_colony_stats,
        crate::layer3::diplomacy_reflection::update_diplomatic_traits
            .after(crate::layer3::diplomacy_reflection::aggregate_colony_stats),
        crate::layer3::diplomacy_reflection::apply_diplomatic_reactions
            .after(crate::layer3::diplomacy_reflection::update_diplomatic_traits),
    ));

    schedule.add_systems(
        (
            crate::layer3::diplomacy::succession::process_succession_system,
            crate::layer3::diplomacy::xenolinguistics::process_alien_responses_system,
            crate::layer3::diplomacy::cultural_ransom::process_artifact_raid_system,
            crate::layer3::diplomacy::cultural_ransom::apply_hostage_penalties_system,
            crate::layer3::diplomacy::cultural_ransom::handle_ransom_negotiation_system,
            crate::layer3::diplomacy::red_tape_defense::process_bureaucracy_delays,
            crate::layer3::integration::red_tape_chronicle_bridge,
            crate::layer3::integration::sovereign_armada_chronicle_bridge,
            crate::layer3::integration::dynastic_succession_chronicle_bridge,
            crate::layer3::integration::dynastic_crisis_chronicle_bridge,
            crate::layer3::diplomacy::fading_homeworld::update_core_world_decay_system,
            crate::layer3::diplomacy::fading_homeworld::generate_core_world_demand_system,
            crate::layer3::diplomacy::fading_homeworld::handle_core_world_demands_system,
            crate::layer3::diplomacy::endless_draft::draft_order_generation_system,
            crate::layer3::diplomacy::endless_draft::process_draft_compliance_system,
            crate::layer3::diplomacy::endless_draft::process_draft_refusal_system,
            crate::layer3::diplomacy::endless_draft::spawn_veteran_system,
            crate::layer3::integration::endless_draft_bridge_system,
        )
            .chain(),
    );

    // The Degraded God-Mind (spec 1381): bit-rot, monument upkeep, schism
    // crises, and the corrupted-memory war chronicle bridge.
    schedule.add_systems((
        crate::layer3::diplomacy::god_mind::god_mind_rot_system,
        crate::layer3::diplomacy::god_mind::god_mind_monument_upkeep_system,
        crate::layer3::diplomacy::god_mind::god_mind_schism_crisis_system,
        crate::layer3::integration::god_mind_war_chronicle_bridge,
    ));
    // Exclusive system: rolls edicts from &mut World each tick.
    schedule.add_systems(crate::layer3::diplomacy::god_mind::god_mind_edict_tick_system);

    schedule.add_systems((
        crate::layer3::map::stellar_drift_system,
        crate::layer3::map::hyperlane_maintenance_system
            .after(crate::layer3::map::stellar_drift_system),
        crate::layer3::map::hyperlane_formation_system
            .after(crate::layer3::map::hyperlane_maintenance_system),
        crate::layer3::map::trigger_hyperlane_collapse_system,
        crate::layer3::map::process_hyperlane_collapse_system
            .after(crate::layer3::map::trigger_hyperlane_collapse_system)
            .after(crate::layer3::map::hyperlane_maintenance_system),
        crate::layer3::map::recalculate_trade_routes_system
            .after(crate::layer3::map::process_hyperlane_collapse_system),
        crate::layer3::integration::hyperlane_collapse_chronicle_bridge,
        crate::layer3::integration::hyperlane_formed_chronicle_bridge
            .after(crate::layer3::map::hyperlane_formation_system),
        crate::layer3::integration::anomaly_discovered_chronicle_bridge
            .after(crate::layer3::map::process_hyperlane_collapse_system),
        crate::layer3::integration::diplomatic_fashion_chronicle_bridge,
        crate::layer3::integration::feral_logistics_chronicle_bridge,
        crate::layer3::integration::stranded_fleet_chronicle_bridge,
        crate::layer3::diplomacy::wormhole_dumping::process_dump_waste,
        crate::layer3::diplomacy::retro_contracts::handle_retro_contract_acceptance,
        crate::layer3::diplomacy::retro_contracts::evaluate_retro_contracts,
        crate::layer3::integration::retro_contract_accepted_bridge_system,
        crate::layer3::integration::retro_contract_failed_bridge_system,
    ));

    schedule.add_systems((crate::layer3::events::refugee_waves::process_refugee_decision,));
    // Spec 380 The Great Filter: advance -> trigger -> activate -> tick
    // -> fail -> wipe, with benefit + chronicle bridges after the chain.
    schedule.add_systems(
        (
            crate::layer3::tech::advance_tech_system,
            crate::layer3::events::great_filter::trigger_filter_events_system,
            crate::layer3::events::great_filter::activate_filters_system,
            crate::layer3::events::great_filter::tick_active_filters_system,
            crate::layer3::events::great_filter::process_failed_filters_system,
            crate::layer3::events::great_filter::apply_civilization_wipe_system,
            crate::layer3::events::great_filter::filter_survival_benefit_system,
            crate::layer3::events::great_filter::filter_chronicle_bridge_system,
        )
            .chain(),
    );
    schedule.add_systems((
        crate::layer3::economy::market_shock::monitor_luxury_production_system,
        crate::layer3::economy::market_shock::trigger_ally_civil_war_system,
    ));
    schedule.add_systems((
        crate::layer3::diplomacy::galactic_games::resolve_galactic_games_system,
        crate::layer3::integration::galactic_games_chronicle_bridge
            .after(crate::layer3::diplomacy::galactic_games::resolve_galactic_games_system),
    ));

    // Spec 466 Phantom Sub-Routines: buildup accrual (automated
    // network + Layer 1 scrapcode) -> threshold spawns -> ghost
    // fleets burn fuel and disband.
    schedule.add_systems((
        crate::layer2::phantom::automation_buildup_system,
        crate::layer2::phantom::check_scrapcode_threshold_system
            .after(crate::layer1::scrapcode::scrapcode_decay_system)
            .after(crate::layer2::phantom::automation_buildup_system),
        crate::layer2::phantom::spawn_ghost_fleet_system
            .after(crate::layer2::phantom::check_scrapcode_threshold_system),
        crate::layer2::phantom::ghost_fleet_lifecycle_system
            .after(crate::layer2::phantom::spawn_ghost_fleet_system),
    ));

    schedule.add_systems((
        crate::layer2::governance::apply_governor_effects_system,
        crate::layer2::governance::update_governor_ambition_system
            .after(crate::layer2::governance::apply_governor_effects_system),
        crate::layer2::governance::check_governor_rebellion_system
            .after(crate::layer2::governance::update_governor_ambition_system),
        crate::layer2::integration::rebellion_chronicle_bridge_system
            .after(crate::layer2::governance::check_governor_rebellion_system),
        crate::layer2::tourism::process_disaster_tourism_system.after(Layer1SystemSet::Execution),
        crate::layer2::stolen_fleet::process_defection_events,
        crate::layer2::stolen_fleet::process_fleet_upkeep,
        crate::layer2::integration::stolen_fleet_chronicle_bridge_system
            .after(crate::layer2::stolen_fleet::process_defection_events),
        crate::layer2::rogue_planets::rogue_planet_drift_system,
        crate::layer2::integration::process_grief_tourist_arrival_system
            .after(crate::layer2::tourism::process_disaster_tourism_system),
        crate::layer2::navigation::stellar_weather::apply_stellar_weather_effects,
        crate::layer2::integration::stellar_weather_damage_bridge_system
            .after(crate::layer2::navigation::stellar_weather::apply_stellar_weather_effects),
        crate::layer2::events_new::reverse_quarantine::process_refugee_decisions_system,
        crate::layer2::integration::reverse_quarantine_chronicle_bridge
            .after(crate::layer2::events_new::reverse_quarantine::process_refugee_decisions_system),
        crate::layer2::moon_hermits::process_hermit_desertions,
        crate::layer2::integration::moon_hermits_chronicle_bridge_system
            .after(crate::layer2::moon_hermits::process_hermit_desertions),
        crate::layer2::moon_hermits::hermit_theft_system,
    ));

    schedule.add_systems((
        crate::layer2::asteroid_hermits::evaluate_hermit_exodus_system,
        crate::layer2::asteroid_hermits::process_hermit_discoveries_system,
        crate::layer2::empathic_plague::process_empathic_resonance
            .after(Layer1SystemSet::Observation),
        crate::layer3::pirates::evaluate_pirate_amnesty_system,
        crate::layer3::pirates::process_hyper_resources,
        crate::layer3::pirates::threat_cooldown_system,
    ));

    schedule.add_systems((
        crate::layer2::integration::asteroid_hermit_exodus_chronicle_bridge
            .after(crate::layer2::asteroid_hermits::evaluate_hermit_exodus_system),
        crate::layer2::integration::asteroid_hermit_discovery_chronicle_bridge
            .after(crate::layer2::asteroid_hermits::process_hermit_discoveries_system),
        crate::layer3::pirates::resource_curse_raid_bridge,
        crate::layer1::social::pirates::process_pirate_amnesty_system
            .after(crate::layer3::pirates::evaluate_pirate_amnesty_system),
        crate::layer1::social::pirates::pirate_crime_system,
        crate::layer1::social::pirates::pirate_theft_system,
        crate::layer1::social::pirates::pirate_brawl_system,
        crate::layer1::social::pirates::process_pension_upkeep_system,
        crate::layer1::social::pirates::process_pension_default_system
            .after(crate::layer1::social::pirates::process_pension_upkeep_system),
    ));

    #[cfg(feature = "nova")]
    crate::experimental::tavern_brawls::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::grave_robbery::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::tectonic_prophets::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::feral_foraging::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::gloom_sickness::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::echo_chamber::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::the_haunted_cartographer::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::the_final_will::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::digital_seance::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::whispering_well::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::echoing_footsteps::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::panic_buying::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::sleepwalking_hazards::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::solar_flare_sickness::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::magnetic_lightning::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::supercharged_anomalies::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::cassandra_warning::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::weather_madness::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::engine_cultist_rituals::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::acoustic_hallucinations::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::hoarder_sleepwalking::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::storm_thieves::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::manic_cleaning::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::fungal_death::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::homesick_craving::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::privatized_healthcare::register(schedule);

    schedule.add_systems((
        crate::layer3::map::map_data_rot_system,
        crate::layer3::map::scout_ship_scan_system,
        crate::layer3::map::fleet_arrival_anomaly_system,
        crate::layer3::sovereign_armada::armada_arrival_system,
        crate::layer3::physics::relativity::process_time_dilation_system,
        crate::layer3::physics::relativity::update_fleet_local_time_system
            .after(crate::layer3::physics::relativity::process_time_dilation_system),
        crate::layer2::exploration::void_whispers::accumulate_void_whispers_in_deep_space,
        crate::layer2::exploration::void_whispers::spread_whispers_to_colony,
        crate::layer2::integration::void_whispers_chronicle_bridge,
        crate::layer2::integration::orbital_junkyard_bridge_system,
    ));

    schedule.add_systems((crate::layer3::integration::jump_risk_bridge_system
        .after(crate::layer3::stellar_cartography::handle_jump_risk_system),));

    schedule.add_systems((
        crate::layer2::ftl::wakes::generate_subspace_wake_system,
        crate::layer1::hazards::wakes::resolve_subspace_wakes_system,
        crate::layer1::core::integration::subspace_stowaways_chronicle_bridge,
    ));

    schedule.add_systems((
        crate::layer3::fleets::simulate_transit_drift_system,
        crate::layer3::fleets::apply_drift_on_foundation_system,
        crate::cross_layer::generation_ship_mutiny::generation_ship_radicalization_system,
        crate::cross_layer::generation_ship_mutiny::evaluate_mutiny_system,
        // 1064 Digital Detritus
        crate::layer3::digital_detritus::process_data_mining_system,
        crate::layer3::digital_detritus::record_virus_event_chronicle_system,
    ));

    schedule.add_systems((
        crate::layer1::culture::gastronomers::spawn_gastronomer_faction_system,
        crate::layer1::culture::gastronomers::apply_culinary_singularity_buff_system,
        crate::layer1::core::integration::gastronomer_chronicle_bridge,
        crate::layer1::core::integration::visitor_chronicle_bridge,
        crate::layer1::economy::apex_diet::apex_meat_harvest_bridge_system,
        crate::layer1::economy::apex_diet::apex_meat_distribution_system
            .before(crate::layer1::agriculture::farm::consume_food_system),
    ));

    schedule.add_systems((
        crate::layer3::bureaucracy_of_vanity::vanity_building_listener_system,
        crate::layer3::bureaucracy_of_vanity::vanity_sabotage_system,
        (
            crate::layer3::integration::bureaucracy_of_truth_integration_system,
            crate::layer3::bureaucracy_of_truth::generate_colony_reports_system,
        )
            .chain(),
        (
            crate::layer3::bureaucracy::colony_reporting_system,
            crate::layer3::bureaucracy::empire_resource_distribution_system,
            crate::layer3::integration::cargo_cult_chronicle_bridge,
            crate::layer3::integration::discover_ghost_town_system,
        )
            .chain(),
    ));
    #[cfg(feature = "nova")]
    crate::experimental::subconscious_computing::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::adblock_siphoning::register(schedule);
    #[cfg(feature = "nova")]
    crate::experimental::rainy_day_reading::register(schedule);
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::setup_world;
    use crate::shared::state::GameState;
    use bevy::prelude::Time;

    #[test]
    fn test_run_simulation_tick_increments() {
        let mut world = setup_world();

        world.init_resource::<bevy::prelude::Events<
            crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent,
        >>();
        world.init_resource::<bevy::prelude::Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer2::dead_protocols::ViolationEvent>>();
        world
            .init_resource::<crate::layer1::environment::bio_acoustic_miasma::MiasmaRecordedSecret>(
            );
        world.init_resource::<Events<crate::layer1::economy::existential_audit::ExistentialAuditCompletedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::energy::gravity_siphon::OrbitalDecayEvent>>();

        world.init_resource::<bevy::prelude::Events<crate::layer2::skyhooks::LaunchIntent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::infrastructure::ancient::ConduitSurgeEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer2::weather::StormImpactEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::law::justice::CrimeCommittedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::social::grievances::PostGrievanceEvent>>();
        world.init_resource::<Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
        world.init_resource::<Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer1::agriculture::zero_g_flora::DepressurizationEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::DeclarationOfIndependenceEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::WarDeclarationEvent>>();
        world.insert_resource(crate::layer3::diplomacy::system_sovereignty::ColonyStatus {
            is_sovereign: false,
            overlord_id: Some(1),
        });
        world.insert_resource(
            crate::layer3::diplomacy::system_sovereignty::FactionRelations::default(),
        );
        world.init_resource::<bevy::prelude::Events<crate::layer1::pop_memories::FamineEvent>>();
        world.init_resource::<crate::layer3::digital_detritus::DataMiningQueue>();
        world.init_resource::<crate::layer3::digital_detritus::DiscoveredTechs>();
        world.init_resource::<Events<crate::layer3::digital_detritus::VirusEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::living_architecture::PopConsumedEvent>>();
        world
            .init_resource::<Events<crate::layer1::architecture::embezzlement::EmbezzlementEvent>>(
            );
        world.init_resource::<crate::layer3::digital_detritus::JunkDataFilter>();
        world.init_resource::<crate::layer1::culture::gastronomers::EmpireAdvancement>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer1::culture::gastronomers::CulinarySingularityEvent>>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer1::petrification::PopPetrifiedEvent>>();
        world.init_resource::<Events<crate::layer1::predecessors::WorldTriggerEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::chrono_vault::SealVaultEvent>>();
        world.init_resource::<Events<crate::layer2::auction::VaultOpenedEvent>>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer2::orbit::asteroid_claims::AttackColonyEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::open_source_science::PublishDiscoveryEvent>>();
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtInheritedEvent>>(
            );
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtSocializedEvent>>(
            );
        world.init_resource::<Events<crate::layer1::AcceptSponsorshipEvent>>();
        world.init_resource::<Events<crate::layer1::crafting::CraftEvent>>();
        world
            .init_resource::<Events<crate::layer1::biology::symbiotic_insurgency::SabotageEvent>>();
        world.insert_resource(crate::layer1::biology::symbiotic_insurgency::SymbiontFaction {
        members: 0,
        // INT-555: the trigger system escalates to critical (airlock) sabotage
        // at this size; the unit tests assume 40. A default of 0 made EVERY
        // sabotage event take the critical path.
        critical_mass: 40,
    });
        world.init_resource::<crate::layer1::biology::symbiotic_insurgency::InfectionConfig>();
        world.init_resource::<Events<crate::layer1::psychology::memory_blackout::MemoryBlackoutEvent>>();
        world.init_resource::<Events<crate::layer1::RepairBuildingEvent>>();
        world.init_resource::<Events<crate::layer1::social::hedonic_treadmill::ConsumeItemEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::sunk_cost_monument::CancelConstructionEvent>>();
        *world.resource_mut::<GameState>() = GameState::Running;

        let tick_before = world.resource::<SimulationTime>().tick;
        run_simulation_tick(&mut world);
        let tick_after = world.resource::<SimulationTime>().tick;

        assert_eq!(tick_after, tick_before + 1);
    }

    #[test]
    fn test_run_multiple_ticks() {
        let mut world = setup_world();

        world.init_resource::<bevy::prelude::Events<
            crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent,
        >>();
        world.init_resource::<bevy::prelude::Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world
            .init_resource::<crate::layer1::environment::bio_acoustic_miasma::MiasmaRecordedSecret>(
            );
        world.init_resource::<Events<crate::layer1::economy::existential_audit::ExistentialAuditCompletedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::energy::gravity_siphon::OrbitalDecayEvent>>();

        world.init_resource::<Events<crate::layer2::celestial_library::LibraryDonationEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer2::skyhooks::LaunchIntent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::law::justice::CrimeCommittedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::social::grievances::PostGrievanceEvent>>();
        world.init_resource::<Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
        world.init_resource::<Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer1::agriculture::zero_g_flora::DepressurizationEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::DeclarationOfIndependenceEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::WarDeclarationEvent>>();
        world.init_resource::<Events<crate::layer2::celestial_library::LibraryDonationEvent>>();
        world.insert_resource(crate::layer3::diplomacy::system_sovereignty::ColonyStatus {
            is_sovereign: false,
            overlord_id: Some(1),
        });
        world.insert_resource(
            crate::layer3::diplomacy::system_sovereignty::FactionRelations::default(),
        );
        world.init_resource::<bevy::prelude::Events<crate::layer2::weather::StormImpactEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::pop_memories::FamineEvent>>();
        world.init_resource::<crate::layer3::digital_detritus::DataMiningQueue>();
        world.init_resource::<crate::layer3::digital_detritus::DiscoveredTechs>();
        world.init_resource::<Events<crate::layer3::digital_detritus::VirusEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::living_architecture::PopConsumedEvent>>();
        world
            .init_resource::<Events<crate::layer1::architecture::embezzlement::EmbezzlementEvent>>(
            );
        world.init_resource::<crate::layer3::digital_detritus::JunkDataFilter>();
        world.init_resource::<Events<crate::layer1::architecture::sunk_cost_monument::CancelConstructionEvent>>();
        *world.resource_mut::<GameState>() = GameState::Running;

        for _ in 0..10 {
            run_simulation_tick(&mut world);
        }

        assert_eq!(world.resource::<SimulationTime>().tick, 10);
    }

    #[test]
    fn test_schedule_builds_without_panic() {
        let _schedule = build_simulation_schedule();
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn test_schedule_runs_on_fresh_world() {
        let mut world = setup_world();
        init_simulation_resources(&mut world);
        *world.resource_mut::<GameState>() = GameState::Running;
        world
            .init_resource::<crate::layer1::administration::invasive_bureaucracy::EmpireStability>(
            );
        #[cfg(feature = "nova")]
        world.init_resource::<crate::experimental::ghost_grid::GhostGrid>();

        // Initialize Detection Risk for test
        world.init_resource::<Events<crate::layer1::architecture::chrono_vault::SealVaultEvent>>();
        world.init_resource::<Events<crate::layer2::auction::VaultOpenedEvent>>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer2::orbit::asteroid_claims::AttackColonyEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::open_source_science::PublishDiscoveryEvent>>();
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtInheritedEvent>>(
            );
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtSocializedEvent>>(
            );
        world.init_resource::<Events<crate::layer1::AcceptSponsorshipEvent>>();
        world.init_resource::<Events<crate::layer1::crafting::CraftEvent>>();
        world
            .init_resource::<Events<crate::layer1::biology::symbiotic_insurgency::SabotageEvent>>();
        world.insert_resource(crate::layer1::biology::symbiotic_insurgency::SymbiontFaction {
        members: 0,
        // INT-555: the trigger system escalates to critical (airlock) sabotage
        // at this size; the unit tests assume 40. A default of 0 made EVERY
        // sabotage event take the critical path.
        critical_mass: 40,
    });
        world.init_resource::<crate::layer1::biology::symbiotic_insurgency::InfectionConfig>();
        world.init_resource::<Events<crate::layer1::psychology::memory_blackout::MemoryBlackoutEvent>>();
        world.init_resource::<Events<crate::layer1::RepairBuildingEvent>>();
        world.init_resource::<Events<crate::layer1::social::hedonic_treadmill::ConsumeItemEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::sunk_cost_monument::CancelConstructionEvent>>();
        world.init_resource::<Events<crate::layer1::anomalies::echo::SpawnEchoSourceEvent>>();
        world.init_resource::<Events<crate::layer1::anomalies::void_sirens::SirenSignalEvent>>();
        world.init_resource::<Events<crate::layer1::agriculture::pollination::GrowthCycleEvent>>();
    world.init_resource::<Events<crate::layer1::seasons::SeasonTransitionEvent>>();
        world
            .init_resource::<Events<crate::layer1::memetics::memetic_hazards::ConversationEvent>>();

        world.init_resource::<Events<crate::layer1::economy::black_market::SmugglerArrivalEvent>>();
        world
            .init_resource::<Events<crate::layer1::economy::black_market::ShutdownDropNodeEvent>>();
        world.init_resource::<Events<crate::layer1::economy::apex_diet::ConsumeFoodEvent>>();
        world.init_resource::<crate::layer1::economy::apex_diet::ApexMeatStores>();
        world
            .init_resource::<crate::layer1::biology::cybernetic_ascendancy::ColonyAverageUtility>();
        world.init_resource::<crate::layer3::silence::DetectionRisk>();
        world.init_resource::<bevy::prelude::Events<crate::layer2::weather::StormImpactEvent>>();
        world
            .init_resource::<crate::layer1::environment::bio_acoustic_miasma::MiasmaRecordedSecret>(
            );
        world.init_resource::<bevy::prelude::Events<crate::layer2::skyhooks::LaunchIntent>>();
        world.init_resource::<Events<crate::layer2::moon_hermits::PopDesertedEvent>>();
        world.init_resource::<Events<crate::layer2::ftl::wakes::FtlJumpEvent>>();
        world.init_resource::<Events<crate::layer2::ftl::wakes::SubspaceWakeEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::social::grievances::PostGrievanceEvent>>();
        world.init_resource::<Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
        world.init_resource::<Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer1::agriculture::zero_g_flora::DepressurizationEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::DeclarationOfIndependenceEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::WarDeclarationEvent>>();
        world.insert_resource(crate::layer3::diplomacy::system_sovereignty::ColonyStatus {
            is_sovereign: false,
            overlord_id: Some(1),
        });
        world.insert_resource(
            crate::layer3::diplomacy::system_sovereignty::FactionRelations::default(),
        );
        world.init_resource::<Events<crate::layer1::law::embassy::ArrestEvent>>();
        world.init_resource::<Events<crate::layer1::law::embassy::DiplomaticIncidentEvent>>();
        world.init_resource::<Events<crate::layer1::economy::existential_audit::ExistentialAuditCompletedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::energy::gravity_siphon::OrbitalDecayEvent>>();

        world.init_resource::<Events<crate::layer1::ransom_broker::RansomDemandEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::fading_homeworld::CoreWorldDemandEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::fading_homeworld::PlayerDemandResponse>>();
        world.init_resource::<Events<crate::layer1::ransom_broker::PayRansomEvent>>();
        world.init_resource::<Events<crate::layer1::ransom_broker::RefuseRansomEvent>>();
        world.init_resource::<Events<crate::layer1::ransom_broker::PopRansomedEvent>>();
        world.init_resource::<Events<crate::layer1::ransom_broker::PopLostToPiratesEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::RescueRansomEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopRescuedEvent>>();
    world.init_resource::<Events<crate::layer1::ransom_broker::PopCapturedEvent>>();
    world.init_resource::<crate::layer1::ransom_broker::RansomLedger>();
        world.init_resource::<Events<crate::layer3::silence::HostileSpawnEvent>>();
        world.init_resource::<Events<crate::layer1::grafting::GraftBuildingEvent>>();
        world
            .init_resource::<Events<crate::layer2::refugees::fleet_arrival::RefugeeArrivalEvent>>();

        world.init_resource::<Events<crate::layer1::administration::edicts::TogglePolicyEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::AccessDeniedEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::HackCentralHubEvent>>();
        world.init_resource::<Events<crate::layer1::administration::edicts::RevokePolicyEvent>>();
        world.init_resource::<Events<crate::layer3::fleets::ColonyFoundedEvent>>();
        world.init_resource::<crate::layer1::diplomacy::factions::rivals::TerritoryGrid>();
        world.init_resource::<Events<crate::layer1::temporal_ghost_towns::TemporalStutterEvent>>();
        world.init_resource::<Events<crate::layer3::planet::black_market_terraforming::RogueTerraformEvent>>();
        world.init_resource::<Events<crate::layer3::market::quantum_famine::MarketPanicEvent>>();
        world.init_resource::<Events<crate::layer3::market::quantum_famine::ExportDumpEvent>>();
        if !world
            .contains_resource::<Events<crate::layer3::diplomacy_reflection::EntityKilledEvent>>()
        {
            world.init_resource::<Events<crate::layer3::diplomacy_reflection::EntityKilledEvent>>();
        }
        if !world
            .contains_resource::<Events<crate::layer3::diplomacy_reflection::FloraPlantedEvent>>()
        {
            world.init_resource::<Events<crate::layer3::diplomacy_reflection::FloraPlantedEvent>>();
        }
        if !world
            .contains_resource::<Events<crate::layer3::diplomacy_reflection::TraitChangedEvent>>()
        {
            world.init_resource::<Events<crate::layer3::diplomacy_reflection::TraitChangedEvent>>();
        }
        world.init_resource::<crate::layer2::cartographers_curse::MapTelemetry>();
        world.init_resource::<Events<crate::layer2::cartographers_curse::SellTelemetryEvent>>();

        world.init_resource::<Events<crate::layer1::spiteful_will::InheritanceEvent>>();
        world.init_resource::<Events<crate::layer1::spiteful_will::OverrideWillEvent>>();
        world
            .init_resource::<Events<crate::layer1::nature::biosphere_empathy::FloraDamagedEvent>>();
        world.init_resource::<Events<crate::layer1::nature::long_night::StartLongNightEvent>>();
        world.init_resource::<crate::layer2::phantom::EmpireAutomationState>();
    world.init_resource::<crate::layer2::phantom::PhantomState>();
        world.init_resource::<Events<crate::layer2::trade::blockade::TradeShipArrivalEvent>>();
        world.init_resource::<Events<crate::layer2::trade::routes::SentientTollDemandEvent>>();
        world.init_resource::<Events<crate::layer2::trade::routes::TradeRouteExecutedEvent>>();
        world.init_resource::<Events<crate::layer2::trade::escape_velocity::LaunchShipEvent>>();
        world.init_resource::<crate::layer2::trade::blockade::ColonyDebt>();
        world.init_resource::<crate::layer2::trade::blockade::BlockadeLedger>();
        world.init_resource::<Events<crate::layer2::trade::blockade::TradeInterceptionEvent>>();

        world.init_resource::<Events<crate::layer3::events::debt_prison::BailoutOfferEvent>>();
        world.init_resource::<Events<crate::layer3::events::debt_prison::AcceptBailoutEvent>>();
        world.init_resource::<Events<crate::layer3::events::refugee_waves::RefugeeWaveEvent>>();
        world.init_resource::<crate::layer1::economy::smugglers_cove::ColonyAuthority>();

        world.init_resource::<Events<crate::layer1::diplomacy::wards::WarDeclaredEvent>>();
        if !world.contains_resource::<crate::layer1::diplomacy::wards::DiplomaticStanding>() {
            world.insert_resource(crate::layer1::diplomacy::wards::DiplomaticStanding {
                faction_relations: std::collections::HashMap::new(),
            });
        }

        world.init_resource::<Events<crate::layer2::phantom::SpawnGhostFleetEvent>>();

        world.init_resource::<Events<crate::layer2::silent_mutiny::SensorGlitchEvent>>();
        world.init_resource::<Events<crate::layer1::nanite_fabrication::ContainmentBreachEvent>>();
        world.init_resource::<Events<crate::layer1::social::sub_lithic::SabotageEvent>>();
        world.init_resource::<Events<crate::layer1::cryo_prison::SabotageEvent>>();
        world.init_resource::<Events<crate::layer1::genetics::GeneSplicingEvent>>();
        world.init_resource::<Events<crate::layer1::genetics::GeneSplicingResultEvent>>();
        world.init_resource::<Events<crate::layer2::trade::penal_contracts::PrisonerDiedEvent>>();
        world.init_resource::<Events<crate::layer2::governance::RebellionEvent>>();
        world.init_resource::<Events<crate::layer1::environment::disasters::DisasterEvent>>();
        world.init_resource::<Events<crate::layer2::tourism::disaster_tourism::GriefTouristArrivalEvent>>();
        world.init_resource::<Events<crate::layer1::culture::celestial_cemeteries::ClearCemeteryEvent>>();
        world.init_resource::<Events<crate::layer1::culture::memorial_revolt::PetDeathEvent>>();
        world.init_resource::<Events<crate::layer1::social::pets::PetDeathEvent>>();
        world.init_resource::<Events<crate::layer1::gravity_funerals::SunBurialRequestEvent>>();
        world.init_resource::<Events<crate::layer2::celestial_library::LibraryDonationEvent>>();
        world.init_resource::<Events<crate::layer2::station::ShipConstructionCompletedEvent>>();
        world.init_resource::<Events<crate::layer1::agony_extract::HarvestAgonyExtractEvent>>();
        world.init_resource::<crate::layer1::agony_extract::AgonyExtractConfig>();
        world.init_resource::<Events<crate::layer2::trade::biomass_tariff::TradeDeal>>();

        world.init_resource::<Events<crate::layer2::trade::routes::TradeRouteExecutedEvent>>();
        world.init_resource::<Events<crate::layer2::trade::feral_logistics::FeralDeliveryTriggerEvent>>();
        world.init_resource::<Events<crate::layer2::ship::logistics::StrandedEvent>>();

        world.init_resource::<crate::layer2::trade::feral_logistics::FeralLogisticsNetwork>();
        world.init_resource::<Events<crate::layer1::geodetic::GolemFormedEvent>>();
        world.init_resource::<crate::layer3::council::GalacticCouncil>();
        world.init_resource::<crate::layer3::market::GalacticMarket>();
        world.init_resource::<crate::layer1::stress::TraumaTracker>();
        // Spec 276 The Flesh Famine.
        world.init_resource::<crate::layer1::social::flesh_famine::FleshFamineState>();
        world.init_resource::<Events<crate::layer1::social::flesh_famine::PlantBlight>>();
        // Spec 377 Heirloom Seeds.
        world.init_resource::<crate::layer1::agriculture::heirloom::SeedStock>();
        world.init_resource::<crate::layer1::agriculture::heirloom::HeirloomSeedState>();
        world.init_resource::<crate::layer1::agriculture::heirloom::SeedReturnRng>();
        world.init_resource::<Events<crate::layer1::agriculture::heirloom::PlantCropEvent>>();
        world.init_resource::<Events<crate::layer1::agriculture::heirloom::HarvestCropEvent>>();
        world.init_resource::<Events<crate::layer1::agriculture::heirloom::SeedDisasterEvent>>();
    // Spec 378 Comms Relay.
    world.init_resource::<crate::layer2::comms::SignalNoiseMap>();
    world.init_resource::<crate::layer2::comms::CommsRevealState>();
    world.init_resource::<Events<crate::layer2::comms::EntityRevealedEvent>>();
        world.init_resource::<crate::layer1::economy::deep_sleep_syndicates::ProductionModifier>();
        world.init_resource::<Events<crate::layer1::economy::deep_sleep_syndicates::ThawSyndicateEvent>>();
        world.init_resource::<Events<crate::layer2::skyhooks::LaunchIntent>>();
        world.init_resource::<Events<crate::layer1::tech::rogue_automation_cults::MachineCultFormedEvent>>();
        world.init_resource::<Events<crate::layer1::heirloom_tool::EquipHeirloomEvent>>();
        world.init_resource::<Events<crate::layer2::events_new::reverse_quarantine::RefugeeFleetEvent>>();

        world.init_resource::<Events<crate::layer1::predecessors::WorldTriggerEvent>>();
        world.init_resource::<Events<crate::layer1::grafting::GraftBuildingEvent>>();
        world
            .init_resource::<Events<crate::layer2::refugees::fleet_arrival::RefugeeArrivalEvent>>();

        world.init_resource::<Events<crate::layer3::fleets::ColonyFoundedEvent>>();
        world.init_resource::<crate::layer1::diplomacy::factions::rivals::TerritoryGrid>();
        world.init_resource::<Events<crate::layer3::planet::black_market_terraforming::RogueTerraformEvent>>();
        world.init_resource::<Events<crate::layer3::market::quantum_famine::MarketPanicEvent>>();
        world.init_resource::<Events<crate::layer3::market::quantum_famine::ExportDumpEvent>>();
        world
            .init_resource::<Events<crate::layer2::exploration::void_whispers::FleetReturnedEvent>>(
            );
        world.init_resource::<Events<crate::layer1::core::integration::PirateAmnestyEvent>>();
        world.init_resource::<Events<crate::layer1::social::pirates::PensionDefaultEvent>>();
        world.init_resource::<Events<crate::layer1::economy::resources::ResourceMinedEvent>>();
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtInheritedEvent>>(
            );
        world
            .init_resource::<Events<crate::layer1::economy::debt_of_the_dead::DebtSocializedEvent>>(
            );
        world.init_resource::<crate::layer3::pirates::PirateThreatLevel>();
        world.init_resource::<crate::layer3::pirates::ResourceCurseSettings>();
        world.init_resource::<Events<crate::layer1::law::justice::CrimeCommittedEvent>>();
        world.init_resource::<Events<crate::layer1::pop_memories::FamineEvent>>();
        world
            .init_resource::<Events<crate::layer2::navigation::stellar_weather::FleetDamagedEvent>>(
            );
        world.init_resource::<Events<crate::layer1::environment::ignition::SparkEvent>>();
        world.init_resource::<Events<crate::layer1::environment::ignition::ExplosionEvent>>();
        world.init_resource::<Events<crate::layer1::environment::events::DebrisFallEvent>>();
        world.init_resource::<Events<crate::layer1::shields::DamageEvent>>();

        world.init_resource::<crate::layer3::intellectual_property_wars::PatentRegistry>();

        world.init_resource::<Events<crate::layer3::intellectual_property_wars::TechDiscoveredEvent>>();

        world.init_resource::<Events<crate::layer3::intellectual_property_wars::EspionageSuccessEvent>>();
        world.init_resource::<Events<crate::layer1::law::penal::OrganHarvestedEvent>>();
        world.init_resource::<crate::layer1::law::penal::ColonyInventory>();
    world.init_resource::<crate::layer1::law::penal::PenalLedger>();
        world.init_resource::<Events<crate::layer1::whispering_ore::MinedOreEvent>>();
        world.init_resource::<Events<crate::layer1::whispering_ore::MineSealedEvent>>();
        world.init_resource::<Events<crate::layer1::deep_crust_resonance::ExcavationEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::mycelial::ContaminationEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::mycelial::MycelialTransportEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::mycelial::ContagionEvent>>();
    // Spec 463 Biological Transit: ledger, nutrient staging, event bus (first-tick pattern).
    world.init_resource::<crate::layer1::logistics::biological_transit::BioTransitState>();
    world.init_resource::<crate::layer1::logistics::biological_transit::BioTransitNutrients>();
    world.init_resource::<Events<crate::layer1::logistics::biological_transit::BioTransitEvent>>();
        world.init_resource::<Events<crate::layer1::mycelial::MycelialTripwireEvent>>();
        world.init_resource::<crate::layer3::council::GalacticCouncil>();
        world.init_resource::<crate::layer2::syzygy::SyzygyCycle>();
        world.init_resource::<crate::layer2::syzygy::PlanetaryGravity>();
        world.init_resource::<crate::layer2::syzygy::TidalForce>();

        world.init_resource::<crate::layer3::map::MapData>();
        world.init_resource::<Events<crate::layer3::map::FleetArrivalEvent>>();
        world.init_resource::<Events<crate::layer3::map::AnomalyDiscoveredEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy_reflection::EntityKilledEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy_reflection::FloraPlantedEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy_reflection::TraitChangedEvent>>();

        world.init_resource::<crate::layer1::mind::sleep_debt::SleepDebtConfig>();
        world.init_resource::<Events<crate::layer1::mind::sleep_debt::RepoManArrivalEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::mass_driver::LaunchEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::mass_driver::BombardmentEvent>>();
        world.init_resource::<Events<crate::layer2::bombardment::BombardmentEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::flesh_tax::FleshTaxPaymentEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::flesh_tax::FleshTaxFailedEvent>>();
        world.init_resource::<Events<crate::layer2::bombardment::BombardmentEvent>>();

        world.init_resource::<Events<crate::layer2::cascade::LogisticsStrainedEvent>>();
        world.init_resource::<Events<crate::layer2::cascade::DefenseWeakenedEvent>>();

        world.init_resource::<crate::layer3::physics::relativity::SimulationTime>();
        world.init_resource::<Events<crate::layer1::void_sirens::SirenSignalEvent>>();
        world.init_resource::<crate::layer1::void_sirens::SirenConfig>();

        world.init_resource::<Events<crate::layer2::moon_hermits::PopDesertedEvent>>();
        world.init_resource::<Events<crate::layer2::ftl::wakes::FtlJumpEvent>>();
        world.init_resource::<Events<crate::layer2::ftl::wakes::SubspaceWakeEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::social::grievances::PostGrievanceEvent>>();
        world.init_resource::<Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
        world.init_resource::<Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer1::agriculture::zero_g_flora::DepressurizationEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::DeclarationOfIndependenceEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::system_sovereignty::WarDeclarationEvent>>();
        world.insert_resource(crate::layer3::diplomacy::system_sovereignty::ColonyStatus {
            is_sovereign: false,
            overlord_id: Some(1),
        });
        world.insert_resource(
            crate::layer3::diplomacy::system_sovereignty::FactionRelations::default(),
        );

        world.init_resource::<Time>();
        world.init_resource::<Events<crate::layer2::primitives::InvasionEvent>>();
        world.init_resource::<Events<crate::layer2::orphan_fleet::HackOrphanFleetEvent>>();
        world.init_resource::<Events<crate::layer2::orphan_fleet::OrphanFleetDefectionEvent>>();

        world.init_resource::<Events<crate::layer1::social::ghost_shift_strike::GhostShiftStartedEvent>>();
        world.init_resource::<Events<crate::layer1::social::factions::subcontractor_factions::LeaseZoneEvent>>();
        world.init_resource::<Events<
            crate::layer1::social::factions::subcontractor_factions::MegacorpSecuritySweepEvent,
        >>();
        world.init_resource::<Events<crate::layer3::diplomacy::succession::SuccessionEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::xenolinguistics::MessageResponseEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::diplomatic_fashion::DiplomaticMeetingEvent>>();
        world.init_resource::<Events<crate::layer1::pop_memories::FamineEvent>>();
        world
            .init_resource::<Events<crate::layer3::diplomacy::succession::SuccessionCrisisEvent>>();

        world.init_resource::<Events<crate::layer3::ghost_ships::EvaluateTransitEvent>>();
        world.init_resource::<Events<crate::layer3::ghost_ships::EvaluateLostShipReturnEvent>>();
        world.init_resource::<Events<crate::layer1::unseen_bureaucracy::PhantomShiftEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::cultural_ransom::RaidEvent>>();
        world.init_resource::<Events<crate::layer2::planetary_spin_up::PlanetaryTorqueEvent>>();
        world.insert_resource(
            crate::layer1::environment::terminator_habitats::TerminatorLine { x_coordinate: 50.0 },
        );
        world.insert_resource(
            crate::layer1::environment::terminator_habitats::LibrationCycle {
                current_tick: 0.0,
                amplitude: 5.0,
                speed: 0.1,
            },
        );

        world.init_resource::<Events<crate::layer3::diplomacy::cultural_ransom::DiplomaticNegotiationEvent>>();
        world.init_resource::<crate::layer3::linguistic_drift::LinguisticNetwork>();
        world.init_resource::<Events<crate::layer3::linguistic_drift::CulturalSyncEvent>>();
        world.init_resource::<Events<crate::layer3::linguistic_drift::TradeEvent>>();
        world.init_resource::<Events<crate::layer1::logistics::beanstalk::BeanstalkEvent>>();
        world.init_resource::<Events<crate::layer3::treaty_cruisers::InspectionEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::retro_contracts::AcceptRetroContractEvent>>();
        world.init_resource::<Events<crate::layer3::diplomacy::retro_contracts::RetroContractFailedEvent>>();
        world.init_resource::<crate::layer3::treaty_cruisers::ActiveTreaties>();

        world.init_resource::<crate::layer3::digital_detritus::DataMiningQueue>();
        world.init_resource::<crate::layer3::digital_detritus::DiscoveredTechs>();
        world.init_resource::<Events<crate::layer3::digital_detritus::VirusEvent>>();
        world.init_resource::<Events<crate::layer1::architecture::living_architecture::PopConsumedEvent>>();
        world
            .init_resource::<Events<crate::layer1::architecture::embezzlement::EmbezzlementEvent>>(
            );
        world.init_resource::<crate::layer3::digital_detritus::JunkDataFilter>();
        world.init_resource::<crate::layer1::culture::gastronomers::EmpireAdvancement>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer1::culture::gastronomers::CulinarySingularityEvent>>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer1::petrification::PopPetrifiedEvent>>();
        world.init_resource::<Events<crate::layer1::predecessors::WorldTriggerEvent>>();
        world.init_resource::<Events<crate::layer1::economy::existential_audit::ExistentialAuditCompletedEvent>>();
        world.init_resource::<bevy::prelude::Events<crate::layer1::energy::gravity_siphon::OrbitalDecayEvent>>();

        world.init_resource::<Events<crate::layer2::communications::signal_latency::ExecuteOrderEvent>>();
        world.init_resource::<Events<crate::layer2::communications::signal_decay::RawCommsMessageEvent>>();
        world.init_resource::<Events<crate::layer2::communications::signal_decay::CommsMessageEvent>>();
        world.init_resource::<bevy_ecs::event::Events<crate::layer1::physics::magnetic_reversal::PoleFlipEvent>>();
        world.init_resource::<bevy_ecs::event::Events<
            crate::layer2::trade::phantom_trade_routes::FixPhantomRouteEvent,
        >>();
        world.init_resource::<Events<crate::layer2::trade::phantom_limb_logistics::InterceptDropEvent>>();
        world
            .init_resource::<Events<crate::layer2::trade::phantom_limb_logistics::AuditRiskEvent>>(
            );
        world.init_resource::<crate::layer1::nature::atmosphere::SmogGrid>();
        world.init_resource::<Events<crate::layer1::heroic_acts::TriggerHeroicAct>>();
        world.init_resource::<Events<crate::layer1::tech::teleporter::psychosis::TeleportEvent>>();
        world.init_resource::<crate::layer1::nature::long_night::LongNightEvent>();
        world.init_resource::<crate::layer1::fungal_network::SporeNetwork>();
        world.init_resource::<crate::layer2::solar_sail_migration::SolarMigrationState>();

        let schedule = build_simulation_schedule();
        world.add_schedule(schedule);
        world.run_schedule(SimulationSchedule);

        // Should not panic — all systems run correctly on a fresh world
    }
}
