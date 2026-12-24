use super::Layer1SystemSet;
use crate::layer1::entities::blob::{
    blob_consumption_system, blob_expansion_system, blob_spread_system,
};
use crate::layer1::*;
use bevy_ecs::prelude::*;

#[allow(clippy::too_many_lines)]
pub fn register(schedule: &mut Schedule) {
    schedule.add_systems(
        (
            crate::layer1::predecessors::predecessor_ruins_passive_bonus_system,
            crate::layer1::nature::crustal_tides::process_crustal_tides,
            crate::layer1::predecessors::predecessor_ruins_trigger_system,
            crate::layer1::predecessors::predecessor_ruins_awakening_system,
            crate::layer1::core::integration::apply_ruin_environmental_buffs_system,
            crate::layer1::core::integration::trigger_ruin_machinery_system,
            crate::layer1::core::integration::apply_ruin_psychological_stress_system,
            crate::layer1::core::integration::architecture_of_regret_bridge_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::environment::geothermal::geothermal_pulse_system,
            crate::layer1::environment::geothermal::geothermal_boost_system,
            crate::layer1::environment::geothermal::geothermal_decay_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::anomalies::echo::create_echo_source_system,
            crate::layer1::anomalies::echo::manifest_echo_system,
            crate::layer1::anomalies::echo::despawn_echo_system,
            crate::layer1::anomalies::echo::echo_reaction_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::shadow_market::despawn_in_light_system,
            crate::layer1::shadow_market::spawn_shadow_trader_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::environment::orbital_tether::detect_tether_destruction_system,
            crate::layer1::environment::orbital_tether::process_tether_whip_system.after(
                crate::layer1::environment::orbital_tether::detect_tether_destruction_system,
            ),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            fire_pressure_check_system,
            fire_spread_system.after(fire_pressure_check_system),
            fire_damage_pops_system.after(fire_spread_system),
            crate::layer1::structure::fire_damage_structure_system.after(fire_spread_system),
            fire_damage_system
                .after(fire_spread_system)
                .after(fire_damage_pops_system)
                .after(crate::layer1::structure::fire_damage_structure_system),
            (
                blob_expansion_system,
                crate::layer1::entities::blob::blob_building_destruction_system
                    .after(blob_expansion_system),
                blob_spread_system,
                blob_consumption_system,
            ),
            blob_consumption_system.after(blob_spread_system),
            flora_attack_system,
            crate::layer1::flora::process_flora_migration,
            ancient_structure_decay_system,
            crate::layer1::graffiti::graffiti_decay_system,
            crate::layer1::environment::orbital_crossfire::impact_system,
            crate::layer1::environment::volatile::volatile_decay_system,
            crate::layer1::environment::volatile::handle_explosion_system
                .after(crate::layer1::environment::volatile::volatile_decay_system),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 356 Orbital Crossfire: the organic director spawns OrbitalEvent
    // strikes (debris-scaled chance); impact_system above resolves them.
    // Own block to stay clear of the tuple arity limit. A strike spawned
    // this tick resolves this tick or the next — either is live.
    schedule.add_systems(
        (crate::layer1::environment::orbital_crossfire::crossfire_director_system,)
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 1388 The Director: per-tick accrual + interval spend checks
    // (exclusive World, same style as the crossfire director above).
    schedule.add_systems(
        (crate::layer1::director::director_system,).in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::environment::impact::process_impact_countdown_system,
            crate::layer1::environment::impact::process_impact_strike_system,
            crate::layer1::logistics::pneumatic::tube_clog_system,
            crate::layer1::ecology::biome_collapse_system,
            crate::layer1::social::grievances::decay_notes_system,
            crate::layer1::hum::update_hum_system,
            crate::layer1::environment::bio_acoustic_miasma::update_miasma_clouds,
            crate::layer1::architecture::embezzlement::process_embezzlement,
            crate::layer1::core::integration::embezzlement_chronicle_bridge,
            crate::layer1::parasitic_architecture::process_megastructure_consumption,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::nature::megafauna_terrain::process_mining_titan_system,
            crate::layer1::nature::megafauna_terrain::awaken_titan_system
                .after(crate::layer1::nature::megafauna_terrain::process_mining_titan_system),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 330 Biome Aggression: throttled flora encroachment on civilized
    // tiles + the weeding-directive counterplay. Own block (not folded into
    // the fire/flora tuple above) so the encroachment system gets an explicit
    // `.after(flora_attack_system)` edge — both touch `Flora` mutably and
    // Bevy 0.15 will not run them unordered.
    schedule.add_systems(
        (
            biome_encroachment_system.after(flora_attack_system),
            biome_weeding_directive_system.after(biome_encroachment_system),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 332 Architectural Eras: era advancement, construction stamping,
    // heritage scoring, efficiency decay, and morale auras. Chained in
    // dependency order (stamp -> calculate -> apply -> relief).
    schedule.add_systems(
        (
            crate::layer1::architecture::architectural_eras::advance_era_system,
            crate::layer1::architecture::architectural_eras::stamp_architectural_era_system,
            crate::layer1::architecture::architectural_eras::calculate_heritage_system,
            crate::layer1::architecture::architectural_eras::apply_heritage_efficiency_system,
            crate::layer1::architecture::architectural_eras::apply_heritage_aura_system,
            crate::layer1::architecture::architectural_eras::heritage_aura_relief_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 336 Material Provenance: stamp inherited material properties at
    // construction (multi-material average first, then single-material
    // canonical profiles), then tune flammability of freshly stamped buildings.
    schedule.add_systems(
        (
            crate::layer1::construction::material_provenance::apply_material_provenance_system,
            crate::layer1::construction::material_provenance::stamp_single_material_provenance_system,
            crate::layer1::construction::material_provenance::tune_flammability_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 338 Structural Integrity: mined rock loses support; unsupported
    // ceilings collapse. Chained in dependency order (mine -> diffuse ->
    // check -> execute): diffusion reads Changed<MinedStatus>, execute reads
    // CaveInEvent, and the Collapsed marker keeps each collapse to one event.
    schedule.add_systems(
        (
            crate::layer1::structural_integrity::mining_system,
            crate::layer1::structural_integrity::support_diffusion_system,
            crate::layer1::structural_integrity::cave_in_check_system,
            crate::layer1::structural_integrity::cave_in_execute_system,
        )
            .chain()
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::architecture::biomimetic::adjust_sympathetic_infrastructure_system,
            crate::layer1::architecture::living_architecture::living_building_healing_system,
            crate::layer1::architecture::living_architecture::living_building_consume_pop_system,
            crate::layer1::architecture::smart_matter::update_smart_matter_state,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (crate::layer1::energy::phantom_grid::phantom_grid_hum_system,)
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::temporal_ghost_towns::process_temporal_stutters,
            crate::layer1::temporal_ghost_towns::process_temporal_recovery,
            crate::layer1::environment::ephemeral_moons::handle_moon_capture_system,
            crate::layer1::environment::ephemeral_moons::decay_ephemeral_moons_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::environment::photophobic::photophobic_decay_system,
            crate::layer1::geodetic::update_living_stone_system,
            crate::layer1::geodetic::form_golem_system
                .after(crate::layer1::geodetic::update_living_stone_system),
            crate::layer1::integration::golem_formed_chronicle_bridge_system
                .after(crate::layer1::geodetic::form_golem_system),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::environment::geomes::diffuse_geome_hazards_system,
            crate::layer1::environment::geomes::environmental_damage_system
                .after(crate::layer1::environment::geomes::diffuse_geome_hazards_system),
            // Spec 345: carnivorous flora bites pops near strangling
            // vines, but only on worlds carrying the quirk.
            crate::layer1::quirks::carnivorous_flora_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );

    schedule.add_systems(
        (
            crate::layer1::clutter::clutter_accumulation_system,
            crate::layer1::environment::artificial_sunspots::process_sunspot_event_system,
            crate::layer1::environment::artificial_sunspots::update_sunspot_lifecycle_system,
            crate::layer1::environment::artificial_sunspots::apply_sunspot_effects_system,
            crate::layer1::environment::artificial_sunspots::update_outdoor_exposure_system,
            crate::layer1::environment::artificial_sunspots::apply_sunspot_radiation_system.after(
                crate::layer1::environment::artificial_sunspots::update_outdoor_exposure_system,
            ),
            crate::layer1::environment::artificial_sunspots::track_sunspot_chronicle_system,
            (
                crate::layer1::environment::terminator_habitats::apply_libration_wobble_system,
                crate::layer1::environment::terminator_habitats::calculate_tile_temperatures_system,
                crate::layer1::environment::terminator_habitats::building_temperature_damage_system,
            )
                .chain(),
        )
            .in_set(Layer1SystemSet::Environment),
    );

    schedule.add_systems(
        (
            crate::layer1::environment::seismic::update_seismic_system,
            crate::layer1::environment::seismic::seismic_flora_reaction_system
                .after(crate::layer1::environment::seismic::update_seismic_system),
            crate::layer1::environment::seismic::seismic_instability_system
                .after(crate::layer1::environment::seismic::update_seismic_system),
            crate::layer1::geology::seismic_decay_system,
            crate::layer1::geology::subsurface::kinetic_strike_system,
            crate::layer1::geology::check_seismic_events
                .after(crate::layer1::geology::seismic_decay_system),
            crate::layer1::geology::random_geological_event_system,
            crate::layer1::geology::apply_geological_event_system
                .after(crate::layer1::geology::check_seismic_events)
                .after(crate::layer1::environment::seismic::seismic_instability_system)
                .after(crate::layer1::geology::random_geological_event_system),
            crate::layer1::core::integration::trigger_tectonic_fracking_system,
            crate::layer1::core::integration::heavy_industry_tectonic_stress_bridge,
            crate::layer1::geology::tectonic::update_stress_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (
            crate::layer1::geology::fracking::tectonic_fracking_system
                .after(crate::layer1::core::integration::trigger_tectonic_fracking_system),
            crate::layer1::geology::tectonic::trigger_relief_quake_system
                .after(crate::layer1::geology::tectonic::update_stress_system),
            crate::layer1::geology::tectonic::check_quake_system
                .after(crate::layer1::geology::tectonic::trigger_relief_quake_system),
            crate::layer1::geology::tectonic::apply_mega_quake_damage_system
                .after(crate::layer1::geology::tectonic::check_quake_system),
            spirit_decay_system,
            quirk_generation_system.after(spirit_decay_system),
            entropy_system,
            crate::layer1::structure::fragile_decay_system.after(entropy_system),
            crate::layer1::crowding::crowding_decay_system,
            #[cfg(feature = "nova")]
            crate::layer1::loci::update_loci_system,
        )
            .in_set(Layer1SystemSet::Environment),
    );

    // Spec 420 Ephemeral Architecture: ice melts, salt dissolves, packed
    // mud washes away — environmental decay on the real Structure pool,
    // in Environment alongside entropy/fire (own block: the entropy
    // tuple above is at the arity comfort limit).
    schedule.add_systems(
        (crate::layer1::architecture::ephemeral::ephemeral_decay_system,)
            .in_set(Layer1SystemSet::Environment),
    );

    schedule.add_systems(
        (crate::layer1::social::empty_room::update_sanctuary_system,)
            .in_set(Layer1SystemSet::Environment),
    );

    schedule.add_systems(
        (
            crate::layer1::atmosphere::update_atmospheric_tide_system,
            crate::layer1::atmosphere::sync_global_wind_system
                .after(crate::layer1::atmosphere::update_atmospheric_tide_system),
            crate::layer1::wind::update_wind_system
                .after(crate::layer1::atmosphere::sync_global_wind_system),
            // Spec 1374: canyon map refreshes sparingly from terrain heights.
            crate::layer1::physics::resonance::recompute_canyon_map_system
                .after(crate::layer1::wind::update_wind_system),
            #[cfg(feature = "nova")]
            crate::layer1::constellations::update_sky_system,
            malfunction_system.after(entropy_system),
            crate::layer1::resources::waste_pollution_bridge,
            crate::layer1::nature::biosphere_empathy::sync_empathic_network_system,
            crate::layer1::nature::biosphere_empathy::handle_flora_damage_empathy_system,
            crate::layer1::atmosphere::update_atmosphere_system
                .after(crate::layer1::resources::waste_pollution_bridge)
                .after(crate::layer1::wind::update_wind_system),
            crate::layer1::atmosphere::corrosion_damage_system
                .after(crate::layer1::atmosphere::update_atmosphere_system),
            crate::layer1::environment::terraforming::update_planetary_atmosphere_system
                .after(crate::layer1::atmosphere::update_atmosphere_system),
            crate::layer1::atmosphere::update_weather_diffusion_system.after(
                crate::layer1::environment::terraforming::update_planetary_atmosphere_system,
            ),
            crate::layer1::environment::terraforming::apply_planetary_effects_system
                .after(crate::layer1::atmosphere::update_weather_diffusion_system),
            crate::layer1::atmosphere::simulate_diffusion_system
                .after(crate::layer1::environment::terraforming::apply_planetary_effects_system),
            crate::layer1::environment::mycorrhizal_network::fungal_network_sharing_system,
            crate::layer1::environment::fungal_monoliths::fungal_monolith_eruption_system,
            crate::layer1::environment::mycorrhizal_network::fungal_tax_system,
            crate::layer1::logistics::orbital_drop::process_orbital_drops,
            crate::layer1::nanite_storms::apply_nanite_storm_effects,
            crate::layer1::environment::orbital_junkyard::process_debris_rain,
        )
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        (crate::layer1::environment::orbital_junkyard::process_falling_debris,)
            .in_set(Layer1SystemSet::Environment),
    );

    schedule.add_systems(
        (
            update_pressure_system,
            crate::layer1::physics::pressure::lifesupport_damage_warning_system
                .after(update_pressure_system),
            crate::layer1::physics::pressure::lifesupport_self_repair_system
                .after(update_pressure_system),
            // Item 77 Phase 2: atmosphere telegraphing + counterplay.
            crate::layer1::physics::pressure::lifesupport_power_warning_system
                .after(update_pressure_system),
            crate::layer1::physics::pressure::update_colony_atmosphere_system
                .after(update_pressure_system),
            crate::layer1::physics::pressure::shelter_order_system
                .after(update_pressure_system),
            crate::layer1::ruins::ruin_chronicle_system,
            update_noise_system.after(update_pressure_system),
            // Spec 1374: canyon howling adds noise after the reset/propagation,
            // before the leisure/morale drain sees it.
            crate::layer1::physics::resonance::calculate_howling_system
                .after(update_noise_system),
            crate::layer1::physics::resonance::howling_chronicle_system
                .after(crate::layer1::physics::resonance::calculate_howling_system),
            apply_noise_effects_system
                .after(crate::layer1::physics::resonance::calculate_howling_system),
            crate::layer1::temperature::update_temperature_system.after(update_pressure_system),
            crate::layer1::radioactive::radiation_system
                .after(crate::layer1::temperature::update_temperature_system),
            crate::layer1::suction::suction_system.after(update_pressure_system),
            crate::layer1::integration::vacuum_clears_pollution_system
                .after(crate::layer1::atmosphere::update_atmosphere_system)
                .after(update_pressure_system),
            biocompatibility_system.after(crate::layer1::atmosphere::update_atmosphere_system),
            crate::layer1::pheromone::reactive_emitter_system
                .after(crate::layer1::atmosphere::update_atmosphere_system),
            crate::layer1::pheromone::pheromone_emission_system
                .after(crate::layer1::pheromone::reactive_emitter_system),
            crate::layer1::biology::gravity_caste::adapt_gravity_caste_system,
            crate::layer1::biology::gravity_caste::apply_gravity_penalties_system
                .after(crate::layer1::biology::gravity_caste::adapt_gravity_caste_system),
        )
            .in_set(Layer1SystemSet::Environment),
    );
    // Item 104: dwell-filtered LifeSupport bar warning, fed by the fresh
    // atmosphere snapshot (display-only; never feeds back into the sim).
    // Separate add_systems: the Environment tuple above is at Bevy's
    // system-tuple arity cap.
    schedule.add_systems(
        (crate::layer1::physics::pressure::update_lifesupport_warning_display_system
            .after(crate::layer1::physics::pressure::update_colony_atmosphere_system),)
            .in_set(Layer1SystemSet::Environment),
    );
    // Spec 335: Orbital Shadow. The projection rebuild lives in
    // Environment; the light application must run AFTER
    // update_lighting_system (Execution, which resets the map to ambient),
    // and the solar dimming in Economy after update_solar_output_system
    // and before power_grid_system. Environment runs after Economy in the
    // real schedule, so all three systems are registered here with their
    // ordering edges instead of in one Environment tuple.
    schedule.add_systems(
        crate::layer1::environment::orbital_shadow::project_orbital_shadows_system
            .in_set(Layer1SystemSet::Environment),
    );
    schedule.add_systems(
        crate::layer1::environment::orbital_shadow::apply_orbital_shadows_system
            .after(crate::layer1::lighting::update_lighting_system)
            .in_set(Layer1SystemSet::Execution),
    );
    schedule.add_systems(
        crate::layer1::environment::orbital_shadow::dim_shadowed_solar_system
            .after(crate::layer1::solar::update_solar_output_system)
            .before(crate::layer1::energy::power_grid_system)
            .in_set(Layer1SystemSet::Economy),
    );
}
