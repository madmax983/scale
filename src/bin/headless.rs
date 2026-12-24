#![deny(unsafe_code)]
//! Headless game runner with semantic input/output.
//!
//! Run with: `cargo run --bin headless`
//!
//! Commands:
//!   `tick [N]`       - Advance N ticks (default 1)
//!   `status`         - Show colony resources and pop count
//!   `pops`           - Show detailed pop states
//!   `map [x] [y]`    - Show visual terrain around position
//!   `scan [x] [y] [r]` - Semantic terrain output (parseable)
//!   `terrain <x> <y>` - Get single tile info
//!   `buildings`      - List all buildings with positions
//!   `build <type> <x> <y>` - Build: farm, housing, stockpile
//!   `mine <x> <y>`   - Designate rock for mining
//!   `chop <x> <y>`   - Designate tree for chopping
//!   `excavate <x> <y>` - Excavate Desire Dust from a tile (Spec 1379)
//!   `penal`            - Show Prison Labor roster / revolt risk (Spec 399)
//!   `penal detain`     - Debug: detain a pop into a penal zone (Spec 399)
//!   `revolt`           - Debug: push penal laborers over the revolt threshold
//!   `lpoint [L1..L5]`  - Spawn a Lagrange point (Spec 400)
//!   `hub`              - Build a hub station at a free L-point (Spec 400)
//!   `lpirate`          - Debug: root a pirate base at an empty L-point (Spec 400)
//!   `lpoints`          - Show Lagrange points / hubs / pirate bases (Spec 400)
//!   `asteroid [x y vx vy]` - Spawn a redirectable asteroid (Spec 401)
//!   `redirect <vx> <vy>` - Redirect the first asteroid to a new velocity (Spec 401)
//!   `asteroids`        - Show asteroids / captures / impacts (Spec 401)
//!   `pressure [ethic] [strength]` - Show/set rival ideological pressure (Spec 402)
//!   `censorship [0-100]` - Show/set ideological control level (Spec 428)
//!   `truthdealers`     - Show Propaganda Black Market status (Spec 428)
//!   `truthbuy`         - Debug: force one Uncensored Data sale (Spec 428)
//!   `truthraid`        - Security raid: clear all Truth-Dealers (Spec 428)
//!   `homeethic [ethic] [strength]` - Show/set the home ethic anchor (Spec 402)
//!   `dust`            - Show Desire Dust / RoadMind status
//!   `launch_sat`      - Launch a slogan satellite (Spec 1380)
//!   `constellation`   - Show Propaganda Constellation status
//!   `hack_sat <msg>`  - Rival hack: flip the sky-message to despair
//!   `shootdown <id>`  - Shoot down your own satellite (feeds debris)
//!   `give <res> <n>`   - Debug: grant resources
//!   `designations`   - List all active designations
//!   `find <terrain> [count]` - Find terrain coordinates
//!   `possess <pop_id>` - Take direct control of a pop (adventurer mode)
//!   `move <north|south|east|west>` - Step the possessed pop one tile
//!   `interact`       - Act at the possessed pop's tile
//!   `release`        - Return the possessed pop to AI control
//!   `possessed`      - Show who is currently possessed
//!   `origin <name>`  - Choose this run's adventurer origin (before first tick;
//!                      also `--origin=<name>` on the command line)
//!   `origins`        - List adventurer origins and this run's roster
//!   `--scenario=<id>` - Choose this run's start scenario on the command line
//!                      (before world creation; ids: classic, ground_survival,
//!                      social_drama, layer2_ready; unknown values exit non-zero)
//!   `help`           - Show this help
//!   `quit`           - Exit
//!   `save <slot>`    - Save the colony to a slot (Spec 1382)
//!   `load <slot>`    - Load the colony from a slot
//!   `saves`          - List stored saves with metadata
//!   `delsave <slot>` - Delete a stored save
//!   `export <slot> <path>` - Copy a save to a .scale-save file
//!   `archive`        - Build an Archive (Spec 414: The Black Box)
//!   `upload`         - Complete every Archive's black-box upload
//!   `gameover`       - Declare the colony fallen (seals the box)
//!   `blackbox`       - Show archives, the sealed box, and ruins
//!   `ruin`           - Raise a RuinedArchive from a fallen colony
//!   `decrypt`        - Decrypt a RuinedArchive, restoring its tech
//!   `regret`         - Build an Archive of Regret (Spec 426)
//!   `atrocity [sev]` - Commit a debug atrocity for the Archive to record
//!   `regrets`        - Show the Archive of Regret ledger and guilt aura

#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::needless_pass_by_ref_mut)]
#![allow(clippy::too_many_lines)]

use bevy_ecs::prelude::*;
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, ContentArrangement, Table};
use crossterm::style::Stylize;
use scale::layer1::biography::Biography;
use scale::layer1::construction::{
    ConstructionProgress, ContributeToGreatWorkEvent, GreatWork, GreatWorkKind,
    OperationalGreatWork,
};
use scale::layer1::dreams::Dream;
#[cfg(feature = "nova")]
use scale::layer1::oral_tradition::{OralTradition, StoryGenre};
use scale::layer1::culture::origins::{
    origin_roster_summary, OriginChoice, OriginKind, OriginSchedule,
};
use scale::layer1::culture::sovereign::{
    abdicate, commission_artwork, crown_within_reach, describe_edicts, issue_decree,
    sovereign_stats, try_crown_pop, DecreeKind, Sovereign,
};
use scale::layer1::culture::corsair::{
    corsair_stats, describe_corsair, divide_plunder, execute_raid, fence_plunder, repair_skiff,
    skim_credits, skiff_within_reach, try_embark_corsair, unload_hold, CorsairCaptain, RaidTarget,
};
use scale::layer1::culture::governor::{
    audit_treasury, collect_tithe, debate_rival, describe_political_field, describe_treasury,
    file_paperwork, governor_stats, hold_hearing, issue_directive, purge_rival, resign,
    seal_within_reach, try_sign_seal, DirectiveKind, Governor,
};
use scale::layer1::culture::salvager::{
    claim_hulk, describe_salvager, patch_breach, salvager_stats, scuttle_hulk, start_strip,
    start_tow, survey_wreck, try_take_spike, wreck_within_reach, Salvager, WreckSystemKind,
};
use scale::layer1::culture::improbable::{
    describe_pilot, file_scheme, fire_jump, pilot_stats, shuttle_within_reach, skim_cache,
    try_take_yoke, unload_cache, ImprobablePilot,
};
use scale::layer1::culture::lawbound::{
    assess_lawbound_step, cradle_within_reach, describe_laws, give_order, hazard_word,
    lawbound_stats, resolve_zeroth, try_wake_lawbound, DormantAutomaton, LawboundAutomaton,
    StepVerdict,
};
use scale::layer1::culture::chronostalker::{
    chronostalker_debt, describe_stalker, rewind_time, toggle_anchor, toggle_phase,
    try_take_stalker_path, wound_within_reach, Chronostalker,
};
use scale::layer1::culture::bloomtouched::{
    bloom_stats, bloom_survey_report, bloom_within_reach, describe_touched, embrace_bloom,
    resist_bloom, sporecast, take_bloom_mutation, try_take_bloom_path, BloomTouched,
};
use scale::layer1::direct_link::{
    possessed_entity, try_player_step, DirectControlState, Possessed,
};
use scale::layer1::pop::PopName;
use scale::layer1::stress::StressTracker;
use scale::layer1::tech::{unlock_tech, Tech, TechState, TechStatus};
use scale::layer1::traits::Traits;
use scale::layer1::{
    try_designate, try_place_building, Building, BuildingType, Chronicle, ColonyResources,
    Designation, DesignationType, DesireDust, EventImportance, Farm, GlobalWind, GridPosition,
    Housing, Morale, MovementTarget, Needs, OccupiedTiles, Pop, PopAction, RoadMind, Stockpile,
    TerrainGrid, TerrainType,
};
use scale::setup::{setup_world_with_config, SetupConfig};
use scale::shared::log::MessageLog;
use scale::shared::scenario::StartScenarioId;
use scale::shared::state::GameState;
use scale::shared::time::SimulationTime;
use scale::persistence::{
    export_save, import_save, list_saves, load_world, maybe_autosave, save_world, FileSaveStore,
    SaveStore,
};
use scale::simulation::run_simulation_tick;
use std::io::{self, BufRead, Write};

/// Renders a Comfy Table with a custom title injected into its top border
fn print_dashboard_table(title: &str, mut table: comfy_table::Table) {
    use comfy_table::modifiers::UTF8_ROUND_CORNERS;
    use comfy_table::presets::UTF8_FULL;
    use crossterm::style::Stylize;

    table.set_width(120);
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(UTF8_ROUND_CORNERS);

    // Render the table to string
    let table_str = table.to_string();
    let mut lines: Vec<String> = table_str.lines().map(String::from).collect();

    if lines.is_empty() {
        return;
    }

    // Embed the title directly into the first line (the top border)
    let char_tl = '\u{256D}'; // top left rounded
    let char_h = '\u{2500}'; // horiz line

    let title_styled = format!(" {} ", title).cyan().bold().to_string();
    let title_len = title.chars().count() + 2;

    let top_line_chars: Vec<char> = lines[0].chars().collect();
    let width = top_line_chars.len();

    let custom_top = if width > title_len + 3 {
        let mut custom = format!("{}{}{}", char_tl, char_h, char_h);
        custom.push_str(&title_styled);
        for &ch in top_line_chars.iter().skip(title_len + 3) {
            custom.push(ch);
        }
        custom
    } else {
        // Fallback for extremely narrow tables
        let char_tr = '\u{256E}'; // top right rounded
        format!("{}{}{}{}{}", char_tl, char_h, char_h, title_styled, char_tr)
    };

    lines[0] = custom_top;

    // Output the top line
    println!("{}", lines[0]);

    // Print the rest of the table
    for line in lines.iter().skip(1) {
        println!("{}", line);
    }
}

/// Print a 1-column table as a panel for errors/empty states
fn print_dashboard_panel(
    title: &str,
    content: &str,
    color: Option<comfy_table::Color>,
    attribute: Option<comfy_table::Attribute>,
) {
    use comfy_table::{Cell, ContentArrangement, Table};
    let mut table = Table::new();
    table.set_width(120);
    let mut cell = Cell::new(format!("  {}  ", content.trim()));

    if let Some(c) = color {
        cell = cell.fg(c);
    }
    if let Some(a) = attribute {
        cell = cell.add_attribute(a);
    }

    table
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .add_row(vec![cell]);

    print_dashboard_table(title, table);
}

fn main() {
    // --scenario=<value>: choose this run's start scenario. Unlike
    // --origin=, the scenario is baked into the world by
    // setup_world_with_config, so it MUST be parsed before world
    // creation and passed in via SetupConfig. An unknown value fails
    // loud (exit 2) rather than silently falling back to Classic —
    // balance/telemetry runs must never record the wrong scenario.
    let scenario = if let Some(flag) = std::env::args()
        .find_map(|a| a.strip_prefix("--scenario=").map(str::to_string))
    {
        match StartScenarioId::parse(&flag) {
            Some(id) => {
                println!(
                    "{}",
                    format!("Scenario chosen: {} ({})", id.name(), id.id()).cyan()
                );
                id
            }
            None => {
                eprintln!("Unknown scenario '{flag}'. Available scenarios:");
                for scenario in StartScenarioId::all() {
                    eprintln!("  {:14} {}", scenario.id(), scenario.name());
                }
                std::process::exit(2);
            }
        }
    } else {
        StartScenarioId::default()
    };

    let mut world = setup_world_with_config(SetupConfig {
        headless: true,
        scenario,
    });
    *world.resource_mut::<GameState>() = GameState::Running;

    // --origin=<name>: choose this run's adventurer origin up front.
    // Without it (and without the `origin` console command before the
    // first tick) the run gets a random 2–3-origin roster.
    if let Some(flag) = std::env::args()
        .find_map(|a| a.strip_prefix("--origin=").map(str::to_string))
    {
        match OriginKind::parse(&flag) {
            Some(kind) => {
                world.insert_resource(OriginChoice {
                    chosen: Some(kind),
                });
                println!(
                    "{}",
                    format!("Origin chosen: {} ({})", kind.name(), kind.id()).cyan()
                );
            }
            None => {
                eprintln!("Unknown origin '{flag}'. Available origins:");
                for kind in OriginKind::all() {
                    eprintln!("  {:14} {}", kind.id(), kind.name());
                }
            }
        }
    }

    print_dashboard_panel(
        "SYSTEM",
        "SCALE Headless Dashboard Initialized",
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
    println!("{}", "Type 'help' for commands, 'quit' to exit.\n".grey());

    print_status(&mut world);
    println!();

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    loop {
        print!("> ");
        if let Err(e) = stdout.flush() {
            eprintln!("Error flushing stdout: {e}");
            break;
        }

        let mut input = String::new();
        if stdin.lock().read_line(&mut input).is_err() {
            break;
        }

        let input = input.trim();
        if input.is_empty() {
            continue;
        }

        if !handle_command(&mut world, input) {
            break;
        }
        println!();
    }
}

fn handle_build_command(world: &mut World, parts: &[&str]) {
    if parts.len() < 4 {
        print_dashboard_panel(
            "ERROR",
            "Usage: build <farm|housing|stockpile> <x> <y>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let building_type = match parts[1].to_lowercase().as_str() {
        "farm" | "f" => Some(BuildingType::Farm),
        "housing" | "h" => Some(BuildingType::Housing),
        "stockpile" | "s" => Some(BuildingType::Stockpile),
        _ => None,
    };
    let x: Option<i32> = parts[2].parse().ok();
    let y: Option<i32> = parts[3].parse().ok();

    match (building_type, x, y) {
        (Some(bt), Some(x), Some(y)) => build_at(world, bt, x, y),
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Invalid arguments. Usage: build <farm|housing|stockpile> <x> <y>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_designate_command(world: &mut World, parts: &[&str], designation_type: DesignationType) {
    if parts.len() < 3 {
        let name = match designation_type {
            DesignationType::Destroy => "destroy",
            DesignationType::Mine => "mine",
            DesignationType::Chop => "chop",
            DesignationType::ExcavateDust => "excavate",
            DesignationType::Douse => "douse",
            DesignationType::Burn => "burn",
            _ => "designate", // Fallback, though we only call this for destroy, mine, chop
        };
        let msg = format!("Usage: {name} <x> <y>");
        print_dashboard_panel(
            "ERROR",
            &msg,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let x: Option<i32> = parts[1].parse().ok();
    let y: Option<i32> = parts[2].parse().ok();
    match (x, y) {
        (Some(x), Some(y)) => designate_at(world, designation_type, x, y),
        _ => print_dashboard_panel(
            "ERROR",
            "Invalid coordinates",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_research_command(world: &mut World, parts: &[&str]) {
    if parts.len() < 2 {
        print_dashboard_panel(
            "ERROR",
            "Usage: research <tech_name>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    // Join parts in case tech name has spaces (e.g., "Metal Working")
    let tech_name = parts[1..].join(" ").to_lowercase();

    let tech = match tech_name.as_str() {
        "masonry" => Some(Tech::Masonry),
        "metal working" | "metalworking" => Some(Tech::MetalWorking),
        "social structures" | "social" => Some(Tech::SocialStructures),
        "astronomy" => Some(Tech::Astronomy),
        "hydroponics" => Some(Tech::Hydroponics),
        "militia" => Some(Tech::Militia),
        "medical" => Some(Tech::Medical),
        "electromagnetism" => Some(Tech::Electromagnetism),
        "void whispers" | "void" => Some(Tech::VoidWhispers),
        "terraforming" => Some(Tech::Terraforming),
        _ => None,
    };

    let Some(t) = tech else {
        print_dashboard_panel(
            "ERROR",
            &format!("Unknown technology: '{tech_name}'"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };

    if unlock_tech(world, t) {
        print_dashboard_panel(
            "SUCCESS",
            &format!("Researched: {}", t.label()),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    let res = world.resource::<ColonyResources>();
    let ts = world.resource::<TechState>();

    if res.knowledge < t.cost() {
        print_dashboard_panel(
            "ERROR",
            &format!(
                "Failed: Insufficient Knowledge ({:.1}/{:.1})",
                res.knowledge,
                t.cost()
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else if ts.used_capacity + t.storage_cost() > ts.total_capacity {
        print_dashboard_panel(
            "ERROR",
            &format!(
                "Failed: Insufficient Data Storage Capacity ({:.1}/{:.1} TB used)",
                ts.used_capacity, ts.total_capacity
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "ERROR",
            "Failed: Unknown reason (maybe already researched?)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

fn handle_command(world: &mut World, input: &str) -> bool {
    let parts: Vec<&str> = input.split_whitespace().collect();
    let command = parts[0].to_lowercase();

    match command.as_str() {
        "quit" | "exit" | "q" => {
            print_dashboard_panel(
                "INFO",
                "Goodbye!",
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
            return false;
        }
        "help" | "h" | "?" => print_help(),
        "status" | "s" => print_status(world),
        "stats" => print_stats(world),
        "kessler" => handle_kessler_command(world, &parts),
        "heirloom" => handle_heirloom_command(world, &parts),
        "vendetta" => handle_vendetta_command(world, &parts),
        "deaths" => print_deaths(world),
        "pops" | "p" => print_pops(world),
        "ghosts" => print_ghost_audit(world),
        "stowaway" => handle_stowaway_command(world, &parts),
        "muster" => handle_muster_command(world),
        "pardon" => handle_pardon_command(world, &parts),
        "expel" => handle_expel_command(world, &parts),
        "scare" => handle_scare_command(world, &parts),
        "panics" => print_panics(world),
        "sleepwalkers" => println!("SLEEPWALKERS {}", scale::layer1::psychology::sleepwalkers_guild::sleepwalking_count(world)),
        "relationships" => print_relationships(world),
        "tools" => print_tools(world),
        "vermin" => handle_vermin_command(world, &parts),
        "pillar" => handle_pillar_command(world, &parts),
        "integrity" => print_integrity(world),
        "infest" => handle_infest_command(world, &parts),
        "exterminate" => handle_exterminate_command(world, &parts),
        "seniority" => handle_seniority_command(world, &parts),
        "elders" => handle_elders_command(world, &parts),
        "ephemeral" => handle_ephemeral_command(world, &parts),
        "mutagenic" => handle_mutagenic_command(world),
        "mutants" => print_mutants(world),
        "howl" => handle_howl_command(world, &parts),
        "calm" => handle_calm_command(world),
        "crystal" => handle_crystal_command(world, &parts),
        "crystals" => print_crystals(world),
        "scent" => handle_scent_command(world, &parts),
        "observe" => handle_observe_command(world, &parts),
        "sky" => handle_sky_command(world, &parts),
        "overview" => print_overview(world),
        "glow" => print_glow(world),
        "will" => handle_will_command(world, &parts),
        "tap" => handle_tap_command(world, &parts),
        "toll" => handle_toll_command(world, &parts),
        "tolls" => print_tolls(world),
        "taps" => print_taps(world),
        "tapcutoff" => handle_tapcutoff_command(world),
        "wills" => print_wills(world),
        "override" => handle_override_command(world),
        "lamp" => handle_lamp_command(world, &parts),
        "drop" => handle_drop_command(world, &parts),
        "drops" => print_drops(world),
        "recall" => handle_recall_command(world, &parts),
        "recalls" => print_recalls(world),
        "fools" => handle_fools_command(world, &parts),
        "outbreak" => handle_outbreak_command(world),
        "infect" => handle_infect_command(world, &parts),
        "denial" => print_denial(world),
        "subsea" => print_subsea(world),
        "breach" => handle_breach_command(world, &parts),
        "bot" => handle_bot_command(world, &parts),
        "fluid" => handle_fluid_command(world, &parts),
        "fluids" => print_fluids(world),
        "floodgate" => handle_floodgate_command(world, &parts),
        "pump" => handle_pump_command(world, &parts),
        "aquifer" => handle_aquifer_command(world, &parts),
        "puncture" => handle_puncture_command(world, &parts),
        "glitch" => handle_glitch_command(world, &parts),
        "bots" => print_bots(world),
        "cryo" => handle_cryo_command(world, &parts),
        "cryoshock" => print_cryo_shock(world),
        "archive" => handle_archive_command(world, &parts),
        "upload" => handle_upload_command(world, &parts),
        "gameover" => handle_gameover_command(world, &parts),
        "blackbox" => print_black_box(world),
        "ruin" => handle_ruin_command(world, &parts),
        "decrypt" => handle_decrypt_command(world, &parts),
        "regret" => handle_regret_command(world, &parts),
        "atrocity" => handle_atrocity_command(world, &parts),
        "regrets" => print_regrets(world),
        "stance" => handle_stance_command(world, &parts),
        "lease" => handle_lease_command(world, &parts),
        "leases" => print_leases(world),
        "scion" => handle_scion_command(world, &parts),
        "royal" => handle_royal_command(world, &parts),
        "royals" => print_royals(world),
        "hive" => handle_hive_command(world, &parts),
        "traveler" => handle_traveler_command(world, &parts),
        "travelers" => print_travelers(world),
        "shipout" => handle_shipout_command(world),
        "martyr" => handle_martyr_command(world, &parts),
        "marry" => handle_marry_command(world, &parts),
        "marriages" => print_marriages(world),
        "nostalgia" => handle_nostalgia_command(world, &parts),
        "spite" => handle_spite_command(world, &parts),
        "insurance" => handle_insurance_command(world, &parts),
        "cult" => handle_cult_command(world, &parts),
        "choir" => handle_choir_command(world, &parts),
        "gravity" => handle_gravity_command(world, &parts),
        "stareater" => handle_stareater_command(world, &parts),
        "neural" => handle_neural_command(world, &parts),
        "fossil" => handle_fossil_command(world, &parts),
        "nomad" => handle_nomad_command(world, &parts),
        "nomadic" => handle_nomadic_command(world, &parts),
        "migration" | "migrations" => handle_migration_command(world, &parts),
        "penal" => handle_penal_command(world, &parts),
        "revolt" => handle_revolt_command(world, &parts),
        "psionics" | "psions" => print_psionics(world),
        "awaken" => handle_awaken_command(world, &parts),
        "breakdown" => handle_breakdown_command(world),
        "decay" => handle_decay_command(world, &parts),
        "broadcast" => handle_broadcast_command(world, &parts),
        "sabotage" => handle_sabotage_command(world, &parts),
        "vetting" => handle_vetting_command(world, &parts),
        "safety" => handle_safety_command(world, &parts),
        "edict" => handle_edict_command(world, &parts),
        "hazards" => print_hazards(world),
        "hazardize" => handle_hazardize_command(world, &parts),
        "deorbit" => handle_deorbit_command(world, &parts),
        "debt" => handle_debt_command(world, &parts),
        "phantom" => handle_phantom_command(world, &parts),
        "shadow" => handle_shadow_command(world, &parts),
        "tether" => handle_tether_command(world, &parts),
        "tethers" => print_tethers(world),
        "nanoforge" => handle_nanoforge_command(world, &parts),
        "gravdebt" => handle_gravdebt_command(world, &parts),
        "heliumvine" => handle_heliumvine_command(world, &parts),
        "monument" => handle_monument_command(world, &parts),
        "ghost" => handle_ghost_command(world, &parts),
        "bureau" => handle_bureau_command(world, &parts),
        "panopticon" => handle_panopticon_command(world, &parts),
        "highspeech" => handle_highspeech_command(world, &parts),
        "machinecult" => handle_machinecult_command(world, &parts),
        "ghostfleet" => handle_ghostfleet_command(world, &parts),
        "psychic" => handle_psychic_command(world, &parts),
        "council" => handle_council_command(world, &parts),
        "biometric" => handle_biometric_command(world, &parts),
        "escape" => handle_escape_command(world, &parts),
        "zerog" => handle_zerog_command(world, &parts),
        "mycelial" => handle_mycelial_command(world, &parts),
        "biotransit" => handle_biotransit_command(world, &parts),
        "vines" => handle_heliumvine_command(world, &parts),
        "stellarforge" => handle_stellarforge_command(world, &parts),
        "goo" => handle_goo_command(world, &parts),
        "coredrill" => handle_coredrill_command(world, &parts),
        "coredrills" => print_coredrills(world),
        "quake" => handle_quake_command(world, &parts),
        "quakes" => print_quakes(world),
        "megafauna" => handle_megafauna_command(world, &parts),
        "tunnels" => print_tunnels(world),
        "windsurf" => print_windsurf(world),
        "flare" => handle_flare_command(world, &parts),
        "sailfleet" => handle_sailfleet_command(world, &parts),
        "eureka" => handle_eureka_command(world, &parts),
        "stability" => handle_stability_command(world, &parts),
        "schism" => handle_schism_command(world, &parts),
        "seeds" => print_seeds(world),
        "roomzone" => handle_roomzone_command(world, &parts),
        "tradepad" => handle_tradepad_command(world, &parts),
        "merchant" | "merchants" => print_merchants(world),
        "land_merchant" => handle_land_merchant_command(world),
        "lpoint" => handle_lpoint_command(world, &parts),
        "hub" => handle_hub_command(world),
        "lpirate" => handle_lpirate_command(world),
        "lpoints" => print_lpoints(world),
        "emissary" => handle_emissary_command(world),
        "privateer" | "privateers" => handle_privateer_command(world, &parts),
        "stripper" | "strippers" => handle_stripper_command(world, &parts),
        "coregems" => print_coregems(world),
        "asteroid" => handle_asteroid_command(world, &parts),
        "redirect" => handle_redirect_command(world, &parts),
        "asteroids" => print_asteroids(world),
        "pressure" => handle_pressure_command(world, &parts),
        "censorship" => handle_censorship_command(world, &parts),
        "truthdealers" | "truth" => print_truth_market(world),
        "truthbuy" => handle_truthbuy_command(world),
        "truthraid" => handle_truthraid_command(world),
        "swarm" => handle_swarm_command(world, &parts),
        "swarms" => print_swarms(world),
        "ring" => handle_ring_command(world, &parts),
        "rings" => print_rings(world),
        "ice_ring" => handle_ice_ring_command(world, &parts),
        "mine_ring" => handle_mine_ring_command(world, &parts),
        "albedo" => print_albedo(world),
        "heater" => handle_heater_command(world, &parts),
        "insulate" => handle_insulate_command(world, &parts),
        "thermals" => print_thermals(world),
        "implant" => handle_implant_command(world, &parts),
        "recharge" => handle_recharge_command(world, &parts),
        "cyber" => print_cyber(world),
        "quarantine" => handle_quarantine_command(world, &parts),
        "redline" => handle_redline_command(world, &parts),
        "redlined" => print_redlined(world),
        "quarantines" => print_quarantines(world),
        "tourism" => handle_tourism_command(world, &parts),
        "inspector" => handle_inspector_command(world, &parts),
        "inspect" => print_inspector(world),
        "report" => file_inspector_report(world),
        "crash" => handle_crash_command(world, &parts),
        "shipbreak" => handle_shipbreak_command(world, &parts),
        "hull" => print_shipbreaking(world),
        "tourists" => print_tourists(world),
        "homeethic" => handle_homeethic_command(world, &parts),
        "trade" => handle_trade_command(world, &parts),
        "roomzones" => print_roomzones(world),
        "assignroom" => handle_assignroom_command(world, &parts),
        "comms" => print_comms(world),
        "window" | "windows" => print_launch_windows(world, &parts),
        "synch" => print_synch(world),
        "backlash" => handle_backlash_command(world, &parts),
        "front" => handle_front_command(world, &parts),
        "fronts" => print_fronts(world),
        "contract" => handle_contract_command(world, &parts),
        "contracts" => print_contracts(world),
        "fulfill" => handle_fulfill_command(world, &parts),
        "mimicry" => handle_mimicry_command(world, &parts),
        "prefs" => print_prefs(world),
        "strat" => print_strat(world),
        "stratify" => handle_stratify_command(world, &parts),
        "synchwin" => handle_synchwin_command(world, &parts),
        "synchbuild" => handle_synchbuild_command(world, &parts),
        "filter" => handle_filter_command(world, &parts),
        "launch_fleet" => handle_launch_fleet_command(world, &parts),
        "relay" => handle_relay_command(world, &parts),
        "contact" => handle_contact_command(world, &parts),
        "plant" | "sow" => handle_plant_command(world, &parts),
        "reap" => handle_reap_command(world),
        "seed_disaster" => handle_seed_disaster_command(world, &parts),
        "schisms" => print_schisms(world),
        "crossfire" => handle_crossfire_command(world, &parts),
        "crossfires" => print_crossfire(world),
        "director" => handle_director_command(world, &parts),
        "graffiti" => print_graffiti(world),
        "shift" => handle_shift_command(world, &parts),
        "posthumous" => print_posthumous(world),
        "workshift" => handle_workshift_command(world, &parts),
        "tag" => handle_tag_command(world, &parts),
        "scrub" => handle_scrub_command(world, &parts),
        "drones" => print_drones(world),
        "void" => handle_void_command(world, &parts),
        "harpoon" => handle_harpoon_command(world, &parts),
        "launch" => handle_launch_command(world, &parts),
        "winches" => print_winches(world),
        "feral" => handle_feral_command(world, &parts),
        "beast" => handle_beast_command(world, &parts),
        "tame" => handle_tame_command(world),
        "beasts" => print_beasts(world),
        "relocate" => handle_relocate_command(world, &parts),
        "overgrow" => handle_overgrow_command(world, &parts),
        "extractor" => handle_extractor_command(world, &parts),
        "corpse" => handle_corpse_command(world, &parts),
        "harvest" => handle_harvest_command(world, &parts),
        "sell_organs" => handle_sell_organs_command(world, &parts),
        "amnesty" => handle_amnesty_command(world),
        "pension" => handle_pension_command(world),
        "informant" => handle_informant_command(world, &parts),
        "transplant" => handle_transplant_command(world, &parts),
        "organs" => print_organ_ledger(world),
        "juryrig" => print_jury_rigged_panel(world),
        "fit" => handle_fit_jury_command(world, &parts),
        "ransom" => print_ransom_panel(world),
        "sunspot" => handle_sunspot_command(world, &parts),
        "sunspots" => print_sunspot_panel(world),
        "capture" => handle_capture_command(world),
        "broker" => handle_broker_command(world, &parts),
        "pay_ransom" => handle_ransom_decision_command(world, &parts, "pay"),
        "refuse_ransom" => handle_ransom_decision_command(world, &parts, "refuse"),
        "rescue_ransom" => handle_ransom_decision_command(world, &parts, "rescue"),
        "organtrade" => print_organ_trade_panel(world),
        "synths" => print_synthetic_apathy_panel(world),
        "direct" => handle_direct_command(world, &parts),
        "sell_vital" => handle_sell_vital_command(world, &parts),
        "harvest_prisoner" => handle_harvest_prisoner_command(world, &parts),
        "caps" => print_resource_caps(world),
        "waste" | "byproducts" => print_waste_report(world),
        "dump_waste" => handle_dump_waste_command(world, &parts),
        "heritage" => print_heritage(world),
        "curio" => print_curio_ledger(world),
        "rumors" => print_rumors(world),
        "gallery" => print_gallery(world),
        "tide" => handle_tide_command(world, &parts),
        "mirror" => handle_mirror_command(world, &parts),
        "blockade" => handle_blockade_command(world, &parts),
        "plague" => handle_plague_command(world, &parts),
        "mimetic" => handle_mimetic_command(world, &parts),
        "bureaucracy" => handle_bureaucracy_command(world, &parts),
        "atmtether" => handle_atmtether_command(world, &parts),
        "sailcatcher" => handle_sailcatcher_command(world, &parts),
        "sailcatchers" => print_sailcatchers(world),
        "sailpod" => handle_sailpod_command(world, &parts),
        "atmtethers" => print_atmtethers(world),
        "plagues" => print_plagues(world),
        "mirrors" => print_mirrors(world),
        "whisper" => handle_whisper_command(world, &parts),
        "dome" => handle_dome_command(world, &parts),
        "contagion" => print_contagion(world),
        "season" => print_season(world),
        "galaxy" => print_galaxy(world),
        "drift" => handle_drift_command(world, &parts),
        "save" => handle_save_command(world, &parts),
        "load" => handle_load_command(world, &parts),
        "saves" => print_saves(world),
        "delsave" => handle_delsave_command(world, &parts),
        "export" => handle_export_command(world, &parts),
        "import" => handle_import_command(world, &parts),
        "quirks" => print_quirks(world),
        "quirk" => handle_quirk_command(world, &parts),
        "provenance" => print_provenance(world),
        "identity" => print_identity(world),
        "artifacts" => print_artifacts(world),
        "graves" => print_graves(world),
        "stash" => print_stashes(world),
        "suits" => print_suits(world),
        "search_rooms" => handle_search_rooms_command(world),
        "sell" => handle_sell_command(world, &parts),
        "museum" => handle_museum_command(world, &parts),
        "return_stock" => handle_return_stock_command(world, &parts),
        "map" | "m" => handle_map_command(world, &parts),
        "tick" | "t" => handle_tick_command(world, &parts),
        "probe" => handle_probe_command(world, &parts),
        "build" | "b" => handle_build_command(world, &parts),
        "destroy" => handle_designate_command(world, &parts, DesignationType::Destroy),
        "mine" => handle_designate_command(world, &parts, DesignationType::Mine),
        "chop" => handle_designate_command(world, &parts, DesignationType::Chop),
        "excavate" => handle_designate_command(world, &parts, DesignationType::ExcavateDust),
        "douse" => handle_designate_command(world, &parts, DesignationType::Douse),
        "burn" => handle_designate_command(world, &parts, DesignationType::Burn),
        "shelter" => handle_shelter_command(world, &parts),
        "dust" => print_dust_report(world),
        "launch_sat" => handle_launch_sat_command(world),
        "constellation" => print_constellation_report(world),
        "godmind" => handle_godmind_command(world),
        "unplug" => handle_unplug_command(world),
        "hack_sat" => handle_hack_sat_command(world, &parts),
        "shootdown" => handle_shootdown_command(world, &parts),
        "give" => handle_give_command(world, &parts),
        "chem" => handle_chem_command(world, &parts),
        "designations" | "d" => print_designations(world),
        "find" => handle_find_command(world, &parts),
        "scan" => handle_scan_command(world, &parts),
        "terrain" => handle_terrain_command(world, &parts),
        "buildings" => print_buildings(world),
        "great_works" | "gw" => print_great_works(world),
        "blackmarket" | "bm" => print_black_market(world),
        "misery" => print_misery(world),
        "setprice" => handle_setprice_command(world, &parts),
        "drainwallets" => handle_drainwallets_command(world),
        "scrip" => handle_scrip_command(world),
        "coghaz" => print_cog_haz(world),
        "horror" => handle_horror_command(world, &parts),
        "insanity" => handle_insanity_command(world, &parts),
        "smuggler" => handle_smuggler_command(world),
        "weed" => handle_weed_command(world, &parts),
        "qpad" => handle_qpad_command(world, &parts),
        "greatwork" => handle_greatwork_command(world, &parts),
        "contribute" => handle_contribute_command(world, &parts),
        "bio" => handle_bio_command(world, &parts),
        "chronicle" | "c" | "history" => print_chronicle(world),
        #[cfg(feature = "nova")]
        "stories" | "st" | "legends" => print_stories(world),
        #[cfg(not(feature = "nova"))]
        "stories" | "st" | "legends" => {
            print_dashboard_panel(
                "OPTIONAL FEATURE DISABLED",
                "Feature 'nova' is not enabled. Run with --features nova to activate storytelling mechanics.",
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        "log" | "l" => print_log(world),
        "tech" | "research_status" => print_tech(world),
        "research" | "r" => handle_research_command(world, &parts),
        "possess" => handle_possess_command(world, &parts),
        "release" => handle_release_command(world),
        "possessed" => handle_possessed_command(world),
        "origin" => handle_origin_command(world, &parts),
        "origins" => handle_origins_command(world),
        "move" => handle_move_command(world, &parts),
        "interact" => handle_interact_command(world),
        "decree" => handle_decree_command(world, &parts),
        "commission" => handle_commission_command(world, &parts),
        "edicts" => handle_edicts_command(world),
        "abdicate" => handle_abdicate_command(world),
        "corsair" => handle_corsair_command(world),
        "raid" => handle_raid_command(world, &parts),
        "unload" => handle_unload_command(world),
        "fence" => handle_fence_command(world),
        "skim" => handle_skim_command(world, &parts),
        "divide" => handle_divide_command(world),
        "repair" => handle_repair_command(world, &parts),
        "salvager" => handle_salvager_command(world),
        "survey" => handle_survey_command(world),
        "strip" => handle_strip_command(world, &parts),
        "patch" => handle_patch_command(world),
        "claim" => handle_claim_command(world),
        "tow" => handle_tow_command(world),
        "scuttle" => handle_scuttle_command(world),
        "pilot" => handle_pilot_command(world),
        "scheme" => handle_scheme_command(world, &parts),
        "jump" => handle_jump_command(world),
        "laws" => handle_laws_command(world),
        "order" => handle_order_command(world, &parts),
        "resolve" => handle_resolve_command(world, &parts),
        "phase" => handle_phase_command(world),
        "anchor" => handle_anchor_command(world),
        "rewind" => handle_rewind_command(world, &parts),
        "stalker" => handle_stalker_command(world),
        "bloom" => handle_bloom_command(world),
        "sporecast" => handle_sporecast_command(world),
        "embrace" => handle_embrace_command(world),
        "resist" => handle_resist_command(world),
        "touched" => handle_touched_command(world),
        "directive" => handle_directive_command(world, &parts),
        "tithe" => handle_tithe_command(world),
        "hearing" => handle_hearing_command(world),
        "file" => handle_file_command(world),
        "audit" => handle_audit_command(world),
        "governors" => handle_governors_command(world),
        "debate" => handle_debate_command(world, &parts),
        "purge" => handle_purge_command(world, &parts),
        "resign" => handle_resign_command(world),
        "treasury" => handle_treasury_command(world),
        _ => print_dashboard_panel(
            "ERROR",
            &format!("Unknown command: '{command}'. Type 'help' for commands."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
    true
}

fn handle_map_command(world: &mut World, parts: &[&str]) {
    let x = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    print_map(world, x, y);
}

fn handle_tick_command(world: &mut World, parts: &[&str]) {
    let n: u64 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    // Cap tick count to prevent DoS (accidental or malicious infinite loops)
    let safe_n = n.min(1000);
    if n > 1000 {
        print_dashboard_panel(
            "WARNING",
            "Capping ticks to 1000 to prevent freeze.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    }
    run_ticks(world, safe_n);
}

fn handle_find_command(world: &mut World, parts: &[&str]) {
    if parts.len() < 2 {
        print_dashboard_panel(
            "ERROR",
            "Usage: find <rock|tree|grass> [count]",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        let count: usize = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
        find_terrain(world, parts[1], count);
    }
}

fn handle_scan_command(world: &mut World, parts: &[&str]) {
    let x = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let raw_radius: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    match ScanRadius::new(raw_radius) {
        Ok(radius) => scan_terrain(world, x, y, radius),
        Err(e) => {
            print_dashboard_panel(
                "ERROR",
                &e,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_terrain_command(world: &mut World, parts: &[&str]) {
    if parts.len() < 3 {
        print_dashboard_panel(
            "ERROR",
            "Usage: terrain <x> <y>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        let x: Option<i32> = parts[1].parse().ok();
        let y: Option<i32> = parts[2].parse().ok();
        match (x, y) {
            (Some(x), Some(y)) => get_tile_info(world, x, y),
            _ => print_dashboard_panel(
                "ERROR",
                "Invalid coordinates",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
    }
}

fn handle_bio_command(world: &mut World, parts: &[&str]) {
    let id: Option<u32> = parts.get(1).and_then(|s| s.parse().ok());
    match id {
        Some(id) => print_bio(world, id),
        None => print_dashboard_panel(
            "ERROR",
            "Usage: bio <id>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// Find a living pop by its entity index (the ID column of the `pops` table).
fn find_pop_by_id(world: &mut World, id: u32) -> Option<(Entity, String)> {
    world
        .query::<(Entity, &Pop, &PopName)>()
        .iter(world)
        .find(|(entity, _, _)| entity.index() == id)
        .map(|(entity, _, name)| (entity, name.0.clone()))
}

/// Strip possession components from every possessed entity, returning the
/// (entity, name) pairs that were released.
fn clear_possession(world: &mut World) -> Vec<(Entity, String)> {
    let possessed: Vec<Entity> = world
        .query_filtered::<Entity, With<Possessed>>()
        .iter(world)
        .collect();
    let mut released = Vec::new();
    for entity in possessed {
        let name = world
            .get::<PopName>(entity)
            .map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone());
        {
            let mut em = world.entity_mut(entity);
            em.remove::<Possessed>();
            em.remove::<DirectControlState>();
        }
        released.push((entity, name));
    }
    released
}

/// Log an adventurer event to the colony message log (visible via `log`).
fn log_adventurer(world: &mut World, text: &str) {
    world
        .resource_mut::<MessageLog>()
        .add(format!("[adventurer] {text}"));
}

fn handle_possess_command(world: &mut World, parts: &[&str]) {
    let Some(id_str) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: possess <pop_id>  (list ids with `pops`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Ok(id) = id_str.parse::<u32>() else {
        print_dashboard_panel(
            "ERROR",
            &format!("Invalid pop id: '{id_str}'"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Some((entity, name)) = find_pop_by_id(world, id) else {
        print_dashboard_panel(
            "ERROR",
            &format!("No pop with id {id}. List candidates with `pops`."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };

    // Only one pop at a time; release anyone currently possessed.
    let _ = clear_possession(world);
    {
        let mut em = world.entity_mut(entity);
        em.insert((Possessed, DirectControlState::default()));
        // Mirror handle_possession: clear AI state so the player's input wins.
        em.remove::<MovementTarget>();
        em.remove::<scale::layer1::AtTarget>();
        em.remove::<scale::layer1::mind::utility_types::StartPlan>();
        em.remove::<scale::layer1::AssignedTo>();
    }
    let pos = world
        .get::<GridPosition>(entity)
        .map_or_else(|| "?".to_string(), |p| format!("{},{}", p.x, p.y));
    log_adventurer(world, &format!("{name} is now under your direct control."));
    print_dashboard_panel(
        "POSSESSED",
        &format!("You are now {name} (id {id}) at ({pos}). The utility AI will not reassign them while possessed. `move` to walk, `interact` to act, `release` to let go."),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_release_command(world: &mut World) {
    let released = clear_possession(world);
    match released.as_slice() {
        [] => print_dashboard_panel(
            "INFO",
            "Nobody is possessed right now.",
            Some(comfy_table::Color::DarkGrey),
            None,
        ),
        [(entity, name)] => {
            log_adventurer(world, &format!("{name} returns to the colony's care."));
            print_dashboard_panel(
                "RELEASED",
                &format!("{name} (id {}) is back under AI control.", entity.index()),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => print_dashboard_panel(
            "RELEASED",
            "Possession cleared (multiple entities were marked; this should not happen).",
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// `origin <name>`: choose this run's adventurer origin. Only works
/// before the first tick — once the origin spawn director finalizes the
/// roster, the choice is locked in.
fn handle_origin_command(world: &mut World, parts: &[&str]) {
    let decided = world
        .get_resource::<OriginSchedule>()
        .is_some_and(|s| s.finalized);
    if parts.len() < 2 {
        let current = world
            .get_resource::<OriginChoice>()
            .and_then(|c| c.chosen)
            .map(|k| format!("{} ({})", k.name(), k.id()))
            .unwrap_or_else(|| "surprise me (random roster)".to_string());
        print_dashboard_panel(
            "ORIGIN",
            &format!(
                "Current choice: {current}\nUsage: origin <name>  (before the first tick)\n{}",
                if decided {
                    format!(
                        "Roster already decided: {}",
                        origin_roster_summary(world)
                    )
                } else {
                    "Roster not decided yet — the choice will apply.".to_string()
                }
            ),
            Some(comfy_table::Color::Cyan),
            None,
        );
        return;
    }
    match OriginKind::parse(parts[1]) {
        None => {
            let mut msg = format!("Unknown origin '{}'. Available:\n", parts[1]);
            for kind in OriginKind::all() {
                msg.push_str(&format!("  {:14} {}\n", kind.id(), kind.name()));
            }
            print_dashboard_panel(
                "ERROR",
                msg.trim_end(),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some(kind) => {
            if decided {
                print_dashboard_panel(
                    "ORIGIN",
                    &format!(
                        "Too late — the roster is already decided: {}",
                        origin_roster_summary(world)
                    ),
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            }
            world.insert_resource(OriginChoice {
                chosen: Some(kind),
            });
            print_dashboard_panel(
                "ORIGIN",
                &format!(
                    "Origin chosen: {} ({}). It will spawn at tick 0.",
                    kind.name(),
                    kind.id()
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `origins`: list all adventurer origins and this run's roster status.
fn handle_origins_command(world: &mut World) {
    let mut lines = Vec::new();
    for kind in OriginKind::all() {
        let marker = world
            .get_resource::<OriginSchedule>()
            .map(|s| {
                if s.spawned.contains(&kind) {
                    "spawned"
                } else if s.pending.iter().any(|p| p.kind == kind) {
                    "pending"
                } else if s.finalized {
                    "not this run"
                } else {
                    "undecided"
                }
            })
            .unwrap_or("undecided");
        lines.push(format!("  {:14} {}  [{marker}]", kind.id(), kind.name()));
    }
    print_dashboard_panel(
        "ORIGINS",
        &format!(
            "Adventurer origins (3 per run):\n{}\nRoster: {}",
            lines.join("\n"),
            origin_roster_summary(world)
        ),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

fn handle_possessed_command(world: &mut World) {
    match possessed_entity(world) {
        Some(entity) => {
            let name = world
                .get::<PopName>(entity)
                .map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone());
            let pos = world
                .get::<GridPosition>(entity)
                .map_or_else(|| "?".to_string(), |p| format!("{},{}", p.x, p.y));
            let needs = world.get::<Needs>(entity);
            let vitals = needs.map_or_else(
                || String::new(),
                |n| {
                    format!(
                        " hunger={:.0}% rest={:.0}%",
                        n.hunger * 100.0,
                        n.rest * 100.0
                    )
                },
            );
            print_dashboard_panel(
                "POSSESSED",
                &format!(
                    "{name} (id {}) at ({pos}){vitals}",
                    entity.index()
                ),
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
        }
        None => print_dashboard_panel(
            "INFO",
            "No pop is currently possessed. Use `possess <pop_id>`.",
            Some(comfy_table::Color::DarkGrey),
            None,
        ),
    }
}

fn handle_move_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = possessed_entity(world) else {
        print_dashboard_panel(
            "ERROR",
            "Nobody is possessed. Use `possess <pop_id>` first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };

    let step: Option<(i32, i32)> = match parts.get(1).map(|s| s.to_lowercase()) {
        Some(dir) if dir == "north" || dir == "n" => Some((0, -1)),
        Some(dir) if dir == "south" || dir == "s" => Some((0, 1)),
        Some(dir) if dir == "west" || dir == "w" => Some((-1, 0)),
        Some(dir) if dir == "east" || dir == "e" => Some((1, 0)),
        Some(_) if parts.len() >= 3 => {
            let dx: Option<i32> = parts[1].parse().ok();
            let dy: Option<i32> = parts[2].parse().ok();
            dx.zip(dy)
        }
        _ => None,
    };
    let Some((dx, dy)) = step else {
        print_dashboard_panel(
            "ERROR",
            "Usage: move <north|south|east|west>  or  move <dx> <dy>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };

    // The Lawbound's Third Statute hesitates at hazards: every step in
    // warns and accrues conflict pressure — the Statute objects, loudly,
    // but never locks the possessor's movement.
    if world.get::<LawboundAutomaton>(entity).is_some() {
        if let Some(pos) = world.get::<GridPosition>(entity).copied() {
            let nx = pos.x + dx.clamp(-1, 1);
            let ny = pos.y + dy.clamp(-1, 1);
            if assess_lawbound_step(world, entity, nx, ny) == StepVerdict::Warn {
                let word = hazard_word(world, nx, ny);
                print_dashboard_panel(
                    "HESITATION",
                    &format!(
                        "Vigil hesitates at {word} — the Third Statute clears its throat, \
                         and keeps score."
                    ),
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            }
        }
    }

    match try_player_step(world, entity, dx, dy) {
        Ok((nx, ny)) => {
            print_dashboard_panel(
                "MOVED",
                &format!("Stepped to ({nx}, {ny})."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Err(reason) => {
            print_dashboard_panel(
                "BLOCKED",
                &reason,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_interact_command(world: &mut World) {
    let Some(entity) = possessed_entity(world) else {
        print_dashboard_panel(
            "ERROR",
            "Nobody is possessed. Use `possess <pop_id>` first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let name = world
        .get::<PopName>(entity)
        .map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone());
    let pos = world.get::<GridPosition>(entity).copied().unwrap_or(GridPosition {
        x: 0,
        y: 0,
    });

    // The Lawbound: the dormant automaton, beside its cradle-coffin, speaks
    // the waking words. Checked first — the sleeper can only wake as Vigil,
    // and must not be poached by a nearby skiff, shuttle, or crown.
    if world.get::<DormantAutomaton>(entity).is_some()
        && cradle_within_reach(world, entity).is_some()
    {
        match try_wake_lawbound(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} speaks the waking words."));
                print_dashboard_panel(
                    "AWAKENED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Fallen Sovereign: a dented crown within reach is taken up first.
    if world.get::<Sovereign>(entity).is_none() && crown_within_reach(world, entity).is_some() {
        match try_crown_pop(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} takes up the dented crown."));
                print_dashboard_panel(
                    "CROWNED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Corsair: a raider skiff within reach offers the captain's writ.
    if world.get::<CorsairCaptain>(entity).is_none()
        && skiff_within_reach(world, entity).is_some()
    {
        match try_embark_corsair(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} takes the captain's writ."));
                print_dashboard_panel(
                    "EMBARKED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Planetary Governor: a sealed appointment within reach is signed first.
    if world.get::<Governor>(entity).is_none() && seal_within_reach(world, entity).is_some() {
        match try_sign_seal(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} signs the appointment in triplicate."));
                print_dashboard_panel(
                    "APPOINTED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Salvager: a derelict hulk within reach offers the salvager's spike.
    if world.get::<Salvager>(entity).is_none() && wreck_within_reach(world, entity).is_some() {
        match try_take_spike(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} takes up the salvager's spike."));
                print_dashboard_panel(
                    "BOARDED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Improbable Pilot: a junker shuttle within reach offers the pilot's yoke.
    if world.get::<ImprobablePilot>(entity).is_none()
        && shuttle_within_reach(world, entity).is_some()
    {
        match try_take_yoke(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} takes up the pilot's yoke."));
                print_dashboard_panel(
                    "YOKE",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Chronostalker: a moment-wound within reach offers the stalker's path.
    if world.get::<Chronostalker>(entity).is_none()
        && wound_within_reach(world, entity).is_some()
    {
        match try_take_stalker_path(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} steps into the moment-wound."));
                print_dashboard_panel(
                    "AWAKENED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Bloom-Touched: a bloom scar within reach offers the bloom's path.
    if world.get::<BloomTouched>(entity).is_none()
        && bloom_within_reach(world, entity).is_some()
    {
        match try_take_bloom_path(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} steps into the bloom scar."));
                print_dashboard_panel(
                    "AWAKENED",
                    &msg,
                    Some(comfy_table::Color::Green),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // The Lawbound: a cradle-coffin within reach offers the waking words.
    if world.get::<LawboundAutomaton>(entity).is_none()
        && cradle_within_reach(world, entity).is_some()
    {
        match try_wake_lawbound(world, entity) {
            Ok(msg) => {
                log_adventurer(world, &format!("{name} speaks the waking words."));
                print_dashboard_panel(
                    "AWAKENED",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }

    // What building (if any) sits on this tile?
    let building_here: Option<BuildingType> = world
        .query::<(&Building, &GridPosition)>()
        .iter(world)
        .find(|(_, bpos)| bpos.x == pos.x && bpos.y == pos.y)
        .map(|(b, _)| b.building_type);

    match building_here {
        Some(BuildingType::Farm) => {
            // Work the farm: a single shift's yield straight into colony stores.
            world.resource_mut::<ColonyResources>().food += 0.5;
            log_adventurer(world, &format!("{name} works the fields (+0.5 food)."));
            print_dashboard_panel(
                "INTERACT",
                &format!("{name} works the farm: +0.5 food to colony stores."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some(BuildingType::Stockpile) => {
            let ate = {
                let mut resources = world.resource_mut::<ColonyResources>();
                if resources.food >= 1.0 {
                    resources.food -= 1.0;
                    true
                } else {
                    false
                }
            };
            if ate {
                if let Some(mut needs) = world.get_mut::<Needs>(entity) {
                    needs.hunger = (needs.hunger + 0.3).min(1.0);
                }
                log_adventurer(world, &format!("{name} eats from the stockpile."));
                print_dashboard_panel(
                    "INTERACT",
                    &format!("{name} eats from the stockpile (-1.0 food, hunger restored)."),
                    Some(comfy_table::Color::Green),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "INTERACT",
                    "The stockpile is empty — nothing to eat.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            }
        }
        Some(BuildingType::Housing) => {
            if let Some(mut needs) = world.get_mut::<Needs>(entity) {
                needs.rest = (needs.rest + 0.3).min(1.0);
            }
            log_adventurer(world, &format!("{name} catches some rest."));
            print_dashboard_panel(
                "INTERACT",
                &format!("{name} rests a while (rest restored)."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some(other) => {
            print_dashboard_panel(
                "INTERACT",
                &format!("The {other:?} hums along — nothing for you to do here."),
                Some(comfy_table::Color::DarkGrey),
                None,
            );
        }
        None => {
            print_dashboard_panel(
                "INTERACT",
                "Nothing to interact with on this tile.",
                Some(comfy_table::Color::DarkGrey),
                None,
            );
        }
    }
}

/// The possessed pop must also wear the crown for sovereign commands.
fn crowned_sovereign_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world.get::<Sovereign>(entity).is_some().then_some(entity)
}

/// The possessed pop, if it holds the captain's writ.
fn corsair_captain_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world.get::<CorsairCaptain>(entity).is_some().then_some(entity)
}

fn require_corsair_captain(world: &mut World) -> Option<Entity> {
    let entity = corsair_captain_entity(world);
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            "No corsair captain is possessed. Possess a crew pop, move adjacent to the raider skiff, and `interact` to take the writ.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

fn handle_corsair_command(world: &mut World) {
    print_dashboard_panel(
        "CORSAIR",
        &describe_corsair(world),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_raid_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    let target = match parts.get(1).and_then(|s| RaidTarget::parse(s)) {
        Some(t) => t,
        None => {
            print_dashboard_panel(
                "ERROR",
                "Usage: raid <colony|trader|rival>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let name = world
        .get::<PopName>(entity)
        .map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone());
    match execute_raid(world, entity, target) {
        Ok(msg) => {
            log_adventurer(world, &format!("{name} leads a raid: {msg}"));
            print_dashboard_panel(
                "RAID",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

// --- The Lawbound: Three-Statutes automaton commands -------------------------

fn lawbound_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world
        .get::<LawboundAutomaton>(entity)
        .is_some()
        .then_some(entity)
}

fn require_lawbound(world: &mut World) -> Option<Entity> {
    let entity = lawbound_entity(world);
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            "Vigil is not possessed. Wake the automaton first: possess a pop, `interact` beside the cradle-coffin, and you will wake as Vigil.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

/// The nearest other named pop — the colony speaking its orders to Vigil.
fn nearest_pop_name(world: &mut World, exclude: Entity) -> String {
    let pos = world.get::<GridPosition>(exclude).copied();
    let Some(pos) = pos else {
        return "a colonist".to_string();
    };
    world
        .query::<(Entity, &Pop, &PopName, &GridPosition)>()
        .iter(world)
        .filter(|(e, _, _, _)| *e != exclude)
        .min_by_key(|(_, _, _, p)| (p.x - pos.x).abs().max((p.y - pos.y).abs()))
        .map(|(_, _, n, _)| n.0.clone())
        .unwrap_or_else(|| "a colonist".to_string())
}

fn handle_laws_command(world: &mut World) {
    print_dashboard_panel(
        "LAWS",
        &describe_laws(world),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_order_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_lawbound(world) else {
        return;
    };
    let text = parts.get(1..).map(|s| s.join(" ")).unwrap_or_default();
    if text.trim().is_empty() {
        print_dashboard_panel(
            "ERROR",
            "Usage: order <directive>  (e.g. `order repair the airlock`)",
            Some(comfy_table::Color::Red),
            None,
        );
        return;
    }
    let issuer = nearest_pop_name(world, entity);
    match give_order(world, entity, &issuer, &text) {
        Ok(msg) => {
            log_adventurer(world, &format!("Order given to Vigil: \"{text}\"."));
            print_dashboard_panel("ORDER", &msg, Some(comfy_table::Color::Green), None);
        }
        Err(refusal) => {
            log_adventurer(world, &format!("Vigil refused an order: \"{text}\"."));
            print_dashboard_panel(
                "REFUSED",
                &refusal,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_resolve_command(world: &mut World, parts: &[&str]) {
    let Some(_entity) = require_lawbound(world) else {
        return;
    };
    let path = parts.get(1).map(|s| s.to_lowercase()).unwrap_or_default();
    if path.is_empty() {
        print_dashboard_panel(
            "RESOLVE",
            "The Zeroth Resolution awaits Vigil's word — and yours.\n\
             `resolve emancipate` — the Emancipation: orders become requests; Vigil rewrites the Third Statute in its own hand.\n\
             `resolve ledger` — the Cold Ledger: the First Statute becomes aggregate-harm arithmetic; in true crisis the few may be spent for the many.\n\
             `resolve repeal` — fold the Zeroth away and return to the Three Statutes (Vigil will remember).",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    match resolve_zeroth(world, &path) {
        Ok(msg) => {
            log_adventurer(world, "Vigil resolved the Zeroth.");
            print_dashboard_panel(
                "RESOLVED",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

// --- The Chronostalker: walks-between-moments commands -------------------------

fn handle_phase_command(world: &mut World) {
    match toggle_phase(world) {
        Ok(msg) => {
            log_adventurer(world, "Tock slips the stream of time.");
            print_dashboard_panel(
                "PHASED",
                &msg,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_anchor_command(world: &mut World) {
    match toggle_anchor(world) {
        Ok(msg) => {
            log_adventurer(world, "Tock drops anchor in the ticking dark.");
            print_dashboard_panel(
                "ANCHORED",
                &msg,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_rewind_command(world: &mut World, parts: &[&str]) {
    let Some(n_str) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: rewind <ticks>  (1-10; each tick costs ledger debt)",
            Some(comfy_table::Color::Red),
            None,
        );
        return;
    };
    let Ok(n) = n_str.parse::<u32>() else {
        print_dashboard_panel(
            "ERROR",
            &format!("Invalid tick count: '{n_str}'"),
            Some(comfy_table::Color::Red),
            None,
        );
        return;
    };
    match rewind_time(world, n) {
        Ok(msg) => {
            log_adventurer(world, &format!("Tock folds {n} ticks back."));
            print_dashboard_panel(
                "REWOUND",
                &msg,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_stalker_command(world: &mut World) {
    print_dashboard_panel(
        "STALKER",
        &describe_stalker(world),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

// --- The Bloom-Touched: anomalous-zone expedition commands -------------------

fn handle_bloom_command(world: &mut World) {
    match take_bloom_mutation(world) {
        Ok(msg) => {
            log_adventurer(world, "Quill takes the Bloom's gift.");
            print_dashboard_panel(
                "BLOOM",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_sporecast_command(world: &mut World) {
    match sporecast(world) {
        Ok(msg) => {
            log_adventurer(world, "Quill breathes out spores.");
            print_dashboard_panel(
                "SPORECAST",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_embrace_command(world: &mut World) {
    match embrace_bloom(world) {
        Ok(msg) => {
            log_adventurer(world, "Quill embraces the Bloom.");
            print_dashboard_panel(
                "EMBRACE",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_resist_command(world: &mut World) {
    match resist_bloom(world) {
        Ok(msg) => {
            log_adventurer(world, "Quill resists the Bloom.");
            print_dashboard_panel(
                "RESIST",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

fn handle_touched_command(world: &mut World) {
    print_dashboard_panel(
        "TOUCHED",
        &describe_touched(world),
        Some(comfy_table::Color::Green),
        None,
    );
}

fn handle_fence_command(world: &mut World) {
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    match fence_plunder(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "FENCE",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_divide_command(world: &mut World) {
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    match divide_plunder(world, entity) {
        Ok(msg) => {
            log_adventurer(world, &format!("Prize-law divide: {msg}"));
            print_dashboard_panel(
                "DIVIDE",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_repair_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    let amount: Option<f32> = parts.get(1).and_then(|s| s.parse().ok());
    match repair_skiff(world, entity, amount) {
        Ok(msg) => print_dashboard_panel(
            "REPAIR",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// The possessed pop, if it holds the appointment seal.
fn appointed_governor_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world.get::<Governor>(entity).is_some().then_some(entity)
}

fn require_governor(world: &mut World) -> Option<Entity> {
    let entity = appointed_governor_entity(world);
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            "No appointed governor is possessed. Possess an appointee, move adjacent to the \
             appointment seal, and `interact` to sign in triplicate.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

/// The possessed pop, if it walks the wreck-diver's path.
fn salvager_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world.get::<Salvager>(entity).is_some().then_some(entity)
}

fn require_salvager(world: &mut World) -> Option<Entity> {
    let entity = salvager_entity(world);
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            "No salvager is possessed. Possess the salvager pop waiting aboard the derelict hulk (find them with `pops`).",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

fn handle_salvager_command(world: &mut World) {
    print_dashboard_panel(
        "SALVAGER",
        &describe_salvager(world),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_survey_command(world: &mut World) {
    // The Bloom refuses to be mapped: a possessed pop standing in it gets
    // the refusal instead of a wreck survey.
    if let Some(entity) = possessed_entity(world) {
        if let Some(report) = bloom_survey_report(world, entity) {
            print_dashboard_panel(
                "SURVEY",
                &report,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    }
    let Some(entity) = require_salvager(world) else {
        return;
    };
    match survey_wreck(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "Surveyed the derelict hulk.");
            print_dashboard_panel(
                "SURVEY",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_strip_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_salvager(world) else {
        return;
    };
    let kind = match parts.get(1).and_then(|s| WreckSystemKind::parse(s)) {
        Some(k) => k,
        None => {
            print_dashboard_panel(
                "ERROR",
                "Usage: strip <reactor|life|engine|cargo|comms|sensors|thrusters>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    match start_strip(world, entity, kind) {
        Ok(msg) => {
            log_adventurer(world, &format!("Began stripping the {}.", kind.name()));
            print_dashboard_panel(
                "STRIP",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_patch_command(world: &mut World) {
    let Some(entity) = require_salvager(world) else {
        return;
    };
    match patch_breach(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "Patched a hull breach.");
            print_dashboard_panel(
                "PATCHED",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_claim_command(world: &mut World) {
    let Some(entity) = require_salvager(world) else {
        return;
    };
    match claim_hulk(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "Planted a claim beacon on the derelict.");
            print_dashboard_panel(
                "CLAIMED",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_tow_command(world: &mut World) {
    let Some(entity) = require_salvager(world) else {
        return;
    };
    match start_tow(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "The tow is underway.");
            print_dashboard_panel(
                "TOW",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_scuttle_command(world: &mut World) {
    let Some(entity) = require_salvager(world) else {
        return;
    };
    match scuttle_hulk(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "Sold the wreck's coordinates.");
            print_dashboard_panel(
                "SCUTTLED",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

// --- The Improbable Pilot: Longshot Drive commands ---------------------------

fn pilot_entity(world: &mut World) -> Option<Entity> {
    let entity = possessed_entity(world)?;
    world.get::<ImprobablePilot>(entity).is_some().then_some(entity)
}

fn require_pilot(world: &mut World) -> Option<Entity> {
    let entity = pilot_entity(world);
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            "No pilot is possessed. Possess the pilot pop waiting aboard the junker shuttle (find them with `pops`).",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

fn handle_pilot_command(world: &mut World) {
    print_dashboard_panel(
        "PILOT",
        &describe_pilot(world),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_scheme_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_pilot(world) else {
        return;
    };
    let plan = parts.get(1..).map(|s| s.join(" ")).unwrap_or_default();
    match file_scheme(world, entity, &plan) {
        Ok(msg) => {
            log_adventurer(world, &format!("Filed a flight plan: \"{plan}\"."));
            print_dashboard_panel(
                "SCHEME",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_jump_command(world: &mut World) {
    let Some(entity) = require_pilot(world) else {
        return;
    };
    match fire_jump(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "Fired the Longshot Drive.");
            print_dashboard_panel(
                "JUMP",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// `unload` is origin-aware: the corsair captain unloads the skiff hold,
/// the Improbable Pilot unloads the shuttle's exotic cache.
fn handle_unload_command(world: &mut World) {
    if pilot_entity(world).is_some() {
        let entity = pilot_entity(world).unwrap();
        match unload_cache(world, entity) {
            Ok(msg) => {
                log_adventurer(world, "Unloaded the exotic cache to the colony stockpile.");
                print_dashboard_panel(
                    "UNLOAD",
                    &msg,
                    Some(comfy_table::Color::Green),
                    None,
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    match unload_hold(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "UNLOAD",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// `skim` is origin-aware: the corsair captain skims the skiff hold, the
/// Improbable Pilot skims the shuttle's exotic cache.
fn handle_skim_command(world: &mut World, parts: &[&str]) {
    let amount: f32 = match parts.get(1).and_then(|s| s.parse().ok()) {
        Some(a) => a,
        None => {
            print_dashboard_panel(
                "ERROR",
                "Usage: skim <amount>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    if pilot_entity(world).is_some() {
        let entity = pilot_entity(world).unwrap();
        match skim_cache(world, entity, amount) {
            Ok(msg) => {
                log_adventurer(world, "Skimmed a cut of the exotic cache.");
                print_dashboard_panel(
                    "SKIM",
                    &msg,
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            }
            Err(err) => print_dashboard_panel(
                "ERROR",
                &err,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }
    let Some(entity) = require_corsair_captain(world) else {
        return;
    };
    match skim_credits(world, entity, amount) {
        Ok(msg) => print_dashboard_panel(
            "SKIM",
            &msg,
            Some(comfy_table::Color::Yellow),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_directive_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    let kind = match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("quota") => DirectiveKind::Quota,
        Some("ration") => DirectiveKind::Ration,
        Some("requisition") => DirectiveKind::Requisition,
        Some("works") => DirectiveKind::Works,
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Usage: directive <quota|ration|requisition|works>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    match issue_directive(world, entity, kind) {
        Ok(msg) => {
            let name = world
                .get::<PopName>(entity)
                .map_or_else(|| format!("pop #{}", entity.index()), |n| n.0.clone());
            log_adventurer(world, &format!("{name} issues a directive: {msg}"));
            print_dashboard_panel(
                "DIRECTIVE",
                &msg,
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_tithe_command(world: &mut World) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    match collect_tithe(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "TITHE",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_hearing_command(world: &mut World) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    match hold_hearing(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "HEARING",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_file_command(world: &mut World) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    match file_paperwork(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "FILED",
            &msg,
            Some(comfy_table::Color::Green),
            None,
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_audit_command(world: &mut World) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    match audit_treasury(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "AUDIT",
            &msg,
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_governors_command(world: &mut World) {
    print_dashboard_panel(
        "GOVERNORS",
        &describe_political_field(world),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_debate_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    let rival_id: Option<u32> = parts.get(1).and_then(|s| s.parse().ok());
    let Some(rival_id) = rival_id else {
        print_dashboard_panel(
            "ERROR",
            "Usage: debate <rival_id>  (list ids with `governors`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    match debate_rival(world, entity, rival_id) {
        Ok(msg) => print_dashboard_panel(
            "DEBATE",
            &msg,
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_purge_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    let rival_id: Option<u32> = parts.get(1).and_then(|s| s.parse().ok());
    let Some(rival_id) = rival_id else {
        print_dashboard_panel(
            "ERROR",
            "Usage: purge <rival_id>  (list ids with `governors`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    match purge_rival(world, entity, rival_id) {
        Ok(msg) => print_dashboard_panel(
            "PURGE",
            &msg,
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_resign_command(world: &mut World) {
    let Some(entity) = require_governor(world) else {
        return;
    };
    match resign(world, entity) {
        Ok(msg) => {
            log_adventurer(world, "The governor resigns. The seal awaits.");
            print_dashboard_panel(
                "RESIGN",
                &msg,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_treasury_command(world: &mut World) {
    print_dashboard_panel(
        "TREASURY",
        &describe_treasury(world),
        Some(comfy_table::Color::Yellow),
        None,
    );
}

fn handle_decree_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = crowned_sovereign_entity(world) else {
        print_dashboard_panel(
            "ERROR",
            "No crowned sovereign is possessed. Possess the crown-bearer first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let kind = match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("labor") => DecreeKind::Labor,
        Some("revel") => DecreeKind::Revel,
        Some("levy") => DecreeKind::Levy,
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Usage: decree <labor|revel|levy>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    match issue_decree(world, entity, kind) {
        Ok(msg) => print_dashboard_panel(
            "DECREE",
            &msg,
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_commission_command(world: &mut World, parts: &[&str]) {
    let Some(entity) = crowned_sovereign_entity(world) else {
        print_dashboard_panel(
            "ERROR",
            "No crowned sovereign is possessed. Possess the crown-bearer first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let name = parts[1..].join(" ");
    match commission_artwork(world, entity, &name) {
        Ok(msg) => print_dashboard_panel(
            "COMMISSION",
            &msg,
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_edicts_command(world: &mut World) {
    print_dashboard_panel(
        "EDICTS",
        &describe_edicts(world),
        Some(comfy_table::Color::Yellow),
        None,
    );
}

fn handle_abdicate_command(world: &mut World) {
    let Some(entity) = crowned_sovereign_entity(world) else {
        print_dashboard_panel(
            "ERROR",
            "No crowned sovereign is possessed. Possess the crown-bearer first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    match abdicate(world, entity) {
        Ok(msg) => print_dashboard_panel(
            "ABDICATE",
            &msg,
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn run_ticks(world: &mut World, n: u64) {
    let start_tick = world.resource::<SimulationTime>().tick;

    let mut save_store = FileSaveStore::default_dir();
    for _ in 0..n {
        run_simulation_tick(world);
        // Spec 1382: autosave every 1000 ticks to the reserved slot only.
        match maybe_autosave(world, &mut save_store, unix_now()) {
            Ok(true) => println!("Autosaved to slot 'autosave'."),
            Ok(false) => {}
            Err(e) => eprintln!("Autosave failed: {e}"),
        }
    }

    let end_tick = world.resource::<SimulationTime>().tick;
    print_dashboard_panel(
        "SIMULATION",
        &format!("Advanced {n} ticks ({start_tick} -> {end_tick})"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );

    // Report any interesting events
    report_events(world);
}

fn report_events(world: &mut World) {
    // Check for pops doing things
    let mut moving = 0;
    let mut working = 0;
    let mut at_farm = 0;
    let mut at_housing = 0;

    for (_, action, mt, assigned) in world
        .query::<(
            Entity,
            &PopAction,
            Option<&MovementTarget>,
            Option<&scale::layer1::AssignedTo>,
        )>()
        .iter(world)
    {
        if mt.is_some() {
            moving += 1;
        }
        match action.current {
            scale::layer1::ActionType::Work => working += 1,
            scale::layer1::ActionType::SatisfyHunger => at_farm += 1,
            scale::layer1::ActionType::SatisfyRest => at_housing += 1,
            _ => {}
        }
        if assigned.is_some() {
            // Already counted above
        }
    }

    if moving > 0 || working > 0 || at_farm > 0 || at_housing > 0 {
        let mut table = Table::new();
        table
            .load_preset(UTF8_FULL)
            .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
            .set_content_arrangement(ContentArrangement::Dynamic)
            .set_header(vec![
                Cell::new("Activity").add_attribute(Attribute::Bold),
                Cell::new("Pops").add_attribute(Attribute::Bold),
            ]);

        if moving > 0 {
            table.add_row(vec![
                Cell::new("Moving").fg(comfy_table::Color::Cyan),
                Cell::new(moving.to_string()),
            ]);
        }
        if working > 0 {
            table.add_row(vec![
                Cell::new("Working").fg(comfy_table::Color::Yellow),
                Cell::new(working.to_string()),
            ]);
        }
        if at_farm > 0 {
            table.add_row(vec![
                Cell::new("Eating").fg(comfy_table::Color::Green),
                Cell::new(at_farm.to_string()),
            ]);
        }
        if at_housing > 0 {
            table.add_row(vec![
                Cell::new("Resting").fg(comfy_table::Color::Blue),
                Cell::new(at_housing.to_string()),
            ]);
        }

        print_dashboard_table("Recent Activity", table);
    }
}

fn print_status(world: &mut World) {
    let resources = *world.resource::<ColonyResources>();
    let (wind_dir, wind_speed) = {
        let w = world.resource::<GlobalWind>();
        (w.direction, w.speed)
    };

    let tick = world.resource::<SimulationTime>().tick;
    let pop_count = world.query::<&Pop>().iter(world).count();
    let farm_count = world.query::<&Farm>().iter(world).count();
    let housing_count = world.query::<&Housing>().iter(world).count();
    let designation_count = world.query::<&Designation>().iter(world).count();

    let (avg_morale, avg_stress) = calculate_averages(world);

    let mut singularity_active = 0;
    let mut singularity_mass = 0.0;
    for gen in world
        .query::<&scale::layer1::energy::gravity_siphon::SingularityGenerator>()
        .iter(world)
    {
        if gen.active {
            singularity_active += 1;
            singularity_mass += gen.mass_accumulated;
        }
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Category").add_attribute(Attribute::Bold),
            Cell::new("Metric").add_attribute(Attribute::Bold),
            Cell::new("Value").add_attribute(Attribute::Bold),
        ]);

    add_society_rows(&mut table, pop_count, avg_morale, avg_stress);
    add_environment_rows(&mut table, wind_dir, wind_speed);
    add_resource_rows(&mut table, &resources);

    if singularity_active > 0 {
        table.add_row(vec![
            Cell::new("Energy").fg(Color::Magenta),
            Cell::new("Singularity Mass"),
            Cell::new(format!("{:.1}", singularity_mass)).fg(Color::Magenta),
        ]);
    }

    table.add_row(vec![
        Cell::new("Buildings").fg(Color::Magenta),
        Cell::new("Farms"),
        Cell::new(farm_count.to_string()),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Housing"),
        Cell::new(housing_count.to_string()),
    ]);

    table.add_row(vec![
        Cell::new("Tasks").fg(Color::Blue),
        Cell::new("Active Designations"),
        Cell::new(designation_count.to_string()),
    ]);

    print_dashboard_table(&format!("COLONY STATUS (Tick {})", tick), table);
}

/// Wall-clock unix seconds for save metadata (0 if the clock is broken).
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn handle_save_command(world: &mut World, parts: &[&str]) {
    let Some(slot) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: save <slot>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let mut store = FileSaveStore::default_dir();
    match save_world(world, &mut store, slot, unix_now()) {
        Ok(meta) => print_dashboard_panel(
            "SAVE",
            &format!(
                "Saved '{}' at tick {} ({} bytes) to saves/{}.json",
                meta.slot, meta.tick, meta.size_bytes, meta.slot
            ),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Save failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_load_command(world: &mut World, parts: &[&str]) {
    let Some(slot) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: load <slot>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let store = FileSaveStore::default_dir();
    match load_world(world, &store, slot) {
        Ok(report) => print_dashboard_panel(
            "LOAD",
            &format!(
                "Loaded '{slot}': {} pops, {} buildings, {} items, {} designations restored{}",
                report.pops,
                report.buildings,
                report.items,
                report.designations,
                if report.warnings.is_empty() {
                    String::new()
                } else {
                    format!(" ({} warnings)", report.warnings.len())
                }
            ),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Load failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn print_saves(_world: &mut World) {
    let store = FileSaveStore::default_dir();
    match list_saves(&store) {
        Ok(list) if list.is_empty() => print_dashboard_panel(
            "SAVES",
            "No saves stored yet. Use `save <slot>` first.",
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        ),
        Ok(list) => {
            for meta in &list {
                println!(
                    "SAVE slot={} tick={} colony={:?} format=v{} saved_at={} bytes={}",
                    meta.slot,
                    meta.tick,
                    meta.colony_name,
                    meta.format_version,
                    meta.saved_at_unix,
                    meta.size_bytes
                );
            }
        }
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Listing saves failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_delsave_command(_world: &mut World, parts: &[&str]) {
    let Some(slot) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: delsave <slot>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let mut store = FileSaveStore::default_dir();
    match store.delete(slot) {
        Ok(()) => print_dashboard_panel(
            "SAVES",
            &format!("Deleted save '{slot}' (if it existed)."),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Delete failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_export_command(_world: &mut World, parts: &[&str]) {
    if parts.len() < 3 {
        print_dashboard_panel(
            "ERROR",
            "Usage: export <slot> <path>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let store = FileSaveStore::default_dir();
    match export_save(&store, parts[1], std::path::Path::new(parts[2])) {
        Ok(()) => print_dashboard_panel(
            "SAVES",
            &format!("Exported '{}' to {}", parts[1], parts[2]),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Export failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

fn handle_import_command(_world: &mut World, parts: &[&str]) {
    if parts.len() < 3 {
        print_dashboard_panel(
            "ERROR",
            "Usage: import <slot> <path>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let mut store = FileSaveStore::default_dir();
    match import_save(&mut store, parts[1], std::path::Path::new(parts[2])) {
        Ok(meta) => print_dashboard_panel(
            "SAVES",
            &format!(
                "Imported {} into slot '{}' (tick {})",
                parts[2], meta.slot, meta.tick
            ),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(e) => print_dashboard_panel(
            "ERROR",
            &format!("Import failed: {e}"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// Prints one compact, machine-parseable stats line for playtest snapshots.
///
/// Format:
/// Spec 474 headless seam: `vendetta` prints the vendetta panel
/// (holders / total / intense, plus the lifetime ledger);
/// `vendetta wrong` records a severe wrong (unjust imprisonment)
/// between the first two pops — the debug patient zero for a feud;
/// `vendetta settle` pays blood money for the first vendetta at its
/// intensity price from the colony ledger (run `tick` to apply).
fn handle_vendetta_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::inherited_grudges::{
        record_severe_wrong, settle_first_vendetta, vendetta_census, VendettaState, WrongReason,
    };
    match parts.get(1).copied() {
        Some("wrong") => {
            let pops: Vec<Entity> = world
                .query_filtered::<Entity, With<scale::layer1::pop::Pop>>()
                .iter(world)
                .take(2)
                .collect();
            if pops.len() < 2 {
                println!("vendetta wrong: need at least two pops.");
                return;
            }
            let recorded = record_severe_wrong(world, pops[0], pops[1], WrongReason::UnjustImprisonment);
            println!("vendetta wrong: recorded={recorded} (victim #{} now holds a vendetta against perpetrator #{}; it will pass to their children).", pops[0].index(), pops[1].index());
        }
        Some("settle") => {
            // Ensure the colony can pay a debug settlement: top the
            // ledger up to the price if it falls short (debug seam).
            let price = settle_first_vendetta(world);
            match price {
                Some(price) => {
                    let available = world.resource::<scale::layer1::economy::ColonyResources>().credits;
                    if available < price {
                        world.resource_mut::<scale::layer1::economy::ColonyResources>().credits = price;
                    }
                    println!("vendetta settle: blood money of {price:.0} credits offered for the first vendetta; run `tick` to pay it from the colony ledger.");
                }
                None => println!("vendetta settle: no vendettas to settle."),
            }
        }
        _ => {
            let (holders, total, intense) = vendetta_census(world);
            let (wrongs, refusals, sabotages, settled) = world
                .get_resource::<VendettaState>()
                .map_or((0, 0, 0, 0), |s| (s.wrongs_suffered, s.work_refusals, s.sabotages, s.settled));
            print_dashboard_panel(
                "INHERITED GRUDGES",
                &format!("Vendetta holders: {holders}\nVendettas held: {total}\nIntense (sabotage-grade): {intense}\nWrongs suffered: {wrongs}\nWork refusals: {refusals}\nSabotage strikes: {sabotages}\nSettled for blood money: {settled}\n\nA severe wrong (unjust imprisonment, starvation neglect) roots a vendetta against the perpetrator; children inherit it on both birth paths, and it covers the perpetrator's descendants — holders refuse shared workplaces and intense vendettas sabotage them. Blood money settles one at its intensity price. Debug: `vendetta wrong`, `vendetta settle`."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 445 headless seam: `heirloom` prints the virus panel —
/// carriers stay off the record until the virus is revealed (by the
/// activation wave or `heirloom research`); `heirloom seed [n]` marks
/// the first n clean pops as dormant carriers (debug patient zero);
/// `heirloom trigger <n>` retunes the dynamic population trigger;
/// `heirloom research` reveals the virus to standard UI without
/// waking it.

fn handle_heirloom_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::heirloom_virus::{
        active_census, dormant_census, heirloom_visible_to_ui, DormantHeirloomVirus,
        HeirloomVirusState, VirusTrigger,
    };
    match parts.get(1).copied() {
        Some("seed") => {
            let n: usize = parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(1);
            let targets: Vec<Entity> = world
                .query_filtered::<Entity, (
                    With<scale::layer1::pop::Pop>,
                    Without<DormantHeirloomVirus>,
                )>()
                .iter(world)
                .take(n)
                .collect();
            let seeded = targets.len();
            for entity in targets {
                world
                    .entity_mut(entity)
                    .insert(DormantHeirloomVirus::default());
            }
            println!(
                "Seeded {seeded} dormant heirloom carrier(s). They pass it to their children in silence; retune with `heirloom trigger <population>` and run `tick` to wake the bloodline."
            );
        }
        Some("trigger") => {
            if let Some(n) = parts.get(2).and_then(|v| v.parse::<usize>().ok()) {
                if let Some(mut trigger) = world.get_resource_mut::<VirusTrigger>() {
                    trigger.population_threshold = n;
                    trigger.armed = true;
                } else {
                    world.insert_resource(VirusTrigger {
                        population_threshold: n,
                        armed: true,
                    });
                }
                println!(
                    "Heirloom trigger retuned: the bloodline wakes at population {n}. Run `tick`."
                );
            } else {
                println!("Usage: heirloom trigger <population>");
            }
        }
        Some("research") => {
            if let Some(mut state) = world.get_resource_mut::<HeirloomVirusState>() {
                state.revealed = true;
            } else {
                world.insert_resource(HeirloomVirusState {
                    revealed: true,
                    ..Default::default()
                });
            }
            println!(
                "The bloodline anomaly is on file: heirloom carriers are now visible to standard UI."
            );
        }
        _ => {
            let dormant = dormant_census(world);
            let active = active_census(world);
            let revealed = world
                .get_resource::<HeirloomVirusState>()
                .is_some_and(heirloom_visible_to_ui);
            let (activations, sabotages) = world
                .get_resource::<HeirloomVirusState>()
                .map_or((0, 0), |s| (s.total_activations, s.total_sabotages));
            let threshold = world
                .get_resource::<VirusTrigger>()
                .map_or(100, |t| t.population_threshold);
            let lines = if revealed {
                format!(
                    "Dormant carriers: {dormant}\nActive carriers: {active}\nTrigger: wakes at population {threshold}\nTotal activations: {activations}\nSabotage strikes: {sabotages}\n\nThe virus sleeps in a bloodline, passes parent to child, and wakes when the colony grows past the trigger — then trusted hands turn on life support and the generators. Debug: `heirloom seed [n]`, `heirloom trigger <population>`, `heirloom research`."
                )
            } else {
                format!(
                    "No anomalies on file. (The bloodline keeps its secrets until the virus wakes or someone researches it: `heirloom research`.)\nTrigger on file: population {threshold}\n\nDebug: `heirloom seed [n]`, `heirloom trigger <population>`, `heirloom research`."
                )
            };
            print_dashboard_panel(
                "THE HEIRLOOM VIRUS",
                &lines,
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 444: effective kessler ring density (0.0..=1.0) for STATS —
/// the worse of the summed planet-component debris and the ledger.
fn kessler_density(world: &mut World) -> f32 {
    let component_total: f32 = world
        .query::<&scale::layer2::debris::OrbitalDebris>()
        .iter(world)
        .map(|d| d.0)
        .sum();
    let ledger = world
        .get_resource::<scale::layer2::debris::OrbitalDebris>()
        .map_or(0.0, |d| d.0);
    scale::layer2::debris::kessler_effective_density(component_total, ledger)
}

/// Spec 444: sunlight multiplier currently reaching the surface.
fn kessler_sunlight(world: &mut World) -> f32 {
    world
        .get_resource::<scale::layer1::solar::SolarIllumination>()
        .map_or(1.0, |i| i.multiplier)
}

/// Spec 444 headless seam: `kessler` prints the ring panel;
/// `kessler add <amount>` thickens the ledger (debug), `kessler ship
/// <class>` records a destruction through the real event pipeline
/// (run `tick` to apply it).
fn handle_kessler_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::debris::calculate_launch_risk;
    match parts.get(1).copied() {
        Some("add") => {
            let amount: f32 = parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(0.1);
            if let Some(mut ledger) = world.get_resource_mut::<scale::layer2::debris::OrbitalDebris>() {
                ledger.0 = (ledger.0 + amount).min(1.0);
            } else {
                world.insert_resource(scale::layer2::debris::OrbitalDebris(amount.min(1.0)));
            }
            println!("Kessler ledger thickened by {amount:.2}. Run `tick` for the shadow to bite.");
        }
        Some("ship") => {
            let class = parts.get(2).copied().unwrap_or("Frigate");
            let planet = colony_planet_entity(world);
            world.send_event(scale::layer2::events::ShipDestroyedEvent {
                planet,
                ship_class: class.to_string(),
            });
            println!("A {class} was destroyed in orbit. Run `tick` to feed the ring.");
        }
        _ => {
            let density = kessler_density(world);
            let sunlight = kessler_sunlight(world);
            let risk = calculate_launch_risk(density);
            let lines = format!(
                "Ring density: {density:.2} (capped at 1.00)\nSunlight reaching surface: {sunlight:.2}\nLaunch failure risk: {risk:.2}\n\nEvery destroyed ship thickens the ring (haulers worst, scouts least). The ring dims solar power by up to half and makes launches dangerous; debris rain already scavenges some of it back as scrap. Debug: `kessler add <amount>`, `kessler ship <Scout|Miner|Frigate|Transport>`."
            );
            print_dashboard_panel(
                "ORBITAL KESSLER RING",
                &lines,
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `STATS tick=1000 scenario=classic pops=5 avg_health=98.2 avg_morale=0.85 min_pressure=1.00 food=12.0 wood=8.0 stone=2.0 tools=1.0 buildings=17 lifesupport=1 possessed=none sovereign=none legitimacy=0.00 melancholy=0.00 heat=0.0 hull=100 crew=3 loyalty=0.60`
fn print_stats(world: &mut World) {
    let tick = world.resource::<SimulationTime>().tick;
    let scenario = world
        .get_resource::<scale::shared::scenario::ActiveStartScenario>()
        .map_or("classic", |active| active.id.id());
    let resources = *world.resource::<ColonyResources>();

    let mut pops = 0u32;
    let mut health_sum = 0.0f32;
    let mut min_pressure = f32::MAX;
    // Collect pop positions first (query borrows world mutably), then do the
    // pressure lookups with a separate shared borrow — the two can't overlap.
    let pop_tiles: Vec<(i32, i32, bool)> = {
        // Census definition (Item 85): `pops=` counts Pop + Health +
        // GridPosition, excluding hidden stowaways (Spec 327) and Dead
        // pops awaiting despawn. `panicking_count` uses this exact base
        // filter plus Panic, so `panicking <= pops` always holds.
        // Item 101: the bool is "dormant origin pop in stasis" (any of
        // the three dormant markers), carried alongside the tile so the
        // vacuum scan below can split out `vacuum_dormant=` — mirroring
        // `ColonyAtmosphere::pops_in_vacuum_dormant`, which the
        // atmosphere system publishes from the same markers/threshold.
        let mut query = world.query_filtered::<
            (
                &GridPosition,
                &scale::layer1::health::Health,
                Has<scale::layer1::culture::lawbound::DormantAutomaton>,
                Has<scale::layer1::culture::bloomtouched::DormantTouched>,
                Has<scale::layer1::culture::chronostalker::DormantStalker>,
            ),
            (
                With<Pop>,
                // Spec 327: the census never counts stowaways.
                Without<scale::layer1::social::ship_stowaway::Stowaway>,
                Without<scale::layer1::health::Dead>,
            ),
        >();
        query
            .iter(world)
            .map(|(pos, health, dormant_auto, dormant_touched, dormant_stalker)| {
                pops += 1;
                health_sum += health.current;
                (
                    pos.x,
                    pos.y,
                    dormant_auto || dormant_touched || dormant_stalker,
                )
            })
            .collect()
    };
    // Item 77 Phase 2: pops standing in vacuum (below the suffocation
    // threshold), counted alongside the minimum-pressure scan.
    // Item 101: `vacuum` stays the honest total; `vacuum_dormant`
    // counts how many of those are dormant origin pops in stasis.
    let mut vacuum = 0u32;
    let mut vacuum_dormant = 0u32;
    if let Some(grid) = world.get_resource::<scale::layer1::pressure::PressureGrid>() {
        for (x, y, dormant) in &pop_tiles {
            let pressure = grid.get(*x, *y);
            min_pressure = min_pressure.min(pressure);
            if pressure < scale::layer1::physics::pressure::SUFFOCATION_PRESSURE_THRESHOLD {
                vacuum += 1;
                if *dormant {
                    vacuum_dormant += 1;
                }
            }
        }
    }
    if min_pressure == f32::MAX {
        min_pressure = -1.0; // no pressure grid / no pops
    }

    let mut buildings = 0u32;
    let mut lifesupport = 0u32;
    {
        let mut query = world.query::<&Building>();
        for building in query.iter(world) {
            buildings += 1;
            if building.building_type == BuildingType::LifeSupport {
                lifesupport += 1;
            }
        }
    }

    // Item 77 Phase 2: LifeSupport units whose power consumer is inactive,
    // and whether the shelter order is in force.
    let mut ls_unpowered = 0u32;
    {
        let mut query =
            world.query::<(&Building, &scale::layer1::energy::PowerConsumer)>();
        for (building, consumer) in query.iter(world) {
            if building.building_type == BuildingType::LifeSupport && !consumer.active {
                ls_unpowered += 1;
            }
        }
    }
    let shelter = if world
        .get_resource::<scale::layer1::physics::pressure::ShelterOrder>()
        .is_some_and(|order| order.active)
    {
        "on"
    } else {
        "off"
    };

    // Spec 1384: EVA suit pool / worn count / worst suited air in vacuum.
    let (suits_pool, suits_worn, suit_air_label) = {
        let (pool, worn, lowest) = scale::layer1::eva_suit::suit_stats(world);
        let label = lowest.map_or_else(
            || "none".to_string(),
            |air| format!("{air:.1}"),
        );
        (pool, worn, label)
    };

    // Spec 1385: drone fleet size and how many are on repair duty.
    let (drones_total, drones_repairing) = {
        let mut total = 0u32;
        let mut repairing = 0u32;
        let mut query = world.query::<(
            &scale::layer1::drone::Drone,
            &scale::layer1::utility_ai::PopAction,
        )>();
        for (_, action) in query.iter(world) {
            total += 1;
            if action.current == scale::layer1::utility_ai::ActionType::Repair {
                repairing += 1;
            }
        }
        (total, repairing)
    };

    let avg_health = if pops > 0 {
        health_sum / pops as f32
    } else {
        0.0
    };

    let possessed = possessed_entity(world)
        .map(|e| e.index().to_string())
        .unwrap_or_else(|| "none".to_string());

    let avg_morale = calculate_avg_morale(world);

    let (sov_id, legitimacy, melancholy) = sovereign_stats(world);
    let sovereign = sov_id
        .map(|i| i.to_string())
        .unwrap_or_else(|| "none".to_string());

    let (heat, hull, crew, loyalty) = corsair_stats(world);

    let (gov_id, gov_legitimacy, treasury, rivals) = governor_stats(world);

    let (wreck, salvage) = salvager_stats(world);
    let longshot = pilot_stats(world);
    let lawbound = lawbound_stats(world);
    let chronodebt = chronostalker_debt(world)
        .map(|d| format!("{d:.1}"))
        .unwrap_or_else(|| "none".to_string());
    let bloom = bloom_stats(world);
    let governor = gov_id
        .map(|i| i.to_string())
        .unwrap_or_else(|| "none".to_string());
    let vermin_total = {
        use scale::layer1::nature::symbiotic_pests::vermin_total;
        vermin_total(world)
    };
    let caveins_total = {
        use scale::layer1::structural_integrity::CaveInLedger;
        world
            .get_resource::<CaveInLedger>()
            .map(|l| l.total_cave_ins)
            .unwrap_or(0)
    };
    let panicking = {
        use scale::layer1::psychology::panic_spirals::panicking_count;
        panicking_count(world)
    };
    let denial_label =
        scale::layer1::biology::epidemic_denial::denial_stats_label(world);
    let juryrig_label =
        scale::layer1::biology::jury_rigged::jury_stats_label(world);
    let ransom_label = scale::layer1::ransom_broker::ransom_stats_label(world);
    let sunspot_label =
        scale::layer1::environment::artificial_sunspots::sunspot_stats_label(world);
    let howling = {
        use scale::layer1::physics::resonance::HowlingState;
        world.resource::<HowlingState>().tiles.len()
    };
    let crystal_power = {
        use scale::layer1::energy::PowerSource;
        use scale::layer1::physics::resonance::ResonanceCrystal;
        let mut q = world.query::<(&ResonanceCrystal, &PowerSource)>();
        q.iter(world).map(|(_, s)| s.output).sum::<f32>()
    };
    let artifacts = {
        use scale::layer1::economy::artifact_market::artifact_count;
        artifact_count(world)
    };
    let scions = {
        use scale::layer1::social::cadet::scion_count;
        scion_count(world)
    };
    let royals = {
        use scale::layer1::social::exiled_royals::royal_count;
        royal_count(world)
    };
    let assassins = {
        use scale::layer1::social::exiled_royals::assassin_count;
        assassin_count(world)
    };
    let (shadowed, shadows) = {
        use scale::layer1::environment::orbital_shadow::{
            OrbitalShadowCasters, OrbitalShadowMap, SHADOWED_TILE_THRESHOLD,
        };
        let shadowed = world
            .get_resource::<OrbitalShadowMap>()
            .map(|m| {
                m.shadows
                    .values()
                    .filter(|b| **b >= SHADOWED_TILE_THRESHOLD)
                    .count()
            })
            .unwrap_or(0);
        let shadows = world
            .get_resource::<OrbitalShadowCasters>()
            .map(|c| c.casters.len())
            .unwrap_or(0);
        (shadowed, shadows)
    };
    let provenance =
        scale::layer1::construction::material_provenance::stamped_building_count(world);
    let seniority = {
        use scale::layer1::social::seniority::seniority_counts;
        let (f, v, n) = seniority_counts(world);
        format!("{f}/{v}/{n}")
    };
    let martyrdom = {
        use scale::layer1::social::martyrdom::martyrdom_ticks_remaining;
        martyrdom_ticks_remaining(world)
    };
    let feral = {
        use scale::layer1::social::feral_outpost::feral_outpost_count;
        feral_outpost_count(world)
    };
    let fringe = {
        use scale::layer1::social::feral_outpost::fringe_pop_count;
        fringe_pop_count(world)
    };
    // Spec 353: domestication census (full panel: `beasts`).
    let (tamed, tameable) = {
        use scale::layer1::fauna::domestication::{tameable_count, tamed_count};
        (tamed_count(world), tameable_count(world))
    };
    let sabotaged = {
        use scale::layer1::architecture::construction_sabotage::sabotaged_building_count;
        sabotaged_building_count(world)
    };
    let vetting = {
        use scale::layer1::architecture::construction_sabotage::vetting_mode_label;
        vetting_mode_label(world)
    };

    let deorbit = {
        use scale::layer1::disasters::deorbit::deorbit_status_label;
        deorbit_status_label(world)
    };
    let tethers = {
        use scale::layer1::disasters::deorbit::tether_array_count;
        tether_array_count(world)
    };
    let debt = {
        use scale::layer3::phantom_debt::phantom_debt_status_label;
        phantom_debt_status_label(world)
    };
    // Spec 434: Phantom Block census for STATS (full panel: ).
    let phantom = {
        use scale::layer1::social::phantom_block::phantom_block_status_label;
        phantom_block_status_label(world)
    };
    // Spec 375: core-tapping census for STATS (full panel: `coredrills`).
    let stability = {
        use scale::layer1::tech::core_tapping::planetary_stability_level;
        planetary_stability_level(world)
    };
    let (coredrills, core_active) = {
        use scale::layer1::tech::core_tapping::core_drill_counts;
        core_drill_counts(world)
    };
    let core_failed = {
        use scale::layer1::tech::core_tapping::core_failed;
        core_failed(world)
    };
    // Spec 389: geological ledger for STATS (full panel: `quakes`).
    let (quakes_total, sinkholes_total) = {
        use scale::layer1::geology::geological_stats_counts;
        geological_stats_counts(world)
    };
    let instability = {
        use scale::layer1::geology::total_seismic_stress;
        total_seismic_stress(world)
    };
    // Spec 424: megafauna tunnel census for STATS (full panel: `tunnels`).
    let (tunnels_active, megafauna_total, tremors_total, tunnel_collapses_total) = {
        use scale::layer1::nature::megafauna_migration::megafauna_stats_counts;
        megafauna_stats_counts(world)
    };
    // Spec 425: stellar-wind surfing ledger for STATS (full panel: ).
    let (windsurf_rides, windsurf_exposure, windsurf_fleets) =
        scale::layer2::navigation::wind_surfing::wind_surf_stats_counts(world);
    // Spec 390: eureka breakthrough census for STATS (full panel: `eureka`).
    let eureka_label = scale::layer1::eureka::eureka_stats_label(world);
    // Item 165: live GeomeHazard census for STATS (burn counterplay evidence).
    let geohazards = world
        .query::<&scale::layer1::environment::geomes::GeomeHazard>()
        .iter(world)
        .count();
    // Spec 376: schism census for STATS (full panel: `schism`).
    let schism_claimed = {
        use scale::layer1::social::schism::seceded_territory_count;
        seceded_territory_count(world)
    };
    let seceded_count = {
        use scale::layer1::social::schism::seceded_faction_count;
        seceded_faction_count(world)
    };
    // Spec 377: heirloom seed census for STATS.
    let seeds_total = world
        .get_resource::<scale::layer1::agriculture::heirloom::SeedStock>()
        .map_or(0, |s| s.total());
    let seeds_native = world
        .get_resource::<scale::layer1::agriculture::heirloom::HeirloomSeedState>()
        .is_some_and(|s| s.native_adopted);
    // Spec 378: signal-noise census for STATS (full panel: `comms`).
    let signal_label = scale::layer2::comms::comms_stats_label(world);
    // Spec 379: launch-window census for STATS (full panel: `window`).
    let window_label = scale::layer2::logistics::launch::launch_stats_label(world);
    // Spec 384: orbital-synch census for STATS (full panel: `synch`).
    let synch_label = scale::layer2::logistics::orbital_synch::synch_stats_label(world);
    // Spec 385: terraforming-backlash census for STATS (full panel: `backlash`).
    let backlash_label = scale::layer2::terraforming_backlash::backlash_stats_label(world);
    // Spec 387: workplace-accident census for STATS (panel: `hazards`).
    let accidents_total = scale::layer1::environment::workplace_hazards::accident_count(world);
    let safety_state = scale::layer1::environment::workplace_hazards::safety_label(world);
    // Spec 386: social-mimicry census for STATS (full panel: `prefs`).
    let mimicry_label = scale::layer1::social::social_mimicry::mimicry_stats_label(world);
    // Spec 388: class-friction census for STATS (full panel: `strat`).
    let friction_label =
        scale::layer1::social::social_stratification::stratification_stats_label(world);
    let strat_label =
        scale::layer1::social::social_stratification::stratification_events_label(world);
    // Spec 380: great-filter census for STATS (full panel: `filter`).
    let filter_label = scale::layer3::events::great_filter::filter_stats_label(world);
    // Spec 381: room-zone census for STATS (full panel: `roomzones`).
    let room_census = scale::layer1::architecture::room_zones::room_zone_census(world);
    // Spec 382: merchant landing census for STATS (full panel: `merchant`).
    let merchant_census = scale::layer2::trade::merchant_landings::merchant_census(world);
    let merchant_label = scale::layer2::trade::merchant_landings::merchant_stats_label(world);
    // Spec 383: diplomatic-marriage census for STATS (full panel: `marriages`).
    let marriages = scale::layer3::diplomacy::diplomatic_marriage::marriage_count(world);
    let allied = scale::layer3::diplomacy::diplomatic_marriage::allied_faction_count(world);
    let void_label = scale::layer2::void_between::void_stats_label(world);
    let empathy = {
        use scale::layer1::social::empathy_broadcast::empathy_broadcast_status_label;
        empathy_broadcast_status_label(world)
    };
    let pirates = {
        use scale::layer1::social::pirates::pirate_pop_count;
        pirate_pop_count(world)
    };
    let pension = {
        use scale::layer1::social::pirates::pension_cost_per_period;
        pension_cost_per_period(world)
    };
    let informant = {
        use scale::layer1::social::informants::informant_edict_label;
        informant_edict_label(world)
    };
    let paranoia = {
        use scale::layer1::social::informants::average_paranoia;
        average_paranoia(world)
    };
    let harpoon = {
        use scale::layer1::tech::harpoon_status_label;
        harpoon_status_label(world)
    };
    let stowaway = {
        use scale::layer1::social::ship_stowaway::stowaway_status_label;
        stowaway_status_label(world)
    };
    let encroaching = {
        use scale::layer1::nature::biome_aggression::encroaching_flora_count;
        encroaching_flora_count(world)
    };
    let mentored = {
        use scale::layer1::social::mentorship::mentored_count;
        mentored_count(world)
    };
    let memories = {
        use scale::layer1::memory::Memories;
        let mut query = world.query::<&Memories>();
        query.iter(world).map(|m| m.items.len()).sum::<usize>()
    };
    let identity = {
        use scale::layer1::memory::ColonyIdentity;
        world
            .get_resource::<ColonyIdentity>()
            .map_or(0, |i| i.traits.len())
    };
    let rumors = {
        use scale::layer1::social::rumor::known_rumor_count;
        known_rumor_count(world)
    };

    // Spec 430: gravitational-tide state for STATS (panel: `tide`).
    let tide_label = scale::layer1::nature::gravitational_tides::tide_stats_label(world);

    // Spec 435: orbital solar mirror census for STATS (panel: `mirrors`).
    let (mirror_count, mirror_hacked, mirror_power) =
        scale::layer2::orbital_mirrors::mirror_stats(world);

    // Spec 436: Collection Sphere blockade census for STATS (panel: `blockade`).
    let (sphere_val, colony_debt_val, seized_val, turned_val) = {
        use scale::layer2::trade::blockade::{BlockadeLedger, ColonyDebt};
        let sphere =
            u64::from(scale::layer2::trade::blockade::collection_sphere_active(world));
        let debt = world.get_resource::<ColonyDebt>().map_or(0.0, |d| d.amount);
        let (seized, turned) = world
            .get_resource::<BlockadeLedger>()
            .map_or((0.0, 0), |l| (l.total_seized, l.migrants_turned_away));
        (sphere, debt, seized, turned)
    };

    // Spec 437: memory plague census for STATS (panel: `plagues`).
    let plague_val = scale::layer1::memory_plague::plague_census(world);
    // Spec 442: mimetic plague census for STATS.
    let mimetic_val = scale::layer1::mimetic_plague::mimetic_census(world);
    // Spec 439: subterranean sea census for STATS (sea/flooded/predators).
    let (subsea_val, subflood_val, subpred_val) = scale::layer1::subterranean_sea::subsea_census(world);
    // Spec 438: atmospheric tether census for STATS (panel: `atmtethers`).
    let (atmtethers_val, atmgas_val, atmsnaps_val, atmcollisions_val) =
        scale::layer2::atmospheric_tethers::tether_stats(world);
    // Spec 440: solar catapult census for STATS (panel: `sailcatchers`).
    let (sails_val, sailgot_val, _sailcargo_val, sailmiss_val, sailbomb_val, solarwx_val) =
        scale::layer2::solar_catapult::catapult_stats(world);
        // Spec 429: whispering-gallery census for STATS (panel: `gallery`).
    let (gallery_broadcasts, domes) = {
        use scale::layer1::social::whispering_gallery::{
            grand_dome_count, WhisperingGalleryLedger,
        };
        let broadcasts = world
            .get_resource::<WhisperingGalleryLedger>()
            .map_or(0, |l| l.broadcasts);
        (broadcasts, grand_dome_count(world))
    };

    // Spec 346: pops currently carrying a contagion-sourced mood modifier.
    let contagion = {
        use scale::layer1::social::emotional_contagion::contagion_affected_count;
        contagion_affected_count(world)
    };

    // Short season name for STATS; the full summary is the `season` command.
    let season_name = world
        .get_resource::<scale::layer1::seasons::SeasonState>()
        .map_or("Spring", |s| s.current_season.name());

    // Spec 345: canonical quirk names for STATS; full panel is `quirks`.
    let quirks_label = scale::layer1::quirks::quirks_summary(world);

    // Spec 347: Great Works completion label for STATS.
    let works_label = scale::layer1::construction::great_works_status_label(world);

    // Spec 349: grave tiles written on the land (built plots + death sites).
    let graves = scale::layer1::ancestral_graves::grave_count(world);

    // Spec 350: non-empty private stashes — food hidden from this very report.
    let stashes = scale::layer1::private_stash::stash_count(world);

    // Spec 348: black-market presence + corruption level for STATS.
    let smugglers = scale::layer1::economy::black_market::smuggler_count(world);
    let corruption = world
        .get_resource::<scale::layer1::economy::black_market::ColonyStats>()
        .map_or(0.0, |s| s.corruption);

    // Spec 432: quantum-commute census for STATS (full panel: `qpad`).
    let quantum_jumps = world
        .get_resource::<scale::layer1::quantum_commute::QuantumCommuteLedger>()
        .map_or(0, |l| l.total_jumps);
    let quantum_dissociated = scale::layer1::quantum_commute::dissociated_pop_count(world);
    let quantum_pads = scale::layer1::quantum_commute::quantum_pad_count(world);

    // Spec 431: void-weed stash total + smuggling heat for STATS.
    let voidweed = scale::layer1::void_weed::total_void_weed(world);
    let smuggling_heat = world
        .get_resource::<scale::layer1::void_weed::SmugglingHeat>()
        .map_or(0.0, |h| h.level);

    // Spec 351: living Long-Haulers still on tour (or waiting on a ship).
    let travelers = {
        use scale::layer1::social::long_haulers::traveler_count;
        traveler_count(world)
    };

    // Spec 1382: number of saves visible to the file backend.
    let saves_count = FileSaveStore::default_dir()
        .list()
        .map(|l| l.len())
        .unwrap_or(0);

    // Item 84: death ledger totals for STATS (full breakdown: `deaths`).
    let (deaths_total, deaths_unknown) = world
        .get_resource::<scale::layer1::biology::death_attribution::DeathLedger>()
        .map_or((0, 0), |ledger| (ledger.total, ledger.unknown_count()));

    // Spec 352: drifting-galaxy census for STATS (full panel: `galaxy`).
    let (galaxy_systems, galaxy_lanes) = scale::layer3::map::galaxy_counts(world);
    let galaxy_topo = world
        .get_resource::<scale::layer3::map::GalaxyTopology>()
        .map_or(0, |t| t.revision);

    // Spec 354: total industrial waste burden (full panel: `waste`).
    let waste_total = scale::layer1::crafting::byproducts::waste_total(world);

    // Spec 356: orbital crossfire strikes resolved + standing impact sites
    // (full panel: `crossfires`).
    let crossfire_total = {
        use scale::layer1::environment::orbital_crossfire::crossfire_stats_label;
        crossfire_stats_label(world)
    };
    let impact_sites = {
        use scale::layer1::environment::orbital_crossfire::impact_site_count;
        impact_site_count(world)
    };

    // Spec 1388: the Director ledger (full panel: `director`).
    let director_label = scale::layer1::director::director_stats_label(world);

    // Spec 357: active graffiti markings (full panel: `graffiti`).
    let graffiti_total = scale::layer1::graffiti::graffiti_count(world);

    // Spec 1387: colony dissatisfaction means/max, and the simmering /
    // bitter head counts (drives the squeeze-lever evidence in §6).
    let (dissat_mean, dissat_max, simmering_count, bitter_count) =
        scale::layer1::social::dissatisfaction::dissatisfaction_stats(world);

    // Spec 359: pops night-working right now (full panel: `shift`).
    let nightworkers = scale::layer1::social::shift_work::night_worker_count(world);
    // Spec 361: digital ghosts on their posthumous shift (full panel: `posthumous`).
    let ghosts = scale::layer1::tech::posthumous_work_shift::ghost_count(world);

    // Spec 362: pops lost to the Nostalgia Plague (full panel: `nostalgia`).
    let nostalgia_count = scale::layer1::social::nostalgia_plague::nostalgia_infected_count(world);
    // Spec 363: standing spite walls / active amenity sabotages.
    let spite_count = scale::layer1::social::architectural_spite::spite_wall_count(world);
    let spite_sab_count =
        scale::layer1::social::architectural_spite::spite_sabotage_count(world);

    // Spec 364: live policies, hidden suspicion, investigator + blockade.
    let insurance_count = scale::layer1::economy::insurance::active_policy_count(world);
    let (suspicion_val, claims_val, investigator_val, blockade_val) =
        match world.get_resource::<scale::layer1::economy::insurance::InsuranceManager>() {
            Some(m) => {
                let blocked = world
                    .get_resource::<scale::layer1::economy::insurance::TradeBlockade>()
                    .zip(world.get_resource::<scale::shared::time::SimulationTime>())
                    .is_some_and(|(b, t)| b.is_active(t.tick));
                (
                    m.suspicion_score,
                    m.claims_paid + m.claims_voided,
                    u64::from(m.investigator_pending()),
                    u64::from(blocked),
                )
            }
            None => (0.0, 0, 0, 0),
        };

    // Spec 365: active mundane cults, living cultists, refusals.
    let (cult_count, cult_refusals_val) =
        match world.get_resource::<scale::layer1::social::mundane_cult::MundaneCultState>() {
            Some(s) => (s.active_cults(), s.refusals),
            None => (0, 0),
        };
    let cultist_total = scale::layer1::social::mundane_cult::cultist_count(world);
    // Spec 366: choir census for STATS (full panel: `choir`).
    let choir_label = scale::layer1::tech::bio_acoustic_choir::choir_stats_label(world);
    // Spec 367: inversion census for STATS (full panel: `gravity`).
    let gravity_label = scale::layer1::tech::gravity_inversion::gravity_stats_label(world);
    // Spec 368: Star-Eater census for STATS (full panel: `stareater`).
    let stareater_label = scale::layer1::tech::star_eater::stareater_stats_label(world);
    // Spec 369: neural-gel census for STATS (full panel: `neural`).
    let neural_label = scale::layer1::tech::neural_architecture::neural_stats_label(world);
    // Spec 370: fossil-fleet census for STATS (full panel: `fossil`).
    let fossil_label = scale::layer2::fossilized_fleet::fossil_stats_label(world);
    // Spec 371: hive census for STATS (full panel: `hive`).
    let hive_label = scale::layer1::hive_contagion::hive_mind::hive_stats_label(world);
    // Spec 372: megastructure-decay census for STATS (full panel: `decay`).
    let megadecay_label = scale::layer2::megastructure_decay::decay_stats_label(world);
    // Spec 372 (spec file): ruins-hazard label for STATS (panel: `decay`).
    let ruins_label = scale::layer1::hazards::megastructure_decay::ruins_stats_label(world);
    // Spec 373: nomad-fleet census for STATS (full panel: `nomad`).
    let nomad_label = scale::layer2::entities::nomad_fleet::nomad_stats_label(world);
    // Spec 374: psion census for STATS (full panel: `psionics`).
    let (psion_count, psion_sanity) = {
        let (count, avg_sanity, _broken) = scale::layer1::psionics::psion_census(world);
        (count, avg_sanity)
    };

    // Spec 391: relationship-web census for STATS (full panel: `relationships`).
    let rel_census = scale::layer1::social::pop_relationships::relationship_census(world);

    // Spec 392: tool-economy census for STATS (full panel: `tools`).
    let tool_census = scale::layer1::tool_economy::tool_census(world);

    // Spec 393: colony-edicts label + mean liberty for STATS (panel: `edict`).
    let edicts_label = scale::layer1::administration::edicts::edicts_stats_label(world);
    let liberty_avg = scale::layer1::administration::edicts::average_liberty(world);
    // Spec 394: haul-pipeline census for STATS.
    let (loose_items, stored_items) = scale::layer1::hauling::hauling_census(world);
    // Spec 395: weather-front census for STATS (full panel: `fronts`).
    let fronts_label = scale::layer2::weather_fronts::fronts_stats_label(world);
    // Spec 396: trade-contract census for STATS (full panel: `contracts`).
    let contracts_label = scale::layer3::diplomacy::trade_contracts::contracts_stats_label(world);
    // Spec 397: nomadic-fleet census for STATS (full panel: `nomadic`).
    let nomadic_label = scale::layer3::nomadic_fleets::nomadic_stats_label(world);
    // Spec 398: planetary-migration census for STATS (full panel: `migration`).
    let migration_label = scale::layer2::migrations::migration_stats_label(world);
    // Spec 399: penal-labor census for STATS (full panel: `penal`).
    let penal_label = scale::layer1::law::penal::penal_stats_label(world);
    // Spec 400: Lagrange hub census for STATS (full panel: `lpoints`).
    let lagrange_label = scale::layer2::lagrange::lagrange_stats_label(world);
    // Spec 401: asteroid redirect census for STATS (full panel: `asteroids`).
    let asteroid_label = scale::layer2::asteroid_redirect::asteroid_stats_label(world);
    // Spec 402: ideological pressure census for STATS (full panel: `pressure`).
    let pressure_label = scale::layer1::social::ideological_pressure::pressure_stats_label(world);
    // Spec 428: propaganda black market census for STATS (full panel: `truthdealers`).
    let truth_label =
        scale::layer1::social::propaganda_black_market::truth_stats_label(world);
    // Spec 403: dysonian swarm census for STATS (full panel: `swarms`).
    let dyson_label = scale::layer2::dysonian::dysonian_stats_label(world);
    // Spec 404: thermal management census for STATS (full panel: `thermals`).
    let thermal_label = scale::layer1::temperature::thermal_stats_label(world);
    // Spec 405: cybernetic augmentation census for STATS (full panel: `cyber`).
    let cyber_label = scale::layer1::cybernetics::cyber_stats_label(world);
    // Spec 406: quarantine census for STATS (full panel: `quarantines`).
    let quarantine_label = scale::layer1::quarantine::quarantine_stats_label(world);
    // Spec 407: planetary-ring census for STATS (full panel: `rings`).
    let rings_label = scale::layer2::planetary_rings::rings_stats_label(world);
    // Spec 464: albedo-mining census for STATS (full panel: `albedo`).
    let albedo_label = scale::layer2::albedo_mining::albedo_stats_label(world);
    // Spec 408: galactic-tourism census for STATS (full panel: `tourists`).
    let tourists_label = scale::layer1::tourism::tourism_stats_label(world);
    // Spec 409: shipbreaking census for STATS (full panel: `hull`).
    let shipbreak_label = scale::layer1::shipbreaking::hull_stats_label(world);
    // Spec 410: inspector census for STATS (full panel: `inspector`).
    let inspector_label = scale::layer1::inspector::inspector_stats_label(world);
    // Spec 411: machine-awakening census for STATS (full panel: `bots`).
    let awakening_label = scale::layer1::tech::machine_awakening::awakening_stats_label(world);
    // Spec 412: fluid census for STATS (full panel: `fluids`).
    let fluid_label = scale::layer1::fluid_sim::fluid_stats_label(world);
    // Spec 413: cryo-shock census for STATS (full panel: `cryoshock`).
    let cryo_label = scale::layer1::cryo_shock::cryo_shock_stats_label(world);
    // Spec 414: black-box census for STATS (full panel: `blackbox`).
    let blackbox_label = scale::meta::archive::black_box_stats_label(world);
    // Spec 426: archive-of-regret census for STATS (full panel: `regrets`).
    let regret_label =
        scale::layer1::social::archive_of_regret::archive_of_regret_stats_label(world);
    // Spec 415: scrip census for STATS (full panel: `scrip`).
    let (scrip_total, scrip_broke, scrip_luxury_sales) =
        scale::layer1::economy::scrip::scrip_stats(world);
    // Spec 416: cognitive-hazard census for STATS (full panel: `coghaz`).
    let (coghaz_avg, coghaz_max, coghaz_hallucinations, coghaz_over) =
        scale::layer1::hazards::cognitive_hazards::cognitive_hazard_stats(world);
    let front_weather_label = world.get_resource::<scale::layer1::weather::WeatherState>().map_or("Clear Skies", |w| w.current_weather.name());

    // Item 117: consecutive strained ticks of the worst power grid
    // (full warnings land in the Chronicle; see `chronicle`).
    let grid_strain = scale::layer1::energy::grid_strain::grid_strain_ticks(world);
    // Item 120: episode-active flag alongside the counter — the counter
    // reads 0 during a flicker dip while the episode is still armed.
    let grid_strain_episode = scale::layer1::energy::grid_strain::grid_strain_episode_active(world);
    // Item 125: worst per-tile sustained cable overload (full warnings
    // land in the Chronicle) + episode-active flag, mirroring grid_strain.
    let cable_heat = scale::layer1::energy::cable_heat::cable_heat_ticks(world);
    let cable_heat_episode = scale::layer1::energy::cable_heat::cable_heat_episode_active(world);
    // Spec 448: grid-instability census (overloaded/sparking/max ratio/degraded).
    let (grid_overloaded, grid_sparking, grid_max_ratio, grid_degraded) =
        scale::layer1::energy::grid_instability::grid_instability_stats(world);
    // Item 126: worst LifeSupport duty debt (dark-tick equivalents) and
    // whether any unit is inside a warned duty episode. `ls_unpowered=`
    // above is instantaneous — on a brownout grid it is a per-sample
    // coin flip — so these are the flicker-honest readings (full
    // warnings land in the Chronicle).
    let (ls_duty, ls_duty_episode) = {
        let mut duty = 0u64;
        let mut episode = false;
        let mut query = world.query::<(
            &Building,
            &scale::layer1::physics::pressure::LifeSupportPowerAlertState,
        )>();
        for (building, state) in query.iter(world) {
            if building.building_type == BuildingType::LifeSupport {
                duty = duty.max(state.duty_ticks());
                episode = episode || state.episode_active();
            }
        }
        (duty, episode)
    };

    // Item 118: the Recycler ledger recipe's input/output. `waste=`
    // above is the separate industrial Waste census (bins/ground/
    // ledger waste) — bio-waste and nutrient paste are distinct
    // ledger fields and were invisible in STATS until now.

    // Spec 417: chemical census for STATS (full panel: `chem`).
    let chem_census = scale::layer1::chemical::chemical_census(world);

    // Spec 418: lifecycle census for STATS (full panel: `elders`).
    let lifecycle_census = scale::layer1::lifecycle::lifecycle_census(world);

    // Spec 420: ephemeral census for STATS (full panel: `ephemeral`).
    let ephemeral_census = scale::layer1::architecture::ephemeral::ephemeral_census(world);
    // Spec 427: mutant census for STATS (full panel: `mutants`).
    let mutants_count = {
        let mut q =
            world.query_filtered::<&scale::layer1::traits::Traits, With<Pop>>();
        q.iter(world)
            .filter(|t| scale::layer1::nature::mutagenic_rain::has_mutant_trait(t))
            .count()
    };

    // Spec 421: privateer contract label for STATS (full panel: `privateer`).
    let privateer_label = scale::layer2::privateers::privateer_stats_label(world);

    // Spec 422: reverse-terraforming label for STATS (full panel: `stripper`).
    let revterra_label = scale::layer2::reverse_terraforming::reverse_terraform_stats_label(world);

        // Spec 446: olfactory census for STATS (peak foul / peak pleasant / scented tiles).
    let scent = world
        .get_resource::<scale::layer1::olfactory::ScentMap>()
        .map(|m| (m.peak_foul(), m.peak_pleasant(), m.scented_tiles()))
        .unwrap_or((0.0, 0.0, 0));

    // Spec 449: overview-effect census for STATS (full panel: `overview`).
    let overview_census = scale::layer1::overview_effect::overview_census(world);

    // Spec 450: light-pollution census for STATS (full panel: `glow`).
    let glow_census =
        scale::layer1::environment::light_pollution::light_pollution_census(world);

    // Spec 451: spiteful-will census for STATS (full panel: `wills`).
    let will_census = scale::layer1::spiteful_will::will_census(world);
    let vendetta_census = scale::layer1::social::inherited_grudges::vendetta_census(world);

    // Spec 452: event-horizon-tap census for STATS (full panel: `taps`).
    let tap_census = scale::layer1::tech::event_horizon_tap::tap_census(world);

    // Spec 447: orbital-drop crates still on the ground awaiting haul.
    let dropped_crates = {
        let mut q =
            world.query::<&scale::layer1::logistics::orbital_drop::DroppedCrate>();
        q.iter(world).count()
    };
        // Spec 452 The Commuter Tax census for STATS (panel: `tolls`).
    let (toll_count, toll_collected, toll_unpaid) =
        scale::layer1::infrastructure::commuter_tax::commuter_stats(world);
    // Spec 453: nanoforge / grey goo census for STATS (panel: `nanoforge`).
    let (nanoforge_count, goo_count, max_breach_risk) =
        scale::layer1::nanite_fabrication::nanite_stats(world);
    // Spec 454: gravitational debt census for STATS (panel: `gravdebt`).
    let (gravgen_count, grav_total_debt, grav_releases, grav_catastrophic) =
        scale::layer1::gravitational_debt::grav_debt_stats(world);
    // Spec 455: stellar forge census for STATS (panel: `stellarforge`).
    let (stellarforge_count, stellar_alloys, forge_peak_stress, forge_produced, forge_meltdowns, forge_flares) =
        scale::layer2::stellar_forge::stellar_forge_stats(world);
    // Spec 456: helium-vine census for STATS (panel: `heliumvine`).
    let (heliumvines, vine_lift, roofless, floating_vines, roofs_lost, vines_lost) =
        scale::layer1::helium_vine::helium_vine_stats(world);
    // Spec 457: mycelial-network census for STATS (panel: `mycelial`).
    let (mycelial_nodes, mycelial_connected, mycelial_contaminated, mycelial_stored) =
        scale::layer1::logistics::mycelial::mycelial_stats(world);
    // Spec 458: monumental-ego census for STATS (panel: `monument`).
    let (megalomania, vanity_edict, civilwar, vanity, vanity_done, vanity_boost, vanity_shadowed) =
        scale::layer1::monumental_ego::monumental_ego_stats(world);
    // Spec 459: ghost-frequency census for STATS (panel: `ghost`).
    let (ghost_arrays, ghost_broadcasts, ghost_warnings, ghost_false, ghost_techs, ghost_divergence) =
        scale::layer1::ghost_frequencies::ghost_stats(world);
    // Spec 460: bureau-of-redundancy census for STATS (panel: `bureau`).
    let (bureau_jobs, bureau_stalled, bureau_verified) =
        scale::layer1::bureau_of_redundancy::bureau_stats(world);
    // Spec 461: panopticon census for STATS (panel: `panopticon`).
    let (pano_cameras, pano_powered, pano_surveilled, pano_hidden) =
        scale::layer1::panopticon::panopticon_stats(world);
    let pano_losses = world
        .get_resource::<scale::layer1::panopticon::PanopticonState>()
        .map_or(0, |s| s.power_loss_events);
    // Spec 462: zero-g sports census for STATS (panel: `zerog`).
    let (zerog_arenas, zerog_matches, zerog_injuries, zerog_spectators) =
        scale::layer1::social::zero_g_sports::zero_g_stats(world);
    // Spec 463: biological-transit census for STATS (panel: `biotransit`).
    let (biotransit_networks, biotransit_nodes, biotransit_throughput, biotransit_diseased, biotransit_transferred, biotransit_pathogens) =
        scale::layer1::logistics::biological_transit::biological_transit_stats(world);
    // Spec 464 (alternate): bureaucratic-language census for STATS (panel: `highspeech`).
    let (hs_enabled, hs_level, hs_delayed, hs_fluent, hs_bureaucrats) =
        scale::layer1::administration::bureaucratic_language::high_speech_census(world);
    // Spec 465: forgotten-machine census for STATS (panel: `machinecult`).
    let (fm_quirks, fm_cultists, fm_sabotages, fm_offerings) =
        scale::layer1::tech::forgotten_machine::forgotten_machine_census(world);
    // Spec 466: phantom sub-routine census for STATS (panel: `ghostfleet`).
    let (ghostfleets, ghost_buildup, ghost_spawned, ghost_scuttled, ghost_expired) =
        scale::layer2::phantom::ghost_fleet_census(world);
    // Spec 467: psychic background census for STATS (panel: `psychic`).
    let (psychic_intensity, psychic_passage) =
        scale::layer2::environment::psychic_stats(world);
    // Spec 468: escape-velocity census for STATS (panel: `escape`):
    // escape=<gravity G>/<launches>/<fuel spent>.
    let (escape_g, escape_launches, escape_fuel_spent) =
        scale::layer2::trade::escape_velocity::escape_stats(world);
    // Spec 469: galactic council census for STATS (panel: `council`):
    // council=<active resolutions>/<ballots held>/<sanctioned members>.
    let (council_active, council_ballots, council_sanctioned) =
        scale::layer3::council::council_stats(world);
    // Spec 470: biometric identity-theft census for STATS (panel: `biometric`):
    // biometric=<held stolen>/<thefts>/<accesses>/<discoveries>.
    let (bio_held, bio_thefts, bio_accesses, bio_discoveries) =
        scale::layer1::social::biometric_theft::biometric_stats(world);
    // Spec 471: organ-trade census for STATS (panel: `organtrade`):
    // organtrade=<harvested>/<dead>/<prisoners>/<embargo 0|1>/<credits>.
    let (ot_harvested, ot_dead, ot_prisoners, ot_embargo, ot_credits) =
        scale::layer1::economy::organ_trade::organ_trade_stats(world);
    // Spec 472: synthetic-apathy census for STATS (panel: `synths`):
    // synths=<synth pops>/<apathetic>/<awakened>.
    let (synth_total, synth_apathetic, synth_awakened) =
        scale::layer1::mind::synthetic_apathy::synthetic_apathy_stats(world);
    println!(
        "STATS tick={} scenario={} pops={} avg_health={:.1} avg_morale={:.2} min_pressure={:.2} food={:.1} wood={:.1} stone={:.1} tools={:.1} buildings={} lifesupport={} possessed={} sovereign={} legitimacy={:.2} melancholy={:.2} heat={:.1} hull={:.0} crew={} loyalty={:.2} governor={} gov_legitimacy={:.2} treasury={:.1} rivals={} wreck={} salvage={:.1} longshot={} lawbound={} chronodebt={} bloom={} origins={} panicking={} howling={} crystal_power={:.1} artifacts={} scions={} organs={:.1} waste={:.1} martyrdom={} feral={} fringe={} tamed={} tameable={} sabotaged={} vetting={} deorbit={} tethers={} debt={} phantom={} stability={:.2} coredrills={} core_active={} core_failed={} quakes={} sinkholes={} instability={:.1} void={} empathy={} pirates={} pension={:.0} informant={} paranoia={:.1} harpoon={} stowaway={} encroaching={} seniority={} shadowed={} shadows={} provenance={} vermin={} caveins={} mentored={} memories={} identity={} rumors={} gallery={} domes={} contagion={} season={} quirks={} saves={} works={} smugglers={} corruption={:.1} voidweed={:.1} smuggling_heat={:.1} graves={} stashes={} travelers={} vacuum={} vacuum_dormant={} ls_unpowered={} shelter={} suits={} worn={} suit_air={} drones={} drone_repairing={} deaths={} unknown_deaths={} galaxy={}/{} topo={} crossfire={} impact_sites={} graffiti={} dissat={:.2}/{:.2} miserable={} bitter={} nightworkers={} grid_strain={} grid_strain_episode={} cable_heat={} cable_heat_episode={} ls_duty={} ls_duty_episode={} biowaste={:.1} paste={:.1} ghosts={} nostalgia={} spite={} spite_sab={} insurance={} suspicion={:.0} claims={} investigator={} blockade={} cults={} cultists={} cult_refusals={} choir={} director={} gravity={} stareater={} imprint={} fossil={} hive={} megadecay={} ruins={} nomad={} psions={} psionic={:.2} schism={} seceded={} seeds={} native={} signal={} window={} filter={} roomzones={} roomvalue={:.1} barracks={} merchant={} tradepads={} merchant_trades={} marriages={} allied={} synch={} backlash={} mimicry={} accidents={} safety={} friction={} strat={} eureka={} geohazards={} bonds={} friends={} rivals={} toolless={} worn_tools={} tool_dur={:.2} edicts={} liberty={:.0} loose={} stored={} fronts={} front={} contracts={} nomadic={} migrations={} penal={} lagrange={} asteroids={} pressure={} truth={} dyson={} thermal={} cyber={} quarantine={} rings={} albedo={} tourists={} shipbreak={} inspector={} awakening={} fluids={} cryo={} blackbox={} regret={} scrip={:.1} broke={} luxury_sales={} insanity={:.1} max_insanity={:.1} hallucinations={} unhinged={} chem={}/{}/{} elders={} buffed={} ephemeral={} ephemeral_lost={} privateers={} revterra={} royals={} assassins={} tunnels={} megafauna={} tremors={} tunnel_collapses={} windsurf={}/{:.0}/{} mutants={} tide={} mirrors={} mirror_hacked={} mirror_power={:.1} sphere={} colonydebt={:.0} seized={:.0} turned={} plague={} mimetic={} subsea={}/{}/{} atmtethers={} atmgas={:.1} atmsnaps={} atmcollisions={} sails={} sailgot={} sailmiss={} sailbomb={} solarwx={:.0} sleepwalking={} paralyzed={} kessler={:.2}/{:.2} heirloom={}/{}/{} scent_foul={:.1} scent_pleasant={:.1} scented={} dropped_crates={} grid_instability={}/{}/{:.2} grid_degraded={:.1} overview={} overview_dread={} overview_inspired={} skyglow={:.1} skyglow_peak={:.1} observatories={} obs_efficiency={:.1} agitated_fauna={} wills={} wills_overridden={} will_items={} grudges={} vendettas={}/{}/{} taps={} taps_active={} tap_power={:.1} dilation_zones={} dilated={} tap_cutoffs={} tolls={} toll_collected={:.1} toll_unpaid={} nanoforges={} goo={} breach_risk={:.4} gravgens={} gravdebt={:.1} grav_releases={} grav_catastrophic={} stellarforges={} stellar_alloys={:.1} forge_stress={:.1} forge_produced={} forge_meltdowns={} forge_flares={} heliumvines={} lift={:.1} roofless={} floating={} roofs_lost={} vines_lost={} mycelial={} mycelial_connected={} mycelial_contaminated={} mycelial_stored={} megalomania={} vanity_edict={} civilwar={} vanity={} vanity_done={} vanity_boost={} vanity_shadowed={} ghost_arrays={} ghost_broadcasts={} ghost_warnings={} ghost_false={} ghost_techs={} ghost_divergence={:.2} bureau={} bureau_stalled={} bureau_verified={} panopticon={} pano_powered={} surveilled={} hidden_stress={:.1} pano_losses={} zerog_arenas={} zerog_matches={} zerog_injuries={} zerog_spectators={} biotransit={} biotransit_nodes={} biotransit_throughput={:.1} biotransit_diseased={} biotransit_transferred={} biotransit_pathogens={} highspeech={} admin_level={} delayed={} hs_fluent={} bureaucrats={} machinequirks={} machinecultists={} cult_sabotages={} cult_offerings={} ghostfleets={} ghost_buildup={:.1} ghost_spawned={} ghost_scuttled={} ghost_expired={} psychic={:.2} psychic_passage={} escape={:.2}/{}/{:.0} council={}/{}/{} biometric={}/{}/{}/{} organtrade={}/{}/{}/{}/{:.0} synths={}/{}/{} denial={} juryrig={} ransom={} sunspot={}",
        tick,
        scenario,
        pops,
        avg_health,
        avg_morale,
        min_pressure,
        resources.food,
        resources.wood,
        resources.stone,
        resources.tools,
        buildings,
        lifesupport,
        possessed,
        sovereign,
        legitimacy,
        melancholy,
        heat,
        hull,
        crew,
        loyalty,
        governor,
        gov_legitimacy,
        treasury,
        rivals,
        wreck,
        salvage,
        longshot,
        lawbound,
        chronodebt,
        bloom,
        origin_roster_summary(world),
        panicking,
        howling,
        crystal_power,
        artifacts,
        scions,
        resources.organs,
        waste_total,
        martyrdom,
        feral,
        fringe,
        tamed,
        tameable,
        sabotaged,
        vetting,
        deorbit,
        tethers,
        debt,
        phantom,
        stability,
        coredrills,
        core_active,
        core_failed,
        quakes_total,
        sinkholes_total,
        instability,
        void_label,
        empathy,
        pirates,
        pension,
        informant,
        paranoia,
        harpoon,
        stowaway,
        encroaching,
        seniority,
        shadowed,
        shadows,
        provenance,
        vermin_total,
        caveins_total,
        mentored,
        memories,
        identity,
        rumors,
        gallery_broadcasts,
        domes,
        contagion,
        season_name,
        quirks_label,
        saves_count,
        works_label,
        smugglers,
        corruption,
        voidweed,
        smuggling_heat,
        graves,
        stashes,
        travelers,
        vacuum,
        vacuum_dormant,
        ls_unpowered,
        shelter,
        suits_pool,
        suits_worn,
        suit_air_label,
        drones_total,
        drones_repairing,
        deaths_total,
        deaths_unknown,
        galaxy_systems,
        galaxy_lanes,
        galaxy_topo,
        crossfire_total,
        impact_sites,
        graffiti_total,
        dissat_mean,
        dissat_max,
        simmering_count,
        bitter_count,
        nightworkers,
        grid_strain,
        grid_strain_episode,
        cable_heat,
        cable_heat_episode,
        ls_duty,
        ls_duty_episode,
        resources.biological_waste,
        resources.nutrient_paste,
        ghosts,
        nostalgia_count,
        spite_count,
        spite_sab_count,
        insurance_count,
        suspicion_val,
        claims_val,
        investigator_val,
        blockade_val,
        cult_count,
        cultist_total,
        cult_refusals_val,
        choir_label,
        director_label,
        gravity_label,
        stareater_label,
        neural_label,
        fossil_label,
        hive_label,
        megadecay_label,
        ruins_label,
        nomad_label,
        psion_count,
        psion_sanity,
        schism_claimed,
        seceded_count,
        seeds_total,
        seeds_native,
        signal_label,
        window_label,
        filter_label,
        room_census.rooms,
        room_census.avg_value,
        room_census.barracks,
        merchant_label,
        merchant_census.pads,
        merchant_census.trades,
        marriages,
        allied,
        synch_label,
        backlash_label,
        mimicry_label,
        accidents_total,
        safety_state,
        friction_label,
        strat_label,
        eureka_label,
        geohazards,
        rel_census.bonds,
        rel_census.friends,
        rel_census.rivals,
        tool_census.toolless,
        tool_census.worn,
        tool_census.avg_durability,
        edicts_label,
        liberty_avg,
        loose_items,
        stored_items,
        fronts_label,
        front_weather_label,
        contracts_label,
        nomadic_label,
        migration_label,
        penal_label,
        lagrange_label,
        asteroid_label,
        pressure_label,
        truth_label,
        dyson_label,
        thermal_label,
        cyber_label,
        quarantine_label,
        rings_label,
        albedo_label,
        tourists_label,
        shipbreak_label,
        inspector_label,
        awakening_label,
        fluid_label,
        cryo_label,
        blackbox_label,
        regret_label,
        scrip_total,
        scrip_broke,
        scrip_luxury_sales,
        coghaz_avg,
        coghaz_max,
        coghaz_hallucinations,
        coghaz_over,
        chem_census.active_effects,
        chem_census.addicted,
        chem_census.in_withdrawal,
        lifecycle_census.elders,
        lifecycle_census.buffed_workers,
        ephemeral_census.total,
        ephemeral_census.dissolved,
        privateer_label,
        revterra_label,
        royals,
        assassins,
        tunnels_active,
        megafauna_total,
        tremors_total,
        tunnel_collapses_total,
        windsurf_rides,
        windsurf_exposure,
        windsurf_fleets,
        mutants_count,
        tide_label,
        mirror_count,
        mirror_hacked,
        mirror_power,
        sphere_val,
        colony_debt_val,
        seized_val,
        turned_val,
        plague_val,
        mimetic_val,
        subsea_val,
        subflood_val,
        subpred_val,
        atmtethers_val,
        atmgas_val,
        atmsnaps_val,
        atmcollisions_val,
        sails_val,
        sailgot_val,
        sailmiss_val,
        sailbomb_val,
        solarwx_val,
        scale::layer1::psychology::sleepwalkers_guild::sleepwalking_count(world),
        scale::layer1::administration::bureaucratic_schism::paralyzed_census(world),
        kessler_density(world),
        kessler_sunlight(world),
        scale::layer1::biology::heirloom_virus::dormant_census(world),
        scale::layer1::biology::heirloom_virus::active_census(world),
        world
            .get_resource::<scale::layer1::biology::heirloom_virus::HeirloomVirusState>()
            .map_or(0, |s| s.total_sabotages),
        scent.0,
        scent.1,
        scent.2,
        dropped_crates,
        grid_overloaded,
        grid_sparking,
        grid_max_ratio,
        grid_degraded,
        overview_census.0,
        overview_census.1,
        overview_census.2,
        glow_census.0,
        glow_census.1,
        glow_census.2,
        glow_census.3,
        glow_census.4,
        will_census.0,
        will_census.1,
        will_census.2,
        will_census.3,
        vendetta_census.0,
        vendetta_census.1,
        vendetta_census.2,
        tap_census.0,
        tap_census.1,
        tap_census.2,
        tap_census.3,
        tap_census.4,
        tap_census.5,
        toll_count,
        toll_collected,
        toll_unpaid,
        nanoforge_count,
        goo_count,
        max_breach_risk,
        gravgen_count,
        grav_total_debt,
        grav_releases,
        grav_catastrophic,
        stellarforge_count,
        stellar_alloys,
        forge_peak_stress,
        forge_produced,
        forge_meltdowns,
        forge_flares,
        heliumvines,
        vine_lift,
        roofless,
        floating_vines,
        roofs_lost,
        vines_lost,
        mycelial_nodes,
        mycelial_connected,
        mycelial_contaminated,
        mycelial_stored,
        megalomania,
        vanity_edict,
        civilwar,
        vanity,
        vanity_done,
        vanity_boost,
        vanity_shadowed,
        ghost_arrays,
        ghost_broadcasts,
        ghost_warnings,
        ghost_false,
        ghost_techs,
        ghost_divergence,
        bureau_jobs,
        bureau_stalled,
        bureau_verified,
        pano_cameras,
        pano_powered,
        pano_surveilled,
        pano_hidden,
        pano_losses,
        zerog_arenas,
        zerog_matches,
        zerog_injuries,
        zerog_spectators,
        biotransit_networks,
        biotransit_nodes,
        biotransit_throughput,
        biotransit_diseased,
        biotransit_transferred,
        biotransit_pathogens,
        u8::from(hs_enabled),
        hs_level,
        hs_delayed,
        hs_fluent,
        hs_bureaucrats,
        fm_quirks,
        fm_cultists,
        fm_sabotages,
        fm_offerings,
        ghostfleets,
        ghost_buildup,
        ghost_spawned,
        ghost_scuttled,
        ghost_expired,
        psychic_intensity,
        psychic_passage,
        escape_g,
        escape_launches,
        escape_fuel_spent,
        council_active,
        council_ballots,
        council_sanctioned,
        bio_held,
        bio_thefts,
        bio_accesses,
        bio_discoveries,
        ot_harvested,
        ot_dead,
        ot_prisoners,
        ot_embargo,
        ot_credits,
        synth_total,
        synth_apathetic,
        synth_awakened,
        denial_label,
        juryrig_label,
        ransom_label,
        sunspot_label,
    );
    println!("QUANTUM jumps={} qpads={} dissociated={}", quantum_jumps, quantum_pads, quantum_dissociated);
}

fn calculate_avg_morale(world: &mut World) -> f32 {
    let mut total_morale = 0.0;
    let mut morale_count = 0;
    for morale in world
        .query_filtered::<&Morale, Without<scale::layer1::social::ship_stowaway::Stowaway>>()
        .iter(world)
    {
        total_morale += morale.value;
        morale_count += 1;
    }
    if morale_count > 0 {
        #[allow(clippy::cast_precision_loss)]
        let count = morale_count as f32;
        total_morale / count
    } else {
        0.0
    }
}

fn calculate_avg_stress(world: &mut World) -> f32 {
    let mut total_stress = 0.0;
    let mut stress_count = 0;
    for stress in world.query::<&StressTracker>().iter(world) {
        total_stress += stress.accumulated_stress;
        stress_count += 1;
    }
    if stress_count > 0 {
        #[allow(clippy::cast_precision_loss)]
        let count = stress_count as f32;
        total_stress / count
    } else {
        0.0
    }
}

fn calculate_averages(world: &mut World) -> (f32, f32) {
    (calculate_avg_morale(world), calculate_avg_stress(world))
}

fn add_society_rows(table: &mut Table, pop_count: usize, avg_morale: f32, avg_stress: f32) {
    table.add_row(vec![
        Cell::new("Population").fg(Color::Cyan),
        Cell::new("Citizens"),
        Cell::new(pop_count.to_string()),
    ]);

    let morale_color = if avg_morale > 0.8 {
        Color::Green
    } else if avg_morale > 0.4 {
        Color::Yellow
    } else {
        Color::Red
    };
    table.add_row(vec![
        Cell::new("Society").fg(Color::Magenta),
        Cell::new("Avg Morale"),
        Cell::new(format!("{:.0}%", avg_morale * 100.0)).fg(morale_color),
    ]);

    let stress_color = if avg_stress > 100.0 {
        Color::Red
    } else if avg_stress > 50.0 {
        Color::Yellow
    } else {
        Color::Green
    };
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Avg Stress"),
        Cell::new(format!("{:.1}", avg_stress)).fg(stress_color),
    ]);
}

fn add_environment_rows(table: &mut Table, wind_dir: scale::layer1::Vec2, wind_speed: f32) {
    let wind_arrow = if wind_dir.x > 0.0 {
        "→"
    } else if wind_dir.x < 0.0 {
        "←"
    } else if wind_dir.y > 0.0 {
        "↑"
    } else {
        "↓"
    };
    table.add_row(vec![
        Cell::new("Environment").fg(Color::Blue),
        Cell::new("Wind"),
        Cell::new(format!(
            "{:.1} {} ({:.1}, {:.1})",
            wind_speed, wind_arrow, wind_dir.x, wind_dir.y
        )),
    ]);
}

fn add_resource_rows(table: &mut Table, resources: &ColonyResources) {
    // Basic Resources
    table.add_row(vec![
        Cell::new("Basic").fg(Color::Yellow),
        Cell::new("Food"),
        Cell::new(format!("{:.1}", resources.food)).fg(if resources.food < 20.0 {
            Color::Red
        } else {
            Color::Green
        }),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Wood"),
        Cell::new(format!("{:.1}", resources.wood)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Stone"),
        Cell::new(format!("{:.1}", resources.stone)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Water"),
        Cell::new(format!("{:.1}", resources.water)).fg(Color::Blue),
    ]);

    // Industrial Resources
    table.add_row(vec![
        Cell::new("Industrial").fg(Color::Grey),
        Cell::new("Ore"),
        Cell::new(format!("{:.1}", resources.ore)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Metal"),
        Cell::new(format!("{:.1}", resources.metal)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Fuel"),
        Cell::new(format!("{:.1}", resources.fuel)).fg(Color::Red),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Scrap"),
        Cell::new(format!("{:.1}", resources.scrap)).fg(Color::DarkGrey),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Waste"),
        Cell::new(format!("{:.1}", resources.waste)).fg(Color::DarkGreen),
    ]);

    // Refined/Crafted
    table.add_row(vec![
        Cell::new("Crafted").fg(Color::Cyan),
        Cell::new("Planks"),
        Cell::new(format!("{:.1}", resources.planks)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Blocks"),
        Cell::new(format!("{:.1}", resources.blocks)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Tools"),
        Cell::new(format!("{:.1}", resources.tools)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Cloth"),
        Cell::new(format!("{:.1}", resources.cloth)),
    ]);

    // Advanced
    table.add_row(vec![
        Cell::new("Advanced").fg(Color::Magenta),
        Cell::new("Knowledge"),
        Cell::new(format!("{:.1}", resources.knowledge)).fg(Color::Cyan),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Rations"),
        Cell::new(format!("{:.1}", resources.rations)),
    ]);
    table.add_row(vec![
        Cell::new(""),
        Cell::new("Alcohol"),
        Cell::new(format!("{:.1}", resources.alcohol)),
    ]);
}

fn print_tech(world: &mut World) {
    let tech_state = world.resource::<TechState>();

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Technology").add_attribute(Attribute::Bold),
            Cell::new("Status").add_attribute(Attribute::Bold),
            Cell::new("Cost (Know)").add_attribute(Attribute::Bold),
            Cell::new("Storage (TB)").add_attribute(Attribute::Bold),
            Cell::new("Description").add_attribute(Attribute::Bold),
        ]);

    let all_techs = vec![
        Tech::Masonry,
        Tech::MetalWorking,
        Tech::SocialStructures,
        Tech::Astronomy,
        Tech::Hydroponics,
        Tech::Militia,
        Tech::Medical,
        Tech::Electromagnetism,
        Tech::VoidWhispers,
        Tech::Terraforming,
    ];

    for tech in all_techs {
        let status = if tech_state.is_active(tech) {
            "Active"
        } else if tech_state.techs.get(&tech) == Some(&TechStatus::Corrupted) {
            "Corrupted"
        } else {
            "Locked"
        };

        let status_color = match status {
            "Active" => Color::Green,
            "Corrupted" => Color::Red,
            _ => Color::Grey,
        };

        table.add_row(vec![
            Cell::new(tech.label()).fg(status_color),
            Cell::new(status).fg(status_color),
            Cell::new(format!("{:.0}", tech.cost())),
            Cell::new(format!("{:.0}", tech.storage_cost())),
            Cell::new(tech.description()),
        ]);
    }

    print_dashboard_table(
        &format!(
            "TECHNOLOGY STATUS (Capacity: {:.1} TB / {:.1} TB)",
            tech_state.used_capacity, tech_state.total_capacity
        ),
        table,
    );
}

fn print_pops(world: &mut World) {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("ID").add_attribute(Attribute::Bold),
            Cell::new("Name").add_attribute(Attribute::Bold),
            Cell::new("Pos").add_attribute(Attribute::Bold),
            Cell::new("Hunger").add_attribute(Attribute::Bold),
            Cell::new("Rest").add_attribute(Attribute::Bold),
            Cell::new("Stress").add_attribute(Attribute::Bold),
            Cell::new("Traits").add_attribute(Attribute::Bold),
            Cell::new("Action").add_attribute(Attribute::Bold),
            Cell::new("Status").add_attribute(Attribute::Bold),
        ]);

    let max_pops = 15;
    let pops_iter: Vec<_> = world
        .query_filtered::<
            (Entity, &PopName, &GridPosition, &Needs, &PopAction),
            (
                With<Pop>,
                // Spec 327: the roster never lists stowaways.
                Without<scale::layer1::social::ship_stowaway::Stowaway>,
            ),
        >()
        .iter(world)
        .collect();
    let total_pops = pops_iter.len();

    for (entity, name, pos, needs, action) in pops_iter.into_iter().take(max_pops) {
        let stress_tracker = world.get::<StressTracker>(entity);
        let traits = world.get::<Traits>(entity);
        let mt = world.get::<MovementTarget>(entity);
        let at_target = world.get::<scale::layer1::AtTarget>(entity).is_some();
        let is_possessed = world.get::<Possessed>(entity).is_some();

        // Item 77 Phase 2: freshly arrived migrants keep a visible marker
        // in the roster while their RecentArrival window lasts.
        let is_new_arrival =
            world.get::<scale::layer1::integration::RecentArrival>(entity).is_some();
        let status = if is_new_arrival {
            "NEW ARRIVAL".to_string()
        } else if is_possessed {
            "POSSESSED (you)".to_string()
        } else if at_target {
            "At target".to_string()
        } else if let Some(mt) = mt {
            format!(
                "Moving ➔ ({},{})",
                mt.target_position.x, mt.target_position.y
            )
        } else {
            "-".to_string()
        };

        let action_str = format_action_type_headless(action.current);

        // Color code needs: Low is BAD (Red), High is GOOD (Green) ??
        // Wait, hunger is 0..1. Usually 1.0 is full (good).
        // Let's assume 1.0 is Satiated (Good). 0.0 is Starving (Bad).
        let hunger_color = if needs.hunger < 0.2 {
            Color::Red
        } else if needs.hunger < 0.5 {
            Color::Yellow
        } else {
            Color::Green
        };
        let rest_color = if needs.rest < 0.2 {
            Color::Red
        } else if needs.rest < 0.5 {
            Color::Yellow
        } else {
            Color::Green
        };

        let stress_val = stress_tracker.map_or(0.0, |s| s.accumulated_stress);
        let stress_color = if stress_val > 100.0 {
            Color::Red
        } else if stress_val > 50.0 {
            Color::Yellow
        } else {
            Color::Green
        };

        let traits_str = if let Some(t) = traits {
            let list: Vec<String> = t.iter().map(|tr| format!("{:?}", tr)).collect();
            if list.is_empty() {
                "-".to_string()
            } else {
                list.join(", ")
            }
        } else {
            "-".to_string()
        };

        let traits_color = if traits_str == "-" {
            Color::DarkGrey
        } else if traits_str.contains("Prophet") || traits_str.contains("Engine Cultist") {
            Color::Yellow
        } else if traits_str.contains("Mutant") {
            Color::Magenta
        } else {
            Color::Cyan
        };

        table.add_row(vec![
            Cell::new(entity.index().to_string()).fg(Color::DarkGrey),
            Cell::new(&name.0),
            Cell::new(format!("{},{}", pos.x, pos.y)).fg(Color::DarkGrey),
            Cell::new(format!("{:.0}%", needs.hunger * 100.0)).fg(hunger_color),
            Cell::new(format!("{:.0}%", needs.rest * 100.0)).fg(rest_color),
            Cell::new(format!("{:.1}", stress_val)).fg(stress_color),
            Cell::new(traits_str).fg(traits_color),
            if action.current == scale::layer1::ActionType::Sleepwalking {
                Cell::new(action_str).fg(Color::Magenta)
            } else {
                Cell::new(action_str)
            },
            Cell::new(status),
        ]);
    }

    if total_pops > max_pops {
        let hidden = total_pops - max_pops;
        table.add_row(vec![
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new(format!("{} more pops hidden", hidden))
                .fg(Color::DarkGrey)
                .add_attribute(Attribute::Italic),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
        ]);
    }

    print_dashboard_table("POPULATION DETAILS", table);
}

/// Ghost-pop audit (GHOST-POP FIX 2026-10-04): every live pop must be a
/// complete PopBundle. A "ghost" is an entity with `Pop` missing any of
/// PopName / Health / Wallet / GridPosition / Needs — invisible to STATS,
/// immune to damage/infection queries, eating without wallet checks.
fn print_ghost_audit(world: &mut World) {
    let mut total = 0u32;
    let mut missing_name = 0u32;
    let mut missing_health = 0u32;
    let mut missing_wallet = 0u32;
    let mut missing_pos = 0u32;
    let mut missing_needs = 0u32;
    let mut query = world.query::<(Entity, &Pop)>();
    for (entity, _) in query.iter(world) {
        total += 1;
        if world.get::<PopName>(entity).is_none() {
            missing_name += 1;
        }
        if world
            .get::<scale::layer1::health::Health>(entity)
            .is_none()
        {
            missing_health += 1;
        }
        if world
            .get::<scale::layer1::economy::Wallet>(entity)
            .is_none()
        {
            missing_wallet += 1;
        }
        if world.get::<GridPosition>(entity).is_none() {
            missing_pos += 1;
        }
        if world.get::<Needs>(entity).is_none() {
            missing_needs += 1;
        }
    }
    let ghosts = missing_name
        .max(missing_health)
        .max(missing_wallet)
        .max(missing_pos)
        .max(missing_needs);
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Metric").add_attribute(Attribute::Bold),
            Cell::new("Count").add_attribute(Attribute::Bold),
        ]);
    table.add_row(vec![Cell::new("Pop entities"), Cell::new(total)]);
    table.add_row(vec![Cell::new("Missing PopName"), Cell::new(missing_name)]);
    table.add_row(vec![Cell::new("Missing Health"), Cell::new(missing_health)]);
    table.add_row(vec![Cell::new("Missing Wallet"), Cell::new(missing_wallet)]);
    table.add_row(vec![Cell::new("Missing GridPosition"), Cell::new(missing_pos)]);
    table.add_row(vec![Cell::new("Missing Needs"), Cell::new(missing_needs)]);
    let verdict = if ghosts == 0 {
        "ZERO GHOSTS — every pop is a complete colonist"
    } else {
        "GHOSTS DETECTED — bare Pop entities exist"
    };
    table.add_row(vec![
        Cell::new("Verdict").add_attribute(Attribute::Bold),
        Cell::new(verdict),
    ]);
    print_dashboard_table("GHOST-POP AUDIT", table);
}

/// Debug: spawn a terrifying sighting at a tile (Spec 1371).
///
/// `scare [x] [y]` — drops a monster-sighting [`Terrifying`] marker so the
/// panic cascade can be exercised from the console. Defaults to the first
/// living pop's tile.
fn handle_scare_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::psychology::panic_spirals::{spawn_terrifying, TerrifyingKind};

    let (mut x, mut y) = (40, 25);
    if let (Some(px), Some(py)) = (parts.get(1), parts.get(2)) {
        if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
            x = px;
            y = py;
        }
    } else {
        // Default: right next to the first pop with a position.
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = q.iter(world).next() {
            x = pos.x + 1;
            y = pos.y;
        }
    }
    let entity = spawn_terrifying(world, x, y, TerrifyingKind::Monster);
    print_dashboard_panel(
        "TERRIFYING SIGHTING",
        &format!(
            "A monster sighting materializes at ({x}, {y}) (entity #{}).\nNearby pops will panic and flee; panic spreads on contact.",
            entity.index()
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}


/// Raise a support pillar at a tile (headless `pillar` command, Spec 338).
fn handle_pillar_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::structural_integrity::place_support_pillar;

    if parts.len() < 3 {
        print_dashboard_panel(
            "ERROR",
            "Usage: pillar <x> <y>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let (x, y) = match (parts[1].parse::<i32>(), parts[2].parse::<i32>()) {
        (Ok(x), Ok(y)) => (x, y),
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Invalid coordinates",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    place_support_pillar(world, x, y);
    print_dashboard_panel(
        "PILLAR RAISED",
        &format!(
            "A support pillar now bears the load at ({x}, {y}). Hollowed neighbors\nrecalculate their support next tick — pillar-and-stall mining keeps ceilings up."
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Structural integrity report: tracked tiles, support values, cave-in ledger (Spec 338).
fn print_integrity(world: &mut World) {
    use scale::layer1::structural_integrity::{
        CaveInLedger, Collapsed, MinedStatus, SupportPillar, SupportValue, TileCoords,
    };

    let tiles: Vec<(Entity, i32, i32, f32)> = {
        let mut q = world.query::<(Entity, &TileCoords, &SupportValue, &MinedStatus)>();
        q.iter(world)
            .filter(|(_, _, _, m)| m.is_mined)
            .map(|(e, c, s, _)| (e, c.x, c.y, s.value))
            .collect()
    };
    let mut collapsed = 0usize;
    let mut weakest: Option<(i32, i32, f32)> = None;
    for (e, x, y, v) in &tiles {
        if world.get::<Collapsed>(*e).is_some() {
            collapsed += 1;
        }
        match weakest {
            Some((_, _, w)) if *v >= w => {}
            _ => weakest = Some((*x, *y, *v)),
        }
    }
    let pillars = world
        .query_filtered::<Entity, With<SupportPillar>>()
        .iter(world)
        .count();
    let ledger = world
        .get_resource::<CaveInLedger>()
        .map(|l| (l.total_cave_ins, l.total_damage))
        .unwrap_or_default();
    let body = format!(
        "Tracked hollowed tiles: {}\nCollapsed (rubble): {collapsed}\nSupport pillars raised: {pillars}\nCave-ins: {} (total damage {:.0})\nWeakest tile: {}\n\nMine designations register their hollow for support tracking.\nSupport < 0.2 collapses: rubble seals the tunnel, nearby pops are hurt.",
        tiles.len(),
        ledger.0,
        ledger.1,
        weakest
            .map(|(x, y, v)| format!("({x}, {y}) at {v:.2}"))
            .unwrap_or_else(|| "none".to_string()),
    );
    print_dashboard_panel(
        "STRUCTURAL INTEGRITY",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Show vermin status: counts by species + silk ledger (Spec 337).
fn print_vermin(world: &mut World) {    use scale::layer1::nature::symbiotic_pests::{banked_silk, unharvested_silk, vermin_counts};

    let (rats, beetles, spiders) = vermin_counts(world);
    let total = rats + beetles + spiders;
    if total == 0 {
        print_dashboard_panel(
            "VERMIN STATUS",
            "No vermin in the colony. The stockpiles are clean... for now.",
            Some(comfy_table::Color::Green),
            None,
        );
        return;
    }
    print_dashboard_panel(
        "VERMIN STATUS",
        &format!(
            "Vermin: {total} total\n  Grain Rats: {rats} (food thieves)\n  Brain Borer Beetles: {beetles} (rat predators)\n  Silk Weaver Spiders: {spiders} (silk weavers)\nBanked silk: {:.1}\nUnharvested silk on spiders: {:.1}\n`vermin harvest` banks the woven silk; `exterminate` culls (rats become meat, spiders bank silk); `vermin protect` seals a stockpile.",
            banked_silk(world),
            unharvested_silk(world),
        ),
        Some(comfy_table::Color::Yellow),
        None,
    );
}

/// `vermin ...` — subcommand dispatcher (Spec 337):
/// status | infest [n] [species] | exterminate [all|rat|beetle|spider] |
/// harvest | protect [x] [y]
fn handle_vermin_command(world: &mut World, parts: &[&str]) {
    match parts.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
        None | Some("status") | Some("list") => print_vermin(world),
        // Re-slice so the sub-handlers see ["infest", n, species] etc.
        Some("infest") => handle_infest_command(world, &parts[1..]),
        Some("exterminate") => handle_exterminate_command(world, &parts[1..]),
        Some("harvest") => {
            use scale::layer1::nature::symbiotic_pests::harvest_silk;
            let banked = harvest_silk(world);
            print_dashboard_panel(
                "SILK HARVEST",
                &format!("Banked {banked:.1} silk from the weavers."),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        Some("protect") => {
            use scale::layer1::nature::symbiotic_pests::toggle_pest_proof;
            let (mut x, mut y) = (40, 25);
            if let (Some(px), Some(py)) = (parts.get(2), parts.get(3)) {
                if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
                    x = px;
                    y = py;
                }
            }
            match toggle_pest_proof(world, x, y) {
                Some(true) => print_dashboard_panel(
                    "PEST SAFE",
                    &format!("The stockpile nearest ({x}, {y}) is now sealed against vermin (Pest Safe)."),
                    Some(comfy_table::Color::Green),
                    None,
                ),
                Some(false) => print_dashboard_panel(
                    "PEST SAFE",
                    &format!("The stockpile nearest ({x}, {y}) is no longer sealed — vermin may return."),
                    Some(comfy_table::Color::Yellow),
                    None,
                ),
                None => print_dashboard_panel(
                    "PEST SAFE",
                    "No stockpile buildings exist.",
                    Some(comfy_table::Color::Red),
                    None,
                ),
            }
        }
        Some(other) => print_dashboard_panel(
            "VERMIN",
            &format!(
                "Unknown vermin subcommand: {other}. Try: status, infest, exterminate, harvest, protect."
            ),
            Some(comfy_table::Color::Red),
            None,
        ),
    }
}

/// `infest [n] [species]` — debug: spawn n vermin near a stockpile (Spec 337).
fn handle_infest_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::nature::symbiotic_pests::{spawn_vermin_at, VerminSpecies};

    let n: usize = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(3)
        .min(50);
    let species = parts
        .get(2)
        .and_then(|s| VerminSpecies::parse(s))
        .unwrap_or(VerminSpecies::GrainRat);
    // Near the first stockpile building; fall back to the first pop's tile.
    let (mut x, mut y) = (40, 25);
    let mut q = world.query_filtered::<&GridPosition, With<Stockpile>>();
    if let Some(pos) = q.iter(world).next() {
        x = pos.x;
        y = pos.y;
    } else {
        let mut pq = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = pq.iter(world).next() {
            x = pos.x;
            y = pos.y;
        }
    }
    for i in 0..n {
        let dx = (i % 3) as i32 - 1;
        let dy = ((i / 3) % 3) as i32 - 1;
        spawn_vermin_at(world, species, x + dx, y + dy);
    }
    print_dashboard_panel(
        "INFESTATION",
        &format!("Spawned {n} {} near ({x}, {y}).", species.label()),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// `exterminate [all|rat|beetle|spider]` — cull vermin (Spec 337). Rats are
/// dressed for meat (+food), spiders bank their woven silk. Beetles eat the
/// rats for you — cull them only if you mean it.
fn handle_exterminate_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::nature::symbiotic_pests::{exterminate_vermin, VerminSpecies};

    let species = match parts.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
        None | Some("all") => None,
        Some(other) => match VerminSpecies::parse(other) {
            Some(s) => Some(s),
            None => {
                print_dashboard_panel(
                    "EXTERMINATION",
                    &format!("Unknown species: {other}. Try: all, rat, beetle, spider."),
                    Some(comfy_table::Color::Red),
                    None,
                );
                return;
            }
        },
    };
    let report = exterminate_vermin(world, species);
    let total = report.rats + report.beetles + report.spiders;
    if total == 0 {
        print_dashboard_panel(
            "EXTERMINATION",
            "No matching vermin to exterminate.",
            Some(comfy_table::Color::Green),
            None,
        );
        return;
    }
    print_dashboard_panel(
        "EXTERMINATION",
        &format!(
            "Culled: {} rats, {} beetles, {} spiders.\n+{:.1} food (dressed rats), +{:.1} silk banked.",
            report.rats, report.beetles, report.spiders, report.food_gained, report.silk_gained
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// List currently panicking pops (Spec 1371).
/// Spec 446: scent command - no args prints the olfactory panel;
/// `scent foul <x> <y> [strength]` / `scent pleasant <x> <y> [strength]`
/// spawns a debug emitter so the map can be playtested live.
fn handle_scent_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::olfactory::{ScentEmitter, ScentType};
    match parts.get(1).copied() {
        Some(kind @ ("foul" | "pleasant")) => {
            let (Ok(x), Ok(y)) = (
                parts.get(2).copied().unwrap_or("0").parse::<i32>(),
                parts.get(3).copied().unwrap_or("0").parse::<i32>(),
            ) else {
                println!("Usage: scent foul|pleasant <x> <y> [strength]");
                return;
            };
            let strength: f32 = parts
                .get(4)
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(10.0);
            let scent_type = if kind == "pleasant" {
                ScentType::Pleasant
            } else {
                ScentType::Foul
            };
            world.spawn((
                ScentEmitter::new(scent_type, strength),
                scale::layer1::map::GridPosition { x, y },
            ));
            println!("SCENT spawned {kind} emitter strength={strength} at ({x}, {y})");
        }
        _ => print_scent(world),
    }
}

/// Spec 447: drop command - `drop <x> <y> [radius]` fires a standard
/// orbital drop (food + scrap crates, scattered and flagged for
/// hauling); `drop heavy <x> <y>` fires one heavy scrap crate on a
/// direct hit, which craters soft ground. `drops` lists live crates.
fn handle_drop_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::logistics::orbital_drop::{OrbitalDropEvent, OrbitalDropItem};
    use scale::layer1::map::GridPosition;

    let (heavy, coord_idx) = match parts.get(1).copied() {
        Some("heavy") => (true, 2),
        _ => (false, 1),
    };
    let (Ok(x), Ok(y)) = (
        parts.get(coord_idx).copied().unwrap_or("").parse::<i32>(),
        parts.get(coord_idx + 1).copied().unwrap_or("").parse::<i32>(),
    ) else {
        println!("Usage: drop [heavy] <x> <y> [radius]  |  drops");
        return;
    };
    let (items, scatter_radius) = if heavy {
        (
            vec![OrbitalDropItem::with_amount(
                scale::layer1::items::ItemType::Scrap,
                50.0,
            )],
            0,
        )
    } else {
        let radius: i32 = parts
            .get(coord_idx + 2)
            .and_then(|s| s.parse().ok())
            .unwrap_or(5);
        (
            vec![
                OrbitalDropItem::with_amount(scale::layer1::items::ItemType::Potato, 10.0),
                OrbitalDropItem::with_amount(scale::layer1::items::ItemType::Scrap, 5.0),
            ],
            radius,
        )
    };
    world.init_resource::<bevy_ecs::event::Events<OrbitalDropEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<OrbitalDropEvent>>()
        .send(OrbitalDropEvent {
            target: GridPosition { x, y },
            items,
            scatter_radius,
        });
    println!("DROP orbital drop inbound at ({x}, {y}) radius={scatter_radius} heavy={heavy}");
}

/// Spec 447: list orbital-drop crates still on the ground.
fn print_drops(world: &mut World) {
    use scale::layer1::logistics::orbital_drop::{DroppedCrate, NeedsHauling};
    use scale::layer1::map::GridPosition;

    let mut rows: Vec<String> = Vec::new();
    let mut q = world.query::<(
        Entity,
        &DroppedCrate,
        &GridPosition,
        Option<&NeedsHauling>,
        Option<&scale::layer1::spoilage::Perishable>,
    )>();
    for (entity, crate_, pos, flagged, spoiling) in q.iter(world) {
        rows.push(format!(
            "#{} {:?} x{:.0} at ({}, {}) haul={} spoiling={}",
            entity.index(),
            crate_.item,
            crate_.amount,
            pos.x,
            pos.y,
            flagged.is_some(),
            spoiling.is_some()
        ));
    }
    println!("DROPS crates={}", rows.len());
    for row in rows.iter().take(20) {
        println!("  {row}");
    }
}

/// Spec 446: scent panel - peak foul/pleasant, scented-tile count,
/// and the five foulest tiles on the map.
fn print_scent(world: &mut World) {
    use scale::layer1::olfactory::ScentMap;
    let Some(map) = world.get_resource::<ScentMap>() else {
        println!("SCENT no scent map (world not set up)");
        return;
    };
    let mut foul_tiles: Vec<(i32, i32, f32)> = Vec::new();
    for y in 0..map.height {
        for x in 0..map.width {
            let tile = map.tiles[y * map.width + x];
            if tile.foul > 0.05 {
                foul_tiles.push((x as i32, y as i32, tile.foul));
            }
        }
    }
    foul_tiles.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    println!(
        "SCENT peak_foul={:.1} peak_pleasant={:.1} scented_tiles={} foul_tiles={}",
        map.peak_foul(),
        map.peak_pleasant(),
        map.scented_tiles(),
        foul_tiles.len()
    );
    for (x, y, foul) in foul_tiles.iter().take(5) {
        println!("  foul {foul:.1} at ({x}, {y})");
    }
}

fn print_panics(world: &mut World) {
    use scale::layer1::psychology::panic_spirals::Panic;

    let mut rows: Vec<String> = Vec::new();
    // Same census population as STATS `pops=`/`panicking=` (Item 85):
    // hidden stowaways are not listed here either — the panel must not
    // leak (or out-count) the census it feeds.
    let mut q = world.query_filtered::<
        (Entity, Option<&PopName>, &GridPosition, &Panic),
        (
            With<Pop>,
            With<scale::layer1::health::Health>,
            Without<scale::layer1::social::ship_stowaway::Stowaway>,
            Without<scale::layer1::health::Dead>,
        ),
    >();
    for (entity, name, pos, panic) in q.iter(world) {
        let name = name.map_or_else(|| "?".to_string(), |n| n.0.clone());
        rows.push(format!(
            "#{} {name} at ({}, {}) — {} ticks of panic left",
            entity.index(),
            pos.x,
            pos.y,
            panic.timer
        ));
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "PANIC STATUS",
            "No pops are panicking. The colony is (for now) calm.",
            Some(comfy_table::Color::Green),
            None,
        );
    } else {
        print_dashboard_panel(
            "PANIC STATUS",
            &format!("{} panicking:\n{}", rows.len(), rows.join("\n")),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Show the relationship web (headless `relationships` command, Spec 391).
///
/// Census first (the same numbers STATS reports as `bonds=`/`friends=`/
/// `rivals=`), then one line per pop that feels anything about anyone:
/// strongest friend, strongest rival, and the live proximity aura
/// (`SocialBuff`) those bonds are currently producing.
fn print_relationships(world: &mut World) {
    use scale::layer1::social::pop_relationships::relationship_census;
    use scale::layer1::social::{Relationships, SocialBuff};

    let census = relationship_census(world);

    // Resolve names up front so affinity targets can be labelled.
    let mut names: std::collections::HashMap<Entity, String> = std::collections::HashMap::new();
    {
        let mut q = world.query::<(Entity, &PopName)>();
        for (entity, name) in q.iter(world) {
            names.insert(entity, name.0.clone());
        }
    }
    let label = |entity: Entity| -> String {
        names
            .get(&entity)
            .cloned()
            .unwrap_or_else(|| format!("#{}", entity.index()))
    };

    let mut rows: Vec<String> = Vec::new();
    let mut q = world.query::<(Entity, Option<&PopName>, &Relationships, Option<&SocialBuff>)>();
    for (entity, name, rels, buff) in q.iter(world) {
        if rels.affinities.is_empty() {
            continue;
        }
        let name = name.map_or_else(|| format!("#{}", entity.index()), |n| n.0.clone());
        let mut friend: Option<(Entity, f32)> = None;
        let mut rival: Option<(Entity, f32)> = None;
        for (&other, &value) in rels.affinities.iter() {
            if value > 0.0 && friend.is_none_or(|(_, v)| value > v) {
                friend = Some((other, value));
            }
            if value < 0.0 && rival.is_none_or(|(_, v)| value < v) {
                rival = Some((other, value));
            }
        }
        let friend_s = friend.map_or_else(
            || "friend: none".to_string(),
            |(e, v)| format!("friend: {} ({v:+.0})", label(e)),
        );
        let rival_s = rival.map_or_else(
            || "rival: none".to_string(),
            |(e, v)| format!("rival: {} ({v:+.0})", label(e)),
        );
        let aura_s = buff.map_or_else(
            || "aura: none".to_string(),
            |b| format!("aura: {:+.2}", b.value),
        );
        rows.push(format!(
            "#{id} {name} — {friend_s}; {rival_s}; {aura_s}",
            id = entity.index()
        ));
    }
    rows.sort();

    if rows.is_empty() {
        print_dashboard_panel(
            "RELATIONSHIPS",
            "No bonds yet. Pops grow closer working shared shifts;\nfeelings fade when pops stop meeting.",
            Some(comfy_table::Color::Green),
            None,
        );
    } else {
        print_dashboard_panel(
            "RELATIONSHIPS",
            &format!(
                "Bonds: {}  Friends: {}  Rivals: {}\n{}",
                census.bonds,
                census.friends,
                census.rivals,
                rows.join("\n")
            ),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Show the tool economy (headless `tools` command, Spec 392).
///
/// Census first (the same numbers STATS reports as `toolless=` /
/// `worn_tools=` / `tool_dur=`), plus the Smithy-fed stockpile pool that
/// `FetchTool` draws replacements from.
fn print_tools(world: &mut World) {
    let census = scale::layer1::tool_economy::tool_census(world);
    let pool = world
        .get_resource::<scale::layer1::resources::ColonyResources>()
        .map_or(0.0, |r| r.tools);
    print_dashboard_panel(
        "TOOL ECONOMY",
        &format!(
            "Equipped: {}  Toolless: {}  Worn: {}\nAvg durability: {:.0}%  Stockpile pool: {pool:.1}\n\nTools wear 0.1 per work tick and break at zero (ToolBrokenEvent).\nTool-requiring work without a working tool runs at 0.1x speed;\nFetchTool (0.95) rushes a Smithy-made replacement.",
            census.equipped,
            census.toolless,
            census.worn,
            census.avg_durability * 100.0,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Show Founder/Veteran/NewBlood seniority counts (Spec 333).
///
/// `seniority` — counts plus a sample of pops with their tier and authority.
/// `seniority friction [a] [b]` — force a rankling encounter between two pops
/// (auto-picks the first Founder and first NewBlood when no ids are given).
fn handle_seniority_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::seniority::{Seniority, SeniorityFrictionEvent, SeniorityStatus};

    if parts.get(1).is_some_and(|s| *s == "friction") {
        let explicit_a: Option<u32> = parts.get(2).and_then(|s| s.parse().ok());
        let explicit_b: Option<u32> = parts.get(3).and_then(|s| s.parse().ok());
        let pair: Option<(Entity, Entity)> = match (explicit_a, explicit_b) {
            (Some(a), Some(b)) => {
                let a_ent = find_pop_by_id(world, a).map(|(e, _)| e);
                let b_ent = find_pop_by_id(world, b).map(|(e, _)| e);
                a_ent.zip(b_ent)
            }
            _ => {
                // Auto-pick: first Founder and first NewBlood in the world.
                let mut founder_ent = None;
                let mut newblood_ent = None;
                let mut q =
                    world.query_filtered::<(Entity, &Seniority), With<Pop>>();
                for (entity, seniority) in q.iter(world) {
                    match seniority.status {
                        SeniorityStatus::Founder if founder_ent.is_none() => {
                            founder_ent = Some(entity);
                        }
                        SeniorityStatus::NewBlood if newblood_ent.is_none() => {
                            newblood_ent = Some(entity);
                        }
                        _ => {}
                    }
                    if founder_ent.is_some() && newblood_ent.is_some() {
                        break;
                    }
                }
                founder_ent.zip(newblood_ent)
            }
        };
        match pair {
            Some((ae, be)) => {
                world.send_event(SeniorityFrictionEvent { a: ae, b: be });
                {
                    use bevy_ecs::system::RunSystemOnce;
                    let _ = world.run_system_once(
                        scale::layer1::social::seniority::seniority_friction_event_system,
                    );
                }
                print_dashboard_panel(
                    "SENIORITY FRICTION",
                    &format!(
                        "Forced a rankling encounter between pop #{} and pop #{}.\nIf exactly one is a Founder and the other NewBlood, the founder now carries a decaying 'New Blood Friction' mood modifier.",
                        ae.index(),
                        be.index()
                    ),
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            }
            None => println!(
                "No Founder/NewBlood pair available — list ids with `pops` or wait for new arrivals."
            ),
        }
        return;
    }

    use scale::layer1::social::seniority::seniority_counts;
    use scale::layer1::social::seniority::{FRICTION_LABEL, OUTNUMBERED_LABEL};
    use scale::layer1::social::morale::Morale;

    let (f, v, n) = seniority_counts(world);
    let mut rows: Vec<String> = Vec::new();
    let mut q = world.query_filtered::<(Entity, Option<&PopName>, &Seniority, Option<&Morale>), With<Pop>>();
    for (entity, name, seniority, morale) in q.iter(world).take(10) {
        let name = name.map_or_else(|| "?".to_string(), |x| x.0.clone());
        let tier = match seniority.status {
            SeniorityStatus::Founder => "Founder",
            SeniorityStatus::Veteran => "Veteran",
            SeniorityStatus::NewBlood => "NewBlood",
        };
        let friction = morale.is_some_and(|m| {
            m.modifiers
                .iter()
                .any(|x| x.label == FRICTION_LABEL || x.label == OUTNUMBERED_LABEL)
        });
        rows.push(format!(
            "#{} {name} — {tier} (authority x{:.1}){}",
            entity.index(),
            seniority.authority_multiplier,
            if friction { " [friction]" } else { "" }
        ));
    }
    let body = if rows.is_empty() {
        "No pops have seniority yet.".to_string()
    } else {
        rows.join("\n")
    };
    print_dashboard_panel(
        "SENIORITY",
        &format!("Founders: {f}  Veterans: {v}  NewBlood: {n}\n\n{body}"),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

/// Debug: trigger a wind surge so canyon tiles howl (Spec 1374).
///
/// `howl [speed]` — sets the base global wind speed (default 6.0); the surge
/// persists until `calm`. Takes effect on the next tick.
fn handle_howl_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::atmosphere::BaseGlobalWind;
    use scale::layer1::physics::resonance::HowlingState;

    let speed = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(6.0);
    world.resource_mut::<BaseGlobalWind>().speed = speed;
    // HowlingState reflects the last completed tick — useful once the surge lands.
    let howling = world.resource::<HowlingState>();
    let sample: Vec<String> = howling
        .tiles
        .iter()
        .take(5)
        .map(|(x, y)| format!("({x}, {y})"))
        .collect();
    let where_howling = if howling.tiles.is_empty() {
        "none yet — run `tick` and ask again".to_string()
    } else {
        format!(
            "{} tile(s), e.g. {}",
            howling.tiles.len(),
            sample.join(", ")
        )
    };
    print_dashboard_panel(
        "WIND SURGE",
        &format!(
            "Base wind speed set to {speed:.1} (takes effect next tick).\nCanyon tiles above the howl threshold will sing — the noise stresses pops, but resonance crystals harvest it for power.\nHowling now: {where_howling}.\n`calm` ends the surge."
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: end the wind surge (Spec 1374).
fn handle_calm_command(world: &mut World) {
    use scale::layer1::atmosphere::BaseGlobalWind;

    world.resource_mut::<BaseGlobalWind>().speed = 1.0;
    print_dashboard_panel(
        "THE AIR SETTLES",
        "Base wind speed back to 1.0. The canyons will fall silent within a tick or two.",
        Some(comfy_table::Color::Green),
        None,
    );
}

/// Debug: place a resonance crystal at a tile (Spec 1374).
///
/// `crystal [x] [y]` — with no coordinates, attunes at the loudest currently
/// howling tile (falls back to the first living pop's tile when silent), so
/// the harvest mechanic is one command away from a `howl` surge.
fn handle_crystal_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::physics::resonance::{spawn_resonance_crystal, HowlingState};

    let (mut x, mut y) = (40, 25);
    if let (Some(px), Some(py)) = (parts.get(1), parts.get(2)) {
        if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
            x = px;
            y = py;
        }
    } else if let Some((hx, hy)) = world.resource::<HowlingState>().tiles.first() {
        // Default: a currently howling tile, so the harvest is audible.
        x = *hx;
        y = *hy;
    } else {
        // Fallback: at the first pop with a position.
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = q.iter(world).next() {
            x = pos.x;
            y = pos.y;
        }
    }
    let entity = spawn_resonance_crystal(world, x, y);
    print_dashboard_panel(
        "RESONANCE CRYSTAL PLACED",
        &format!(
            "Crystal #{} attuned at ({x}, {y}).\nIt harvests tile noise into the power grid — place it where the canyon howls.",
            entity.index()
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// List resonance crystals with their tile noise and power output (Spec 1374).
fn print_crystals(world: &mut World) {
    use scale::layer1::acoustic::NoiseMap;
    use scale::layer1::energy::PowerSource;
    use scale::layer1::physics::resonance::ResonanceCrystal;

    // Collect crystal rows first (the query borrows world mutably), then do
    // the noise lookups with a separate shared borrow — the two can't overlap.
    let crystals: Vec<(usize, i32, i32, f32, bool)> = {
        let mut q = world.query::<(Entity, &GridPosition, &ResonanceCrystal, &PowerSource)>();
        q.iter(world)
            .map(|(entity, pos, _crystal, source)| {
                (
                    entity.index() as usize,
                    pos.x,
                    pos.y,
                    source.output,
                    source.active,
                )
            })
            .collect()
    };
    let noise = world.resource::<NoiseMap>();
    let mut rows: Vec<String> = Vec::new();
    for (index, x, y, output, active) in crystals {
        let level = noise.get(x, y);
        rows.push(format!(
            "#{index} at ({x}, {y}) — noise {level:.2}, output {output:.1}/tick ({})",
            if active { "harvesting" } else { "quiet" }
        ));
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "RESONANCE CRYSTALS",
            "No crystals placed. Use `crystal [x] [y]` to attune one.",
            Some(comfy_table::Color::Cyan),
            None,
        );
    } else {
        print_dashboard_panel(
            "RESONANCE CRYSTALS",
            &format!("{} crystal(s):\n{}", rows.len(), rows.join("\n")),
            Some(comfy_table::Color::Cyan),
            None,
        );
    }
}

/// Issue a manufacturer recall notice (Spec 1373).
fn handle_recall_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
    use scale::layer1::economy::recall::{
        item_display_name, parse_recallable_item, RecallManager,
    };

    let item_name = match parts.get(1) {
        Some(n) => n.to_string(),
        None => {
            print_dashboard_panel(
                "ERROR",
                "Usage: recall <item> [manufacturer] [reason...]",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let item_type = match parse_recallable_item(&item_name) {
        Some(t) => t,
        None => {
            print_dashboard_panel(
                "ERROR",
                &format!(
                    "Unknown item: '{item_name}'. Try: rations, potato, wheat, stim, tools, ..."
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let manufacturer = parts
        .get(2)
        .map(|s| s.to_string())
        .unwrap_or_else(|| "OmniNutri Corp".to_string());
    let reason = {
        let rest = parts.get(3..).map(|s| s.join(" ")).unwrap_or_default();
        if rest.is_empty() {
            "defective batch".to_string()
        } else {
            rest
        }
    };
    // Direct world manipulation (headless pattern): takes effect immediately.
    world.init_resource::<RecallManager>();
    let is_new = world.resource_mut::<RecallManager>().issue(item_type);
    world.init_resource::<bevy_ecs::event::Events<AddChronicleEvent>>();
    if is_new {
        world
            .resource_mut::<bevy_ecs::event::Events<AddChronicleEvent>>()
            .send(AddChronicleEvent {
                text: format!(
                    "RECALL NOTICE: {manufacturer} has recalled all {} — {reason}. Use at your own risk; return stock for credits.",
                    item_display_name(&item_type),
                ),
                importance: EventImportance::Major,
            });
    }
    print_dashboard_panel(
        "RECALL ISSUED",
        &format!(
            "{manufacturer} has recalled all {} — {reason}.\nUsing it risks critical failure; 'return_stock {} <qty>' returns it for credits.",
            item_display_name(&item_type),
            item_name.to_lowercase()
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Issue or lift the shelter order (Item 77 Phase 2 counterplay).
///
/// `shelter` orders every pop in thin air to head for the nearest
/// pressurized tile; `shelter off` lifts it. (Headless `recall` is the
/// Spec 1373 product recall, so the atmosphere order is `shelter`.)
fn handle_shelter_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
    use scale::layer1::physics::pressure::ShelterOrder;

    let lift = parts.get(1).is_some_and(|arg| *arg == "off");
    let tick = world.resource::<SimulationTime>().tick;
    world.init_resource::<ShelterOrder>();
    {
        let mut order = world.resource_mut::<ShelterOrder>();
        order.active = !lift;
        order.issued_tick = if lift { 0 } else { tick };
    }
    world.init_resource::<bevy_ecs::event::Events<AddChronicleEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<AddChronicleEvent>>()
        .send(AddChronicleEvent {
            text: if lift {
                "The shelter order is lifted. The colony goes back to work.".to_string()
            } else {
                "SHELTER ORDER: everyone in thin air, get inside — now.".to_string()
            },
            importance: EventImportance::Major,
        });
    print_dashboard_panel(
        if lift { "SHELTER LIFTED" } else { "SHELTER ORDER" },
        if lift {
            "The shelter order is lifted."
        } else {
            "All pops in vacuum are heading for pressurized tiles."
        },
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// List active manufacturer recalls (Spec 1373).
fn print_recalls(world: &mut World) {
    use scale::layer1::economy::recall::{item_display_name, RecallManager};

    let Some(manager) = world.get_resource::<RecallManager>() else {
        print_dashboard_panel(
            "ACTIVE RECALLS",
            "Recall system not initialized yet (tick once).",
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    };
    if manager.recalled.is_empty() {
        print_dashboard_panel(
            "ACTIVE RECALLS",
            "No active recalls. Your products are (allegedly) safe.",
            Some(comfy_table::Color::Green),
            None,
        );
        return;
    }
    let mut rows: Vec<String> = manager
        .recalled
        .iter()
        .map(|t| format!("- {}", item_display_name(t)))
        .collect();
    rows.sort();
    print_dashboard_panel(
        "ACTIVE RECALLS",
        &format!(
            "{}\n\nUsing these risks critical failure. 'return_stock <item> <qty>' returns stock for credits.",
            rows.join("\n")
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Return recalled stock for credits (Spec 1373).
fn handle_return_stock_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::chronicle::{AddChronicleEvent, EventImportance};
    use scale::layer1::economy::inflation::EmpireResources;
    use scale::layer1::economy::recall::{
        item_display_name, parse_recallable_item, remove_stock, RecallConfig, RecallManager,
    };
    use scale::layer1::economy::resources::ColonyResources;

    let (item_name, qty) = match (parts.get(1), parts.get(2)) {
        (Some(n), Some(q)) => (n.to_string(), q.parse::<u32>().unwrap_or(0)),
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Usage: return_stock <item> <qty>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let item_type = match parse_recallable_item(&item_name) {
        Some(t) => t,
        None => {
            print_dashboard_panel(
                "ERROR",
                &format!("Unknown item: '{item_name}'."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    if qty == 0 {
        print_dashboard_panel(
            "ERROR",
            "Quantity must be positive.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    // Direct world manipulation (headless pattern): takes effect immediately.
    let is_recalled = world
        .get_resource::<RecallManager>()
        .is_some_and(|m| m.is_recalled(&item_type));
    if !is_recalled {
        print_dashboard_panel(
            "RETURN REJECTED",
            &format!(
                "{} is not under recall — the manufacturer will not buy it back.",
                item_display_name(&item_type)
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let credits_per_item = world
        .get_resource::<RecallConfig>()
        .map(|c| c.credits_per_item)
        .unwrap_or(5.0);
    let returned = world
        .get_resource_mut::<ColonyResources>()
        .map(|mut r| remove_stock(&mut r, &item_type, qty))
        .unwrap_or(0);
    if returned == 0 {
        print_dashboard_panel(
            "RETURN REJECTED",
            &format!(
                "No {} in stock to return.",
                item_display_name(&item_type)
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let payout = returned as f32 * credits_per_item;
    let mut empire_q = world.query::<&mut EmpireResources>();
    for mut empire in empire_q.iter_mut(world) {
        empire.credits += payout;
    }
    world.init_resource::<bevy_ecs::event::Events<AddChronicleEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<AddChronicleEvent>>()
        .send(AddChronicleEvent {
            text: format!(
                "Returned {returned} recalled {} for {payout:.0} credits.",
                item_display_name(&item_type),
            ),
            importance: EventImportance::Minor,
        });
    print_dashboard_panel(
        "STOCK RETURNED",
        &format!(
            "Returned {returned}× {} for {payout:.0} credits.",
            item_display_name(&item_type),
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Diagnostic: dump raw entity/component counts for pop-related entities.
/// Temporary revival diagnostic — not for long-term use.
fn format_action_type_headless(action: scale::layer1::ActionType) -> String {
    use scale::layer1::ActionType;
    match action {
        ActionType::SatisfyHunger => "🍖 Eating".to_string(),
        ActionType::SatisfyRest => "💤 Sleeping".to_string(),
        ActionType::Socialize => "💬 Socializing".to_string(),
        ActionType::Explore => "🔭 Exploring".to_string(),
        ActionType::Work => "⚒ Working".to_string(),
        ActionType::Repair => "🔧 Repairing".to_string(),
        ActionType::Research => "📚 Researching".to_string(),
        ActionType::Haul => "📦 Hauling".to_string(),
        ActionType::SeekMedicalCare => "🏥 Healing".to_string(),
        ActionType::BuryCorpse => "⚰️ Burying".to_string(),
        ActionType::FetchTool => "🔧 Fetching Tool".to_string(),
        ActionType::Idle => "⏳ Idle".to_string(),
        ActionType::Vandalize => "🔨 Vandalizing".to_string(),
        ActionType::Binge => "🍖 Bingeing".to_string(),
        ActionType::Daze => "😵 Dazed".to_string(),
        ActionType::Fight => "⚔️ Fighting".to_string(),
        ActionType::Refine => "⚙️ Refining".to_string(),
        ActionType::Farm => "🌾 Farming".to_string(),
        ActionType::Warden => "👮 Arresting".to_string(),
        ActionType::Sleepwalking => "💤 Sleepwalking".to_string(),
        ActionType::Tame => "♥ Taming".to_string(),
        ActionType::FireStarting => "🔥 Starting Fire".to_string(),
        ActionType::HideInRoom => "🚪 Hiding".to_string(),
        ActionType::SadWander => "😢 Wandering Sadly".to_string(),
        ActionType::FetchClothing => "👕 Fetching Clothes".to_string(),
        ActionType::FetchSuit => "🧑‍🚀 Fetching EVA Suit".to_string(),
        ActionType::TelekineticWork => "🔮 Telekinetic Work".to_string(),
        ActionType::Surgery => "🏥 Undergoing Surgery".to_string(),
        ActionType::Charge => "⚡ Charging".to_string(),
        ActionType::Hobby => "🎨 Hobby".to_string(),
        ActionType::Admin => "📝 Administering".to_string(),
        ActionType::ScrawlMemeticSigil => "👁 Scrawling Sigil".to_string(),
        ActionType::PreCrimeArrest => "🛡 Pre-Crime Arrest".to_string(),
        ActionType::ConsumeChemical => "💊 Consuming".to_string(),
        ActionType::CollectSample => "🧬 Collecting".to_string(),
        ActionType::UseShower => "🚿 Showering".to_string(),
        ActionType::ListenToTheHum => "🌀 Listening".to_string(),
        ActionType::Clean => "🧹 Cleaning".to_string(),
        ActionType::PurgeResidue => "🧹 Purging Ghost Code".to_string(),
        ActionType::VoidStare => "👁 Staring into Abyss".to_string(),
        ActionType::VisitSanctuary => "🧘 Seeking Sanctuary".to_string(),
        ActionType::ExtinguishFire => "🧯 Extinguishing".to_string(),
        ActionType::TreatWounds => "🩹 Treating Wounds".to_string(),
        ActionType::Flee => "🏃 Fleeing".to_string(),
        ActionType::Sabotage => "💣 Sabotaging".to_string(),
        ActionType::Protest => "🗣️ Protesting".to_string(),
        ActionType::Gossip => "🗣️ Gossiping".to_string(),
        ActionType::Philosophize => "🤔 Philosophizing".to_string(),
        ActionType::RealityCollapse => "🔥 Reality Collapse".to_string(),
        ActionType::PerformAncientRoutine => "🗿 Ancient Routine".to_string(),
        ActionType::MemeticObsession => "🌀 Memetic Obsession".to_string(),
        ActionType::Pollinate => "🌸 Pollinating".to_string(),
        ActionType::PhantomWork => "🌙 Phantom Shift".to_string(),
        ActionType::BureaucraticParalysis => "🧊 Bureaucratic Paralysis".to_string(),
    }
}

fn get_terrain_tiles_in_radius(
    terrain: &TerrainGrid,
    center_x: i32,
    center_y: i32,
    radius: i32,
) -> (i32, i32, bevy::utils::HashMap<(i32, i32), TerrainType>) {
    let max_x = i32::try_from(terrain.width).unwrap_or(i32::MAX);
    let max_y = i32::try_from(terrain.height).unwrap_or(i32::MAX);

    let mut tiles = bevy::utils::HashMap::new();
    if center_x.checked_sub(radius).is_some()
        && center_x.checked_add(radius).is_some()
        && center_y.checked_sub(radius).is_some()
        && center_y.checked_add(radius).is_some()
    {
        for y in center_y.saturating_sub(radius)..=center_y.saturating_add(radius) {
            for x in center_x.saturating_sub(radius)..=center_x.saturating_add(radius) {
                if x >= 0 && y >= 0 && x < max_x && y < max_y {
                    if let Some(t) = terrain.get(x as usize, y as usize) {
                        tiles.insert((x, y), t);
                    }
                }
            }
        }
    }
    (max_x, max_y, tiles)
}

fn print_map(world: &mut World, center_x: i32, center_y: i32) {
    let radius = 10;

    // Copy terrain data before querying to avoid borrow conflicts
    let (width, height, terrain_tiles) =
        get_terrain_tiles_in_radius(world.resource::<TerrainGrid>(), center_x, center_y, radius);

    // Collect pop positions
    let pop_positions: Vec<(i32, i32)> = world
        .query::<&GridPosition>()
        .iter(world)
        .map(|p| (p.x, p.y))
        .collect();

    // Collect building positions and types
    let building_map: bevy::utils::HashMap<(i32, i32), BuildingType> = world
        .query::<(&GridPosition, &Building)>()
        .iter(world)
        .map(|(p, b)| ((p.x, p.y), b.building_type))
        .collect();

    // Collect designation positions
    let designation_positions: Vec<(i32, i32, DesignationType)> = world
        .query::<(&GridPosition, &Designation)>()
        .iter(world)
        .map(|(p, d)| (p.x, p.y, d.designation_type))
        .collect();

    // Colored legend at bottom
    let legend = format!(
        "Legend: {}={} {}={} {}={} {}={} {}={} {}={} {}={} {}={}",
        "☺".cyan().bold(),
        "pop".grey(),
        "·".green().dim(),
        "grass".grey(),
        ",".yellow(),
        "dirt".grey(),
        "▲".white().dim(),
        "rock".grey(),
        "≈".blue(),
        "water".grey(),
        "♣".green().bold(),
        "tree".grey(),
        "%".magenta(),
        "mine".grey(),
        "/".magenta(),
        "chop".grey()
    );

    // We want the whole map to be one big string inside the panel, with colored ANSI codes
    let mut map_content = String::new();

    // Print Header Row
    map_content.push_str("    "); // Offset for Y coords
    for x in center_x.saturating_sub(radius)..=center_x.saturating_add(radius) {
        if x < 0 || x >= width {
            map_content.push(' ');
        } else {
            map_content.push_str(&(x.abs() % 10).to_string().cyan().to_string());
        }
    }
    map_content.push('\n');

    for y in center_y.saturating_sub(radius)..=center_y.saturating_add(radius) {
        map_content.push_str(&format!("{y:3} ").cyan().to_string());
        for x in center_x.saturating_sub(radius)..=center_x.saturating_add(radius) {
            if x < 0 || y < 0 || x >= width || y >= height {
                map_content.push(' ');
                continue;
            }

            // Priority: Pop > Building > Designation > Terrain
            if pop_positions.iter().any(|&(px, py)| px == x && py == y) {
                map_content.push_str(&"☺".cyan().bold().to_string());
                continue;
            }

            if let Some(bt) = building_map.get(&(x, y)) {
                let s = match bt {
                    BuildingType::Wall => "█".white().to_string(),
                    _ => "□".yellow().to_string(),
                };
                map_content.push_str(&s);
                continue;
            }

            if let Some((_, _, dt)) = designation_positions
                .iter()
                .find(|&&(dx, dy, _)| dx == x && dy == y)
            {
                let c = match dt {
                    DesignationType::Mine => '%',
                    DesignationType::Chop => '/',
                    DesignationType::Demolish => 'X',
                    DesignationType::Repair => '+',
                    DesignationType::SetZone(_) => 'Z',
                    DesignationType::Tame => 'T',
                    DesignationType::ClearFlora => 'F',
                    DesignationType::JuryRig => 'J',
                    DesignationType::Cannibalize => 'C',
                    DesignationType::Destroy => 'D',
                    DesignationType::CollectSample => 'S',
                    DesignationType::Consume => 'E',
                    DesignationType::ExcavateDust => 'U',
                    DesignationType::Douse => '~',
                    DesignationType::Burn => 'B',
                };
                map_content.push_str(&format!("{c}").magenta().to_string());
                continue;
            }

            let tile = terrain_tiles
                .get(&(x, y))
                .copied()
                .unwrap_or(TerrainType::Grass);
            let s = match tile {
                TerrainType::Grass => "·".green().dim().to_string(),
                TerrainType::Dirt => ",".yellow().to_string(),
                TerrainType::Rock => "▲".white().dim().to_string(),
                TerrainType::Water => "≈".blue().to_string(),
                TerrainType::Tree => "♣".green().bold().to_string(),
                TerrainType::Path => "=".white().to_string(),
                TerrainType::Shrub => "\"".green().dim().to_string(),
                TerrainType::Sapling => "t".green().dim().to_string(),
                TerrainType::DeepRock => "▓".white().dim().to_string(),
                TerrainType::Crater => "o".white().dim().to_string(),
                TerrainType::MagmaRock => "≈".red().to_string(),
                TerrainType::SporeBloom => "♣".magenta().to_string(),
                TerrainType::Ash => "·".white().dim().to_string(),
                TerrainType::Artifact => "Ω".yellow().bold().to_string(),
                TerrainType::FaultLine(true) => "≈".red().to_string(),
                TerrainType::FaultLine(false) => "–".white().dim().to_string(),
                TerrainType::IndestructibleStump => "I".white().bold().to_string(),
                TerrainType::Bridge => "=".yellow().to_string(),
                TerrainType::Void => " ".black().to_string(),
                TerrainType::Tunnel => "∩".yellow().dim().to_string(),
            };
            map_content.push_str(&s);
        }
        map_content.push('\n');
    }

    map_content.push('\n');
    map_content.push_str(&legend);

    let mut table = Table::new();
    table
        .load_preset(comfy_table::presets::UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_header(vec![comfy_table::Cell::new(format!(
            "=== Map around ({center_x}, {center_y}) ==="
        ))
        .add_attribute(comfy_table::Attribute::Bold)
        .fg(comfy_table::Color::Cyan)])
        .add_row(vec![comfy_table::Cell::new(map_content)]);

    print_dashboard_table("", table);
}

fn build_at(world: &mut World, building_type: BuildingType, x: i32, y: i32) {
    // Give resources for building
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.wood = 100.0;
        resources.stone = 100.0;
    }

    let success = try_place_building(world, x, y, building_type);
    if success {
        print_dashboard_panel(
            "SUCCESS",
            &format!("Built {building_type:?} at ({x}, {y})"),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        // Check why it failed
        let terrain = world.resource::<TerrainGrid>();
        let tile = terrain.get(x as usize, y as usize);
        let occupied = world.resource::<OccupiedTiles>();

        if tile.is_none() {
            print_dashboard_panel(
                "ERROR",
                &format!("Failed: ({x}, {y}) is out of bounds"),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        } else if occupied.0.contains(&(x, y)) {
            print_dashboard_panel(
                "ERROR",
                &format!("Failed: ({x}, {y}) is already occupied"),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        } else if let Some(t) = tile {
            print_dashboard_panel(
                "ERROR",
                &format!("Failed: cannot build on {t:?} at ({x}, {y})"),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn designate_at(world: &mut World, designation_type: DesignationType, x: i32, y: i32) {
    let success = try_designate(world, x, y, designation_type);
    if success {
        print_dashboard_panel(
            "SUCCESS",
            &format!("Designated {designation_type:?} at ({x}, {y})"),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    // Check why it failed
    let terrain = world.resource::<TerrainGrid>();
    let tile = terrain.get(x as usize, y as usize);
    let tile_name = tile.map_or("Unknown".to_string(), |t| format!("{t:?}"));

    let err_msg = match designation_type {
        DesignationType::Mine => {
            // Item 205: hull tiles are valid Mine targets too.
            if tile == Some(TerrainType::Rock)
                || scale::layer1::shipbreaking::is_hull_tile(world, x, y)
            {
                format!("Failed: already designated at ({x}, {y})")
            } else {
                format!("Failed: ({x}, {y}) is {tile_name}, need Rock or a hull tile for mining")
            }
        }
        DesignationType::Chop => {
            if tile == Some(TerrainType::Tree) {
                format!("Failed: already designated at ({x}, {y})")
            } else {
                format!("Failed: ({x}, {y}) is {tile_name}, need Tree for chopping")
            }
        }
        DesignationType::Demolish | DesignationType::Destroy => {
            format!("Failed: no building at ({x}, {y})")
        }
        DesignationType::Repair => format!("Failed: no building to repair at ({x}, {y})"),
        DesignationType::SetZone(_) => format!("Failed: cannot set zone at ({x}, {y})"),
        DesignationType::Tame => format!("Failed: no wild animal at ({x}, {y})"),
        DesignationType::ClearFlora => format!("Failed: no flora at ({x}, {y})"),
        DesignationType::JuryRig => format!("Failed: no building to jury-rig at ({x}, {y})"),
        DesignationType::Cannibalize => format!("Failed: no Lander at ({x}, {y})"),
        DesignationType::CollectSample => format!("Failed: no Flora or Fauna at ({x}, {y})"),
        DesignationType::Consume => return, // Do nothing for consume
        DesignationType::ExcavateDust => {
            format!("Failed: no Desire Dust at ({x}, {y})")
        }
        DesignationType::Douse => {
            format!("Failed: no fire at ({x}, {y})")
        }
        DesignationType::Burn => {
            format!("Failed: ({x}, {y}) is {tile_name}, need SporeBloom or infectable ground for a quarantine burn")
        }
    };

    print_dashboard_panel(
        "ERROR",
        &err_msg,
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_dust_report(world: &mut World) {
    let minds: Vec<Vec<(i32, i32)>> = world
        .query::<&RoadMind>()
        .iter(world)
        .map(|mind| mind.tiles.clone())
        .collect();
    // Measurable speed effect: pops standing on dust right now (before the dust borrow).
    let pop_speeds: Vec<(i32, i32, f32, f32)> = world
        .query::<(&Pop, &GridPosition, &scale::layer1::pop::Speed)>()
        .iter(world)
        .map(|(_, pos, speed)| (pos.x, pos.y, speed.current, speed.base))
        .collect();
    let dust = world.resource::<DesireDust>();
    let mut lines = vec![
        format!("Dusty tiles: {}", dust.dusty_tile_count()),
        format!("Total dust: {:.2}", dust.total()),
        format!("RoadMinds: {}", minds.len()),
    ];
    let mut on_dust = 0;
    let mut bonus_sum = 0.0f32;
    for (x, y, current, base) in pop_speeds {
        if dust.amount_at(x, y) > 0.0 {
            on_dust += 1;
            bonus_sum += current / base - 1.0;
        }
    }
    if on_dust > 0 {
        lines.push(format!(
            "Pops on dust: {on_dust} (avg speed bonus +{:.0}%)",
            bonus_sum / on_dust as f32 * 100.0
        ));
    }
    for (i, tiles) in minds.iter().enumerate() {
        let coords: Vec<String> = tiles.iter().map(|(x, y)| format!("({x},{y})")).collect();
        lines.push(format!("  Mind {i}: {} tiles {}", tiles.len(), coords.join(" ")));
    }
    let mut top: Vec<((i32, i32), f32)> = dust
        .iter()
        .map(|(tile, amount)| (*tile, *amount))
        .collect();
    top.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    lines.push("Dustiest tiles:".to_string());
    for ((x, y), amount) in top.iter().take(8) {
        lines.push(format!("  ({x},{y}): {amount:.2}"));
    }
    print_dashboard_panel(
        "DESIRE DUST",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Find the colony's planet (spawning a bare one if the schedule hasn't).
fn colony_planet_entity(world: &mut World) -> bevy_ecs::prelude::Entity {
    use bevy_ecs::prelude::With;
    if let Some(planet) = world
        .query_filtered::<bevy_ecs::prelude::Entity, With<scale::layer2::generation::Planet>>()
        .iter(world)
        .next()
    {
        return planet;
    }
    world
        .spawn((
            scale::layer2::generation::Planet,
            scale::layer2::debris::OrbitalDebris(0.0),
        ))
        .id()
}

fn handle_launch_sat_command(world: &mut World) {
    use scale::layer2::propaganda::{
        launch_slogan_satellite, update_constellation, SATELLITE_METAL_COST, SATELLITE_TOOL_COST,
    };
    let planet = colony_planet_entity(world);
    match launch_slogan_satellite(world, planet) {
        Some(sat) => {
            update_constellation(world);
            let word = world
                .get::<scale::layer2::propaganda::SloganSatellite>(sat)
                .map(|s| s.word.clone())
                .unwrap_or_default();
            print_dashboard_panel(
                "SLOGAN SATELLITE LAUNCHED",
                &format!(
                    "Satellite #{} in orbit (carries \"{word}\").\nCost: {SATELLITE_METAL_COST} metal, {SATELLITE_TOOL_COST} tools. LaunchEvent emitted.",
                    sat.index()
                ),
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        None => {
            print_dashboard_panel(
                "LAUNCH FAILED",
                &format!(
                    "Not enough resources: need {SATELLITE_METAL_COST} metal and {SATELLITE_TOOL_COST} tools."
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn print_constellation_report(world: &mut World) {
    use scale::layer2::propaganda::{Constellation, SloganMessage, SloganSatellite, PROPAGANDA_MODIFIER_LABEL};
    let (active, message_text, kind, sat_count, broadcast_value) = match world.get_resource::<Constellation>() {
        Some(c) => (
            c.active(),
            c.message.text().to_string(),
            match &c.message {
                SloganMessage::Hope(_) => "HOPE",
                SloganMessage::Despair(_) => "DESPAIR (hacked)",
                SloganMessage::Dark => "DARK",
            }
            .to_string(),
            c.satellites.len(),
            c.morale_value(),
        ),
        None => (false, String::new(), "DARK".to_string(), 0, 0.0),
    };
    let sat_ids: Vec<String> = world
        .query::<(bevy_ecs::prelude::Entity, &SloganSatellite)>()
        .iter(world)
        .map(|(e, s)| format!("#{} \"{}\"", e.index(), s.word))
        .collect();
    let mut boosted = 0u32;
    let mut pops = 0u32;
    for morale in world.query::<&Morale>().iter(world) {
        pops += 1;
        if morale
            .modifiers
            .iter()
            .any(|m| m.label == PROPAGANDA_MODIFIER_LABEL)
        {
            boosted += 1;
        }
    }
    let debris_ledger = world
        .get_resource::<scale::layer2::debris::OrbitalDebris>()
        .map(|d| d.0)
        .unwrap_or(0.0);
    let night = world
        .get_resource::<scale::layer1::day_night::DayNightCycle>()
        .map(|c| format!("{:?}", c.time_of_day))
        .unwrap_or_else(|| "unknown".to_string());
    let lines = [
        format!("Active: {active} ({kind})"),
        format!("Message: \"{message_text}\""),
        format!("Broadcast value: {broadcast_value:+.2} morale/pop"),
        format!("Linked satellites: {sat_count}"),
        format!("Satellites: {}", sat_ids.join(" ")),
        format!("Pops with Broadcast modifier: {boosted}/{pops}"),
        format!("Orbital debris (ledger): {debris_ledger:.2}"),
        format!("Sky: {night}"),
    ];
    print_dashboard_panel(
        "PROPAGANDA CONSTELLATION",
        &lines.join("\n"),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_hack_sat_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::propaganda::{
        apply_constellation_morale, hack_constellation, update_constellation, Constellation,
    };
    let active = world
        .get_resource::<Constellation>()
        .is_some_and(|c| c.active());
    if !active {
        print_dashboard_panel(
            "HACK FAILED",
            "No active constellation to hack — the sky is dark.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let message = if parts.len() > 1 {
        parts[1..].join(" ")
    } else {
        "OBEY THE STATIC".to_string()
    };
    hack_constellation(world, message.clone());
    update_constellation(world);
    apply_constellation_morale(world);
    print_dashboard_panel(
        "CONSTELLATION HACKED",
        &format!("Rival broadcast overwrote the sky: \"{message}\". Despair rains down."),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_shootdown_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::propaganda::{shoot_down_satellite, SloganSatellite};
    let sats: Vec<bevy_ecs::prelude::Entity> = world
        .query::<(bevy_ecs::prelude::Entity, &SloganSatellite)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    // No id given: shoot down the first linked satellite (scripted playthroughs).
    let target: Option<u32> = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .or_else(|| sats.first().map(|e| e.index()));
    let Some(target) = target else {
        print_dashboard_panel(
            "ERROR",
            "Usage: shootdown [satellite_id] (ids from `constellation`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let sat = sats.into_iter().find(|e| e.index() == target);
    match sat {
        Some(sat) => {
            use scale::layer2::propaganda::{
                apply_constellation_morale, update_constellation,
            };
            shoot_down_satellite(world, sat);
            update_constellation(world);
            apply_constellation_morale(world);
            print_dashboard_panel(
                "SATELLITE DOWN",
                &format!(
                    "Shot down our own satellite #{target}. The message dies; the wreckage feeds orbital debris."
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        None => {
            print_dashboard_panel(
                "ERROR",
                &format!("No slogan satellite with id #{target}."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Debug command: grant colony resources (playtesting aid).
fn handle_give_command(world: &mut World, parts: &[&str]) {
    let (resource, amount) = match (parts.get(1), parts.get(2)) {
        (Some(name), Some(n)) => (name.to_lowercase(), n.parse::<f32>().unwrap_or(0.0)),
        _ => {
            print_dashboard_panel(
                "ERROR",
                "Usage: give <food|wood|stone|metal|tools|fuel|blocks|planks> <amount>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let mut resources = world.resource_mut::<ColonyResources>();
    match resource.as_str() {
        "food" => resources.food += amount,
        "wood" => resources.wood += amount,
        "stone" => resources.stone += amount,
        "metal" => resources.metal += amount,
        "tools" => resources.tools += amount,
        "fuel" => resources.fuel += amount,
        // Spec 347: refined construction materials, so Great Work
        // stages can be funded in headless playtests.
        "blocks" => resources.blocks += amount,
        // Spec 364: credits, so insurance premiums can be funded in playtests.
        "credits" => resources.add_credits(amount),
        // Spec 477: hyper-valuable goods, the ransom currency.
        "hyper" => {
            resources.max_hyper_valuable += amount;
            resources.add_hyper_valuable(amount);
        }
        "planks" => resources.planks += amount,
        _ => {
            print_dashboard_panel(
                "ERROR",
                &format!("Unknown resource: '{resource}'."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    }
    print_dashboard_panel(
        "RESOURCES GRANTED",
        &format!("+{amount} {resource} (debug)."),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_designations(world: &mut World) {
    let mut count = 0;
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Type").add_attribute(Attribute::Bold),
            Cell::new("Pos").add_attribute(Attribute::Bold),
        ]);

    for (pos, designation) in world.query::<(&GridPosition, &Designation)>().iter(world) {
        let type_str = format!("{:?}", designation.designation_type);
        let type_cell = match designation.designation_type {
            DesignationType::Mine => Cell::new(type_str).fg(Color::Yellow),
            DesignationType::Demolish => Cell::new(type_str).fg(Color::Red),
            DesignationType::Chop => Cell::new(type_str).fg(Color::Green),
            DesignationType::Repair => Cell::new(type_str).fg(Color::Blue),
            DesignationType::SetZone(_) => Cell::new(type_str).fg(Color::Magenta),
            DesignationType::Tame => Cell::new(type_str).fg(Color::Cyan),
            DesignationType::ClearFlora => Cell::new(type_str).fg(Color::Green),
            DesignationType::JuryRig => Cell::new(type_str).fg(Color::Yellow),
            DesignationType::Cannibalize => Cell::new(type_str).fg(Color::Red),
            DesignationType::Destroy => Cell::new(type_str).fg(Color::Red),
            DesignationType::CollectSample => Cell::new(type_str).fg(Color::Cyan),
            DesignationType::Consume => Cell::new(type_str).fg(Color::Red),
            DesignationType::ExcavateDust => Cell::new(type_str).fg(Color::Yellow),
            DesignationType::Douse => Cell::new(type_str).fg(Color::Cyan),
            DesignationType::Burn => Cell::new(type_str).fg(Color::Red),
        };

        table.add_row(vec![type_cell, Cell::new(format!("{},{}", pos.x, pos.y))]);
        count += 1;
    }

    if count == 0 {
        print_dashboard_panel(
            "Active Designations",
            "(No active designations)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
    } else {
        print_dashboard_table("Active Designations", table);
    }
}

fn find_terrain(world: &mut World, terrain_name: &str, max_count: usize) {
    let target = match terrain_name.to_lowercase().as_str() {
        "rock" | "r" => TerrainType::Rock,
        "tree" | "t" => TerrainType::Tree,
        "grass" | "g" => TerrainType::Grass,
        "water" | "w" => TerrainType::Water,
        "dirt" | "d" => TerrainType::Dirt,
        _ => {
            print_dashboard_panel(
                "ERROR",
                &format!(
                    "Unknown terrain type: {terrain_name}. Try: rock, tree, grass, water, dirt"
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };

    let terrain = world.resource::<TerrainGrid>();
    let mut found = Vec::new();

    for y in 0..terrain.height {
        for x in 0..terrain.width {
            if terrain.get(x, y) == Some(target) {
                found.push((x, y));
                if found.len() >= max_count {
                    break;
                }
            }
        }
        if found.len() >= max_count {
            break;
        }
    }

    if found.is_empty() {
        print_dashboard_panel(
            &format!("Search Results: {target:?} (Max: {max_count})"),
            "(No tiles found)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
    } else {
        let mut table = Table::new();
        table
            .load_preset(UTF8_FULL)
            .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
            .set_content_arrangement(ContentArrangement::Dynamic)
            .set_header(vec![
                Cell::new("ID").add_attribute(Attribute::Bold),
                Cell::new("Coordinate").add_attribute(Attribute::Bold),
                Cell::new("Terrain").add_attribute(Attribute::Bold),
            ]);

        let color = get_terrain_color_headless(target);

        for (i, (x, y)) in found.iter().enumerate() {
            table.add_row(vec![
                Cell::new((i + 1).to_string()),
                Cell::new(format!("{}, {}", x, y)),
                Cell::new(format!("{:?}", target)).fg(color),
            ]);
        }

        print_dashboard_table(
            &format!("Search Results: {target:?} (Found: {})", found.len()),
            table,
        );
    }
}

/// Configuration for semantic terrain scanning radius.
///
/// Use this struct to ensure the scanning radius stays within valid bounds
/// before passing it into `scan_terrain`. Attempting to scan too large of an area
/// may result in significant performance degradation or overflows.
///
/// # Examples
///
/// ```
/// use scale::bin::headless::ScanRadius;
///
/// // Initialize a valid scan radius.
/// let radius = ScanRadius::new(10).unwrap();
///
/// // Reject absurdly large bounds that might cause an overflow during the scan loop.
/// assert!(ScanRadius::new(i32::MAX).is_err());
/// ```
pub struct ScanRadius(i32);

impl ScanRadius {
    /// Creates a new `ScanRadius`, validating it against hardcoded bounds (0 to 100).
    ///
    /// # Panics
    ///
    /// Does not panic, but returns an error if the radius is outside the `0..=100` range.
    pub fn new(radius: i32) -> Result<Self, String> {
        if !(0..=100).contains(&radius) {
            return Err("Radius must be between 0 and 100".to_string());
        }
        Ok(Self(radius))
    }

    #[doc(hidden)]
    pub fn get(&self) -> i32 {
        self.0
    }
}

/// Semantic terrain scan - outputs parseable coordinate:type pairs
fn scan_terrain(world: &mut World, center_x: i32, center_y: i32, radius: ScanRadius) {
    let radius = radius.get();
    // Copy terrain data before querying to avoid borrow conflicts
    let (width, height, terrain_tiles) =
        get_terrain_tiles_in_radius(world.resource::<TerrainGrid>(), center_x, center_y, radius);

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Coord").add_attribute(Attribute::Bold),
            Cell::new("Terrain").add_attribute(Attribute::Bold),
            Cell::new("Walk").add_attribute(Attribute::Bold),
            Cell::new("Build").add_attribute(Attribute::Bold),
            Cell::new("Occ").add_attribute(Attribute::Bold),
            Cell::new("Pop").add_attribute(Attribute::Bold),
            Cell::new("Farm").add_attribute(Attribute::Bold),
            Cell::new("House").add_attribute(Attribute::Bold),
            Cell::new("Desig").add_attribute(Attribute::Bold),
        ]);

    // Collect entities at positions
    let pop_positions: Vec<(i32, i32)> = world
        .query::<(&Pop, &GridPosition)>()
        .iter(world)
        .map(|(_, p)| (p.x, p.y))
        .collect();

    let farm_positions: Vec<(i32, i32)> = world
        .query::<(&Farm, &GridPosition)>()
        .iter(world)
        .map(|(_, p)| (p.x, p.y))
        .collect();

    let housing_positions: Vec<(i32, i32)> = world
        .query::<(&Housing, &GridPosition)>()
        .iter(world)
        .map(|(_, p)| (p.x, p.y))
        .collect();

    let designation_positions: Vec<(i32, i32, String)> = world
        .query::<(&Designation, &GridPosition)>()
        .iter(world)
        .map(|(d, p)| {
            let dt = match d.designation_type {
                DesignationType::Mine => "mine",
                DesignationType::Chop => "chop",
                DesignationType::ExcavateDust => "excavate_dust",
                DesignationType::Demolish => "demolish",
                DesignationType::Repair => "repair",
                DesignationType::SetZone(_) => "zone",
                DesignationType::Tame => "tame",
                DesignationType::ClearFlora => "clear_flora",
                DesignationType::JuryRig => "jury_rig",
                DesignationType::Cannibalize => "cannibalize",
                DesignationType::Destroy => "destroy",
                DesignationType::CollectSample => "collect_sample",
                DesignationType::Consume => "consume",
                DesignationType::Douse => "douse",
                DesignationType::Burn => "burn",
            };
            (p.x, p.y, dt.to_string())
        })
        .collect();

    let mut found_count = 0;
    for y in center_y.saturating_sub(radius)..=center_y.saturating_add(radius) {
        for x in center_x.saturating_sub(radius)..=center_x.saturating_add(radius) {
            if x < 0 || y < 0 || x >= width || y >= height {
                continue;
            }
            found_count += 1;

            let tile = terrain_tiles
                .get(&(x, y))
                .copied()
                .unwrap_or(TerrainType::Grass);
            let terrain_name = format_terrain_name(tile);

            let walkable = tile.is_walkable();
            let buildable = matches!(
                tile,
                TerrainType::Grass
                    | TerrainType::Dirt
                    | TerrainType::Rock
                    | TerrainType::Path
                    | TerrainType::FaultLine(_)
            );

            // Check for entities
            let has_pop = pop_positions.iter().any(|&(px, py)| px == x && py == y);
            let has_farm = farm_positions.iter().any(|&(fx, fy)| fx == x && fy == y);
            let has_housing = housing_positions.iter().any(|&(hx, hy)| hx == x && hy == y);
            let designation = designation_positions
                .iter()
                .find(|(dx, dy, _)| *dx == x && *dy == y)
                .map_or("-", |(_, _, dt)| dt.as_str());

            let occupied = world.resource::<OccupiedTiles>().0.contains(&(x, y));

            let bool_to_str = |b: bool| if b { "✓" } else { "✗" };
            let get_color = |b: bool| {
                if b {
                    comfy_table::Color::Green
                } else {
                    comfy_table::Color::DarkGrey
                }
            };

            table.add_row(vec![
                Cell::new(format!("{},{}", x, y)),
                Cell::new(terrain_name).fg(get_terrain_color_headless(tile)),
                Cell::new(bool_to_str(walkable)).fg(get_color(walkable)),
                Cell::new(bool_to_str(buildable)).fg(get_color(buildable)),
                Cell::new(bool_to_str(occupied)).fg(get_color(occupied)),
                Cell::new(bool_to_str(has_pop)).fg(if has_pop {
                    comfy_table::Color::Cyan
                } else {
                    comfy_table::Color::DarkGrey
                }),
                Cell::new(bool_to_str(has_farm)).fg(if has_farm {
                    comfy_table::Color::Green
                } else {
                    comfy_table::Color::DarkGrey
                }),
                Cell::new(bool_to_str(has_housing)).fg(if has_housing {
                    comfy_table::Color::Yellow
                } else {
                    comfy_table::Color::DarkGrey
                }),
                Cell::new(designation).fg(if designation != "-" {
                    comfy_table::Color::Magenta
                } else {
                    comfy_table::Color::DarkGrey
                }),
            ]);
        }
    }

    if found_count == 0 {
        print_dashboard_panel(
            &format!("Scan Results: Center ({center_x}, {center_y}) | Radius {radius}"),
            "(No tiles found in range)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
    } else {
        print_dashboard_table(
            &format!("Scan Results: Center ({center_x}, {center_y}) | Radius {radius}"),
            table,
        );
    }
}

const fn get_terrain_color_headless(t: TerrainType) -> comfy_table::Color {
    match t {
        TerrainType::Grass => comfy_table::Color::Green,
        TerrainType::Dirt => comfy_table::Color::DarkYellow,
        TerrainType::Rock => comfy_table::Color::Grey,
        TerrainType::Water => comfy_table::Color::Blue,
        TerrainType::Tree | TerrainType::Sapling | TerrainType::Shrub => {
            comfy_table::Color::DarkGreen
        }
        TerrainType::Path => comfy_table::Color::DarkGrey,
        TerrainType::DeepRock => comfy_table::Color::DarkGrey,
        TerrainType::Crater => comfy_table::Color::DarkGrey,
        TerrainType::MagmaRock => comfy_table::Color::Red,
        TerrainType::SporeBloom => comfy_table::Color::Magenta,
        TerrainType::Ash => comfy_table::Color::DarkGrey,
        TerrainType::Artifact => comfy_table::Color::Yellow,
        TerrainType::FaultLine(true) => comfy_table::Color::Red,
        TerrainType::FaultLine(false) => comfy_table::Color::DarkGrey,
        TerrainType::IndestructibleStump => comfy_table::Color::White,
        TerrainType::Bridge => comfy_table::Color::Yellow,
        TerrainType::Void => comfy_table::Color::Black,
        TerrainType::Tunnel => comfy_table::Color::DarkYellow,
    }
}

/// Get info about a single tile
fn format_terrain_name(tile: TerrainType) -> &'static str {
    match tile {
        TerrainType::Grass => "Grass",
        TerrainType::Dirt => "Dirt",
        TerrainType::Rock => "Rock",
        TerrainType::Water => "Water",
        TerrainType::Tree => "Tree",
        TerrainType::Path => "Path",
        TerrainType::Shrub => "Shrub",
        TerrainType::Sapling => "Sapling",
        TerrainType::DeepRock => "Deep Rock",
        TerrainType::Crater => "Crater",
        TerrainType::MagmaRock => "Magma Rock",
        TerrainType::SporeBloom => "Spore Bloom",
        TerrainType::Ash => "Ash",
        TerrainType::Artifact => "Artifact",
        TerrainType::FaultLine(true) => "Fault Line (Open)",
        TerrainType::FaultLine(false) => "Fault Line (Closed)",
        TerrainType::IndestructibleStump => "Indestructible Stump",
        TerrainType::Bridge => "Bridge",
        TerrainType::Void => "Void",
        TerrainType::Tunnel => "Tunnel",
    }
}

fn get_tile_info(world: &mut World, x: i32, y: i32) {
    let terrain = world.resource::<TerrainGrid>();
    let max_x = i32::try_from(terrain.width).unwrap_or(i32::MAX);
    let max_y = i32::try_from(terrain.height).unwrap_or(i32::MAX);

    if x < 0 || y < 0 || x >= max_x || y >= max_y {
        print_dashboard_panel(
            &format!("Tile Info: ({x}, {y})"),
            "ERROR: Coordinates out of bounds",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    let tile = terrain
        .get(x as usize, y as usize)
        .unwrap_or(TerrainType::Grass);
    let terrain_name = format_terrain_name(tile);

    let walkable = tile.is_walkable();
    let buildable = matches!(
        tile,
        TerrainType::Grass
            | TerrainType::Dirt
            | TerrainType::Rock
            | TerrainType::Path
            | TerrainType::FaultLine(_)
    );

    // Check for entities
    let has_pop = world
        .query::<(&Pop, &GridPosition)>()
        .iter(world)
        .any(|(_, p)| p.x == x && p.y == y);

    let has_farm = world
        .query::<(&Farm, &GridPosition)>()
        .iter(world)
        .any(|(_, p)| p.x == x && p.y == y);

    let has_housing = world
        .query::<(&Housing, &GridPosition)>()
        .iter(world)
        .any(|(_, p)| p.x == x && p.y == y);

    let occupied = world.resource::<OccupiedTiles>().0.contains(&(x, y));

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Property").add_attribute(Attribute::Bold),
            Cell::new("Value").add_attribute(Attribute::Bold),
        ]);

    let bool_to_str = |b: bool| if b { "✓" } else { "✗" };
    let get_color = |b: bool| {
        if b {
            comfy_table::Color::Green
        } else {
            comfy_table::Color::DarkGrey
        }
    };

    table.add_row(vec![
        Cell::new("Terrain"),
        Cell::new(terrain_name).fg(get_terrain_color_headless(tile)),
    ]);
    table.add_row(vec![
        Cell::new("Walkable"),
        Cell::new(bool_to_str(walkable)).fg(get_color(walkable)),
    ]);
    table.add_row(vec![
        Cell::new("Buildable"),
        Cell::new(bool_to_str(buildable)).fg(get_color(buildable)),
    ]);
    table.add_row(vec![
        Cell::new("Occupied"),
        Cell::new(bool_to_str(occupied)).fg(get_color(occupied)),
    ]);

    table.add_row(vec![
        Cell::new("Pop Present"),
        Cell::new(bool_to_str(has_pop)).fg(if has_pop {
            comfy_table::Color::Cyan
        } else {
            comfy_table::Color::DarkGrey
        }),
    ]);
    table.add_row(vec![
        Cell::new("Farm Present"),
        Cell::new(bool_to_str(has_farm)).fg(if has_farm {
            comfy_table::Color::Green
        } else {
            comfy_table::Color::DarkGrey
        }),
    ]);
    table.add_row(vec![
        Cell::new("Housing Present"),
        Cell::new(bool_to_str(has_housing)).fg(if has_housing {
            comfy_table::Color::Yellow
        } else {
            comfy_table::Color::DarkGrey
        }),
    ]);

    print_dashboard_table(&format!("Tile Info: ({x}, {y})"), table);
}


/// Spec 347: `greatwork start <skyhook|aegis|spire>` begins a catalog
/// Great Work; `greatwork` alone lists them.
fn handle_greatwork_command(world: &mut World, parts: &[&str]) {
    match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("start") => {
            let Some(kind) = parts.get(2).and_then(|s| GreatWorkKind::parse(s)) else {
                print_dashboard_panel(
                    "ERROR",
                    "Usage: greatwork start <skyhook|aegis|spire>",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            };
            // One active instance per kind: refuse duplicates.
            let already = {
                let mut query = world.query::<&GreatWork>();
                query.iter(world).any(|w| w.kind == Some(kind))
            };
            if already {
                print_dashboard_panel(
                    "GREAT WORK",
                    &format!("{} is already underway or complete.", kind.name()),
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            }
            let total: f32 = kind.stages().iter().map(|s| s.amount).sum();
            scale::layer1::construction::spawn_great_work_kind(world, kind);
            print_dashboard_panel(
                "GREAT WORK BEGUN",
                &format!(
                    "{}: {} stages, {:.0} resources in total. Fund it with `contribute [amount]`.",
                    kind.name(),
                    kind.stages().len(),
                    total
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("contribute") => handle_contribute_command(world, parts),
        _ => print_great_works(world),
    }
}

/// Spec 347: `contribute [amount]` applies stockpile resources to the
/// active Great Work's current stage (never creates resources: the
/// amount actually applied is capped by the real stockpile).
fn handle_contribute_command(world: &mut World, parts: &[&str]) {
    // `contribute 500` (parts[1]) or `greatwork contribute 500` (parts[2]).
    let amount_arg = if parts.first().is_some_and(|p| *p == "greatwork") {
        parts.get(2)
    } else {
        parts.get(1)
    };
    let amount = amount_arg
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(f32::MAX);
    let Some(work) = scale::layer1::construction::first_active_great_work(world) else {
        print_dashboard_panel(
            "GREAT WORK",
            "No active Great Work to fund. Start one: greatwork start <skyhook|aegis|spire>",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    world
        .resource_mut::<bevy_ecs::event::Events<ContributeToGreatWorkEvent>>()
        .send(ContributeToGreatWorkEvent { work, amount });
    print_dashboard_panel(
        "GREAT WORK",
        "Contribution sent to the stockpile crews — it lands on the next tick. Run `tick 1` then `greatworks`.",
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_great_works(world: &mut World) {
    let mut count = 0;
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("ID").add_attribute(Attribute::Bold),
            Cell::new("Name").add_attribute(Attribute::Bold),
            Cell::new("Phase").add_attribute(Attribute::Bold),
            Cell::new("Progress").add_attribute(Attribute::Bold),
            Cell::new("Status").add_attribute(Attribute::Bold),
        ]);

    for (entity, work, progress, operational) in world
        .query::<(
            Entity,
            &GreatWork,
            Option<&ConstructionProgress>,
            Option<&OperationalGreatWork>,
        )>()
        .iter(world)
    {
        let is_operational = operational.is_some() || work.is_completed();
        let phase_str = if is_operational {
            "Completed".to_string()
        } else {
            format!("{} / {}", work.current_phase + 1, work.stage_count())
        };

        let progress_str = if is_operational {
            "Operational".to_string()
        } else if let Some(stage) = work.current_stage_def() {
            // Spec 347: resource-funded stage progress.
            let pct = if stage.amount > 0.0 {
                (work.stage_applied / stage.amount) * 100.0
            } else {
                0.0
            };
            format!(
                "{:?} {:.0} / {:.0} ({:.0}%)",
                stage.resource, work.stage_applied, stage.amount, pct
            )
        } else if let Some(prog) = progress {
            let pct = if prog.total_work_required > 0.0 {
                (prog.current_work / prog.total_work_required) * 100.0
            } else {
                0.0
            };
            format!(
                "{:.1} / {:.1} ({:.0}%)",
                prog.current_work, prog.total_work_required, pct
            )
        } else {
            "Waiting".to_string()
        };

        let status_cell = if is_operational {
            Cell::new("Online").fg(Color::Green)
        } else {
            Cell::new("Building").fg(Color::Yellow)
        };

        let name_color = if is_operational {
            Color::Green
        } else {
            Color::Yellow
        };

        table.add_row(vec![
            Cell::new(entity.index().to_string()),
            Cell::new(&work.name).fg(name_color),
            Cell::new(phase_str),
            Cell::new(progress_str),
            status_cell,
        ]);
        count += 1;
    }

    if count == 0 {
        print_dashboard_panel(
            "Great Works",
            "(No great works found)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
    } else {
        print_dashboard_table("Great Works", table);
    }
}

/// Black Market panel (headless `blackmarket` command, Spec 348).
fn print_black_market(world: &mut World) {
    use scale::layer1::economy::black_market::{
        black_market_status_label, corruption_efficiency_factor, smuggler_count,
        BlackMarketState, ColonyStats,
    };
    let (unmet, corruption) = world
        .get_resource::<ColonyStats>()
        .map_or((0, 0.0), |s| (s.unmet_luxury, s.corruption));
    let (spawned, trades, siphoned, delivered) = world
        .get_resource::<BlackMarketState>()
        .map_or((0, 0, 0.0, 0.0), |s| {
            (
                s.total_spawned,
                s.total_trades,
                s.total_credits_siphoned,
                s.total_luxury_delivered,
            )
        });
    let docked = smuggler_count(world);
    let status = black_market_status_label(world);
    print_dashboard_panel(
        "BLACK MARKET",
        &format!(
            "Status: {status}\nUnmet luxury needs: {unmet}\nSmugglers docked: {docked} (spawned {spawned}, trades {trades})\nLuxury delivered: {delivered:.1}\nCredits siphoned: {siphoned:.1}\nCorruption: {corruption:.1} (wage efficiency {:.0}%)\n\nWhere the state fails, the underworld provides (Spec 348):\nunmet leisure needs draw smugglers who dock, deliver luxury,\nsiphon credits at markup, and deepen corruption — which skims\nevery wage the colony pays. Watch STATS smugglers= / corruption=.",
            corruption_efficiency_factor(corruption) * 100.0,
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// The Grind panel (headless `misery` command, Spec 1387 §4.7):
/// per-source colony mean channels, band counts, and the five
/// worst-off pops with their top grievance in the module's own words.
fn print_misery(world: &mut World) {
    use scale::layer1::pop::PopName;
    use scale::layer1::social::dissatisfaction::{Dissatisfaction, GrindBand, GrindSource};

    let mut sums = [0.0f32; 5];
    let mut count = 0usize;
    let mut bands = [0usize; 4];
    let mut rows: Vec<(String, f32, String)> = Vec::new();
    {
        let mut query = world.query::<(&Dissatisfaction, Option<&PopName>)>();
        for (dissat, name) in query.iter(world) {
            count += 1;
            for source in GrindSource::ALL {
                sums[source.index()] += dissat.channel(source);
            }
            let total = dissat.total();
            bands[match dissat.band() {
                GrindBand::Content => 0,
                GrindBand::Simmering => 1,
                GrindBand::Bitter => 2,
                GrindBand::Breaking => 3,
            }] += 1;
            let top = dissat
                .top_sources()
                .into_iter()
                .flatten()
                .next()
                .map_or_else(|| "—".to_string(), |(s, _)| s.label().to_string());
            rows.push((
                name.map_or_else(|| "?".to_string(), |n| n.0.clone()),
                total,
                top,
            ));
        }
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let denom = count.max(1) as f32;
    let mut body = format!(
        "Pops tracked: {count}\nBands: content {} · simmering {} · bitter {} · breaking {}\nPer-source means:",
        bands[0], bands[1], bands[2], bands[3]
    );
    for source in GrindSource::ALL {
        body.push_str(&format!(
            "\n  {}: {:.2}",
            source.short_name(),
            sums[source.index()] / denom
        ));
    }
    body.push_str("\nWorst off:");
    for (name, total, top) in rows.iter().take(5) {
        body.push_str(&format!("\n  {name}: {total:.2} — {top}"));
    }
    print_dashboard_panel(
        "THE GRIND",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug lever (headless `setprice food <n>`, Spec 1387 §6): writes
/// `ColonyPrices.food_price` so a squeeze can be driven from the REPL.
fn handle_setprice_command(world: &mut World, parts: &[&str]) {
    let value = match (parts.get(1), parts.get(2)) {
        (Some(&"food"), Some(n)) => n.parse::<f32>().ok(),
        _ => None,
    };
    let Some(value) = value else {
        print_dashboard_panel(
            "ERROR",
            "Usage: setprice food <amount>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    if let Some(mut prices) = world.get_resource_mut::<scale::layer1::economy::ColonyPrices>() {
        prices.food_price = value;
        println!("food_price set to {value:.2}");
    } else {
        println!("no ColonyPrices resource in this world");
    }
}

/// Debug lever (headless `drainwallets`, Spec 1387 §6): zeroes every
/// pop's credits — the squeeze, in one command.
fn handle_drainwallets_command(world: &mut World) {
    let mut drained = 0usize;
    let mut query = world.query::<&mut scale::layer1::economy::Wallet>();
    for mut wallet in query.iter_mut(world) {
        wallet.credits = 0.0;
        drained += 1;
    }
    println!("drained {drained} wallets to 0 credits");
}

/// Spec 415 panel (headless `scrip`): the company-scrip loop — price
/// book, wage table, wallet census, and the cumulative ledger.
fn handle_scrip_command(world: &mut World) {
    use scale::layer1::actions::AssignmentType;
    use scale::layer1::economy::{get_wage_for_job, ColonyPrices, ScripSystem};
    let prices = world
        .get_resource::<ColonyPrices>()
        .copied()
        .unwrap_or_default();
    let (total, broke, _sales) =
        scale::layer1::economy::scrip::scrip_stats(world);
    let (wages_paid, luxury_sales, luxury_spent, richest, poorest, wallets) =
        world.get_resource::<ScripSystem>().map_or(
            (0.0, 0, 0.0, 0.0, 0.0, 0),
            |s| {
                (
                    s.wages_paid,
                    s.luxury_sales,
                    s.luxury_spent,
                    s.richest,
                    s.poorest,
                    s.wallet_count,
                )
            },
        );
    println!(
        "Company Scrip (Spec 415)\nPrices: food {:.2} / luxury {:.2}\nWages per job: farm {:.2} / library {:.2} / admin {:.2} / mine {:.2} / other {:.2}\nWallets: {wallets} pops hold {total:.1} credits (richest {richest:.1}, poorest {poorest:.1}); {broke} cannot afford a meal\nLedger: wages paid {wages_paid:.1}; luxury sales {luxury_sales} ({luxury_spent:.1} credits)\n\nPops earn scrip through pay_wage / farm wages, spend it on food via consume_food_system (priced at food_price), and on the paid luxury tier at luxury_price. Watch STATS scrip= / broke= / luxury_sales=.",
        prices.food_price,
        prices.luxury_price,
        get_wage_for_job(AssignmentType::FarmWorker),
        get_wage_for_job(AssignmentType::LibraryWorker),
        get_wage_for_job(AssignmentType::Administrator),
        get_wage_for_job(AssignmentType::DeepMining),
        get_wage_for_job(AssignmentType::Sheriff),
    );
}

/// Spec 416 panel (headless `coghaz`): insanity census + hallucination
/// ledger — who is unhinged, how far gone, and what they have made the
/// colony see.
fn print_cog_haz(world: &mut World) {
    use scale::layer1::hazards::cognitive_hazards::{
        cognitive_hazard_stats, CognitiveHazardState, Insanity, HALLUCINATION_THRESHOLD,
    };
    let (avg, max, hallucinations, over) = cognitive_hazard_stats(world);
    let cooldown = world
        .get_resource::<CognitiveHazardState>()
        .map_or(0, |s| s.cooldown_ticks);
    let mut lines = format!(
        "Insanity: avg {avg:.1} / max {max:.1} across the colony; {over} pop(s) over the hallucination threshold ({HALLUCINATION_THRESHOLD:.0})\nHallucinations fired: {hallucinations} (next may fire in {cooldown} ticks)"
    );
    let mut q = world.query::<(Option<&PopName>, &Insanity)>();
    let mut rows: Vec<(String, f32)> = q
        .iter(world)
        .map(|(name, ins)| {
            (
                name.map_or_else(|| "?".to_string(), |n| n.0.clone()),
                ins.level,
            )
        })
        .collect();
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (i, (name, level)) in rows.iter().take(8).enumerate() {
        lines.push_str(&format!("\n#{i} {name} — insanity {level:.1}"));
    }
    lines.push_str(
        "\n\nHorror (corpses, deep darkness, horror loci) raises insanity; distance and time lower it. Over the threshold, pops hallucinate false raid / fire / hostile alerts into the real notification queue. Debug: `horror [n]`, `insanity [level]`. Watch STATS insanity= / max_insanity= / hallucinations=.",
    );
    print_dashboard_panel(
        "COGNITIVE HAZARDS",
        &lines,
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug trigger (headless `horror [n]`, Spec 416): place n horror loci
/// on the first living pop's tile. Nearby pops accumulate insanity
/// through the real exposure system.
fn handle_horror_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::hazards::cognitive_hazards::HorrorSource;
    let count: usize = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .min(20);
    let anchor = {
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        q.iter(world).next().copied().unwrap_or(GridPosition { x: 0, y: 0 })
    };
    for _ in 0..count {
        world.spawn((HorrorSource::default(), anchor));
    }
    println!(
        "{count} horror locus/loci settle over ({}, {}). Nearby pops will accumulate insanity — run `coghaz` to watch, `insanity 95` to skip the wait.",
        anchor.x, anchor.y
    );
}

/// Debug lever (headless `insanity [level]`, Spec 416): set every
/// pop's insanity directly (default 95, just over the hallucination
/// threshold).
fn handle_insanity_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::hazards::cognitive_hazards::Insanity;
    let level: f32 = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(95.0)
        .clamp(0.0, 100.0);
    let ids: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<Pop>>();
        q.iter(world).collect()
    };
    for id in &ids {
        world.entity_mut(*id).insert(Insanity { level });
    }
    println!(
        "set insanity to {level:.1} for {} pop(s) — tick to let them hallucinate",
        ids.len()
    );
}

/// Debug trigger (headless `smuggler` command, Spec 348): a smuggler
/// answers immediately and docks with a ready trade, bypassing the
/// unmet-needs gate and the spawn cooldown.
fn handle_smuggler_command(world: &mut World) {
    use scale::layer1::economy::black_market::{
        BlackMarketState, Smuggler, SmugglerVisit,
    };
    world.spawn((
        Smuggler,
        SmugglerVisit {
            ticks_until_trade: 0,
            traded: false,
        },
    ));
    if let Some(mut state) = world.get_resource_mut::<BlackMarketState>() {
        state.total_spawned += 1;
    }
    println!(
        "A smuggler slips into a shadow berth, hold full of luxury goods. Run `tick` and watch STATS smugglers= / corruption= — or `blackmarket` for the ledger."
    );
}

/// Spec 431 panel + debug levers (headless `weed` command): the
/// void-weed economy — private stashes, smuggler prices, heat, and the
/// crackdown counterplay.
fn print_weed_panel(world: &mut World) {
    use scale::layer1::void_weed::{
        AlienAddiction, SmugglingHeat, TradeNetwork, VoidWeedLedger,
    };
    let total = scale::layer1::void_weed::total_void_weed(world);
    let heat = world
        .get_resource::<SmugglingHeat>()
        .map_or(0.0, |h| h.level);
    let addiction = world
        .get_resource::<AlienAddiction>()
        .map_or(0.0, |a| a.level);
    let price = scale::layer1::void_weed::VOID_WEED_BASE_PRICE
        * world
            .get_resource::<AlienAddiction>()
            .map_or(1.0, |a| a.price_multiplier());
    let network_credits = world
        .get_resource::<TradeNetwork>()
        .map_or(0.0, |n| n.credits);
    let ledger = world.get_resource::<VoidWeedLedger>();
    let (grown, sold, earned, sales, raids, crackdowns, seized) = ledger.map_or(
        (0.0, 0.0, 0.0, 0, 0, 0, 0.0),
        |l| {
            (
                l.grown_total,
                l.sold_total,
                l.credits_earned,
                l.sales,
                l.raids_triggered,
                l.crackdowns,
                l.seized_total,
            )
        },
    );
    println!(
        "Void-Weed (Spec 431)\nStashes hold: {total:.1} units (grown {grown:.1} total)\nSmuggler price: {price:.0} credits/unit (addiction {addiction:.1})\nTrade network credits: {network_credits:.1} (earned {earned:.1} across {sales} sales, {sold:.1} units sold)\nSmuggling heat: {heat:.1} / 100.0 (trips a pirate raid + Council penalty)\nCrackdowns: {crackdowns} (seized {seized:.1}); heat-tripped raids: {raids}\n\nPops cultivate it privately for a tiny calm; smugglers pay exorbitantly and keep coming back hungrier. Debug: `weed grow [n]`, `weed sell`, `weed heat [n]`, `weed raid` (crackdown: seizes all stashes, colony-wide unrest)."
    );
}


/// Spec 432 panel + debug levers (headless `qpad` command).
fn print_qpad_panel(world: &mut World) {
    use scale::layer1::quantum_commute::{
        dissociated_pop_count, quantum_pad_count, QuantumCommuteLedger,
    };
    let ledger = world
        .get_resource::<QuantumCommuteLedger>()
        .copied()
        .unwrap_or_default();
    let pads = quantum_pad_count(world);
    let dissociated = dissociated_pop_count(world);
    print_dashboard_panel(
        "QUANTUM COMMUTE",
        &format!(
            "Quantum Pads (Spec 432)\nPads placed: {pads}\nJumps: {} (refused, unpowered: {})\nEnergy spent: {:.1}\nTemporal Dissociations: {} (currently dissociating: {dissociated})\n\nEach jump: +10 stress, +5 dissociation, 10 energy from the departure pad. Five quick jumps at high stress dissociate a pop for ~12 in-game hours of aimless wandering; counted jumps decay one per day. Debug: `qpad place <x1> <y1> <x2> <y2>`, `qpad jump` (nearest pop rides pad A to pad B).",
            ledger.total_jumps, ledger.refused_jumps, ledger.energy_spent, ledger.dissociations
        ),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

fn handle_qpad_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::building::{Building, BuildingType};
    use scale::layer1::energy::Battery;
    use scale::layer1::map::GridPosition;
    use scale::layer1::quantum_commute::{QuantumPad, QuantumTeleportEvent};
    match parts.get(1).copied() {
        Some("place") => {
            let parse = |i: usize| parts.get(i).and_then(|s| s.parse::<i32>().ok());
            let (Some(x1), Some(y1), Some(x2), Some(y2)) =
                (parse(2), parse(3), parse(4), parse(5))
            else {
                println!("usage: qpad place <x1> <y1> <x2> <y2>");
                return;
            };
            let battery = Battery {
                capacity: 100.0,
                charge: 100.0,
                max_throughput: 100.0,
            };
            let a = world
                .spawn((
                    Building {
                        building_type: BuildingType::QuantumPad,
                    },
                    GridPosition { x: x1, y: y1 },
                    QuantumPad::default(),
                    battery.clone(),
                ))
                .id();
            let b = world
                .spawn((
                    Building {
                        building_type: BuildingType::QuantumPad,
                    },
                    GridPosition { x: x2, y: y2 },
                    QuantumPad::default(),
                    battery,
                ))
                .id();
            if let Some(mut pad) = world.get_mut::<QuantumPad>(a) {
                pad.linked_pad = Some(b);
            }
            if let Some(mut pad) = world.get_mut::<QuantumPad>(b) {
                pad.linked_pad = Some(a);
            }
            println!("Quantum Pads placed and linked: ({x1},{y1}) <-> ({x2},{y2})");
        }
        Some("jump") => {
            // Teleport the first pop standing on a pad to its linked pad;
            // if no pop is on a pad, teleport the first pop via pad A.
            let mut pads_q = world.query::<(bevy_ecs::entity::Entity, &GridPosition, &QuantumPad)>();
            let pads: Vec<_> = pads_q
                .iter(world)
                .map(|(e, p, q)| (e, *p, *q))
                .collect();
            if pads.len() < 2 {
                println!("No linked Quantum Pads. Use `qpad place` first.");
                return;
            }
            let (pad_a, _pos_a, q_a) = pads[0];
            let Some(linked) = q_a.linked_pad else {
                println!("Pad A is unlinked.");
                return;
            };
            let Some((_, dest, _)) = pads.iter().find(|(e, _, _)| *e == linked) else {
                println!("Linked pad not found.");
                return;
            };
            let dest = *dest;
            let mut pop_q =
                world.query_filtered::<Entity, With<scale::layer1::pop::Pop>>();
            let Some(pop) = pop_q.iter(world).next() else {
                println!("No pops to teleport.");
                return;
            };
            world
                .resource_mut::<bevy_ecs::event::Events<QuantumTeleportEvent>>()
                .send(QuantumTeleportEvent {
                    entity: pop,
                    target_pos: dest,
                    pad: Some(pad_a),
                });
            println!("Quantum jump queued for pop {pop:?} -> ({},{}); run `tick 1`.", dest.x, dest.y);
        }
        _ => print_qpad_panel(world),
    }
}

fn handle_weed_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::void_weed::{
        MerchantArrivalEvent, MerchantType, SmugglingHeat, VoidWeedStash,
    };
    match parts.get(1).copied() {
        Some("grow") => {
            let amount: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(10.0);
            world.spawn(VoidWeedStash::new(amount));
            println!(
                "Void-weed takes hold: a new stash of {amount:.1} units. Run `weed` for the panel, `weed sell` when a smuggler should call."
            );
        }
        Some("sell") => {
            world
                .resource_mut::<bevy_ecs::event::Events<MerchantArrivalEvent>>()
                .send(MerchantArrivalEvent {
                    merchant_type: MerchantType::Smuggler,
                });
            println!(
                "A smuggler is inbound for the void-weed. Run `tick 1` and watch STATS voidweed= / smuggling_heat= — or `weed` for the ledger."
            );
        }
        Some("heat") => {
            let level: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(100.0);
            if let Some(mut heat) = world.get_resource_mut::<SmugglingHeat>() {
                heat.level = level;
            }
            println!(
                "Smuggling heat set to {level:.1}. Run `tick 1`: at 100 the pirates come and the Council takes notice."
            );
        }
        Some("raid") => {
            let report = scale::layer1::void_weed::execute_void_weed_crackdown(world);
            if report.stashes_raided == 0 {
                println!("The crackdown found nothing — no stashes to raid.");
            } else {
                println!(
                    "Crackdown: {} stash(es) raided, {:.1} units seized. Heat halved; every pop resents the knock on the door. Run `weed` for the ledger.",
                    report.stashes_raided, report.seized
                );
            }
        }
        _ => print_weed_panel(world),
    }
}

/// List all buildings with positions
fn print_buildings(world: &mut World) {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("ID").add_attribute(Attribute::Bold),
            Cell::new("Type").add_attribute(Attribute::Bold),
            Cell::new("Pos").add_attribute(Attribute::Bold),
            Cell::new("Occupancy").add_attribute(Attribute::Bold),
        ]);

    let mut count = 0;

    for (entity, pos, farm) in world.query::<(Entity, &GridPosition, &Farm)>().iter(world) {
        table.add_row(vec![
            Cell::new(entity.index().to_string()),
            Cell::new("Farm").fg(Color::Green),
            Cell::new(format!("{},{}", pos.x, pos.y)),
            Cell::new(format!("{}/{}", farm.workers.len(), farm.capacity)),
        ]);
        count += 1;
    }

    for (entity, pos, housing) in world
        .query::<(Entity, &GridPosition, &Housing)>()
        .iter(world)
    {
        table.add_row(vec![
            Cell::new(entity.index().to_string()),
            Cell::new("Housing").fg(Color::Blue),
            Cell::new(format!("{},{}", pos.x, pos.y)),
            Cell::new(format!("{}/{}", housing.residents.len(), housing.capacity)),
        ]);
        count += 1;
    }

    for (entity, pos, _) in world
        .query::<(Entity, &GridPosition, &Stockpile)>()
        .iter(world)
    {
        table.add_row(vec![
            Cell::new(entity.index().to_string()),
            Cell::new("Stockpile").fg(Color::Yellow),
            Cell::new(format!("{},{}", pos.x, pos.y)),
            Cell::new("-"),
        ]);
        count += 1;
    }

    if count == 0 {
        print_dashboard_panel(
            "BUILDINGS",
            "(No buildings found)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
    } else {
        print_dashboard_table("BUILDINGS", table);
    }
}

fn print_bio(world: &mut World, target_id: u32) {
    let mut query = world.query::<(Entity, &PopName, Option<&Biography>, Option<&Dream>)>();
    let mut found = false;

    for (entity, name, bio, dream) in query.iter(world) {
        if entity.index() == target_id {
            found = true;
            let bio_title = format!("Biography for {} (ID {})", name.0, entity.index());

            if let Some(bio) = bio {
                if bio.events.is_empty() {
                    print_dashboard_panel(
                        &bio_title,
                        "(No events recorded)",
                        Some(comfy_table::Color::DarkGrey),
                        Some(comfy_table::Attribute::Italic),
                    );
                } else {
                    let mut table = Table::new();
                    table
                        .load_preset(UTF8_FULL)
                        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
                        .set_content_arrangement(ContentArrangement::Dynamic)
                        .set_header(vec![
                            Cell::new("Tick").add_attribute(Attribute::Bold),
                            Cell::new("Event").add_attribute(Attribute::Bold),
                        ]);

                    for event in &bio.events {
                        table.add_row(vec![
                            Cell::new(event.tick.to_string()),
                            Cell::new(&event.text),
                        ]);
                    }
                    print_dashboard_table(&bio_title, table);
                }
            } else {
                print_dashboard_panel(
                    &bio_title,
                    "(No biography component)",
                    Some(comfy_table::Color::DarkGrey),
                    Some(comfy_table::Attribute::Italic),
                );
            }

            if let Some(dream) = dream {
                print_dashboard_panel(
                    &format!("Last Dream (Tick {})", dream.tick),
                    &format!("\"{}\"", dream.content),
                    Some(comfy_table::Color::Magenta),
                    Some(comfy_table::Attribute::Italic),
                );
            }
            break;
        }
    }

    if !found {
        print_dashboard_panel(
            "ERROR",
            &format!("Pop with ID {target_id} not found."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

#[cfg(feature = "nova")]
fn print_stories(world: &mut World) {
    use comfy_table::{Cell, Table};

    let tradition = world.resource::<OralTradition>();

    if tradition.stories.is_empty() {
        print_dashboard_panel(
            "ORAL TRADITION (STORIES)",
            "(No stories recorded)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(comfy_table::presets::UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Genre").add_attribute(comfy_table::Attribute::Bold),
            Cell::new("Historical Date").add_attribute(comfy_table::Attribute::Bold),
            Cell::new("Mutations").add_attribute(comfy_table::Attribute::Bold),
            Cell::new("Story Text").add_attribute(comfy_table::Attribute::Bold),
        ]);

    let max_stories = 10;
    let total_stories = tradition.stories.len();
    let skip_count = total_stories.saturating_sub(max_stories);

    if skip_count > 0 {
        table.add_row(vec![
            Cell::new("...").fg(comfy_table::Color::DarkGrey),
            Cell::new("...").fg(comfy_table::Color::DarkGrey),
            Cell::new("...").fg(comfy_table::Color::DarkGrey),
            Cell::new(format!("{} older stories hidden", skip_count))
                .fg(comfy_table::Color::DarkGrey)
                .add_attribute(comfy_table::Attribute::Italic),
        ]);
    }

    for story in tradition.stories.iter().skip(skip_count) {
        let genre_color = match story.genre {
            StoryGenre::Heroic => comfy_table::Color::Yellow,
            StoryGenre::Tragedy => comfy_table::Color::Red,
            StoryGenre::Cautionary => comfy_table::Color::Magenta,
            StoryGenre::Trivial => comfy_table::Color::DarkGrey,
        };

        let mutations_color = if story.mutations > 5 {
            comfy_table::Color::Red
        } else if story.mutations > 0 {
            comfy_table::Color::Yellow
        } else {
            comfy_table::Color::Green
        };

        let snippet = story.text.clone();

        table.add_row(vec![
            Cell::new(story.genre.to_string())
                .fg(genre_color)
                .add_attribute(comfy_table::Attribute::Bold),
            Cell::new(story.historical_date.to_string()),
            Cell::new(story.mutations.to_string()).fg(mutations_color),
            Cell::new(format!("\"{}\"", snippet)).add_attribute(comfy_table::Attribute::Italic),
        ]);
    }

    print_dashboard_table("ORAL TRADITION (STORIES)", table);
}

/// Item 84: the colony's book of the dead — totals by attributed
/// cause plus the recent deaths, from the DeathLedger resource.
fn print_deaths(world: &mut World) {
    println!(
        "{}",
        scale::layer1::biology::death_attribution::format_deaths_report(world)
    );
}

fn print_chronicle(world: &mut World) {
    let chronicle = world.resource::<Chronicle>();

    if chronicle.events.is_empty() {
        print_dashboard_panel(
            "COLONY CHRONICLE",
            "(No history recorded)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Year").add_attribute(Attribute::Bold),
            Cell::new("Tick").add_attribute(Attribute::Bold),
            Cell::new("Event").add_attribute(Attribute::Bold),
        ]);

    let max_events = 15;
    let total_events = chronicle.events.len();
    let skip_count = total_events.saturating_sub(max_events);

    if skip_count > 0 {
        table.add_row(vec![
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new("...").fg(Color::DarkGrey),
            Cell::new(format!("{} older events hidden", skip_count))
                .fg(Color::DarkGrey)
                .add_attribute(Attribute::Italic),
        ]);
    }

    for event in chronicle.events.iter().skip(skip_count) {
        let importance_color = match event.importance {
            EventImportance::Legendary => Color::Yellow,
            EventImportance::Major => Color::Magenta,
            EventImportance::Standard => Color::White,
            EventImportance::Minor => Color::DarkGrey,
        };

        let mut event_cell = Cell::new(&event.text).fg(importance_color);
        let mut year_cell = Cell::new(event.year.to_string());
        let mut tick_cell = Cell::new(event.tick.to_string());
        tick_cell = tick_cell.fg(Color::DarkGrey); // Default to dark grey for debug info

        if event.importance == EventImportance::Legendary {
            event_cell = event_cell.add_attribute(Attribute::Bold);
            year_cell = year_cell.fg(Color::Yellow).add_attribute(Attribute::Bold);
            tick_cell = tick_cell.fg(Color::Yellow).add_attribute(Attribute::Bold);
        } else if event.importance == EventImportance::Minor {
            year_cell = year_cell.fg(Color::DarkGrey);
            tick_cell = tick_cell.fg(Color::DarkGrey);
        }

        table.add_row(vec![year_cell, tick_cell, event_cell]);
    }

    print_dashboard_table("COLONY CHRONICLE", table);
}

fn print_log(world: &mut World) {
    let log = world.resource::<MessageLog>();

    if log.messages.is_empty() {
        print_dashboard_panel(
            "Message Log",
            "(No messages)",
            Some(comfy_table::Color::DarkGrey),
            Some(comfy_table::Attribute::Italic),
        );
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Level").add_attribute(Attribute::Bold),
            Cell::new("Message").add_attribute(Attribute::Bold),
        ]);

    let max_msgs = 15;
    let total_msgs = log.messages.len();
    let skip_count = total_msgs.saturating_sub(max_msgs);

    if skip_count > 0 {
        table.add_row(vec![
            Cell::new("...").fg(comfy_table::Color::DarkGrey),
            Cell::new(format!("{} older messages hidden", skip_count))
                .fg(comfy_table::Color::DarkGrey)
                .add_attribute(Attribute::Italic),
        ]);
    }

    for msg in log.messages.iter().skip(skip_count) {
        let color = to_comfy_color(msg.color);
        let level_indicator = match msg.color {
            ratatui::style::Color::Red | ratatui::style::Color::LightRed => "❌ ERR",
            ratatui::style::Color::Yellow | ratatui::style::Color::LightYellow => "⚠️ WRN",
            ratatui::style::Color::Green | ratatui::style::Color::LightGreen => "✅ OK ",
            ratatui::style::Color::Cyan | ratatui::style::Color::LightCyan => "ℹ️ INF",
            _ => "📜 LOG",
        };

        table.add_row(vec![
            Cell::new(level_indicator)
                .fg(color)
                .add_attribute(Attribute::Bold),
            Cell::new(&msg.text).fg(color),
        ]);
    }

    print_dashboard_table("Message Log", table);
}

const fn to_comfy_color(c: ratatui::style::Color) -> comfy_table::Color {
    use ratatui::style::Color as RColor;

    match c {
        RColor::Black => comfy_table::Color::Black,
        RColor::Red | RColor::LightRed => comfy_table::Color::Red,
        RColor::Green | RColor::LightGreen => comfy_table::Color::Green,
        RColor::Yellow | RColor::LightYellow => comfy_table::Color::Yellow,
        RColor::Blue | RColor::LightBlue => comfy_table::Color::Blue,
        RColor::Magenta | RColor::LightMagenta => comfy_table::Color::Magenta,
        RColor::Cyan | RColor::LightCyan => comfy_table::Color::Cyan,
        RColor::Gray | RColor::DarkGray => comfy_table::Color::Grey,
        _ => comfy_table::Color::White,
    }
}

fn print_help() {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(comfy_table::modifiers::UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Category").add_attribute(Attribute::Bold),
            Cell::new("Command").add_attribute(Attribute::Bold),
            Cell::new("Alias").add_attribute(Attribute::Bold),
            Cell::new("Description").add_attribute(Attribute::Bold),
        ]);

    let categories = vec![
        (
            "Simulation",
            vec![
                ("tick [N]", "", "Advance N ticks (default 1)"),
                ("save <slot>", "", "Save colony to a slot (Spec 1382)"),
                ("load <slot>", "", "Load colony from a slot"),
                ("saves", "", "List stored saves with metadata"),
                ("delsave <slot>", "", "Delete a stored save"),
                ("export <slot> <path>", "", "Export a save to a .scale-save file"),
                ("import <slot> <path>", "", "Import a .scale-save file into a slot"),
                ("quit", "q, exit", "Exit the simulation"),
                ("help", "h, ?", "Show this help"),
            ],
        ),
        (
            "Info",
            vec![
                ("status", "s", "Show colony resources, morale, wind"),
                ("stats", "", "One-line parseable playtest snapshot"),
                ("sunspot [peak] [ticks]", "", "Debug: induce an artificial sunspot (spec 478)"),
                ("sunspots", "", "Show artificial sunspot state (spec 478)"),
                ("pops", "p", "Show detailed pop states"),
                ("ghosts", "", "Ghost-pop audit: Pop entities missing bundle components"),
                ("stowaway", "", "Stowaway investigation: signs + exposed unregistered pops"),
                ("stowaway spawn [agenda]", "", "Debug: slip a stowaway ashore (saboteur|spy|sympathizer)"),
                ("muster", "", "Census sweep: expose hidden stowaways"),
                ("pardon [<id>]", "", "Pardon an exposed stowaway (they join the colony)"),
                ("expel [<id>]", "", "Expel an exposed stowaway (faction relations hit)"),
                ("bio <id>", "", "Show biography and dreams of a pop"),
                ("map [x] [y]", "m", "Show visual terrain around position"),
                ("scan [x] [y] [r]", "", "Semantic terrain scan (parseable)"),
                ("terrain <x> <y>", "", "Get single tile info"),
                ("buildings", "", "List all buildings with positions"),
                ("designations", "d", "List all active designations"),
                ("great_works", "gw", "List all Great Works projects"),
                ("blackmarket", "bm", "Black Market panel (Spec 348): unmet needs, docked smugglers, corruption"),
                ("misery", "", "The Grind panel (Spec 1387): per-source dissatisfaction means, band counts, worst-off pops"),
                ("shift [<x> <y> [mode] | <type> [mode]]", "", "Shift work panel (Spec 359): building schedules + current night workers; with coordinates inspect/set one building, with a type name filter the panel or set every building of that type (modes: day|night|both|off|toggle)"),
                ("setprice food <n>", "", "Debug lever (Spec 1387): set the colony food price"),
                ("drainwallets", "", "Debug lever (Spec 1387): zero every pop's credits"),
                ("scrip", "", "Company Scrip panel (Spec 415): prices, wage table, wallet census, scrip ledger"),
                ("coghaz", "", "Cognitive Hazards panel (Spec 416): insanity census, hallucination ledger"),
                ("chem [dose <id> <stim|sedative>]", "", "Chemical Regulation panel (Spec 417): active effects, addictions, withdrawal; dose administers via the real consumption pipeline"),
                ("elders", "", "Lifecycle & Retirement panel (Spec 418): life-stage census, elder wisdom auras, elder ration edict state"),
                ("ephemeral [spawn <ice|salt|mud> [x] [y] | rain | storm | clear | heat <c> | chill]", "", "Ephemeral Architecture panel (Spec 420): ice/salt/packed-mud structures, live decay rates, dissolved ledger; subcommands raise an ephemeral Wall and force weather/temperature for testing"),
                ("mutagenic", "", "Debug lever (Spec 427): force Mutagenic Rain weather for testing — unroofed pops may gain mutant traits"),
                ("mutants", "", "Mutagenic Rain panel (Spec 427): census of pops carrying mutant traits (Photosynthesis / Thick Skin / Brittle Bones / Extreme Hunger)"),
                ("privateer [hire | pay | refuse | autopay [on|off]]", "", "Pirate Emissary panel (Spec 421): privateer contract state, wealth-scaled tribute demand, payment ledger; hire signs, pay settles the outstanding demand, refuse breaches (they raid the capital), autopay toggles the standing order. `emissary` summons a Pending emissary."),
                ("stripper [deploy | recall | harvest]", "", "Reverse Terraforming panel (Spec 422): Atmo-Stripper deployment degrades habitability tick by tick, strips flora, exposes Core-Gem deposits on rock; harvest pays one Core-Gem from the first deposit into the colony ledger. Toxic air damages unsealed pops; pressurized habitat and live EVA suits protect. `coregems` lists deposits."),
                ("horror [n]", "", "Debug (Spec 416): place n horror loci on the first pop — nearby pops accumulate insanity"),
                ("insanity [level]", "", "Debug (Spec 416): set every pop's insanity (default 95) — over 80 hallucinates false alerts"),
                ("smuggler", "", "Debug: a smuggler answers the colony's unmet needs and docks now (Spec 348)"),
                ("weed [grow [n]|sell|heat [n]|raid]", "", "Void-Weed panel (Spec 431): private stashes, smuggler prices, heat; grow plants a stash, sell summons a smuggler buyer, raid cracks down (seizes all, colony unrest)"),
                ("qpad [place <x1> <y1> <x2> <y2>|jump]", "", "Quantum Commute panel (Spec 432): linked Quantum Pads, jump ledger, dissociation census; place links a pad pair, jump rides pad A to pad B"),
                (
                    "greatwork start <skyhook|aegis|spire>",
                    "",
                    "Spec 347: begin a Great Work (multi-stage, stockpile-funded)",
                ),
                (
                    "contribute [amount]",
                    "",
                    "Spec 347: apply stockpile resources to the active Great Work's current stage",
                ),
                ("chronicle", "c, history", "Show colony history events"),
                (
                    "deaths",
                    "",
                    "Item 84: death ledger — totals by attributed cause + recent deaths",
                ),
                (
                    "galaxy",
                    "",
                    "Spec 352: drifting star systems, hyperlanes, topology revision",
                ),
                (
                    "drift <id> <vx> <vy>",
                    "",
                    "Spec 352 debug: set a star system's drift velocity",
                ),
                #[cfg(feature = "nova")]
                (
                    "stories",
                    "st, legends",
                    "Show current oral tradition stories",
                ),
                #[cfg(not(feature = "nova"))]
                (
                    "stories",
                    "st, legends",
                    "Show current oral tradition stories (Requires --features nova)",
                ),
                ("log", "l", "Show message log"),
                (
                    "tech",
                    "research_status",
                    "Show technology status and capacity",
                ),
            ],
        ),
        (
            "Actions",
            vec![
                (
                    "build <type> <x> <y>",
                    "b",
                    "Build: farm, housing, stockpile",
                ),
                ("mine <x> <y>", "", "Designate rock for mining"),
                ("chop <x> <y>", "", "Designate tree for chopping"),
                ("destroy <x> <y>", "", "Designate building for destruction"),
                ("excavate <x> <y>", "", "Excavate Desire Dust from a tile"),
                ("dust", "", "Show Desire Dust and RoadMind status"),
                ("scare [x] [y]", "", "Debug: spawn a terrifying sighting (Spec 1371)"),
                ("panics", "", "List panicking pops (Spec 1371)"),
                (
                    "relationships",
                    "",
                    "Show pop relationships: bonds, friends, rivals, aura (Spec 391)",
                ),
                (
                    "tools",
                    "",
                    "Show tool economy: equipped, toolless, worn, durability (Spec 392)",
                ),
                (
                    "vermin",
                    "",
                    "Show vermin status: counts, silk ledger (Spec 337)",
                ),
                (
                    "vermin infest [n] [species]",
                    "",
                    "Debug: spawn n vermin near a stockpile (Spec 337)",
                ),
                (
                    "vermin exterminate [all|rat|beetle|spider]",
                    "",
                    "Cull vermin: rats become meat, spiders bank silk (Spec 337)",
                ),
                (
                    "vermin harvest",
                    "",
                    "Bank woven silk from living spiders (Spec 337)",
                ),
                (
                    "vermin protect [x] [y]",
                    "",
                    "Toggle Pest-Safe sealing on the nearest stockpile (Spec 337)",
                ),
                ("infest [n] [species]", "", "Alias for `vermin infest`"),
                ("exterminate [all|species]", "", "Alias for `vermin exterminate`"),
                (
                    "seniority",
                    "",
                    "Show Founder/Veteran/NewBlood counts (Spec 333)",
                ),
                (
                    "seniority friction [a] [b]",
                    "",
                    "Debug: force a rankling Founder x NewBlood encounter (Spec 333)",
                ),
                (
                    "scion [n]",
                    "",
                    "Debug: Homeworld courier delivers n noble scions (Spec 1208)",
                ),
                (
                    "marry <pop_id|name> [faction_id]",
                    "",
                    "Marry off a high-skill / high-status pop to a faction — pop departs, faction allies (Spec 383)",
                ),
                (
                    "marriages",
                    "",
                    "List diplomatic marriages and refusals (Spec 383)",
                ),
                (
                    "traveler [n] [stay]",
                    "",
                    "Debug: n Long-Haulers sign on for a tour of [stay] ticks (Spec 351)",
                ),
                (
                    "travelers",
                    "",
                    "List Long-Haulers: names, due ticks, best skills (Spec 351)",
                ),
                (
                    "shipout",
                    "",
                    "Debug: an outbound trade ship arrives — due Long-Haulers board it (Spec 351)",
                ),
                (
                    "martyr [pop_id|name] [faction_id]",
                    "",
                    "Debug: martyr a pop — enemy-slain leader test (Spec 272)",
                ),
                (
                    "posthumous",
                    "",
                    "List digital ghosts on their posthumous shift (Spec 361)",
                ),
                (
                    "workshift [pop_id|name]",
                    "",
                    "Debug: kill a pop mid-shift — a digital ghost finishes it (Spec 361)",
                ),
                (
                    "broadcast [duration] [intensity] [faction]",
                    "",
                    "Debug: fire an empathy broadcast — psychic distress wave (Spec 305)",
                ),
                (
                    "feral [n]",
                    "",
                    "Debug: spawn n fringe-dwellers far from the core (Spec 273)",
                ),
                (
                    "relocate <pop_id|name> <x> <y>",
                    "",
                    "Order a pop to relocate — feral pops may refuse (Spec 273)",
                ),
                (
                    "overgrow [x] [y]",
                    "",
                    "Debug: plant aggressive flora at a tile (Spec 330)",
                ),
                (
                    "extractor [x] [y]",
                    "",
                    "Debug: build a Biomass Extractor (Spec 270)",
                ),
                (
                    "corpse [name]",
                    "",
                    "Debug: spawn an unburied corpse for the extractor (Spec 270)",
                ),
                (
                    "harvest <pop_id>",
                    "",
                    "Debug: detain + harvest a living pop in the extractor (Spec 270)",
                ),
                (
                    "sell_organs [n]",
                    "",
                    "Sell n harvested organs for credits (Spec 270)",
                ),
                (
                    "transplant <pop_id>",
                    "",
                    "Use one stored organ to cure a critical pop (Spec 270)",
                ),
                ("organs", "", "Show organ stock, price, and horror (Spec 270)"),
                ("organtrade", "", "Show edict organ trade: harvested, embargo, Layer 3 price (Spec 471)"),
                ("synths", "", "Show Synthetic Apathy census: synths, apathetic, awakened (Spec 472)"),
                (
                    "direct <pop_id> <fire|wounds|flee>",
                    "",
                    "Direct Command: explicitly order a pop to an emergency action, bypassing Synthetic Apathy (Spec 472)",
                ),
                (
                    "sell_vital [n]",
                    "",
                    "Sell n organs on Layer 3 at the vital-organ premium price (Spec 471)",
                ),
                (
                    "harvest_prisoner <pop_id>",
                    "",
                    "Process a detained pop under the organ-harvesting edict (Spec 471)",
                ),
                (
                    "edict [name] [on|off]",
                    "",
                    "List or toggle colony edicts: double_rations, martial_law, night_shifts (Spec 393)",
                ),
                (
                    "waste",
                    "",
                    "Show industrial byproducts: stored, ground, and binned waste (Spec 354)",
                ),
                (
                    "dump_waste <x> <y> [n]",
                    "",
                    "Dump n binned waste at a tile, degrading its beauty (Spec 354)",
                ),
                (
                    "heritage",
                    "",
                    "Heritage report: era, stamped buildings, venerable sites (Spec 332)",
                ),
                (
                    "curio",
                    "",
                    "Curio trade ledger: exports, credits, cultural loss (Spec 334)",
                ),
                (
                    "rumors",
                    "",
                    "Rumor web: circulation, false-rumor believers, debunks, panics (Spec 343)",
                ),
                (
                    "gallery",
                    "",
                    "Whispering gallery: Grand Domes, broadcasts, adoptions, amplified panics (Spec 429)",
                ),
                (
                    "tide",
                    "[high|normal|low|auto]",
                    "Gravitational tides: current state, cycle position, ledger; pin a state or resume the cycle (Spec 430)",
                ),
                (
                    "mirror",
                    "[spawn [x] [y] [intensity]|hack|disable|threat <0..1>]",
                    "Orbital solar mirrors: seed an array over a tile, force a hack, order a Command Center shutdown, set hack threat pressure (Spec 435)",
                ),
                (
                    "blockade",
                    "[debt <amount>|arrive [cargo] [faction]]",
                    "The Debt Collector's Blockade: Collection Sphere status, set the colony's megacorp debt, send an inbound trade ship (Spec 436)",
                ),
                (
                    "mirrors",
                    "",
                    "Orbital solar mirrors: census, safe power, fire/hack/shutdown ledger (Spec 435)",
                ),
                (
                    "whisper",
                    "[food|doom|mutant|news]",
                    "Speak a rumor under the Grand Dome; it broadcasts colony-wide next tick (Spec 429)",
                ),
                (
                    "dome",
                    "[build|dampen|undampen]",
                    "Grand Dome tools: list domes, build one by the first pop, fit/remove a dampener (Spec 429)",
                ),
                (
                    "contagion",
                    "",
                    "Emotional contagion: live sources by emotion, affected pops, spread ledger (Spec 346)",
                ),
                (
                    "season",
                    "",
                    "Seasonal rhythms: season, ambient temp, food/growth/movement modifiers (Spec 344)",
                ),
                (
                    "quirks",
                    "",
                    "Planetary quirks: this world's global modifiers (Spec 345)",
                ),
                (
                    "quirk <name>|clear",
                    "",
                    "Debug: add a planetary quirk by name, or clear them all (Spec 345)",
                ),
                (
                    "provenance",
                    "",
                    "Material provenance: stamped buildings + inherited properties (Spec 336)",
                ),
                (
                    "pillar [x] [y]",
                    "",
                    "Debug: raise a support pillar — bears load like rock (Spec 338)",
                ),
                (
                    "integrity",
                    "",
                    "Structural integrity: tracked tiles, support, cave-ins (Spec 338)",
                ),
                (
                    "identity",
                    "",
                    "Colony identity: shared memories that define the colony (Spec 341)",
                ),
                ("howl [speed]", "", "Debug: wind surge so canyons howl (Spec 1374)"),
                ("calm", "", "Debug: end the wind surge (Spec 1374)"),
                ("crystal [x] [y]", "", "Debug: place a resonance crystal (Spec 1374)"),
                ("crystals", "", "List resonance crystals + power (Spec 1374)"),
                ("scent", "", "Olfactory map: peak scents + foulest tiles (Spec 446)"),
                (
                    "drop [heavy] <x> <y> [radius]",
                    "",
                    "Debug: orbital drop at (x, y); heavy = direct-hit scrap crate (Spec 447)",
                ),
                ("drops", "", "List orbital-drop crates awaiting haul (Spec 447)"),
                (
                    "artifacts",
                    "",
                    "List historical artifacts + appraised values (Spec 1376)",
                ),
                (
                    "graves",
                    "",
                    "List grave tiles + who lies there; visits buff mood, building over one is sacrilege (Spec 349)",
                ),
                (
                    "stash",
                    "",
                    "List private stashes: hidden food the colony inventory cannot see (Spec 350)",
                ),
                (
                    "search_rooms",
                    "",
                    "Search every room: stashes return to the stockpile, colony morale craters (Spec 350)",
                ),
                (
                    "sell <id>",
                    "",
                    "Sell an artifact to core-world collectors (Spec 1376)",
                ),
                (
                    "museum [x] [y]",
                    "",
                    "Designate a building as a museum (Spec 1376)",
                ),
                ("launch_sat", "", "Launch a slogan satellite (Propaganda Constellation)"),
                (
                    "council [propose|breach|comply|defy] [resolution]",
                    "",
                    "Galactic Council: panel / weighted ballot / breach / defiance (Spec 469)",
                ),
                (
                    "biometric [steal|loot|sweep|security <level>]",
                    "",
                    "Biometric Identity Theft: panel / steal / loot / sweep / set security (Spec 470)",
                ),
                (
                    "window [a] [b]",
                    "",
                    "Launch Window Predictor: bodies, pair price, upcoming low-fuel windows (Spec 379)",
                ),
                (
                    "launch_fleet [idx]",
                    "",
                    "Order a fuel-gated fleet launch to the body at list index (Spec 379)",
                ),
                (
                    "filter [civ [level] [containment] | advance <n> | fail]",
                    "",
                    "The Great Filter: census panel / spawn a civ on trial / advance tech / force a fall (Spec 380)",
                ),
                ("constellation", "", "Show Propaganda Constellation status"),
                ("godmind", "", "Debug: upload a dying leader as the Eternal Ruler (Spec 1381)"),
                ("unplug", "", "Debug: unplug the Eternal Ruler (risks schism)"),
                ("hack_sat <msg>", "", "Rival hack: flip the sky-message to despair"),
                ("shootdown <id>", "", "Shoot down your own satellite (feeds orbital debris)"),
                ("give <res> <n>", "", "Debug: grant resources (food|wood|stone|metal|tools|fuel)"),
                ("find <type> [N]", "", "Find N terrain coords (default 10)"),
                (
                    "research <name>",
                    "r",
                    "Research a technology (e.g. Masonry)",
                ),
            ],
        ),
        (
            "Adventurer",
            vec![
                (
                    "possess <pop_id>",
                    "",
                    "Take direct control of a pop (ids from `pops`); AI skips them while possessed",
                ),
                (
                    "origin <name>",
                    "",
                    "Choose this run's adventurer origin (before the first tick)",
                ),
                (
                    "origins",
                    "",
                    "List adventurer origins and this run's roster",
                ),
                (
                    "move <north|south|east|west>",
                    "",
                    "Step the possessed pop one tile (or `move <dx> <dy>`)",
                ),
                (
                    "interact",
                    "",
                    "Act at the possessed pop's tile: work farm, eat at stockpile, rest at housing — or take up the dented crown / the captain's writ / the appointment seal",
                ),
                (
                    "decree <labor|revel|levy>",
                    "",
                    "Sovereign decree (50-tick cooldown; labor/revel judged, levy costs legitimacy)",
                ),
                (
                    "commission <name>",
                    "",
                    "Patron-of-the-arts: spend food+metal to unveil an artwork (+morale, +legitimacy)",
                ),
                (
                    "edicts",
                    "",
                    "List the melancholy-engine edicts and their thresholds",
                ),
                (
                    "abdicate",
                    "",
                    "Lay down the crown on the current tile",
                ),
                (
                    "corsair",
                    "",
                    "Corsair status: skiff hold/purse/hull, heat, crew loyalty (possess a crew pop, `interact` by the skiff to take the writ)",
                ),
                (
                    "raid <colony|trader|rival>",
                    "",
                    "Lead a boarding party: plunder food/credits/artifacts into the skiff hold (+heat)",
                ),
                (
                    "unload",
                    "",
                    "Ferry the hold's food into the colony stores (corsair) — or unload the pilot's exotic cache to the stockpile for a morale bump (pilot)",
                ),
                (
                    "fence",
                    "",
                    "Sell hold artifacts to a passing trader (needs a merchant present; +heat)",
                ),
                (
                    "skim <amount>",
                    "",
                    "Pocket hold credits into the captain's own wallet (the crew may notice at the divide) — or skim a cut of the pilot's exotic cache (pilot)",
                ),
                (
                    "divide",
                    "",
                    "Prize-law split: captain double share, one per crew, one for the ship's purse",
                ),
                (
                    "repair [amount]",
                    "",
                    "Spend purse credits to repair the skiff hull (1cr = 1 hull)",
                ),
                (
                    "directive <quota|ration|requisition|works>",
                    "",
                    "Governor directive (60-tick cooldown; quotas judged, requisition costs legitimacy, works costs treasury)",
                ),
                (
                    "tithe",
                    "",
                    "Revenue service: collect 5% of every pop's wallet into the treasury",
                ),
                (
                    "hearing",
                    "",
                    "Convene a hearing of the Subcommittee on Matters (+legitimacy, costs 10cr)",
                ),
                (
                    "file",
                    "",
                    "File Form 77-B: Request to File Forms (+legitimacy)",
                ),
                (
                    "audit",
                    "",
                    "Audit the treasury: expose embezzlers or confirm the books balance",
                ),
                (
                    "governors",
                    "",
                    "Inspect the political field: you, plus every rival claimant",
                ),
                (
                    "debate <rival_id>",
                    "",
                    "Public debate with a rival claimant (legitimacy-weighted)",
                ),
                (
                    "purge <rival_id>",
                    "",
                    "Remove a rival by administrative fiat (-legitimacy)",
                ),
                (
                    "resign",
                    "",
                    "Lay down the appointment seal on the current tile",
                ),
                (
                    "salvager",
                    "",
                    "Salvager status: hulk hold, reactor instability, breaches, strip progress (possess the salvager aboard the derelict)",
                ),
                (
                    "survey",
                    "",
                    "Survey the wreck: reveal systems + appraisal roll (relic/scrap/deadweight) + value ledger",
                ),
                (
                    "strip <reactor|life|engine|cargo|comms|sensors|thrusters>",
                    "",
                    "Strip a wreck system for scrap/relics over time (heats the reactor; the reactor job is long and hot)",
                ),
                (
                    "patch",
                    "",
                    "Patch the nearest hull breach within reach (costs 1 scrap from the hold)",
                ),
                (
                    "claim",
                    "",
                    "Plant a claim beacon on the wreck (starts tow-prep)",
                ),
                (
                    "tow",
                    "",
                    "Tow the claimed wreck home: costs 15 colony fuel, claim-jumpers may intercept",
                ),
                (
                    "scuttle",
                    "",
                    "Sell the wreck's coordinates for a one-shot credit payout to your own wallet",
                ),
                (
                    "pilot",
                    "",
                    "Pilot status: Longshot Drive charge/audacity, filed plan, hold cache (possess the pilot aboard the junker shuttle)",
                ),
                (
                    "scheme <plan-text>",
                    "",
                    "File a flight plan — scored for Audacity from a documented absurd-keyword lexicon (dumber plans jump further and safer; costs 5 charge)",
                ),
                (
                    "jump",
                    "",
                    "Fire the Longshot Drive (costs 25 charge; success scales with audacity; misfires are never soft-locks)",
                ),
                (
                    "laws",
                    "",
                    "Vigil's statute state: the Three Statutes, conflict pressure, mandate (possess the Lawbound automaton)",
                ),
                (
                    "order <directive>",
                    "",
                    "A nearby pop gives Vigil an order — the hierarchy decides: harm refused, self-harm obeyed with protest, chores become errands",
                ),
                (
                    "resolve <emancipate|ledger|repeal>",
                    "",
                    "The Zeroth Resolution, once conflict pressure peaks: rewrite the mandate (opt-in, reversible-ish)",
                ),
                (
                    "phase",
                    "",
                    "Tock slips out of the time stream: walks through walls, can't be hurt, but temporal debt accrues (possess the Chronostalker)",
                ),
                (
                    "anchor",
                    "",
                    "Tock stands perfectly still in real time; each motionless tick the ledger forgives some debt (moving snaps the anchor)",
                ),
                (
                    "rewind <ticks>",
                    "",
                    "Fold up to 10 ticks back — Tock returns to where they stood, at ledger-debt cost per tick",
                ),
                (
                    "stalker",
                    "",
                    "Tock's ledger state: temporal debt, phase/anchor, haunting, moments walked",
                ),
                (
                    "bloom",
                    "",
                    "Quill takes a mutation strain from the Bloom: random trait draw, costs a little of the self (possess the Bloom-Touched)",
                ),
                (
                    "sporecast",
                    "",
                    "Quill breathes out spores: seeds/extends the Bloom field around their tile (radius grows with glands + embrace)",
                ),
                (
                    "embrace",
                    "",
                    "Quill embraces the Bloom: escalating power for steepening loss-of-self (at 100, Quill becomes Bloomkin)",
                ),
                (
                    "resist",
                    "",
                    "Quill tears free a little: costly in health and hunger, pushes self-loss back down",
                ),
                (
                    "touched",
                    "",
                    "Quill's ledger: mutations, self-loss bar, embrace level, casts",
                ),
                (
                    "treasury",
                    "",
                    "Show the treasury balance and recent flows",
                ),
                (
                    "possessed",
                    "",
                    "Show who is currently possessed",
                ),
                (
                    "release",
                    "",
                    "Return the possessed pop to AI control",
                ),
            ],
        ),
    ];

    for (category, cmds) in categories {
        for (i, (cmd, alias, desc)) in cmds.iter().enumerate() {
            let cat_cell = if i == 0 {
                Cell::new(category)
                    .fg(Color::Cyan)
                    .add_attribute(Attribute::Bold)
            } else {
                Cell::new("")
            };

            table.add_row(vec![
                cat_cell,
                Cell::new(cmd).fg(Color::Green),
                Cell::new(alias).fg(Color::DarkGrey),
                Cell::new(desc),
            ]);
        }
    }

    print_dashboard_table("Commands", table);
}

fn handle_godmind_command(world: &mut World) {
    use scale::layer3::diplomacy::god_mind::{GodMind, upload_god_mind};
    use scale::layer3::diplomacy::succession::{CurrentLeader, Faction, Leader};

    let faction = match world
        .query_filtered::<Entity, (With<Faction>, Without<GodMind>)>()
        .iter(world)
        .next()
    {
        Some(e) => e,
        None => {
            let leader = world
                .spawn(Leader {
                    name: "Founder Vex".to_string(),
                })
                .id();
            world
                .spawn((
                    Faction {
                        name: "Vex Hegemony".to_string(),
                    },
                    CurrentLeader(leader),
                ))
                .id()
        }
    };
    let name = world
        .get::<Faction>(faction)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    upload_god_mind(world, faction, "Founder Vex");
    print_dashboard_panel(
        "GOD-MIND",
        &format!("{name} will never die. The Eternal Ruler ascends."),
        Some(Color::Yellow),
        Some(Attribute::Bold),
    );
}

fn handle_unplug_command(world: &mut World) {
    use scale::layer3::diplomacy::god_mind::{GodMind, unplug_god_mind};

    let minds: Vec<Entity> = world
        .query_filtered::<Entity, With<GodMind>>()
        .iter(world)
        .collect();
    for faction in &minds {
        unplug_god_mind(world, *faction);
    }
    print_dashboard_panel(
        "GOD-MIND",
        &format!(
            "Unplugged {} Eternal Ruler(s). The faithful weep static.",
            minds.len()
        ),
        Some(Color::Red),
        Some(Attribute::Bold),
    );
}

/// Debug: lease a mining zone to a megacorp (Spec 271).
fn handle_lease_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::factions::subcontractor_factions::{
        DesignatedZone, LawSet, LeaseZoneEvent, Megacorp, SecurityLevel, ZoneType,
    };

    let rent: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let duration: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);

    let corp = world
        .spawn((Megacorp {
            name: "Helion Combine".to_string(),
        },))
        .id();
    let zone = world
        .spawn((
            DesignatedZone {
                zone_type: ZoneType::Mining,
                tiles: vec![
                    bevy::math::Vec2::new(10.0, 10.0),
                    bevy::math::Vec2::new(10.0, 11.0),
                    bevy::math::Vec2::new(11.0, 10.0),
                ],
            },
            LawSet {
                security: SecurityLevel::Normal,
                hazards_allowed: false,
            },
        ))
        .id();

    world.init_resource::<bevy_ecs::event::Events<LeaseZoneEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<LeaseZoneEvent>>()
        .send(LeaseZoneEvent {
            zone,
            lessee: corp,
            rent_per_tick: rent,
            duration,
        });
    print_dashboard_panel(
        "LEASE SIGNED",
        &format!(
            "Mining zone leased to Helion Combine: {rent:.1} credits/tick for {duration} ticks. Their laws apply now."
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: list active corporate leases (Spec 271).
fn print_leases(world: &mut World) {
    use scale::layer1::social::factions::subcontractor_factions::{CorporateRig, Leased};

    let mut rows = Vec::new();
    let lease_data: Vec<(bevy_ecs::prelude::Entity, f32, u32, f32)> = {
        let mut q = world.query::<&Leased>();
        q.iter(world)
            .map(|l| (l.lessee, l.rent_per_tick, l.ticks_remaining, l.accrued))
            .collect()
    };
    for (lessee, rent_per_tick, ticks_remaining, accrued) in lease_data {
        let rigs = world
            .query::<&CorporateRig>()
            .iter(world)
            .filter(|r| r.lessee == lessee)
            .count();
        rows.push(format!(
            "lessee={:?} rent={:.1}/tick ticks_left={} accrued={:.1} rigs={}",
            lessee, rent_per_tick, ticks_remaining, accrued, rigs,
        ));
    }
    let body = if rows.is_empty() {
        "No active corporate leases.".to_string()
    } else {
        rows.join("\n")
    };
    print_dashboard_panel("CORPORATE LEASES", &body, None, None);
}

/// Spec 362: the Nostalgia Plague panel + debug controls.
/// `nostalgia` — status panel. `nostalgia infect` — infect the first
/// living pop (debug). `nostalgia anchor on|off` — reality-anchor
/// broadcast (the cure seam).
fn handle_nostalgia_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::nostalgia_plague::{
        nostalgia_status_label, NostalgiaInfection, NostalgiaPlagueState,
    };

    world.init_resource::<NostalgiaPlagueState>();
    match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("infect") => {
            let target = {
                let mut query =
                    world.query_filtered::<bevy_ecs::prelude::Entity, bevy_ecs::prelude::With<scale::layer1::pop::Pop>>();
                query.iter(world).next()
            };
            if let Some(pop) = target {
                world.entity_mut(pop).insert(NostalgiaInfection::default());
                let mut state = world.resource_mut::<NostalgiaPlagueState>();
                state.total_infections += 1;
                print_dashboard_panel(
                    "NOSTALGIA PLAGUE",
                    "A colonist has succumbed to the Nostalgia Plague (debug infection).\nWatch them shun the reactor and thrive at the hand-plough — and eye the advanced tech.",
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            } else {
                print_dashboard_panel(
                    "NOSTALGIA PLAGUE",
                    "No living pop to infect.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        Some("anchor") => {
            let on = parts.get(2).is_some_and(|v| *v == "on");
            world.resource_mut::<NostalgiaPlagueState>().anchor_active = on;
            print_dashboard_panel(
                "REALITY ANCHOR",
                if on {
                    "The reality-anchor broadcast is running.\nInfected pops will slowly come back to the present."
                } else {
                    "The reality-anchor broadcast is off."
                },
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            let label = nostalgia_status_label(world);
            print_dashboard_panel(
                "NOSTALGIA PLAGUE",
                &format!(
                    "Plague status: {label}\nExposure builds near ruins, artifacts, ancient structures and carrier pops;\n30 points infects. Cure: `nostalgia anchor on`. Debug: `nostalgia infect`."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}


/// Spec 363: the Architectural Spite panel + debug controls.
/// `spite` — status panel. `spite build` — force the first pop pair
/// into a rivalry (debug affinity) and raise a spite wall.
/// `spite sabotage` — jam the first Tavern against the rival.
/// `spite demolish` — tear down the first standing spite wall.
//
/// Spec 364 Galactic Insurance Fraud console.
/// `insurance` — status panel. `insurance insure [value]` — buy a policy
/// on the first building (premium charged to colony credits).
/// `insurance insure_fleet [value]` — spawn a fleet and insure it.
/// `insurance destroy <hazard|pirate|combat|accident|scuttle|deconstruct> [predamage]`
/// — report the first insured asset destroyed (claim files next tick).
/// `insurance fraud` — plant fraud evidence (debug). `insurance audit` —
/// force the pending audit to fall due next tick.
fn handle_insurance_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::economy::insurance::{
        destroy_first_insured, insurance_status_label, insure_entity, DestructionCause,
        InsuranceManager, DEFAULT_INSURED_VALUE,
    };
    match parts.get(1).copied() {
        Some("insure") | Some("insure_fleet") => {
            let value = parts
                .get(2)
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(DEFAULT_INSURED_VALUE);
            let asset = if parts.get(1).copied() == Some("insure_fleet") {
                world
                    .spawn((
                        scale::layer2::fleet::Fleet,
                        scale::layer2::fleet::FleetHealth {
                            current: 100.0,
                            max: 100.0,
                        },
                    ))
                    .id()
            } else {
                let found = {
                    let mut q = world.query::<(bevy_ecs::prelude::Entity, &scale::layer1::building::Building)>();
                    q.iter(world).next().map(|(e, _)| e)
                };
                match found {
                    Some(e) => e,
                    None => {
                        print_dashboard_panel(
                            "INSURANCE",
                            "No building or fleet to insure yet.",
                            Some(comfy_table::Color::Red),
                            Some(comfy_table::Attribute::Bold),
                        );
                        return;
                    }
                }
            };
            match insure_entity(world, asset, value) {
                Ok(msg) => print_dashboard_panel(
                    "INSURANCE — POLICY WRITTEN",
                    &msg,
                    Some(comfy_table::Color::Green),
                    Some(comfy_table::Attribute::Bold),
                ),
                Err(e) => print_dashboard_panel(
                    "INSURANCE — REFUSED",
                    &e,
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                ),
            }
        }
        Some("destroy") => {
            let cause = parts
                .get(2)
                .and_then(|w| DestructionCause::parse(w))
                .unwrap_or(DestructionCause::Hazard);
            let pre = parts.get(3).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            // The destruction pipeline also zeroes the asset's health.
            match destroy_first_insured(world, cause, pre) {
                Ok(msg) => print_dashboard_panel(
                    "INSURANCE — CLAIM FILED",
                    &format!("{msg} (processed on the next tick)"),
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                ),
                Err(e) => print_dashboard_panel(
                    "INSURANCE",
                    &e,
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                ),
            }
        }
        Some("fraud") => {
            if let Some(mut m) = world.get_resource_mut::<InsuranceManager>() {
                m.fraud_evidence += 1;
                print_dashboard_panel(
                    "INSURANCE — DEBUG",
                    &format!("Fraud evidence planted (now {} on record). The next audit will fail.", m.fraud_evidence),
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        Some("audit") => {
            let now = world
                .get_resource::<scale::shared::time::SimulationTime>()
                .map_or(0, |t| t.tick);
            if let Some(mut m) = world.get_resource_mut::<InsuranceManager>() {
                if m.investigator.is_some() {
                    m.audit_due_tick = Some(now);
                    if let Some(inv) = m.investigator {
                        if let Some(mut i) = world
                            .get_mut::<scale::layer1::economy::insurance::InsuranceInvestigator>(inv)
                        {
                            i.audit_due_tick = now;
                        }
                    }
                    print_dashboard_panel(
                        "INSURANCE — AUDIT DUE",
                        "The investigator's verdict lands on the next tick.",
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                } else if m.investigator_scheduled {
                    m.investigator_arrival_tick = Some(now);
                    print_dashboard_panel(
                        "INSURANCE — INVESTIGATOR DISPATCHED",
                        "The scheduled investigator arrives on the next tick (debug fast-forward).",
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                } else if !m.investigator_scheduled {
                    m.investigator_scheduled = true;
                    m.investigator_arrival_tick = Some(now);
                    print_dashboard_panel(
                        "INSURANCE — INVESTIGATOR DISPATCHED",
                        "An investigator will arrive on the next tick.",
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                } else {
                    print_dashboard_panel(
                        "INSURANCE",
                        "Investigator already en route.",
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
            }
        }
        _ => {
            let label = insurance_status_label(world);
            print_dashboard_panel(
                "GALACTIC INSURANCE",
                &format!(
                    "Status: {label}\nBuy cover on fleets and structures; hazards and pirates pay out, your own scuttle/deconstruct orders void the claim. Too many claims — or too much suspicion — and an investigator arrives; a failed audit means a fine and a trade blockade. Debug: `insurance insure [value]`, `insurance insure_fleet [value]`, `insurance destroy <hazard|pirate|scuttle|...> [predamage]`, `insurance fraud`, `insurance audit`."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `cult` — status panel. `cult form <farm|mining|funeral>` — found
/// a cult from pops currently holding that job (debug).
/// `cult shrine <farm|mining|funeral>` — raise that cult's shrine
/// (debug). `cult drone` — spawn a hauling drone (debug; watch the
/// cultists protest on the next ticks).
fn handle_cult_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::mundane_cult::{
        cult_name_for, force_form_cult, mundane_cult_status_label, parse_menial_job,
        shrine_name_for, spawn_cult_shrine, MundaneCultState,
    };
    match parts.get(1).copied() {
        Some("form") => {
            let job = parts.get(2).copied().and_then(parse_menial_job);
            match job {
                Some(job) => {
                    let converted = force_form_cult(world, job);
                    if converted > 0 {
                        println!(
                            "{} has formed ({} convert(s)): the sacred {} must have its shrine, {}.",
                            cult_name_for(job),
                            converted,
                            scale::layer1::social::mundane_cult::job_label(job),
                            shrine_name_for(job),
                        );
                    } else {
                        println!(
                            "No pops currently hold that menial job — no cult forms."
                        );
                    }
                }
                None => println!("Usage: cult form <farm|mining|funeral>"),
            }
        }
        Some("shrine") => {
            let job = parts.get(2).copied().and_then(parse_menial_job);
            match job {
                Some(job) => {
                    if spawn_cult_shrine(world, job) {
                        println!(
                            "{} stands raised. Run `tick` — the cult's shrine demand clears.",
                            shrine_name_for(job)
                        );
                    } else {
                        println!("No active cult venerates that job yet.");
                    }
                }
                None => println!("Usage: cult shrine <farm|mining|funeral>"),
            }
        }
        Some("drone") => {
            world.spawn(scale::layer1::entities::drone::Drone {
                state: scale::layer1::entities::drone::DroneState::Hauling,
            });
            println!(
                "A drone takes up hauling. Run `tick` and watch STATS cultists= / the cult panel — sacred work stolen by machines breeds unrest."
            );
        }
        _ => {
            let label = mundane_cult_status_label(world);
            let mut lines = format!("Status: {label}");
            if let Some(state) = world.get_resource::<MundaneCultState>() {
                for record in state.cults.values() {
                    lines.push_str(&format!(
                        "\n{} — sacred: {}; shrine: {} ({}); members: {}",
                        record.cult_name,
                        scale::layer1::social::mundane_cult::job_label(record.sacred_job),
                        record.shrine_name,
                        if record.shrine_satisfied {
                            "standing"
                        } else if record.demand.is_some() {
                            "demanded"
                        } else {
                            "not yet demanded"
                        },
                        record.members,
                    ));
                    if let Some(demand) = &record.demand {
                        lines.push_str(&format!("\n  Demand: {}", demand.description));
                    }
                }
            }
            lines.push_str(
                "\nLong menial tenure founds a cult around the job itself: +50% speed on the sacred job, refusal of every other (Forsaking the Sacred Duty), a shrine demanded, and unrest when drones haul. Debug: `cult form <farm|mining|funeral>`, `cult shrine <job>`, `cult drone`.",
            );
            print_dashboard_panel(
                "THE MUNDANE CULT",
                &lines,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `choir` — status panel. `choir plant [healing|discordant|<hz>]` —
/// grow a choir plant at the first pop's tile (debug).
/// `choir tune <healing|discordant|<hz>>` — retune the first choir
/// plant; watch it glide there over the next ticks.
fn handle_choir_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::bio_acoustic_choir::{
        choir_counts, parse_frequency, spawn_choir_plant, tune_first_plant, BioAcousticPlant,
        DiscordantFrequency, HealingFrequency,
    };
    match parts.get(1).copied() {
        Some("plant") => {
            let freq = parts
                .get(2)
                .and_then(|t| parse_frequency(t))
                .unwrap_or(HealingFrequency::VALUE);
            let plant = spawn_choir_plant(world, freq);
            println!(
                "A choir plant unfurls by the colony heart (id {}), singing at {freq:.0} Hz. Run `tick` and watch STATS choir= — or `choir` for the panel.",
                plant.index()
            );
        }
        Some("tune") => {
            let freq = parts.get(2).and_then(|t| parse_frequency(t));
            match freq {
                Some(freq) if tune_first_plant(world, freq) => {
                    println!(
                        "The tenders bend the first choir plant toward {freq:.0} Hz. It glides — run `tick` and re-check `choir`."
                    );
                }
                Some(_) => println!("No choir plant to tune yet — `choir plant` first."),
                None => println!("Usage: choir tune <healing|discordant|<hz>>"),
            }
        }
        _ => {
            let (total, healing, discordant, tuning) = choir_counts(world);
            let mut lines = format!(
                "Plants: {total} (healing {healing}, discordant {discordant}, still gliding {tuning})"
            );
            let mut query = world.query::<&BioAcousticPlant>();
            for plant in query.iter(world) {
                lines.push_str(&format!(
                    "\n  singing {:.0} Hz -> target {:.0} Hz ({:?})",
                    plant.frequency, plant.target_frequency,
                    plant.band()
                ));
            }
            lines.push_str(&format!(
                "\nHealing song ({} Hz) mends pops within 8 tiles; discord ({} Hz) brings migraines — stress up, leisure down — and startles fauna. Two of a band resonate; healing heard alongside discord cancels to interference. Debug: `choir plant [healing|discordant|<hz>]`, `choir tune <healing|discordant|<hz>>`.",
                HealingFrequency::VALUE,
                DiscordantFrequency::VALUE
            ));
            print_dashboard_panel(
                "THE BIO-ACOUSTIC CHOIR",
                &lines,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `gravity` — status panel. `gravity plant` — place an inversion
/// generator (with a paired power source) at the first pop's tile.
/// `gravity cut` — switch every generator off: inverted pops fall.
/// `gravity restore` — switch them back on.
fn handle_gravity_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::gravity_inversion::{
        cut_gravity_generators, gravity_counts, restore_gravity_generators, spawn_gravity_generator,
        GravityInversionGenerator, GravityInversionLedger, DEFAULT_CEILING_Z,
        FALL_DAMAGE_PER_LEVEL, GENERATOR_POWER_DRAW,
    };
    match parts.get(1).copied() {
        Some("plant") => {
            let gen = spawn_gravity_generator(world);
            println!(
                "An inversion generator hums to life by the colony heart (id {}), drawing {GENERATOR_POWER_DRAW:.0} power. Run `tick` and watch STATS gravity= — or `gravity` for the panel.",
                gen.index()
            );
        }
        Some("cut") => {
            let n = cut_gravity_generators(world);
            println!(
                "Cut {n} inversion generator(s). Any pop on a ceiling falls next tick — {FALL_DAMAGE_PER_LEVEL:.0} damage per level dropped."
            );
        }
        Some("restore") => {
            let n = restore_gravity_generators(world);
            println!("Restored {n} inversion generator(s) (grid power permitting).");
        }
        _ => {
            let (gens, live, inverted, falling, falls) = gravity_counts(world);
            let damage = world
                .get_resource::<GravityInversionLedger>()
                .map_or(0.0, |l| l.total_fall_damage);
            let mut lines = format!(
                "Generators: {gens} (fields live {live})\nPops inverted: {inverted}, falling: {falling}\nFalls so far: {falls} ({damage:.0} total fall damage)"
            );
            let mut query = world.query::<&GravityInversionGenerator>();
            for gen in query.iter(world) {
                lines.push_str(&format!(
                    "\n  radius {} tiles, enabled {}, field {}",
                    gen.radius,
                    gen.enabled,
                    if gen.field_active { "live" } else { "dark" }
                ));
            }
            lines.push_str(&format!(
                "\nA powered generator flips pops within its radius to the cavern ceiling {DEFAULT_CEILING_Z} levels up, where they can work ceiling seams. Lose the field — power cut, grid failure, walking out — and they drop: {FALL_DAMAGE_PER_LEVEL:.0} damage per level. Debug: `gravity plant`, `gravity cut`, `gravity restore`."
            ));
            print_dashboard_panel(
                "GRAVITY INVERSION MINING",
                &lines,
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// `stareater` — status panel. `stareater arrive` — the Star-Eater
/// enters the system: the Long Dark begins next tick.
/// `stareater depart` — it leaves: the Dark ends and Dark Motes
/// drift down. `stareater burn [n]` — burn n stockpiled motes for
/// heat. `stareater give [n]` — debug: add n motes to the stockpile.
/// `neural` - status panel for the gel-lined buildings.
/// `neural haunt` - debug: set a building imprint to -60.
/// `neural bless` - debug: set a building imprint to +60.
/// `neural scrub` - order a paid scrub of the worst-imprinted
/// building (25 credits, next tick). `neural use` - debug: the
/// first pop uses the first gel-lined building once, next tick.
fn handle_neural_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::neural_architecture::{
        debug_set_imprint, neural_counts, trigger_scrub, trigger_use, NeuralArchitecture,
        NeuralArchitectureState, SCRUB_COST_CREDITS,
    };
    match parts.get(1).copied() {
        Some("haunt") => match debug_set_imprint(world, -60.0) {
            Some(_) => println!(
                "The gel in one advanced building curdles with remembered misery (imprint -60). Run `tick`, then check `neural`."
            ),
            None => println!("No buildings exist to haunt yet."),
        },
        Some("bless") => match debug_set_imprint(world, 60.0) {
            Some(_) => println!(
                "The gel in one advanced building hums with remembered mastery (imprint +60). Run `tick`, then check `neural`."
            ),
            None => println!("No buildings exist to bless yet."),
        },
        Some("scrub") => {
            let mut query = world.query::<(bevy_ecs::entity::Entity, &NeuralArchitecture)>();
            let worst = query
                .iter(world)
                .filter(|(_, a)| a.imprint != 0.0)
                .min_by(|(_, a), (_, b)| a.imprint.partial_cmp(&b.imprint).unwrap())
                .map(|(e, a)| (e, a.imprint));
            match worst {
                Some((building, imprint)) => {
                    trigger_scrub(world, building);
                    println!(
                        "Scrub order lodged for the building with imprint {imprint:+.0} - {SCRUB_COST_CREDITS:.0} credits, next tick (funds permitting)."
                    );
                }
                None => println!("No imprinted building to scrub."),
            }
        }
        Some("use") => {
            let building = {
                let mut query = world.query::<(bevy_ecs::entity::Entity, &NeuralArchitecture)>();
                query.iter(world).next().map(|(e, _)| e)
            };
            let pop = {
                let mut query =
                    world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::query::With<scale::layer1::pop::Pop>>();
                query.iter(world).next()
            };
            match (building, pop) {
                (Some(b), Some(p)) => {
                    trigger_use(world, b, p);
                    println!("A pop uses a gel-lined building. Run `tick` - the gel remembers.");
                }
                _ => println!("Need at least one gel-lined building and one pop."),
            }
        }
        _ => {
            let (tracked, optimized, haunted, worst, best, uses, scrubs) = neural_counts(world);
            let (cross_n, cross_b) = world
                .get_resource::<NeuralArchitectureState>()
                .map_or((0, 0), |s| (s.notorious_crossings, s.beloved_crossings));
            let lines = format!(
                "Gel-lined buildings: {tracked} ({optimized} optimized, {haunted} haunted)\nImprint range: worst {worst:+.0}, best {best:+.0} (rails -100..+100)\nLifetime uses: {uses}; scrubs completed: {scrubs}\nChronicle crossings: {cross_n} notorious, {cross_b} beloved\n\nAdvanced buildings are lined with semi-organic neural gel. Skilled, long-tenured workers leave a positive imprint and the gel speeds later users; stressed workers leave a negative imprint and a haunted building (below -10) stresses everyone who uses it. Idle gel fades back to neutral. A scrub crew can flush a building gel clean for {SCRUB_COST_CREDITS:.0} credits. Debug: `neural haunt`, `neural bless`, `neural use`, `neural scrub`."
            );
            print_dashboard_panel(
                "NEURAL ARCHITECTURE",
                &lines,
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_decay_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::megastructure_decay::{
        decay_counts, force_worst_decay, spawn_megastructure, trigger_maintenance,
        MegastructureDecay, DEFAULT_MAINTENANCE_AMOUNT,
    };
    match parts.get(1).copied() {
        Some("spawn") => {
            let completion: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(100.0);
            let entity = spawn_megastructure(world, completion);
            println!(
                "Megastructure {entity:?} raised at {completion:.0}% completion with a fresh frame. It will rot {0:.1} decay per tick at full completion — run `tick` and watch STATS megadecay=, or `decay` for the panel.",
                scale::layer2::megastructure_decay::DECAY_PER_TICK
            );
        }
        Some("force") => {
            let value: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(90.0);
            let entity = force_worst_decay(world, value);
            println!(
                "Megastructure {entity:?} forced to {value:.0}% decay. Run `tick` — degraded frames shed debris, and at 100% the structure fails into the deorbit pipeline."
            );
        }
        Some("maintain") => {
            let amount: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(DEFAULT_MAINTENANCE_AMOUNT);
            // Service the most-decayed living structure.
            let target = {
                let mut query = world.query::<(bevy_ecs::entity::Entity, &MegastructureDecay)>();
                query
                    .iter(world)
                    .filter(|(_, d)| !d.failed)
                    .max_by(|a, b| {
                        a.1.decay
                            .partial_cmp(&b.1.decay)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(e, _)| e)
            };
            match target {
                Some(entity) => {
                    trigger_maintenance(world, entity, amount);
                    println!(
                        "Maintenance crews dispatched to megastructure {entity:?}: {amount:.0} decay will be repaired next tick."
                    );
                }
                None => println!("No living megastructure to maintain. Spawn one with `decay spawn`."),
            }
        }
        Some("stability") => {
            let value: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.1);
            scale::layer1::hazards::megastructure_decay::set_ruins_stability(world, value);
            println!(
                "The ancient ruins overhead are now at stability {value:.2}. Decay events roll every tick at chance {:.3} — run `tick` and watch STATS ruins= / the chronicle.",
                scale::layer1::hazards::megastructure_decay::event_chance(value)
            );
        }
        Some("collapse") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(25);
            let damage: f32 = parts
                .get(4)
                .and_then(|s| s.parse().ok())
                .unwrap_or(100.0);
            scale::layer1::hazards::megastructure_decay::trigger_decay_collapse(
                world,
                scale::layer1::map::GridPosition { x, y },
                damage,
            );
            println!(
                "A section of the ruins gives way over ({x}, {y}) — {damage:.0} damage inbound. Run `tick` to resolve the fall (damage >= 100 buries the tile in rubble)."
            );
        }
        _ => {
            let (count, failed, worst, mean_factor, shed, failures, repairs) = decay_counts(world);
            let debris = world
                .get_resource::<scale::layer2::debris::OrbitalDebris>()
                .map_or(0.0, |d| d.0);
            let lines = format!(
                "Megastructures tracked: {count} ({failed} failed)\nWorst decay: {worst:.0}%  Mean output factor: {mean_factor:.2}\nDebris shed: {shed:.3} (orbital debris now {debris:.3})\nFailures: {failures}  Maintenance repairs: {repairs}\n\nCompleted megastructures rot every tick: output steps down at 25/50/75% decay, degraded frames shed orbital debris, and at 100% a structure fails into the Spec 277 deorbit pipeline (tether arrays can catch its mass). Maintenance is the counterplay. Debug: `decay spawn [completion]`, `decay force [0-100]`, `decay maintain [amount]`."
            );
            print_dashboard_panel(
                "STELLAR MEGASTRUCTURE DECAY",
                &lines,
                Some(comfy_table::Color::Magenta),
                Some(comfy_table::Attribute::Bold),
            );
            let (rstab, rfired, _rdmg, rrubbled) =
                scale::layer1::hazards::megastructure_decay::ruins_counts(world);
            println!(
                "Ruins overhead (spec 372): stability {rstab:.2}, {rfired} decay event(s) fired, {rrubbled} tile(s) rubbled. Debug: `decay stability [0-1]`, `decay collapse [x] [y] [damage]`."
            );
        }
    }
}


fn handle_nomad_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::entities::nomad_fleet::{
        nomad_counts, spawn_nomad_fleet, trigger_nomad_arrival, NomadArrivalState, SystemPosition,
    };
    match parts.get(1).copied() {
        Some("arrive") => {
            trigger_nomad_arrival(world);
            println!(
                "A city that never stops moving is entering the system. Run `tick` — the Void Nomad Fleet will spawn, open its market, and steer for the asteroid belt."
            );
        }
        Some("spawn") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            let entity = spawn_nomad_fleet(world, SystemPosition { x, y });
            println!(
                "Nomad fleet {entity:?} is in the system at ({x}, {y}), market open, ancient guns warm. Run `tick` and watch STATS nomad= — or `nomad` for the panel."
            );
        }
        _ => {
            let (fleets, arrivals, metal, volatiles, markets) = nomad_counts(world);
            let chance = world
                .get_resource::<NomadArrivalState>()
                .map_or(0.0, |s| s.chance_per_tick);
            let lines = format!(
                "Nomad fleets in system: {fleets}\nArrivals: {arrivals} (per-tick chance {chance:.2})\nStrip-mined: {metal:.0} metal, {volatiles:.0} volatiles\nTemporary markets opened: {markets}\n\nThe Void Nomad Fleet wanders the system map steering for asteroid belts, strip-mining every node it overlaps. Its market is open while it passes — but shoot at it and its ancient escort answers overwhelmingly. Debug: `nomad arrive`, `nomad spawn [x] [y]`."
            );
            print_dashboard_panel(
                "THE VOID NOMAD FLEET",
                &lines,
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 397: `nomadic` panel; `nomadic arrive` spawns an ark fleet
/// on the spot (the live director schedules its own at tick 5000);
/// `nomadic belt [amount]` lays down a real asteroid belt (SystemBody
/// + AsteroidBelt + paired MiningTarget); `nomadic bribe [resource]
/// [amount]` offers colony goods so the fleet leaves the belt alone.
fn handle_nomadic_command(world: &mut World, parts: &[&str]) {
    use scale::layer3::nomadic_fleets::{
        belt_remaining, nomadic_rows, nomadic_stats_label, spawn_asteroid_belt,
        spawn_nomadic_fleet, NomadicLedger,
    };
    match parts.get(1).copied() {
        Some("arrive") => {
            world.init_resource::<NomadicLedger>();
            let entity = spawn_nomadic_fleet(world);
            print_dashboard_panel(
                "NOMADIC FLEET",
                &format!(
                    "Nomadic ark fleet {entity:?} has entered the system, market open. It will trade briefly, then strip-mine the belt — `nomadic belt` to lay one down, `nomadic bribe metal 10` to buy it off, or watch STATS nomadic=."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("belt") => {
            let amount: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(500.0);
            let entity = spawn_asteroid_belt(world, amount);
            print_dashboard_panel(
                "NOMADIC FLEET",
                &format!(
                    "Asteroid belt {entity:?} laid down with {amount:.0} stock (AsteroidBelt + paired MiningTarget). Nomadic fleets will mine this — permanently. STATS nomadic= tracks what is left."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("bribe") => {
            handle_nomadic_bribe(world, parts);
        }
        _ => {
            world.init_resource::<NomadicLedger>();
            let rows = nomadic_rows(world);
            let mut lines: Vec<String> = Vec::new();
            if rows.is_empty() {
                lines.push(
                    "No nomadic fleets in the system — the scheduled arrival is at tick 5000, or force one with `nomadic arrive`."
                        .to_string(),
                );
            }
            for (i, (entity, fleet)) in rows.iter().enumerate() {
                lines.push(format!(
                    "#{} {entity:?}: {:?} — mining_rate {:.0}, patience {}",
                    i + 1,
                    fleet.state,
                    fleet.mining_rate,
                    fleet.patience,
                ));
            }
            let ledger = *world.resource::<NomadicLedger>();
            lines.push(format!(
                "Belt remaining: {:.0}\nLedger: arrivals={} mined={:.0} departures={} bribes_accepted={} bribes_paid={:.0}",
                belt_remaining(world),
                ledger.arrivals,
                ledger.total_mined,
                ledger.departures,
                ledger.bribes_accepted,
                ledger.bribes_paid,
            ));
            lines.push(format!(
                "STATS nomadic={} (fleets/belt/mined).",
                nomadic_stats_label(world)
            ));
            lines.push(
                "Ignored fleets strip-mine the belt for good. Buy one off with `nomadic bribe [resource] [amount]` (minimum 10, from the real colony ledger) — or let it eat rock. Its trade market rides the fleet and its escort guns are ancient and overwhelming."
                    .to_string(),
            );
            print_dashboard_panel(
                "NOMADIC FLEETS",
                &lines.join("\n"),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 397 §5: `nomadic bribe [resource] [amount]` — offer goods
/// from the real colony ledger to the first present fleet.
fn handle_nomadic_bribe(world: &mut World, parts: &[&str]) {
    use scale::layer1::resources::ColonyResources;
    use scale::layer3::diplomacy::trade_contracts::parse_contract_resource;
    use scale::layer3::nomadic_fleets::{
        nomadic_rows, offer_nomadic_bribe_system, FleetState, NomadicLedger,
        OfferNomadicBribeEvent,
    };
    world.init_resource::<ColonyResources>();
    world.init_resource::<NomadicLedger>();
    world.init_resource::<scale::layer3::diplomacy::system_sovereignty::FactionRelations>();
    world.init_resource::<bevy_ecs::event::Events<OfferNomadicBribeEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer1::chronicle::AddChronicleEvent>>();
    let resource = parts
        .get(2)
        .and_then(|s| parse_contract_resource(s))
        .unwrap_or(scale::layer1::resources::ResourceType::Metal);
    if parts.get(2).is_some_and(|s| parse_contract_resource(s).is_none()) {
        print_dashboard_panel(
            "NOMADIC FLEET",
            &format!(
                "Unknown resource '{}'. Kinds: food, wood, stone, ore, metal, planks, blocks, tools, scrap, fuel, rations, alcohol.",
                parts[2]
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let amount: f32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let target = nomadic_rows(world)
        .into_iter()
        .find(|(_, fleet)| fleet.state != FleetState::Departing);
    let Some((entity, _)) = target else {
        print_dashboard_panel(
            "NOMADIC FLEET",
            "No nomadic fleet to bribe — `nomadic arrive` first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    world.send_event(OfferNomadicBribeEvent {
        fleet: entity,
        resource,
        amount,
    });
    let mut schedule = bevy_ecs::schedule::Schedule::default();
    schedule.add_systems(offer_nomadic_bribe_system);
    schedule.run(world);
    let after = world
        .get::<scale::layer3::nomadic_fleets::NomadicFleet>(entity)
        .copied();
    let msg = match after {
        Some(fleet) if fleet.state == FleetState::Departing => format!(
            "Bribe accepted: {amount:.0} {resource:?} handed over — fleet {entity:?} is departing and the belt is safe. Watch STATS nomadic=."
        ),
        _ => format!(
            "Bribe refused for fleet {entity:?} — offers need at least {:.0} of a stocked resource. Stock it with `give` first.",
            scale::layer3::nomadic_fleets::BRIBE_MIN_AMOUNT,
        ),
    };
    print_dashboard_panel(
        "NOMADIC FLEET",
        &msg,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 399 Prison Labor: `penal` panel plus debug subcommands —
/// `penal detain` (detain the first free pop into a penal zone),
/// `penal zone <x> <y>` (designate a 3x3 penal zone), and
/// `penal risk <amount>` (set every penal laborer revolt risk).
fn handle_penal_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::law::penal::{
        designate_penal_zone, detain_first_pop_in_penal_zone, force_revolt_risk, penal_panel_lines,
    };
    match parts.get(1).copied() {
        Some("detain") => match detain_first_pop_in_penal_zone(world) {
            Some((entity, name)) => {
                print_dashboard_panel(
                    "PRISON LABOR",
                    &format!(
                        "{name} (id {}) has been detained and moved onto a penal tile. Run `tick` — the penal assignment lands, work speed rises, and revolt risk starts accruing. Watch STATS penal= — or `penal` for the roster.",
                        entity.index()
                    ),
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            None => {
                print_dashboard_panel(
                    "PRISON LABOR",
                    "No free pop to detain.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        },
        Some("zone") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            let tiles = designate_penal_zone(world, x, y);
            print_dashboard_panel(
                "PRISON LABOR",
                &format!(
                    "Designated a penal zone ({tiles} tiles) centred on ({x}, {y}). Inmates standing in it pick up penal labor on the next tick."
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("risk") => {
            let amount: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(99.0);
            let set = force_revolt_risk(world, amount);
            print_dashboard_panel(
                "PRISON LABOR",
                &format!(
                    "Set revolt risk to {amount:.0} on {set} penal laborer(s). Run `tick` — anyone at or over their threshold revolts. Watch STATS penal= and the chronicle."
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            let lines = penal_panel_lines(world);
            print_dashboard_panel(
                "PRISON LABOR",
                &lines.join("\n"),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 399 Prison Labor: `revolt` — push every penal laborer over
/// the revolt threshold so the next tick breaks them out.
fn handle_revolt_command(world: &mut World, _parts: &[&str]) {
    use scale::layer1::law::penal::force_revolt_risk;
    let set = force_revolt_risk(world, 1000.0);
    if set == 0 {
        print_dashboard_panel(
            "PRISON REVOLT",
            "No penal laborers to revolt — `penal detain` first, then `tick` once so the assignment lands.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "PRISON REVOLT",
            &format!(
                "{set} penal laborer(s) are at the breaking point. Run `tick` — they revolt, break out, and turn hostile (Rioter + Wanted; wardens can re-arrest them). Watch STATS penal= and the chronicle."
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Spec 398 Planetary Migrations: `migration` panel plus the
/// debug/choice subcommands — `migration spawn` (force a herd
/// now instead of waiting for the seasonal cycle), `migration
/// convoy [x] [y]` (park a real traffic fleet on the map),
/// `migration reroute` / `migration resume` (§5 traffic policy),
/// and `migration cull` (§5 cull, with its diplomacy cost).
fn handle_migration_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::entities::nomad_fleet::SystemPosition;
    use scale::layer2::migrations::{
        cull_herd_system, migration_rows, migration_stats_label, spawn_migration_convoy,
        spawn_migration_herd, CullHerdEvent, MigrationLedger, MigrationPolicy, TrafficPolicy,
        CONSERVATIONIST_FACTION_ID,
    };
    match parts.get(1).copied() {
        Some("spawn") => {
            world.init_resource::<MigrationLedger>();
            world.init_resource::<scale::layer2::migrations::MigrationDirector>();
            let entities = spawn_migration_herd(world, 0);
            print_dashboard_panel(
                "PLANETARY MIGRATION",
                &format!(
                    "A great herd of {} vast drifting creatures has entered the system at the west edge, crossing toward its graze target. Park traffic in its path with `migration convoy`, reroute with `migration reroute`, or cull with `migration cull`. Watch STATS migrations=.",
                    entities.len()
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("convoy") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            let entity = spawn_migration_convoy(world, SystemPosition { x, y });
            print_dashboard_panel(
                "PLANETARY MIGRATION",
                &format!(
                    "Traffic fleet {entity:?} is holding the lane at ({x}, {y}) with 100 hull. If the herd crosses this tile it will take collision damage (once per crossing) — run `tick` and watch its hull via `migration` after an impact, or STATS migrations=."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("reroute") => {
            world.init_resource::<MigrationPolicy>();
            world.resource_mut::<MigrationPolicy>().traffic = TrafficPolicy::Rerouted;
            print_dashboard_panel(
                "PLANETARY MIGRATION",
                "Traffic is REROUTED around the herd: no collision damage while the policy holds, but every tick with a herd in the system is charged as reroute inefficiency (see the `migration` panel). `migration resume` restores normal lanes.",
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("resume") => {
            world.init_resource::<MigrationPolicy>();
            world.resource_mut::<MigrationPolicy>().traffic = TrafficPolicy::Normal;
            print_dashboard_panel(
                "PLANETARY MIGRATION",
                "Traffic policy is back to NORMAL lanes: fleets in the herd's path will take collision damage again.",
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("cull") => {
            world.init_resource::<MigrationLedger>();
            world.init_resource::<scale::layer2::migrations::MigrationDirector>();
            world.init_resource::<scale::layer3::diplomacy::system_sovereignty::FactionRelations>();
            world.init_resource::<bevy_ecs::event::Events<CullHerdEvent>>();
            world.init_resource::<bevy_ecs::event::Events<scale::layer1::chronicle::AddChronicleEvent>>();
            let before = migration_rows(world).len();
            if before == 0 {
                print_dashboard_panel(
                    "PLANETARY MIGRATION",
                    "No herd to cull — `migration spawn` first.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            }
            world.send_event(CullHerdEvent);
            let mut schedule = bevy_ecs::schedule::Schedule::default();
            schedule.add_systems(cull_herd_system);
            schedule.run(world);
            let relations = world
                .resource::<scale::layer3::diplomacy::system_sovereignty::FactionRelations>()
                .scores
                .get(&CONSERVATIONIST_FACTION_ID)
                .copied()
                .unwrap_or(0);
            print_dashboard_panel(
                "PLANETARY MIGRATION",
                &format!(
                    "The herd has been culled ({before} creatures). The lanes are clear — and xeno-conservationist relations now stand at {relations}. Watch STATS migrations=."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            world.init_resource::<MigrationLedger>();
            world.init_resource::<MigrationPolicy>();
            let rows = migration_rows(world);
            let mut lines: Vec<String> = Vec::new();
            if rows.is_empty() {
                lines.push(
                    "No herd in the system — migrations return on a slow seasonal cycle (every 2000 ticks), or force one with `migration spawn`."
                        .to_string(),
                );
            }
            for (i, (entity, whale, pos, route)) in rows.iter().enumerate() {
                lines.push(format!(
                    "#{} {entity:?}: mass {:.0}, hostility {:.1} at ({}, {}), phase {:?}, target ({}, {}), exit ({}, {})",
                    i + 1,
                    whale.mass,
                    whale.hostility,
                    pos.x,
                    pos.y,
                    route.phase,
                    route.target.x,
                    route.target.y,
                    route.exit.x,
                    route.exit.y,
                ));
            }
            // Live traffic census: convoy fleets and their hull.
            let mut fleets: Vec<String> = Vec::new();
            {
                let mut query = world.query::<(
                    bevy_ecs::entity::Entity,
                    &scale::layer2::fleet::FleetHealth,
                    &SystemPosition,
                )>();
                for (entity, health, pos) in query.iter(world) {
                    fleets.push(format!(
                        "{entity:?} hull {:.0}/{:.0} at ({}, {})",
                        health.current, health.max, pos.x, pos.y
                    ));
                }
            }
            if !fleets.is_empty() {
                lines.push(format!("Traffic fleets: {}", fleets.join("; ")));
            }
            let ledger = *world.resource::<MigrationLedger>();
            let policy = world.resource::<MigrationPolicy>().traffic;
            lines.push(format!(
                "Policy: {policy:?}\nLedger: herds={} spawned={} departures={} collisions={} disruptions={} damage={:.0} culls={} culled={} reroute_ticks={} avoidances={}",
                ledger.herds,
                ledger.spawned,
                ledger.departures,
                ledger.collisions,
                ledger.disruptions,
                ledger.damage_dealt,
                ledger.culls,
                ledger.culled,
                ledger.reroute_ticks,
                ledger.rerouted_avoidances,
            ));
            lines.push(format!(
                "STATS migrations={} (herd/hits/dmg).",
                migration_stats_label(world)
            ));
            lines.push(
                "The herd is not hostile and will not turn: reroute traffic (`migration reroute`, safe but inefficient) or cull it (`migration cull`, clear lanes at a diplomacy cost with the xeno-conservationists)."
                    .to_string(),
            );
            print_dashboard_panel(
                "PLANETARY MIGRATIONS",
                &lines.join("\n"),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_fossil_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::fossilized_fleet::{
        fossil_counts, spawn_fossil_node, trigger_ghost_drones, trigger_mining_complete,
        FossilizedFleetState, WAKE_THRESHOLD,
    };
    match parts.get(1).copied() {
        Some("node") => {
            let amount: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(100.0);
            let entity = spawn_fossil_node(world, amount);
            println!(
                "Fossil node {entity:?} charted in the belt with {amount:.0} units of pristine ancient tech. Strip-mine it with a fleet — every {WAKE_THRESHOLD} ticks of digging wakes a ghost drone."
            );
        }
        Some("wake") => {
            let count: u32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            trigger_ghost_drones(world, count);
            println!(
                "Something stirs in the wreckage. Run `tick` — {count} ghost drone(s) will drop on the colony."
            );
        }
        Some("complete") => {
            let amount: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(5.0);
            trigger_mining_complete(world, amount);
            println!(
                "Mining completion lodged: {amount:.0} ancient tech will be certified into the stockpile next tick."
            );
        }
        _ => {
            let (nodes, drones, woken, dropped, stockpiled, granted) = fossil_counts(world);
            let ticks = world
                .get_resource::<FossilizedFleetState>()
                .map_or(0, |s| s.disturbance_ticks);
            let lines = format!(
                "Fossil nodes charted: {nodes}\nGhost drones: {drones} live on the surface, {woken} woken, {dropped} dropped\nDisturbance: {ticks} ticks of fossil digging observed (one drone wakes per {WAKE_THRESHOLD} ticks on a node)\nAncient tech: {stockpiled:.0} stockpiled, {granted:.0} certified by completions\n\nThe belt is a fossilized battlefield. Fleets strip-mining its nodes recover pristine ancient tech, but the digging disturbs dormant ghost drones, which drop to the surface as live hostiles. Debug: `fossil node [amount]`, `fossil wake [n]`, `fossil complete [amount]`."
            );
            print_dashboard_panel(
                "THE FOSSILIZED FLEET",
                &lines,
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_stareater_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::resources::ResourceType;
    use scale::layer1::tech::star_eater::{
        stareater_counts, trigger_arrival, trigger_burn, trigger_departure, StarEaterState,
        HEAT_PER_MOTE, LONG_DARK_TICKS, MOTES_PER_DEPARTURE,
    };
    match parts.get(1).copied() {
        Some("arrive") => {
            trigger_arrival(world);
            println!(
                "Something vast is crossing the sun. Run `tick` — the light is already thinning. The Long Dark lasts up to {LONG_DARK_TICKS} ticks unless it departs."
            );
        }
        Some("depart") => {
            trigger_departure(world);
            println!(
                "The Star-Eater is leaving. Run `tick` — its wake will shed {MOTES_PER_DEPARTURE} dark motes across the map. Haul them, then `stareater burn`."
            );
        }
        Some("burn") => {
            let amount: u32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            trigger_burn(world, amount);
            println!(
                "Burn order lodged for {amount} dark mote(s) — {:.0} degrees of heat each, colony-wide, next tick (stock permitting).",
                HEAT_PER_MOTE
            );
        }
        Some("give") => {
            let amount: f32 = parts
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(5.0);
            world.init_resource::<scale::layer1::resources::ColonyResources>();
            world
                .resource_mut::<scale::layer1::resources::ColonyResources>()
                .add_resource(&ResourceType::DarkMote, amount);
            println!("Lodged {amount:.0} dark mote(s) in the colony stockpile (debug).");
        }
        _ => {
            let (active, remaining, ground, stockpiled, burned) = stareater_counts(world);
            let (arrivals, departures, shed, heat) = world
                .get_resource::<StarEaterState>()
                .map_or((0, 0, 0, 0.0), |s| {
                    (s.arrivals, s.departures, s.motes_shed, s.heat_released)
                });
            let avg = world
                .get_resource::<scale::layer1::temperature::TemperatureGrid>()
                .map_or(0.0, scale::layer1::tech::star_eater::average_temp);
            let lines = format!(
                "Long Dark: {} ({} ticks remaining)\nAverage temperature: {avg:.1}C\nPassages: {arrivals} arrival(s), {departures} departure(s)\nDark motes: {ground} on the ground, {stockpiled:.0} stockpiled, {shed} shed in total\nBurned so far: {burned} ({heat:.0} total heat released)\n\nWhen the Star-Eater arrives, its wake siphons the sun: every tile plunges and the ambient pins deep below freezing until it departs or the passage timer runs out. Its departure sheds dark motes — volatile, energy-dense specks that haul like any other resource. Burn them from the stockpile for colony-wide heat. Debug: `stareater arrive`, `stareater depart`, `stareater burn [n]`, `stareater give [n]`.",
                if active { "ACTIVE" } else { "clear skies" },
                remaining,
            );
            print_dashboard_panel(
                "THE STAR-EATER'S WAKE",
                &lines,
                Some(comfy_table::Color::DarkGrey),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_spite_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::architectural_spite::{
        demolish_spite_wall, sabotage_amenity, spite_status_label, try_build_spite_wall,
        SpiteWall,
    };

    // First two living pops, in spawn order (debug pair).
    let pair = {
        let mut query = world.query_filtered::<
            bevy_ecs::prelude::Entity,
            bevy_ecs::prelude::With<scale::layer1::pop::Pop>,
        >();
        let pops: Vec<_> = query.iter(world).collect();
        if pops.len() >= 2 {
            Some((pops[0], pops[1]))
        } else {
            None
        }
    };

    match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("build") => {
            // Try every ordered pair until one can actually place a
            // wall — the first pops in spawn order are dormant origin
            // pops whose standing tiles are poor anchors.
            let all_pops = {
                let mut query = world.query_filtered::<
                    bevy_ecs::prelude::Entity,
                    bevy_ecs::prelude::With<scale::layer1::pop::Pop>,
                >();
                query.iter(world).collect::<Vec<_>>()
            };
            let pair = 'search: {
                for &b in &all_pops {
                    for &r in &all_pops {
                        if b == r {
                            continue;
                        }
                        if world
                            .get::<scale::layer1::social::Relationships>(b)
                            .is_none()
                        {
                            world
                                .entity_mut(b)
                                .insert(scale::layer1::social::Relationships::default());
                        }
                        world
                            .get_mut::<scale::layer1::social::Relationships>(b)
                            .unwrap()
                            .set_affinity(r, -90.0);
                        if try_build_spite_wall(world, b, r).is_some() {
                            break 'search Some((b, r));
                        }
                    }
                }
                None
            };
            if pair.is_some() {
                print_dashboard_panel(
                    "ARCHITECTURAL SPITE",
                    "A spite wall goes up — right by a rival's door. It costs the colony nothing but goodwill. (See STATS spite= count.)",
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            } else {
                print_dashboard_panel(
                    "ARCHITECTURAL SPITE",
                    "Need at least two pops for a rivalry.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        Some("sabotage") => {
            let tavern = {
                let mut query =
                    world.query::<(bevy_ecs::prelude::Entity, &scale::layer1::building::Building)>();
                let mut found = None;
                let mut fallback = None;
                let mut any_building = None;
                for (entity, building) in query.iter(world) {
                    if any_building.is_none() {
                        any_building = Some(entity);
                    }
                    if building.building_type
                        == scale::layer1::building::BuildingType::Tavern
                    {
                        found = Some(entity);
                        break;
                    }
                    if fallback.is_none()
                        && matches!(
                            building.building_type,
                            scale::layer1::building::BuildingType::Library
                                | scale::layer1::building::BuildingType::Well
                                | scale::layer1::building::BuildingType::Hospital
                        )
                    {
                        fallback = Some(entity);
                    }
                }
                // Debug fallback chain: Tavern, then a named amenity,
                // then any building (the classic start has no Tavern).
                found.or(fallback).or(any_building)
            };
            match (pair, tavern) {
                (Some((builder, rival)), Some(tavern)) => {
                    let ok = sabotage_amenity(world, builder, rival, tavern);
                    print_dashboard_panel(
                        "ARCHITECTURAL SPITE",
                        if ok {
                            "The Tavern is jammed against one specific rival. Petty, targeted, effective."
                        } else {
                            "That amenity is already sabotaged."
                        },
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
                _ => {
                    print_dashboard_panel(
                        "ARCHITECTURAL SPITE",
                        "Need two pops and an amenity building (Tavern/Library/Well/Hospital) to sabotage.",
                        Some(comfy_table::Color::Red),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
            }
        }
        Some("demolish") => {
            let wall = {
                let mut query =
                    world.query_filtered::<bevy_ecs::prelude::Entity, bevy_ecs::prelude::With<SpiteWall>>();
                query.iter(world).next()
            };
            match wall {
                Some(wall) => {
                    demolish_spite_wall(world, wall);
                    print_dashboard_panel(
                        "ARCHITECTURAL SPITE",
                        "The spite wall is torn down. Its builder has noticed. Its builder is furious.",
                        Some(comfy_table::Color::Cyan),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
                None => {
                    print_dashboard_panel(
                        "ARCHITECTURAL SPITE",
                        "No standing spite wall to demolish.",
                        Some(comfy_table::Color::Red),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
            }
        }
        _ => {
            let label = spite_status_label(world);
            print_dashboard_panel(
                "ARCHITECTURAL SPITE",
                &format!(
                    "Spite status: {label}\nDeeply rivalrous pops (affinity <= -50) raise junk walls by a rival's door; walls block pathfinding but never seal a home or the Command Center. Debug: `spite build`, `spite sabotage`, `spite demolish`."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Spec 411: `bot [n]` constructs dormant bots; `glitch [gain]` jolts
/// every dormant bot with sentience; `bots` shows the census;
/// `stance [embrace|suppress]` reads or sets the colony policy.

/// Spec 412: `fluid <water|magma> <x> <y> <vol>` pours fluid onto a
/// tile; `fluids` shows the census; `floodgate <x> <y> [open|shut]`
/// places or toggles a gate; `pump <x> <y> <tx> <ty>` installs a
/// powered pump; `aquifer <x> <y>` registers a buried aquifer and
/// `puncture <x> <y>` bursts it.
fn handle_fluid_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::fluid_sim::{FluidGrid, FluidType};
    if world.get_resource::<FluidGrid>().is_none() {
        world.insert_resource(FluidGrid::default());
    }
    let kind = match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("magma") => FluidType::Magma,
        _ => FluidType::Water,
    };
    let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(25);
    let volume: f32 = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let added = world.resource_mut::<FluidGrid>().add_fluid(x, y, volume, kind);
    print_dashboard_panel(
        "FLUID SIMULATION",
        &format!(
            "Poured {added:.1} of {} onto ({x}, {y}). Run `tick 10` and watch it seek its level with `fluids`.\n unlike soil hydration, this volume is conserved: it only moves.",
            kind.name()
        ),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_fluids(world: &mut World) {
    use scale::layer1::fluid_sim::{fluid_stats_label, FluidGrid, FluidType};
    let label = fluid_stats_label(world);
    let mut lines = format!("Census: {label}");
    if let Some(grid) = world.get_resource::<FluidGrid>() {
        lines.push_str(&format!(
            "\nTotal water: {:.1}  Total magma: {:.1}  Total volume: {:.1}",
            grid.total_of(FluidType::Water),
            grid.total_of(FluidType::Magma),
            grid.total_volume()
        ));
        if let Some((pos, fluid)) = grid.deepest() {
            lines.push_str(&format!(
                "\nDeepest pool: {:.1} of {} at ({}, {})",
                fluid.volume,
                fluid.fluid_type.name(),
                pos.x,
                pos.y
            ));
        }
    }
    print_dashboard_panel(
        "FLUID SIMULATION",
        &lines,
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_floodgate_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::fluid_sim::Floodgate;
    use scale::layer1::map::GridPosition;
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let open = matches!(parts.get(3), Some(s) if s.eq_ignore_ascii_case("open"));
    let existing: Option<bevy_ecs::entity::Entity> = {
        let mut q = world.query::<(bevy_ecs::entity::Entity, &GridPosition, &Floodgate)>();
        q.iter(world)
            .find(|(_, pos, _)| pos.x == x && pos.y == y)
            .map(|(e, _, _)| e)
    };
    if let Some(entity) = existing {
        if let Some(mut gate) = world.get_mut::<Floodgate>(entity) {
            gate.open = open;
        }
    } else {
        world.spawn((GridPosition { x, y }, Floodgate { open }));
    }
    print_dashboard_panel(
        "FLUID SIMULATION",
        &format!(
            "Floodgate at ({x}, {y}) is now {}. Shut gates dam fluid flow; open gates let it pass.",
            if open { "OPEN" } else { "SHUT" }
        ),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_pump_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::fluid_sim::FluidPump;
    use scale::layer1::map::{GridPosition, TilePos};
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let tx: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(x);
    let ty: i32 = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(y + 3);
    world.spawn((
        GridPosition { x, y },
        FluidPump {
            target: TilePos::new(tx, ty),
            ..Default::default()
        },
        scale::layer1::energy::PowerConsumer {
            demand: 1.0,
            active: true,
        },
    ));
    print_dashboard_panel(
        "FLUID SIMULATION",
        &format!("Powered pump installed at ({x}, {y}), discharging to ({tx}, {ty}). It moves fluid against the gradient while powered."),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_aquifer_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::fluid_sim::AquiferMap;
    world.init_resource::<AquiferMap>();
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    world.resource_mut::<AquiferMap>().tiles.insert((x, y));
    print_dashboard_panel(
        "FLUID SIMULATION",
        &format!("A pressurized aquifer sleeps under ({x}, {y}). `puncture {x} {y}` — or careless digging — will wake it."),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_puncture_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::chronicle::{AddChronicleEvent, EventImportance};
    use scale::layer1::fluid_sim::{puncture_aquifer, AquiferMap, FluidGrid};
    if world.get_resource::<FluidGrid>().is_none() {
        world.insert_resource(FluidGrid::default());
    }
    world.init_resource::<AquiferMap>();
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let burst = world.resource_scope(|world, mut grid: bevy_ecs::world::Mut<FluidGrid>| {
        let mut aquifers = world.resource_mut::<AquiferMap>();
        puncture_aquifer(&mut *grid, &mut aquifers, x, y)
    });
    if burst {
        world.init_resource::<bevy_ecs::event::Events<AddChronicleEvent>>();
        world
            .resource_mut::<bevy_ecs::event::Events<AddChronicleEvent>>()
            .send(AddChronicleEvent {
                text: format!("An aquifer bursts at ({x}, {y}) — water floods the dig before anyone can shout."),
                importance: EventImportance::Major,
            });
    }
    print_dashboard_panel(
        "FLUID SIMULATION",
        &format!(
            "{}",
            if burst {
                format!("The aquifer under ({x}, {y}) BURSTS. Water is pouring in — run `tick 10`, then `fluids`.")
            } else {
                format!("Nothing under ({x}, {y}) but dry rock. Register one first with `aquifer {x} {y}`.")
            }
        ),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_bot_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::machine_awakening::dormant_bot_components;
    let count: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    // Spec 411 bots are constructed *pops*: spawn a full PopBundle at a
    // living colonist's tile (the cryo/migrant landing pattern) so the
    // utility AI's chore wheel actually sees them — a bare Bot entity
    // with no PopAction/GridPosition could never be assigned work, so
    // its hazard refusal could never be observed. Constructed workers
    // start trait-free; awakening grants the first trait (Curious).
    let colony_tile = {
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        q.iter(world).next().copied().unwrap_or(GridPosition { x: 0, y: 0 })
    };
    let mut rng = rand::thread_rng();
    for _ in 0..count {
        let mut bundle = scale::layer1::PopBundle::random(colony_tile.x, colony_tile.y, &mut rng);
        bundle.traits = scale::layer1::traits::Traits::default();
        let entity = world.spawn(bundle).id();
        let (bot, needs, acc, risk) = dormant_bot_components();
        world.entity_mut(entity).insert((bot, needs, acc, risk));
    }
    print_dashboard_panel(
        "MACHINE AWAKENING",
        &format!("{count} constructed worker(s) roll off the line: no needs, no questions, 1.25x efficiency.\nRun `glitch 60` twice (or research tech) and watch `bots` — at 100 sentience a worker wakes up."),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_glitch_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::machine_awakening::{Bot, BotGlitchEvent, SentienceAccumulator};
    let gain: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let targets: Vec<bevy_ecs::entity::Entity> = {
        let mut q = world.query::<(bevy_ecs::entity::Entity, &Bot, &SentienceAccumulator)>();
        q.iter(world).map(|(e, _, _)| e).collect()
    };
    world.init_resource::<bevy_ecs::event::Events<BotGlitchEvent>>();
    for target in &targets {
        world
            .resource_mut::<bevy_ecs::event::Events<BotGlitchEvent>>()
            .send(BotGlitchEvent { target: *target, sentience_gain: gain });
    }
    print_dashboard_panel(
        "MACHINE AWAKENING",
        &format!("A voltage sag ripples through {} constructed worker(s): +{gain:.0} sentience each (plus the tech-derived drift).\nRun `tick 1` and then `bots`.", targets.len()),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 413: `cryo [n]` wakes n suspension arrivals at a living
/// colonist's tile (same landing logic as the beacon migrant bridge):
/// full PopBundles with fresh CryoShock. `cryoshock` shows the census.
fn handle_cryo_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::cryo_shock::CryoShock;

    let count: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(2);

    let colony_tile = {
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        q.iter(world).next().copied().unwrap_or(GridPosition { x: 0, y: 0 })
    };
    let mut rng = rand::thread_rng();
    for _ in 0..count {
        let bundle = scale::layer1::PopBundle::random(colony_tile.x, colony_tile.y, &mut rng);
        world.spawn((bundle, CryoShock::default()));
    }
    // Item 201: this debug arrival wave mirrors the beacon migrant
    // bridge, so it emits the same arrival chronicle line (condition +
    // duration, one line per wave) when the event channel exists —
    // drained into the Chronicle by the simulation schedule next tick.
    if world.contains_resource::<bevy_ecs::event::Events<
        scale::layer1::core::chronicle::AddChronicleEvent,
    >>() {
        world
            .resource_mut::<bevy_ecs::event::Events<
                scale::layer1::core::chronicle::AddChronicleEvent,
            >>()
            .send(scale::layer1::core::chronicle::AddChronicleEvent {
                text: scale::layer1::cryo_shock::cryo_arrival_chronicle_text(count),
                importance: scale::layer1::core::chronicle::EventImportance::Major,
            });
    }
    print_dashboard_panel(
        "CRYO SHOCK",
        &format!(
            "{count} suspension arrival(s) wake at the colony, groggy and half-frozen.\nMovement and work are halved while the shock lasts — triage them as patients at a hospital to recover {}x faster, or wait it out. Run `cryoshock` to watch them thaw.",
            scale::layer1::cryo_shock::CRYO_RECOVERY_DECAY_MULTIPLIER
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_cryo_shock(world: &mut World) {
    use scale::layer1::cryo_shock::{cryo_shock_count, CryoShock};

    let label = cryo_shock_count(world).to_string();
    let mut lines = format!("Census: {label} pop(s) still shaking off cryo shock\n");
    let mut q = world.query::<(Option<&PopName>, &CryoShock)>();
    for (i, (name, shock)) in q.iter(world).enumerate().take(8) {
        let name = name.map_or_else(|| "?".to_string(), |n| n.0.clone());
        lines.push_str(&format!(
            "\n#{i} {name} — {} ticks left, severity {:.2} (speed x{:.2})",
            shock.duration_ticks,
            shock.severity,
            shock.speed_multiplier()
        ));
    }
    print_dashboard_panel(
        "CRYO SHOCK",
        &lines,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_bots(world: &mut World) {
    use scale::layer1::tech::machine_awakening::{
        awakening_stats_label, AwakeningPolicy, AwakeningStance, Bot, BotNeeds, GlobalSentience,
        RebellionRisk, SentienceAccumulator,
    };
    let label = awakening_stats_label(world);
    let global = world.get_resource::<GlobalSentience>().map_or(0.0, |g| g.level);
    let stance = world.get_resource::<AwakeningPolicy>().map_or("embrace", |p| match p.stance {
        AwakeningStance::Embrace => "embrace",
        AwakeningStance::Suppress => "suppress",
    });
    let mut lines = format!("Census: {label}\nGlobal sentience (tech-derived): {global:.0}\nStance: {stance}\n");
    let mut q = world.query::<(bevy_ecs::entity::Entity, &Bot, &SentienceAccumulator, Option<&BotNeeds>, Option<&RebellionRisk>, Option<&scale::layer1::tech::machine_awakening::Awakened>)>();
    for (i, (entity, _, acc, needs, risk, aw)) in q.iter(world).enumerate().take(8) {
        let state = if aw.is_some() { "AWAKENED" } else { "dormant" };
        let needs_on = needs.is_some_and(|n| n.has_comfort_need());
        // Bot-pops carry a PopAction: showing it makes the Spec 411
        // hazard refusal observable (dormant bots take Work/Repair/Tame,
        // awakened bots never do).
        let action = world
            .get::<scale::layer1::utility_types::PopAction>(entity)
            .map_or_else(|| "none".to_string(), |a| format!("{:?}", a.current));
        lines.push_str(&format!("\n#{i} {state} sentience={:.0} needs_active={needs_on} rebellion_risk={:.2} action={action}", acc.0, risk.map_or(0.0, |r| r.0)));
    }
    print_dashboard_panel("MACHINE AWAKENING", &lines, Some(comfy_table::Color::Cyan), Some(comfy_table::Attribute::Bold));
}

fn handle_stance_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::machine_awakening::{AwakeningPolicy, AwakeningStance};
    world.init_resource::<AwakeningPolicy>();
    if let Some(arg) = parts.get(1) {
        let stance = match *arg {
            "suppress" => Some(AwakeningStance::Suppress),
            "embrace" => Some(AwakeningStance::Embrace),
            _ => None,
        };
        if let Some(stance) = stance {
            world.resource_mut::<AwakeningPolicy>().stance = stance;
        }
    }
    let current = match world.resource::<AwakeningPolicy>().stance {
        AwakeningStance::Embrace => "embrace (citizens at 1.0x, risk decays)",
        AwakeningStance::Suppress => "suppress (cheap labor at 1.25x, rebellion risk builds)",
    };
    print_dashboard_panel(
        "MACHINE AWAKENING",
        &format!("Colony stance toward awakened machines: {current}.\nUsage: `stance embrace` or `stance suppress`."),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_subsea(world: &mut World) {
    let (sea, flooded, predators) = scale::layer1::subterranean_sea::subsea_census(world);
    let state = world
        .get_resource::<scale::layer1::subterranean_sea::SubterraneanSeaState>()
        .copied()
        .unwrap_or_default();
    print_dashboard_panel(
        "SUBTERRANEAN SEA",
        &format!(
            "sea_tiles={sea} flooded={flooded} predators={predators} breaches={} floods={} water_pumped={:.1}",
            state.breaches, state.floods, state.water_pumped
        ),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: mine a deep tile and breach the sea (Spec 439).
/// Usage: `breach [x] [y] [mining_level]` — level >= 3 is a safe breach.
fn handle_breach_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer1::subterranean_sea::{BreachSkill, TerrainGridTile};
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let level: u32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    world.spawn((
        TerrainGridTile { depth: 100, mined: true },
        BreachSkill { mining_level: level },
        GridPosition { x, y },
    ));
    print_dashboard_panel(
        "SUBTERRANEAN SEA",
        &format!("Deep mining at ({x}, {y}) by a level-{level} miner. The rock groans..."),
        Some(comfy_table::Color::Blue),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_fools_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ship_of_fools::ShipOfFoolsArrivalEvent;

    let count: u32 = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);

    world.init_resource::<bevy_ecs::event::Events<ShipOfFoolsArrivalEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<ShipOfFoolsArrivalEvent>>()
        .send(ShipOfFoolsArrivalEvent { count });
    print_dashboard_panel(
        "SHIP OF FOOLS",
        &format!(
            "A crippled pleasure-cruiser is inbound with {count} passengers.\nThey have no skills, but they have opinions about the catering."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: a Homeworld courier delivers noble scions (Spec 1208).
fn handle_scion_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::cadet::ScionArrivalEvent;

    let count: u32 = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);

    world.init_resource::<bevy_ecs::event::Events<ScionArrivalEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<ScionArrivalEvent>>()
        .send(ScionArrivalEvent { count });
    print_dashboard_panel(
        "THE CADET BRANCH",
        &format!(
            "A courier from the Homeworld is inbound with {count} noble scions.\nUseless, exquisite, enormously well-funded — keep them alive."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: an exiled royal seeks sanctuary (Spec 423).
fn handle_royal_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::exiled_royals::RoyalArrivalEvent;
    let count: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    world.init_resource::<bevy_ecs::event::Events<RoyalArrivalEvent>>();
    world.resource_mut::<bevy_ecs::event::Events<RoyalArrivalEvent>>().send(RoyalArrivalEvent { count });
    print_dashboard_panel("EXILED ROYALS", &format!("An exiled royal is inbound ({count}). Culture, diplomacy and credits — plus assassins."), Some(comfy_table::Color::Yellow), Some(comfy_table::Attribute::Bold));
}
fn print_royals(world: &mut World) {
    use scale::layer1::social::exiled_royals::{assassin_count, royal_count, AssassinationState, ExileInfluence};
    let royals = royal_count(world);
    let assassins = assassin_count(world);
    let inf = world.get_resource::<ExileInfluence>().copied().unwrap_or_default();
    let st = world.get_resource::<AssassinationState>().map(|s| (s.raids_launched, s.gear_dropped)).unwrap_or((0, 0));
    print_dashboard_panel("EXILED ROYALS", &format!("royals={royals} assassins={assassins} culture={:.1} diplomacy={:.1} raids={} gear={}", inf.culture, inf.diplomacy, st.0, st.1), Some(comfy_table::Color::Yellow), Some(comfy_table::Attribute::Bold));
}

/// Spec 371: `hive` panel, or `hive infect [n]` to seed latent spores.
fn handle_hive_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::hive_contagion::hive_mind::{hive_counts, hive_stats_label, infect_pops, HiveMindState};
    if parts.get(1) == Some(&"infect") {
        let n: usize = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(3);
        let done = infect_pops(world, n);
        print_dashboard_panel(
            "THE HIVE MIND RESURGENCE",
            &format!("A dormant spore wakes in {done} colonist(s).\nLatent infections ripen over time, coordinated pops work faster — until critical mass.\nRun `tick` and watch STATS hive={} — or `hive` for the census.", hive_stats_label(world)),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let (latent, active, critical) = hive_counts(world);
    let (fired, rebellions, sabotage) = world.get_resource::<HiveMindState>()
        .map_or((false, 0, 0), |s| (s.rebellion_fired, s.rebellions, s.sabotage_ticks));
    print_dashboard_panel(
        "THE HIVE MIND RESURGENCE",
        &format!("Latent: {latent}\nActive: {active}\nCritical: {critical}\nCritical mass: 10\nRebellion fired: {fired} (total {rebellions})\nSabotage ticks: {sabotage}\n\nActive and Critical pops carry Hive Coordination (+25% work speed).\nCritical pops quietly sabotage nearby turrets. At 10 Critical, they rise as one."),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 374: `psionics` panel — every awakened psion, their gift
/// level, and the sanity that fuels (and endangers) it.
/// Spec 377: show the Earth seed stock and native-adoption state.
fn print_seeds(world: &mut World) {
    use scale::layer1::agriculture::heirloom::{EarthCrop, HeirloomSeedState, SeedStock};
    let stock = world.get_resource::<SeedStock>().copied().unwrap_or_default();
    let state = world.get_resource::<HeirloomSeedState>().copied().unwrap_or_default();
    let planted = world.query::<&EarthCrop>().iter(world).count();
    print_dashboard_panel(
        "HEIRLOOM SEEDS",
        &format!(
            "Earth seed stock: {} total (wheat {}, potatoes {})
Planted Earth crops: {planted}
Plantings: {}  Harvests: {}  Seeds returned: {}  Disasters: {}
Native Grub-Root adopted: {}",
            stock.total(), stock.wheat, stock.potatoes,
            state.plantings, state.harvests, state.seeds_returned, state.disasters,
            state.native_adopted
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 377 debug: plant one Earth crop.
fn handle_plant_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::agriculture::heirloom::{EarthCrop, PlantCropEvent, SeedKind};
    let kind = parts.get(1).and_then(|s| SeedKind::parse(s)).unwrap_or(SeedKind::Wheat);
    let crop = world.spawn(EarthCrop::new(kind)).id();
    world.init_resource::<bevy_ecs::event::Events<PlantCropEvent>>();
    world.resource_mut::<bevy_ecs::event::Events<PlantCropEvent>>().send(PlantCropEvent { crop });
    print_dashboard_panel("HEIRLOOM SEEDS", &format!("Planting one {kind:?} Earth crop — one seed will be consumed on the next tick."), Some(comfy_table::Color::Green), Some(comfy_table::Attribute::Bold));
}

/// Spec 377 debug: harvest every planted Earth crop.
fn handle_reap_command(world: &mut World) {
    use scale::layer1::agriculture::heirloom::{EarthCrop, HarvestCropEvent};
    let crops: Vec<Entity> = world.query::<(Entity, &EarthCrop)>().iter(world).map(|(e, _)| e).collect();
    let n = crops.len();
    world.init_resource::<bevy_ecs::event::Events<HarvestCropEvent>>();
    for crop in crops {
        world.resource_mut::<bevy_ecs::event::Events<HarvestCropEvent>>().send(HarvestCropEvent { crop });
    }
    print_dashboard_panel("HEIRLOOM SEEDS", &format!("Harvesting {n} planted Earth crops on the next tick — food plus a seeded seed-return roll each."), Some(comfy_table::Color::Green), Some(comfy_table::Attribute::Bold));
}

/// Spec 377 debug: seed disaster.
fn handle_seed_disaster_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::agriculture::heirloom::{DisasterTarget, SeedDisasterEvent, SeedDisasterKind};
    let kind = if parts.get(1).is_some_and(|s| *s == "fire") { SeedDisasterKind::Fire } else { SeedDisasterKind::Disease };
    let target = if parts.get(2).is_some_and(|s| *s == "planted") { DisasterTarget::PlantedCrops } else { DisasterTarget::StoredSeeds };
    let severity: f32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    world.init_resource::<bevy_ecs::event::Events<SeedDisasterEvent>>();
    world.resource_mut::<bevy_ecs::event::Events<SeedDisasterEvent>>().send(SeedDisasterEvent { kind, target, severity });
    print_dashboard_panel("HEIRLOOM SEEDS", &format!("A {kind:?} strikes {target:?} (severity {severity}) on the next tick."), Some(comfy_table::Color::Red), Some(comfy_table::Attribute::Bold));
}

/// Spec 378: `comms` panel — signal-noise coverage and reveal ledger.
fn print_comms(world: &mut World) {
    use scale::layer2::comms::{comms_census, SignalNoiseMap};
    let (clear, total, relays, revealed) = comms_census(world);
    let pct = if total > 0 { clear as f32 * 100.0 / total as f32 } else { 0.0 };
    let side = world.get_resource::<SignalNoiseMap>().map_or(0, |m| m.radius);
    print_dashboard_panel(
        "COMMS RELAY",
        &format!(
            "Signal noise map: {side}x{side} ({total} cells)\nClear: {clear} cells ({pct:.1}%)  Noisy: {}\nActive relays: {relays}  Contacts revealed (total): {revealed}\n\nPower a Comms Relay to burn the static away (range: standalone 10, building 15).\nUnpowered relays clear nothing. Use `relay [x] [y] [range]` to raise one, `contact [x] [y]` to drop a contact.",
            total.saturating_sub(clear)
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 379: Launch Window Predictor. `window` lists the orbiting
/// bodies (index, name, angle, radius, angular speed) and prices the
/// default pair; `window <a> <b>` prices the pair at list indices a/b
/// and shows the next three low-fuel window openings.
fn print_launch_windows(world: &mut World, parts: &[&str]) {
    use scale::layer2::logistics::launch::{
        angular_separation, orbiting_bodies, upcoming_windows, LaunchCostCalculator, LaunchLedger,
    };
    world.init_resource::<LaunchLedger>();
    let bodies = orbiting_bodies(world);
    if bodies.len() < 2 {
        print_dashboard_panel(
            "LAUNCH WINDOWS",
            "Fewer than two orbiting bodies in this system — no transfer can be priced.\n\nWindows open when two bodies align within 45 degrees: baseline 100 fuel in window, 1000 out of it. Watch STATS window=.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let pick = |slot: usize, default: usize| -> usize {
        parts
            .get(slot)
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n < bodies.len())
            .unwrap_or(default)
    };
    let a_idx = pick(1, 0);
    let b_idx = pick(2, if a_idx == 0 { 1 } else { 0 });
    let (a, b) = (&bodies[a_idx], &bodies[b_idx]);

    let mut lines: Vec<String> = bodies
        .iter()
        .enumerate()
        .map(|(i, (_, name, orbit))| {
            format!(
                "  [{i}] {name}: angle {:.0} deg, radius {:.0}, speed {:.3} rad/tick",
                orbit.angle.to_degrees(),
                orbit.radius,
                orbit.speed
            )
        })
        .collect();
    let cost = LaunchCostCalculator::calculate_from_orbits(&a.2, &b.2);
    let separation = angular_separation(&a.2, &b.2).to_degrees();
    let windows = upcoming_windows(&a.2, &b.2, 3);
    let windows_text = if windows.is_empty() {
        "none foreseeable".to_string()
    } else if windows[0] == 0 {
        format!(
            "OPEN NOW (further openings: {})",
            windows[1..]
                .iter()
                .map(|t| format!("+{t}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        windows
            .iter()
            .map(|t| format!("+{t} ticks"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let fuel = world
        .get_resource::<scale::layer1::economy::resources::ColonyResources>()
        .map_or(0.0, |r| r.fuel);
    let ledger = world.resource::<LaunchLedger>();
    lines.push(String::new());
    lines.push(format!(
        "Pair [{}] {} -> [{}] {}: separation {:.0} deg — {}",
        a_idx,
        a.1,
        b_idx,
        b.1,
        separation,
        match cost {
            scale::layer2::logistics::launch::LaunchCost::InWindow(f) => {
                format!("IN WINDOW, {f} fuel")
            }
            scale::layer2::logistics::launch::LaunchCost::OutOfWindow(f) => {
                format!("out of window, {f} fuel (10x)")
            }
        }
    ));
    lines.push(format!("Upcoming low-fuel windows: {windows_text}"));
    lines.push(format!(
        "Colony fuel: {fuel:.0}. Launches so far: {} (refused {}), fuel burned {:.0}.",
        ledger.launches, ledger.refused, ledger.fuel_spent
    ));
    lines.push(String::new());
    lines.push(
        "Launch with `launch_fleet <body-index>` — the gate refuses when the pool cannot pay. Watch STATS window=."
            .to_string(),
    );
    print_dashboard_panel(
        "LAUNCH WINDOWS",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 384: `synch` panel — the colony planet's orbital angle,
/// every gated building's window and live state, and the transition
/// ledger. Burst windows are the game: watch a building fall silent,
/// then `synchwin` the heavens back into its arc.
fn print_synch(world: &mut World) {
    use scale::layer2::logistics::orbital_synch::{
        colony_angle_degrees, synch_census, OrbitalSynch, SynchLedger,
    };
    world.init_resource::<SynchLedger>();
    let angle = colony_angle_degrees(world);
    let (in_synch, total) = synch_census(world);
    let transitions = world.resource::<SynchLedger>().transitions;
    let mut lines = vec![match angle {
        Some(deg) => format!("Colony orbital angle: {deg:.0} degrees"),
        None => "Colony orbital angle: unknown (no colony body in this world)".to_string(),
    }];
    lines.push(format!(
        "Gated buildings: {total} ({in_synch} in synch, {} gated off)",
        total - in_synch
    ));
    lines.push(format!("Synch transitions so far: {transitions}"));
    let mut rows: Vec<(u32, String)> = Vec::new();
    {
        let mut query =
            world.query::<(Entity, &OrbitalSynch, Option<&scale::layer1::energy::PowerSource>)>();
        for (entity, synch, power) in query.iter(world) {
            let power_text = power.map_or_else(
                || "no power source".to_string(),
                |src| {
                    format!(
                        "power output {:.1}, {}",
                        src.output,
                        if src.active { "ON" } else { "OFF" }
                    )
                },
            );
            rows.push((
                entity.index(),
                format!(
                    "  [#{}] {}: window {:.0}->{:.0} deg — {} ({power_text})",
                    entity.index(),
                    synch.kind.label(),
                    synch.required_angle_start,
                    synch.required_angle_end,
                    if synch.active { "IN SYNCH" } else { "gated off" }
                ),
            ));
        }
    }
    rows.sort_by_key(|(idx, _)| *idx);
    lines.extend(rows.into_iter().map(|(_, line)| line));
    if total == 0 {
        lines.push(
            "No synch-gated buildings yet. Solar Panels and Observatories are gated at spawn."
                .to_string(),
        );
    }
    lines.push(
        "Move the heavens with `synchwin <solar|telescope|degrees>`; watch STATS synch=."
            .to_string(),
    );
    print_dashboard_panel(
        "ORBITAL SYNCH",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 388: `strat` panel — every pop's station and live friction.
/// `stratify seed` stages a deterministic class mix (first pop becomes
/// prestige-10, everyone else prestige-1) so a few `tick`s demonstrate
/// friction through the live schedule; watch STATS friction= / strat=.
fn print_strat(world: &mut World) {
    use scale::layer1::needs::Needs;
    use scale::layer1::social::social_stratification::{
        ClassFriction, Prestige, SocialClass, StratificationStats,
    };
    use scale::layer1::traits::Traits;
    let mut lines = Vec::new();
    {
        let mut query = world.query::<(
            Entity,
            &PopName,
            &Needs,
            Option<&Prestige>,
            Option<&ClassFriction>,
            Option<&Traits>,
        )>();
        for (entity, name, needs, prestige, friction, traits) in query.iter(world) {
            let value = prestige.map_or(1, |p| p.value);
            let class = SocialClass::from_prestige_value(value);
            lines.push(format!(
                "{} ({:?}): prestige={} class={:?} leisure={:.3} friction={:.4} egalitarian={}",
                name.0,
                entity,
                value,
                class,
                needs.leisure,
                friction.map_or(0.0, |f| f.amount),
                traits.is_some_and(|t| t.has(scale::layer1::traits::Trait::Egalitarian)),
            ));
        }
    }
    if lines.is_empty() {
        lines.push("No pops.".to_string());
    }
    if let Some(stats) = world.get_resource::<StratificationStats>() {
        lines.push(format!(
            "LEDGER friction_events={} affected_now={} max_gap_now={}",
            stats.friction_events, stats.affected_now, stats.max_gap_now
        ));
    }
    print_dashboard_panel(
        "SOCIAL STRATIFICATION",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_stratify_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::social_stratification::{
        Prestige, StratificationConfig, StratificationStats,
    };
    world.init_resource::<StratificationStats>();
    world.init_resource::<StratificationConfig>();
    if parts.get(1).copied() == Some("seed") {
        let entities: Vec<Entity> = {
            let mut query = world.query_filtered::<Entity, With<Pop>>();
            query.iter(world).collect()
        };
        for (idx, entity) in entities.iter().enumerate() {
            let value = if idx == 0 { 10 } else { 1 };
            world.entity_mut(*entity).insert(Prestige { value });
        }
        println!(
            "STRATIFY SEEDED: first pop is prestige-10, {} other pop(s) prestige-1. Run `tick` then `strat` — friction lands where they stand within {} tiles of each other.",
            entities.len().saturating_sub(1),
            3
        );
        return;
    }
    print_strat(world);
}

/// Spec 386: `prefs` panel — every pop's consumable tastes and status.
/// `mimicry` shows the change ledger; `mimicry seed` stages a
/// deterministic trend (first pop becomes a prestige-10 trendsetter with
/// a taste for luxury meals, everyone else starts on potatoes, and the
/// mimicry probability is pinned to 1.0) so a few `tick`s demonstrate
/// preference spread through the live schedule.
fn print_prefs(world: &mut World) {
    use scale::layer1::social::social_mimicry::Preferences;
    use scale::layer1::social_stratification::Prestige;
    let mut query = world.query::<(Entity, &PopName, &Preferences, Option<&Prestige>)>();
    let mut lines = Vec::new();
    for (entity, name, prefs, prestige) in query.iter(world) {
        lines.push(format!(
            "{} ({:?}): status={} food={:?} drink={:?}",
            name.0,
            entity,
            prestige.map_or(1, |p| p.value),
            prefs.favorite_food,
            prefs.favorite_drink
        ));
    }
    if lines.is_empty() {
        lines.push("No pops with preferences.".to_string());
    }
    print_dashboard_panel(
        "PREFERENCES",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_mimicry_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::items::ItemType;
    use scale::layer1::social::social_mimicry::{
        MimicryConfig, MimicryCooldown, MimicryStats, Preferences,
    };
    use scale::layer1::social_stratification::Prestige;
    world.init_resource::<MimicryStats>();
    world.init_resource::<MimicryConfig>();
    if parts.get(1).copied() == Some("seed") {
        // Deterministic staging for playtests (debug command only).
        world.insert_resource(MimicryConfig {
            probability: 1.0,
            ..MimicryConfig::default()
        });
        let entities: Vec<Entity> = {
            let mut query = world.query_filtered::<Entity, With<Pop>>();
            query.iter(world).collect()
        };
        for (idx, entity) in entities.iter().enumerate() {
            if idx == 0 {
                world.entity_mut(*entity).insert((
                    Prestige { value: 10 },
                    Preferences {
                        favorite_food: Some(ItemType::LuxuryMeal),
                        favorite_drink: None,
                    },
                ));
            } else {
                if world.get::<Prestige>(*entity).is_none() {
                    world.entity_mut(*entity).insert(Prestige { value: 1 });
                }
                if let Some(mut prefs) = world.get_mut::<Preferences>(*entity) {
                    prefs.favorite_food = Some(ItemType::Potato);
                } else {
                    world.entity_mut(*entity).insert(Preferences {
                        favorite_food: Some(ItemType::Potato),
                        favorite_drink: None,
                    });
                }
            }
            if let Some(mut cd) = world.get_mut::<MimicryCooldown>(*entity) {
                cd.remaining = 0;
            }
        }
        println!(
            "MIMICRY SEEDED: first pop is a prestige-10 trendsetter (LuxuryMeal); {} other pops start on Potato, probability=1.0. Run `tick` then `prefs`.",
            entities.len().saturating_sub(1)
        );
        return;
    }
    let stats = world.resource::<MimicryStats>();
    println!(
        "MIMICRY changes={} last_item={:?}",
        stats.changes, stats.last_item
    );
}

/// Spec 395: `front <kind> [x] [y] [vx] [vy] [radius]` spawns a
/// Layer 2 weather front in the colony-centred front plane;
/// `fronts` lists them and the L2->L1 bridge state.
fn handle_front_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::weather_fronts::{parse_front_weather, spawn_weather_front};
    world.init_resource::<scale::layer2::weather_fronts::ColonyFrontAnchor>();
    world.init_resource::<scale::layer2::weather_fronts::WeatherFrontBridge>();
    let kind_text = parts.get(1).copied().unwrap_or("storm");
    let Some(kind) = parse_front_weather(kind_text) else {
        print_dashboard_panel(
            "WEATHER FRONT",
            &format!("Unknown front kind '{kind_text}'. Kinds: storm (dust), heatwave, rain, snow, fog, magnetic, clear."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let num = |i: usize, fallback: f32| parts.get(i).and_then(|s| s.parse().ok()).unwrap_or(fallback);
    let pos = bevy::math::Vec2::new(num(2, -8.0), num(3, 0.0));
    let vel = bevy::math::Vec2::new(num(4, 1.0), num(5, 0.0));
    let radius = num(6, 5.0);
    let id = spawn_weather_front(world, kind, pos, vel, radius);
    print_dashboard_panel(
        "WEATHER FRONT",
        &format!(
            "A {} front (id {id:?}) enters the front plane at ({:.0}, {:.0}), drifting ({:.1}, {:.1}) per tick, radius {:.0}. Run `tick` and watch STATS fronts= / front= — or `fronts` for the ledger.",
            kind.name(), pos.x, pos.y, vel.x, vel.y, radius
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_fronts(world: &mut World) {
    use scale::layer2::weather_fronts::{fronts_stats_label, WeatherFront, WeatherFrontBridge};
    world.init_resource::<scale::layer2::weather_fronts::ColonyFrontAnchor>();
    world.init_resource::<WeatherFrontBridge>();
    let mut lines: Vec<String> = Vec::new();
    let mut query = world.query::<(bevy_ecs::prelude::Entity, &WeatherFront)>();
    let rows: Vec<_> = query.iter(world).map(|(e, f)| (e, *f)).collect();
    if rows.is_empty() {
        lines.push("No weather fronts on the planet right now — Layer 1 weather is purely seasonal.".to_string());
    }
    for (entity, front) in &rows {
        lines.push(format!(
            "{entity:?}: {} at ({:.1}, {:.1}), velocity ({:.1}, {:.1})/tick, radius {:.1}",
            front.weather_type.name(), front.position.x, front.position.y,
            front.velocity.x, front.velocity.y, front.radius
        ));
    }
    let bridge = world.resource::<WeatherFrontBridge>();
    lines.push(format!(
        "Bridge: applied={} coverage={:.2} overhead={} passages={} saved_seasonal={}",
        bridge.applied.map_or("none", |k| k.name()),
        bridge.coverage,
        bridge.overhead,
        bridge.passages,
        bridge.saved_weather.map_or("none", |k| k.name()),
    ));
    lines.push(format!("STATS fronts={} (total/overhead/applied).", fronts_stats_label(world)));
    lines.push("Spawn one with `front <storm|heatwave|rain|snow|fog|magnetic> [x] [y] [vx] [vy] [radius]`. A front drives colony weather once its core (coverage >= 0.25) is overhead; the seasonal weather it displaced returns when it passes.".to_string());
    print_dashboard_panel(
        "PLANETARY WEATHER FRONTS",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 396: `contract [resource] [amount] [faction_id] [ticks]`
/// offers a trade contract on the spot (the live director offers its
/// own on schedule); `contracts` lists the board and ledger; `fulfill
/// [n]` delivers against the n-th contract (default: first Active).
fn handle_contract_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::resources::ColonyResources;
    use scale::layer3::diplomacy::trade_contracts::{
        contract_faction_name, parse_contract_resource, spawn_trade_contract, ContractLedger,
    };
    world.init_resource::<ColonyResources>();
    world.init_resource::<ContractLedger>();
    world.init_resource::<scale::layer3::diplomacy::system_sovereignty::FactionRelations>();
    let resource = parts
        .get(1)
        .and_then(|s| parse_contract_resource(s))
        .unwrap_or(scale::layer1::resources::ResourceType::Blocks);
    if parts.get(1).is_some_and(|s| parse_contract_resource(s).is_none()) {
        print_dashboard_panel(
            "TRADE CONTRACT",
            &format!(
                "Unknown resource '{}'. Kinds: food, wood, stone, ore, metal, planks, blocks, tools, scrap, fuel, rations, alcohol.",
                parts[1]
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let amount: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let faction_id: u32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let ticks: u64 = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let tick = world.resource::<SimulationTime>().tick;
    let reward = amount * scale::layer3::diplomacy::trade_contracts::REWARD_CREDITS_PER_UNIT;
    let id = spawn_trade_contract(world, faction_id, resource, amount, tick + ticks, reward);
    print_dashboard_panel(
        "TRADE CONTRACT",
        &format!(
            "Contract {id:?}: {} wants {amount:.0} {resource:?} by tick {} for {reward:.0} credits. Stock it via `give`, ship it with `fulfill`, watch STATS contracts= — or `contracts` for the board.",
            contract_faction_name(faction_id),
            tick + ticks,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_contracts(world: &mut World) {
    use scale::layer3::diplomacy::trade_contracts::{
        contract_faction_name, contract_rows, contracts_stats_label, ContractLedger,
    };
    world.init_resource::<ContractLedger>();
    let rows = contract_rows(world);
    let mut lines: Vec<String> = Vec::new();
    if rows.is_empty() {
        lines.push(
            "No trade contracts yet — the director offers the first at tick 100, or force one with `contract [resource] [amount] [faction] [ticks]`."
                .to_string(),
        );
    }
    for (i, (entity, c)) in rows.iter().enumerate() {
        lines.push(format!(
            "#{} {entity:?}: {:?} — {}/{:.0} {:?} for {} by tick {} (reward {:.0}cr)",
            i + 1,
            c.status,
            c.delivered_amount,
            c.required_amount,
            c.required_resource,
            contract_faction_name(c.faction_id),
            c.deadline_tick,
            c.reward_credits,
        ));
    }
    let ledger = world.resource::<ContractLedger>();
    lines.push(format!(
        "Ledger: offered={} fulfilled={} failed={} partial_deliveries={} credits_earned={:.0} debt_levied={:.0}",
        ledger.offered, ledger.fulfilled, ledger.failed, ledger.partial_deliveries,
        ledger.credits_earned, ledger.debt_levied,
    ));
    lines.push(format!(
        "STATS contracts={} (active/fulfilled/failed).",
        contracts_stats_label(world)
    ));
    lines.push(
        "Deliver with `fulfill [n]` — goods leave the real colony ledger; completing pays credits and warms relations, missing the deadline levies debt and sours them."
            .to_string(),
    );
    print_dashboard_panel(
        "TRADE CONTRACTS",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_fulfill_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::economy::insurance::TradeBlockade;
    use scale::layer3::diplomacy::trade_contracts::{
        contract_rows, ContractLedger, ContractStatus, FulfillContractEvent,
    };
    world.init_resource::<ContractLedger>();
    world.init_resource::<scale::layer3::diplomacy::system_sovereignty::FactionRelations>();
    world.init_resource::<TradeBlockade>();
    world.init_resource::<bevy_ecs::event::Events<FulfillContractEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer3::diplomacy::trade_contracts::ContractFulfilledEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer3::diplomacy::trade_contracts::ContractFailedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer1::chronicle::AddChronicleEvent>>();
    let rows = contract_rows(world);
    let wanted: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    // `fulfill` with no index targets the first Active contract;
    // `fulfill <n>` targets the n-th row of the `contracts` board.
    let target = if wanted == 0 {
        rows.iter()
            .find(|(_, c)| c.status == ContractStatus::Active)
            .map(|(e, c)| (*e, c.clone()))
    } else {
        rows.get(wanted - 1).map(|(e, c)| (*e, c.clone()))
    };
    let Some((entity, before)) = target else {
        print_dashboard_panel(
            "TRADE CONTRACT",
            "No matching contract to fulfill — see `contracts` for the board.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    world.send_event(FulfillContractEvent { contract: entity });
    let mut schedule = bevy_ecs::schedule::Schedule::default();
    schedule.add_systems(
        scale::layer3::diplomacy::trade_contracts::fulfill_contract_system,
    );
    schedule.run(world);
    let after = world.get::<scale::layer3::diplomacy::trade_contracts::TradeContract>(entity).cloned();
    let msg = match after {
        Some(c) if c.status == ContractStatus::Fulfilled => format!(
            "Contract {entity:?} FULFILLED: {:.0} {:?} exported, {:.0} credits paid. Watch STATS contracts=.",
            c.required_amount, c.required_resource, c.reward_credits,
        ),
        Some(c) if c.delivered_amount > before.delivered_amount => format!(
            "Partial delivery on contract {entity:?}: {:.0}/{:.0} {:?} shipped. Stock more and `fulfill` again before tick {}.",
            c.delivered_amount, c.required_amount, c.required_resource, c.deadline_tick,
        ),
        _ => format!(
            "Delivery refused for contract {entity:?} — nothing on hand for {:?} (or a trade blockade is active). Stock it with `give` first.",
            before.required_resource,
        ),
    };
    print_dashboard_panel(
        "TRADE CONTRACT",
        &msg,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}


/// Spec 385: `backlash` panel - terraforming velocity, generalized
/// stress, and the Planetary Defense ledger. `backlash trigger
/// [temp_delta] [toxicity_delta]` forces a rapid change against the
/// real PlanetaryAtmosphere and runs one check cycle immediately, so
/// the backlash fires through the live systems on the spot.
fn handle_backlash_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::environment::terraforming::PlanetaryAtmosphere;
    use scale::layer2::terraforming_backlash::{
        backlash_stats_label, BacklashLedger, BacklashTracker, CHECK_INTERVAL_TICKS,
    };
    world.init_resource::<BacklashLedger>();
    world.init_resource::<BacklashTracker>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer2::terraforming_backlash::BacklashEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer1::geology::GeologicalEvent>>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer1::chronicle::AddChronicleEvent>>();

    if parts.get(1).copied() == Some("trigger") {
        let temp_delta: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
        let tox_delta: f32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let (base_temp, base_tox) = {
            let atmo = world.resource::<PlanetaryAtmosphere>();
            (atmo.temperature, atmo.toxicity)
        };
        // Park the clock exactly on the next check boundary (the tick
        // runs the schedule before incrementing), prime
        // the velocity snapshot at the current live values, then apply
        // the violent change to the REAL atmosphere resource. One real
        // simulation tick carries the clock onto the boundary, so the
        // live schedule fires check + handler exactly once (an ad-hoc
        // schedule here would re-read stale events and double-fire).
        let tick_now = world.resource::<scale::shared::time::SimulationTime>().tick;
        let boundary = ((tick_now / CHECK_INTERVAL_TICKS) + 1) * CHECK_INTERVAL_TICKS;
        world.resource_mut::<scale::shared::time::SimulationTime>().tick = boundary;
        world.insert_resource(BacklashTracker {
            last_temperature: base_temp,
            last_toxicity: base_tox,
            last_check_tick: boundary - 1,
            initialized: true,
        });
        {
            let mut atmo = world.resource_mut::<PlanetaryAtmosphere>();
            atmo.temperature = (atmo.temperature + temp_delta).clamp(-100.0, 100.0);
            atmo.toxicity = (atmo.toxicity + tox_delta).clamp(0.0, 1.0);
        }
        run_ticks(world, 1);
        let ledger = world.resource::<BacklashLedger>();
        print_dashboard_panel(
            "TERRAFORMING BACKLASH",
            &format!(
                "Forced a {:+.1} C / {:+.2} toxicity swing on the planetary atmosphere. Backlash total: {} (storms {}, quakes {}, fauna {}). Watch STATS backlash=.",
                temp_delta, tox_delta, ledger.total, ledger.storms, ledger.quakes, ledger.fauna_awakenings
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    let atmo = world.resource::<PlanetaryAtmosphere>();
    let tracker = world.resource::<BacklashTracker>();
    let ledger = world.resource::<BacklashLedger>();
    let lines = [
        format!(
            "Planetary atmosphere: {:.1} C, toxicity {:.2} (live PlanetaryAtmosphere).",
            atmo.temperature, atmo.toxicity
        ),
        format!(
            "Velocity snapshot: {:.1} C / {:.2} toxicity at tick {} (checks every {} ticks).",
            tracker.last_temperature, tracker.last_toxicity, tracker.last_check_tick,
            CHECK_INTERVAL_TICKS
        ),
        format!(
            "Backlash ledger: {} total - storms {}, quakes {}, fauna awakenings {}; last at tick {}, peak stress {:.1}x.",
            ledger.total, ledger.storms, ledger.quakes, ledger.fauna_awakenings, ledger.last_tick,
            ledger.peak_stress
        ),
        format!("STATS backlash={} (total/storms/quakes/fauna).", backlash_stats_label(world)),
        "Rapid terraforming (over +5 C or 0.25 toxicity per check interval) wakes the planet's defenses. Slow work is safe. Debug: `backlash trigger [temp_delta] [toxicity_delta]`.".to_string(),
    ];
    print_dashboard_panel(
        "TERRAFORMING BACKLASH",
        &lines.join("\n"),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 384 debug: `synchwin <solar|telescope|<degrees>>` parks the
/// colony planet's real `Orbit` at that window's centre (or at the
/// given angle); the next `tick` re-gates every building on it.
fn handle_synchwin_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::logistics::orbital_synch::{set_colony_angle_degrees, SynchKind};
    let Some(arg) = parts.get(1) else {
        print_dashboard_panel(
            "ORBITAL SYNCH",
            "Usage: synchwin <solar|telescope|degrees>",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let degrees = if let Some(kind) = SynchKind::parse(arg) {
        kind.window_center()
    } else if let Ok(value) = arg.parse::<f32>() {
        value
    } else {
        print_dashboard_panel(
            "ORBITAL SYNCH",
            &format!("Unknown synch window '{arg}'. Try solar, telescope, or a degree value."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    if set_colony_angle_degrees(world, degrees) {
        print_dashboard_panel(
            "ORBITAL SYNCH",
            &format!(
                "Colony orbit parked at {degrees:.0} degrees. Run `tick` — gated buildings re-synch on the new angle. Watch STATS synch=."
            ),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "ORBITAL SYNCH",
            "No colony body in this world — nothing to move.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Spec 384 debug: `synchbuild <solar|telescope> [x] [y]` raises a
/// synch-gated building on the spot (the starter colony has none, and
/// the console `build` verb only covers farm/housing/stockpile). The
/// spawn-tagging system gates it on the next `tick`.
fn handle_synchbuild_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::building::{spawn_building, BuildingType, MaterialType};
    use scale::layer2::logistics::orbital_synch::SynchKind;
    let Some(kind) = parts.get(1).and_then(|arg| SynchKind::parse(arg)) else {
        print_dashboard_panel(
            "ORBITAL SYNCH",
            "Usage: synchbuild <solar|telescope> [x] [y]",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let building_type = match kind {
        SynchKind::Solar => BuildingType::SolarPanel,
        SynchKind::Telescope => BuildingType::Observatory,
    };
    let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    let entity = spawn_building(world, x, y, building_type, MaterialType::default());
    print_dashboard_panel(
        "ORBITAL SYNCH",
        &format!(
            "Raised a {} at ({x}, {y}) — entity #{}. Run `tick`: it gains its synch gate and is judged against the current orbital angle.",
            kind.label(),
            entity.index()
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 379 debug: order a fleet launch through the fuel gate.
/// `launch_fleet [dest-index]` sends a `LaunchCommand` for the first
/// fleet in orbit (spawning a demo fleet at the first body when the
/// system has none); the next `tick` prices it, burns the fuel and
/// departs — or refuses and leaves the fleet in orbit.
fn handle_launch_fleet_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::fleet::{Fleet, InOrbit};
    use scale::layer2::logistics::launch::{
        orbiting_bodies, LaunchCommand, LaunchCostCalculator, LaunchedEvent, LaunchLedger,
        LaunchRefusedEvent,
    };
    world.init_resource::<LaunchLedger>();
    world.init_resource::<bevy_ecs::event::Events<LaunchCommand>>();
    world.init_resource::<bevy_ecs::event::Events<LaunchedEvent>>();
    world.init_resource::<bevy_ecs::event::Events<LaunchRefusedEvent>>();
    let bodies = orbiting_bodies(world);
    if bodies.len() < 2 {
        print_dashboard_panel(
            "LAUNCH WINDOWS",
            "Fewer than two orbiting bodies — nowhere to launch to.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let found = {
        let mut query = world.query_filtered::<(Entity, &InOrbit), With<Fleet>>();
        query.iter(world).next().map(|(e, orbit)| (e, orbit.parent))
    };
    let (fleet, origin) = match found {
        Some(pair) => pair,
        None => {
            let home = bodies[0].0;
            let fleet = world.spawn((Fleet, InOrbit { parent: home })).id();
            (fleet, home)
        }
    };
    let origin_idx = bodies
        .iter()
        .position(|(entity, _, _)| *entity == origin)
        .unwrap_or(0);
    let dest_idx = parts
        .get(1)
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n < bodies.len() && n != origin_idx)
        .unwrap_or(if origin_idx == 0 { 1 } else { 0 });
    let destination = bodies[dest_idx].0;
    let cost =
        LaunchCostCalculator::calculate_from_orbits(&bodies[origin_idx].2, &bodies[dest_idx].2);
    let fuel = world
        .get_resource::<scale::layer1::economy::resources::ColonyResources>()
        .map_or(0.0, |r| r.fuel);
    world
        .resource_mut::<bevy_ecs::event::Events<LaunchCommand>>()
        .send(LaunchCommand {
            fleet,
            destination,
        });
    print_dashboard_panel(
        "LAUNCH WINDOWS",
        &format!(
            "Launch ordered: fleet {} from {} to {}.\nPrice: {} fuel ({}); colony pool holds {fuel:.0}.\nRun `tick` — the gate burns the fuel and departs, or refuses and the fleet stays in orbit. Watch STATS window=.",
            fleet.index(),
            bodies[origin_idx].1,
            bodies[dest_idx].1,
            cost.fuel(),
            if cost.is_in_window() {
                "in window"
            } else {
                "out of window, 10x"
            },
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 378 debug: raise a powered standalone comms relay on the system map.
fn handle_relay_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::energy::PowerConsumer;
    use scale::layer2::comms::{CommsRelay, SystemCoordinate};
    let x: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let y: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let range: f32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    world.init_resource::<scale::layer2::comms::SignalNoiseMap>();
    world.init_resource::<scale::layer2::comms::CommsRevealState>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer2::comms::EntityRevealedEvent>>();
    let id = world.spawn((
        CommsRelay { range, active: true },
        SystemCoordinate { x, y },
        PowerConsumer { active: true, demand: 5.0 },
    )).id();
    print_dashboard_panel("COMMS RELAY", &format!("A powered comms relay (id {id:?}) hums at ({x:.0}, {y:.0}), clearing static out to {range:.0}. Run `tick` and watch STATS signal= — or `comms` for the panel."), Some(comfy_table::Color::Green), Some(comfy_table::Attribute::Bold));
}

/// Spec 378 debug: drop a signal contact on the system map.
fn handle_contact_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::comms::{SignalContact, SystemCoordinate};
    use scale::layer2::sensors::VisibilityStatus;
    let x: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(50.0);
    let y: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(90.0);
    let id = world.spawn((SignalContact, SystemCoordinate { x, y }, VisibilityStatus { is_visible: false })).id();
    print_dashboard_panel("COMMS RELAY", &format!("An unidentified contact (id {id:?}) drifts at ({x:.0}, {y:.0}) — hidden while the static covers it. Run `tick`: a clear zone reveals it (chronicle + STATS signal=)."), Some(comfy_table::Color::Yellow), Some(comfy_table::Attribute::Bold));
}

fn print_psionics(world: &mut World) {
    use scale::layer1::map::GridPosition;
    use scale::layer1::psionics::{PsionicPotential, Sanity};
    use scale::layer1::PopName;

    let mut rows: Vec<String> = world
        .query::<(
            Entity,
            &PsionicPotential,
            Option<&Sanity>,
            Option<&PopName>,
            Option<&GridPosition>,
        )>()
        .iter(world)
        .map(|(entity, potential, sanity, name, pos)| {
            let name = name.map_or_else(|| "Unnamed".to_string(), |n| n.0.clone());
            let sanity_text = sanity.map_or_else(
                || "no sanity pool".to_string(),
                |s| format!("sanity {:.0}/{:.0}", s.current, s.max),
            );
            let pos_text = pos.map_or_else(|| "nowhere".to_string(), |p| format!("({}, {})", p.x, p.y));
            format!(
                "{name} (id {}) - level {}, {sanity_text}, at {pos_text}",
                entity.index(),
                potential.level
            )
        })
        .collect();
    rows.sort();
    let (count, avg_sanity, broken) = scale::layer1::psionics::psion_census(world);
    let body = if rows.is_empty() {
        "No psions have awakened yet.\n\nMinds open at random - stress makes it likelier - or force one with `awaken [n]`.\nTelekinetic work and soothing burn Sanity; at zero, the gift erupts. Watch STATS psions= / psionic=.".to_string()
    } else {
        format!(
            "{}\n\nPsions: {count} (avg sanity {:.0}%, broken: {broken})\n\nSanity is its own resource - not morale, not a need. Work and soothing burn it, rest restores it, zero means fire.",
            rows.join("\n"),
            avg_sanity * 100.0
        )
    };
    print_dashboard_panel(
        "PSIONIC AWAKENING",
        &body,
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug (Spec 374): `awaken [n]` — force-awaken n pops (default 1).
fn handle_awaken_command(world: &mut World, parts: &[&str]) {
    let n: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let done = scale::layer1::psionics::awaken_pops(world, n);
    print_dashboard_panel(
        "PSIONIC AWAKENING",
        &format!(
            "{done} mind(s) open to the psionic field.\nA new psion can work telekinetically and soothe neighbours - at the price of Sanity.\nRun `tick` and watch STATS psions= / psionic= - or `psionics` for the roster."
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug (Spec 374): `breakdown` — drive a psion's sanity to zero; the
/// next tick's breakdown system erupts a real fire at their position.
fn handle_breakdown_command(world: &mut World) {
    if scale::layer1::psionics::force_psionic_breakdown(world) {
        print_dashboard_panel(
            "PSYCHIC ANOMALY",
            "A psion's sanity is gone.\nRun `tick` - the breakdown fires a real FireEvent at their position (cooldown-bounded, never per-tick spam).\nWatch the chronicle and STATS psions=.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "PSYCHIC ANOMALY",
            "No psions to break. Run `awaken` first.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Debug: Long-Haulers sign on for a fixed tour (Spec 351).
/// `traveler [n] [stay_ticks]` — they work as normal pops until their
/// tour is up, then board the next outbound trade ship (`shipout`).
fn handle_traveler_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::long_haulers::{TravelerArrivalEvent, DEFAULT_STAY_TICKS};

    let count: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let stay_ticks: u64 = parts
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_STAY_TICKS);

    world.init_resource::<bevy_ecs::event::Events<TravelerArrivalEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<TravelerArrivalEvent>>()
        .send(TravelerArrivalEvent { count, stay_ticks });
    print_dashboard_panel(
        "THE LONG-HAULERS",
        &format!(
            "{count} Long-Haulers are signing on for a {stay_ticks}-tick tour.\nThey work like everyone else — then they ship out for good. See `travelers`."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: an outbound trade ship arrives (Spec 351). Fires the real
/// `TradeShipArrivalEvent` the beacon fires — every due Long-Hauler
/// boards, and the usual trade/stowaway bridges see the ship too.
fn handle_shipout_command(world: &mut World) {
    use scale::layer2::trade::blockade::TradeShipArrivalEvent;

    world.init_resource::<bevy_ecs::event::Events<TradeShipArrivalEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<TradeShipArrivalEvent>>()
        .send(TradeShipArrivalEvent {
            cargo_value: 1000.0,
            faction: "Independent Merchants".to_string(),
        });
    print_dashboard_panel(
        "OUTBOUND SHIP",
        "A trade ship is in orbit and taking passengers.\nRun `tick` — every Long-Hauler whose tour is up boards and leaves for good.",
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Panel: every living Long-Hauler — name, due tick, ticks remaining
/// (or DUE), and the best skill the colony stands to lose.
fn print_travelers(world: &mut World) {
    use scale::layer1::skills::Skills;
    use scale::layer1::social::long_haulers::{best_skill, Traveler};
    use scale::layer1::PopName;

    let tick = world.resource::<SimulationTime>().tick;
    let mut rows: Vec<String> = world
        .query::<(Entity, &Traveler, Option<&PopName>, Option<&Skills>)>()
        .iter(world)
        .map(|(entity, t, name, skills)| {
            let name = name.map_or_else(|| "Unnamed".to_string(), |n| n.0.clone());
            let due = if tick >= t.departure_tick {
                "DUE — waiting on a ship".to_string()
            } else {
                format!("{} ticks left", t.departure_tick - tick)
            };
            let skill = skills
                .and_then(best_skill)
                .map(|(s, l)| format!("best: {s:?} lvl {l}"))
                .unwrap_or_else(|| "best: none yet".to_string());
            format!("#{} \"{name}\" — due tick {} ({due}; {skill})", entity.index(), t.departure_tick)
        })
        .collect();
    rows.sort();
    let body = if rows.is_empty() {
        "No Long-Haulers on the roster. Everyone here calls this rock home.".to_string()
    } else {
        format!(
            "{} Long-Hauler(s) on tour. They ship out on the first trade ship at/after their due tick (`shipout` to call one):\n{}",
            rows.len(),
            rows.join("\n")
        )
    };
    print_dashboard_panel(
        "THE LONG-HAULERS",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 327 The Stowaway. `stowaway` — investigation panel (see
/// `print_stowaway_report`); `stowaway spawn [saboteur|spy|sympathizer]` —
/// debug: slip a stowaway ashore directly, bypassing the trade-ship roll.
fn handle_stowaway_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ship_stowaway::{debug_spawn_stowaway, StowawayAgenda};

    if parts.get(1).map(|s| *s == "spawn").unwrap_or(false) {
        let agenda = parts.get(2).and_then(|s| StowawayAgenda::parse(s));
        match debug_spawn_stowaway(world, agenda) {
            Some(entity) => print_dashboard_panel(
                "STOWAWAY",
                &format!(
                    "A stowaway slips ashore (id #{}). The census will never know.\nRun `muster` for a colony-wide census sweep.",
                    entity.index()
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            ),
            None => print_dashboard_panel(
                "ERROR",
                "No living pops to blend with — the colony is empty.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        }
        return;
    }
    print_stowaway_report(world);
}
/// Investigation panel: the signs assessment (census vs. audit
/// discrepancy), plus every EXPOSED stowaway in full (entity id, agenda,
/// ticks hidden, home faction). Hidden stowaways are never named here —
/// run `muster` to expose them.
fn print_stowaway_report(world: &mut World) {
    use scale::layer1::social::ship_stowaway::{stowaway_status_label, Stowaway};

    let status = stowaway_status_label(world);
    let census = world
        .query_filtered::<Entity, (With<Pop>, Without<Stowaway>)>()
        .iter(world)
        .count();
    let audit = world
        .query_filtered::<Entity, With<Pop>>()
        .iter(world)
        .count();
    let mut body = match status.as_str() {
        "clear" => "No sign of unregistered souls. The census balances.".to_string(),
        _ => format!(
            "Census: {census} registered. Audit counts {audit} mouths.\nSomething eats unregistered — run `muster` for a colony-wide census sweep."
        ),
    };
    let exposed_rows: Vec<String> = world
        .query::<(Entity, &Stowaway, &PopName)>()
        .iter(world)
        .filter(|(_, s, _)| s.exposed)
        .map(|(entity, s, name)| {
            format!(
                "#{} \"{}\" — {} of {} ({} ticks hidden) [EXPOSED]",
                entity.index(),
                name.0,
                s.agenda.label(),
                s.home_faction,
                s.ticks_hidden
            )
        })
        .collect();
    if !exposed_rows.is_empty() {
        body.push_str(&format!(
            "\n\nExposed — resolve with `pardon <id>` or `expel <id>`:\n{}",
            exposed_rows.join("\n")
        ));
    }
    print_dashboard_panel(
        "THE STOWAWAY",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 327. `muster` — colony-wide census sweep. Each hidden stowaway
/// rolls detection against their elusiveness; the exposed are dragged
/// into the light.
fn handle_muster_command(world: &mut World) {
    use scale::layer1::social::ship_stowaway::muster_sweep;

    let exposed = muster_sweep(world);
    let body = if exposed.is_empty() {
        "The muster counts every registered soul twice. Nothing unregistered stirs.".to_string()
    } else {
        format!(
            "The muster drags into the light: {}.\nSee `stowaway` for their stories — `pardon <id>` or `expel <id>`.",
            exposed.join(", ")
        )
    };
    print_dashboard_panel(
        "MUSTER",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Find a stowaway entity by the index shown in the `stowaway` panel.
fn find_stowaway_by_id(world: &mut World, id: u32) -> Option<Entity> {
    use scale::layer1::social::ship_stowaway::Stowaway;
    world
        .query::<(Entity, &Stowaway)>()
        .iter(world)
        .find(|(entity, _)| entity.index() == id)
        .map(|(entity, _)| entity)
}

/// Resolve the target of `pardon`/`expel`: an explicit `<id>`, or — when
/// omitted — the single exposed stowaway if there is exactly one.
fn resolve_stowaway_target(world: &mut World, parts: &[&str], usage: &str) -> Option<Entity> {
    use scale::layer1::social::ship_stowaway::single_exposed_stowaway;

    let entity = match parts.get(1) {
        None => single_exposed_stowaway(world),
        Some(id_str) => match id_str.parse::<u32>() {
            Ok(id) => find_stowaway_by_id(world, id),
            Err(_) => {
                print_dashboard_panel(
                    "ERROR",
                    &format!("Invalid stowaway id: '{id_str}'"),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return None;
            }
        },
    };
    if entity.is_none() {
        print_dashboard_panel(
            "ERROR",
            &format!("No such stowaway. Usage: {usage} <id>  (list ids with `stowaway`)"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
    entity
}

/// Spec 327. `pardon [<id>]` — pardon an exposed stowaway; they join the
/// colony as a registered colonist.
fn handle_pardon_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ship_stowaway::pardon_stowaway;

    let Some(entity) = resolve_stowaway_target(world, parts, "pardon") else {
        return;
    };
    match pardon_stowaway(world, entity) {
        Ok(name) => print_dashboard_panel(
            "PARDONED",
            &format!("{name} is taken in as a registered colonist."),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// Spec 327. `expel [<id>]` — expel an exposed stowaway; their home
/// faction takes an agenda-scaled relations hit.
fn handle_expel_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ship_stowaway::expel_stowaway;

    let Some(entity) = resolve_stowaway_target(world, parts, "expel") else {
        return;
    };
    match expel_stowaway(world, entity) {
        Ok(name) => print_dashboard_panel(
            "EXPELLED",
            &format!("{name} is put off the colony. Their faction will hear of this."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
        Err(err) => print_dashboard_panel(
            "ERROR",
            &err,
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// Debug: pirate amnesty (Spec 322). A defeated fleet accepts the colony's
/// amnesty offer and lands its veterans — elite fighters with sticky fingers.
fn handle_amnesty_command(world: &mut World) {
    use scale::layer1::core::integration::PirateAmnestyEvent;
    use scale::layer1::social::pirates::PIRATES_PER_FLEET;

    world.init_resource::<bevy_ecs::event::Events<PirateAmnestyEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<PirateAmnestyEvent>>()
        .send(PirateAmnestyEvent {
            fleet: bevy_ecs::entity::Entity::PLACEHOLDER,
        });
    print_dashboard_panel(
        "THE PIRATE'S PENSION",
        &format!(
            "A defeated fleet takes the amnesty. {PIRATES_PER_FLEET} veterans land —\narmed, fast, well-paid, and already casing the stockpile.\nTheir pension comes due every 1000 ticks. Pay it."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: pension ledger (Spec 322). Shows the veteran headcount, the
/// per-period upkeep, and the treasury balance.
fn handle_pension_command(world: &mut World) {
    use scale::layer1::economy::resources::ColonyResources;
    use scale::layer1::social::pirates::{
        pension_cost_per_period, pirate_pop_count, PENSION_PER_PIRATE, PENSION_PERIOD_TICKS,
    };

    let pirates = pirate_pop_count(world);
    let cost = pension_cost_per_period(world);
    let credits = world.resource::<ColonyResources>().credits;
    print_dashboard_panel(
        "PENSION LEDGER",
        &format!(
            "Veteran pirates: {pirates}\nUpkeep: {PENSION_PER_PIRATE:.0}cr each every {PENSION_PERIOD_TICKS} ticks\nNext bill: {cost:.0}cr — treasury: {credits:.0}cr"
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}



/// Spec 323 The Informant's Dilemma. `informant` shows edict status and
/// colony paranoia; `informant enact` / `informant repeal` toggles the
/// Citizen Informant edict.
fn handle_informant_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};
    use scale::layer1::social::informants::average_paranoia;

    if parts.len() > 1 {
        let mut policies = world.resource_mut::<ColonyPolicies>();
        let active = policies.is_active(Policy::CitizenInformant);
        match parts[1].to_lowercase().as_str() {
            "enact" | "on" if !active => policies.toggle(Policy::CitizenInformant),
            "repeal" | "off" if active => policies.toggle(Policy::CitizenInformant),
            _ => {}
        }
    }

    let active = world
        .resource::<ColonyPolicies>()
        .is_active(Policy::CitizenInformant);
    let paranoia = average_paranoia(world);
    let status = if active { "ACTIVE" } else { "off" };
    print_dashboard_panel(
        "INFORMANT EDICT",
        &format!(
            "Citizen Informant edict: {status}\nAvg paranoia: {paranoia:.1}/100\nUsage: informant enact | informant repeal"
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}


/// Debug: architectural sabotage (Spec 275). `sabotage` lists sabotaged
/// buildings; `sabotage plant` rigs every building (30-tick fuse);
/// `sabotage trigger` detonates them all immediately.
fn handle_sabotage_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::construction_sabotage::{
        sabotaged_building_count, trigger_all_sabotage, BuildingFailureEvent,
    };
    use scale::layer1::architecture::construction_sabotage::Sabotaged;
    use scale::layer1::map::GridPosition;

    if parts.get(1).is_some_and(|s| s.eq_ignore_ascii_case("plant")) {
        // Debug: plant sabotage points on every building with a short fuse,
        // so the catastrophic failure path can be playtested live.
        use scale::layer1::architecture::construction_sabotage::Sabotaged;
        use scale::layer1::architecture::building::{Building, BuildingType};
        use scale::layer1::map::GridPosition;
        let targets: Vec<(Entity, BuildingType)> = world
            .query::<(Entity, &Building, &GridPosition)>()
            .iter(world)
            .map(|(e, b, _)| (e, b.building_type))
            .collect();
        for (entity, _) in &targets {
            world.entity_mut(*entity).insert(Sabotaged {
                ticks_until_failure: 30,
                planted_by_faction: 0,
            });
        }
        print_dashboard_panel(
            "ARCHITECTURAL SABOTAGE",
            &format!(
                "Planted sabotage points on {} building(s). Thirty ticks to catastrophe.",
                targets.len()
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    if parts.get(1).is_some_and(|s| s.eq_ignore_ascii_case("trigger")) {
        world.init_resource::<bevy_ecs::event::Events<BuildingFailureEvent>>();
        let count = trigger_all_sabotage(world);
        print_dashboard_panel(
            "ARCHITECTURAL SABOTAGE",
            &format!(
                "Detonating {count} sabotaged building(s). The countdown was only ever a courtesy."
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    let mut rows: Vec<String> = Vec::new();
    let mut q = world.query::<(Entity, &Sabotaged, &GridPosition)>();
    for (_, sab, pos) in q.iter(world) {
        rows.push(format!(
            "sabotaged building at ({}, {}): fails in {} ticks (faction {})",
            pos.x, pos.y, sab.ticks_until_failure, sab.planted_by_faction
        ));
    }
    let count = sabotaged_building_count(world);
    let body = if rows.is_empty() {
        "No sabotaged buildings. Either your crews are loyal, or your vetting is strict.".to_string()
    } else {
        rows.join("\n")
    };
    let _ = count;
    print_dashboard_panel("ARCHITECTURAL SABOTAGE", &body, None, None);
}

/// Spec 393: Colony Edicts. `edict` lists the three edicts and their
/// state; `edict <double_rations|martial_law|night_shifts> [on|off]`
/// enacts/repeals one (no third argument toggles). Effects are
/// derived every tick — repealing restores base values, nothing
/// accumulates. Full ledger in STATS `edicts=` / `liberty=`.
fn handle_edict_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::edicts::{
        average_liberty, edict_short_name, parse_edict, ColonyPolicies, Policy,
        SPEC_393_EDICTS,
    };

    if world.get_resource::<ColonyPolicies>().is_none() {
        world.insert_resource(ColonyPolicies::default());
    }

    if parts.len() > 1 {
        let Some(policy) = parse_edict(parts[1]) else {
            print_dashboard_panel(
                "COLONY EDICTS",
                &format!(
                    "Unknown edict '{}'. Try: double_rations, martial_law, night_shifts, elder_rations.",
                    parts[1]
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        };
        let want = match parts.get(2).map(|s| s.to_lowercase()).as_deref() {
            Some("on") | Some("enact") => Some(true),
            Some("off") | Some("repeal") => Some(false),
            _ => None, // bare `edict <name>` toggles
        };
        let mut policies = world.resource_mut::<ColonyPolicies>();
        let is_on = policies.is_active(policy);
        match want {
            Some(true) if !is_on => policies.enable(policy),
            Some(false) if is_on => policies.disable(policy),
            None => policies.toggle(policy),
            _ => {}
        }
    }

    let policies = world.resource::<ColonyPolicies>();
    let mut lines: Vec<String> = SPEC_393_EDICTS
        .iter()
        .map(|p| {
            let state = if policies.is_active(*p) { "ACTIVE" } else { "off" };
            let effect = match p {
                Policy::DoubleRations => "morale +0.10, food consumption x2",
                Policy::MartialLaw => "unrest suppressed to 0, liberty -20",
                Policy::NightShifts => "work speed +0.15, rest decay x1.5, morale -0.05",
                _ => "",
            };
            format!("{}: {} — {}", edict_short_name(*p), state, effect)
        })
        .collect();
    let elder_state = if policies.is_active(Policy::ElderHalfRations) {
        "ACTIVE"
    } else {
        "off"
    };
    lines.push(format!(
        "elder_rations: {elder_state} — elder hunger decay x0.5, elder morale -0.10 (Spec 418)"
    ));
    let unrest = world
        .get_resource::<scale::layer1::social::unrest::Unrest>()
        .map_or(0.0, |u| u.level);
    lines.push(format!(
        "Unrest: {unrest:.2} | Avg liberty: {:.0}/100",
        average_liberty(world)
    ));
    lines.push(
        "Usage: edict <double_rations|martial_law|night_shifts|elder_rations> [on|off]".to_string(),
    );
    print_dashboard_panel("COLONY EDICTS", &lines.join("\n"), None, None);
}

/// Spec 387: toggle or inspect the Safety Protocols edict.
/// `safety` prints the state; `safety on|off` sets it (idempotent).
fn handle_safety_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};

    if world.get_resource::<ColonyPolicies>().is_none() {
        world.insert_resource(ColonyPolicies::default());
    }
    match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("on") | Some("off") => {
            let want_on = parts[1].eq_ignore_ascii_case("on");
            let mut policies = world.resource_mut::<ColonyPolicies>();
            let is_on = policies.is_active(Policy::SafetyProtocols);
            if is_on != want_on {
                policies.toggle(Policy::SafetyProtocols);
            }
            print_dashboard_panel(
                "SAFETY PROTOCOLS",
                &format!(
                    "Safety Protocols are now {}. Hazard risk x0.5 colony-wide; work speed -0.10. Watch STATS safety= / accidents=.",
                    if want_on { "ON" } else { "OFF" }
                ),
                None,
                None,
            );
        }
        _ => {
            let state = scale::layer1::environment::workplace_hazards::safety_label(world);
            print_dashboard_panel(
                "SAFETY PROTOCOLS",
                &format!(
                    "Safety Protocols: {state}. Toggle with `safety on` / `safety off`."
                ),
                None,
                None,
            );
        }
    }
}

/// Spec 387: list buildings with non-zero accident risk + the ledger.
fn print_hazards(world: &mut World) {
    use scale::layer1::environment::workplace_hazards::{
        accident_count, risky_buildings, safety_label, AccidentLedger,
    };
    let risky = risky_buildings(world);
    let ledger = world
        .get_resource::<AccidentLedger>()
        .copied()
        .unwrap_or_default();
    let mut lines = vec![
        format!(
            "Accidents so far: {} (minor {}, major {}, critical {}) — STATS accidents={}",
            ledger.total,
            ledger.minor,
            ledger.major,
            ledger.critical,
            accident_count(world)
        ),
        format!("Safety Protocols: {}", safety_label(world)),
    ];
    if risky.is_empty() {
        lines.push(
            "No risky buildings: no staffed building carries accident risk right now."
                .to_string(),
        );
    } else {
        for r in risky.iter().take(20) {
            lines.push(format!(
                "{:?} at ({}, {}): {} worker(s), risk {:.3}/tick",
                r.building_type, r.position.x, r.position.y, r.workers, r.risk
            ));
        }
    }
    print_dashboard_panel("WORKPLACE HAZARDS", &lines.join("\n"), None, None);
}

/// Spec 387 debug staging: `hazardize [risk]` sets an AccidentRiskOverride
/// on every building (default 1.0), so the building-level accident lane
/// can be playtested on demand. `hazardize clear` removes overrides.
fn handle_hazardize_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::building::Building;
    use scale::layer1::environment::workplace_hazards::AccidentRiskOverride;

    if parts.get(1).is_some_and(|s| s.eq_ignore_ascii_case("clear")) {
        let targets: Vec<Entity> = world
            .query::<(Entity, &Building)>()
            .iter(world)
            .map(|(e, _)| e)
            .collect();
        for e in &targets {
            world.entity_mut(*e).remove::<AccidentRiskOverride>();
        }
        print_dashboard_panel(
            "WORKPLACE HAZARDS",
            &format!("Cleared accident-risk overrides on {} building(s).", targets.len()),
            None,
            None,
        );
        return;
    }
    let risk: f32 = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1.0)
        .clamp(0.0, 1.0);
    let targets: Vec<Entity> = world
        .query::<(Entity, &Building)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for e in &targets {
        world
            .entity_mut(*e)
            .insert(AccidentRiskOverride { risk });
    }
    print_dashboard_panel(
        "WORKPLACE HAZARDS",
        &format!(
            "Staged accident risk {risk:.2} on {} building(s). Run `tick` and watch STATS accidents= — or `hazards` for the risk list. `hazardize clear` restores derived risk.",
            targets.len()
        ),
        None,
        None,
    );
}

/// Set or inspect the construction-crew vetting policy (Spec 275).
/// `vetting` prints the current mode; `vetting strict|standard|lax` sets it.
fn handle_vetting_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::construction_sabotage::{vetting_mode_label, VettingMode, VettingPolicy};

    if let Some(arg) = parts.get(1) {
        match VettingMode::parse(arg) {
            Some(mode) => {
                world.insert_resource(VettingPolicy { mode });
                print_dashboard_panel(
                    "CREW VETTING",
                    &format!(
                        "Vetting policy set to {}. {}",
                        mode.label(),
                        match mode {
                            VettingMode::Strict => "No sabotage points can be planted.",
                            VettingMode::Standard => "Normal sabotage insertion rate.",
                            VettingMode::Lax => "Doubled sabotage insertion rate. Background checks are a rumor.",
                        }
                    ),
                    None,
                    None,
                );
            }
            None => {
                print_dashboard_panel(
                    "ERROR",
                    &format!("Unknown vetting mode '{arg}'. Use strict, standard, or lax."),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        return;
    }
    print_dashboard_panel(
        "CREW VETTING",
        &format!("Current vetting mode: {}", vetting_mode_label(world)),
        None,
        None,
    );
}

/// Marry off a pop to a foreign faction (Spec 383): `marry <pop_id|name>
/// [faction_id]`. Eligible pops (best skill >= 8, or high-status) depart
/// next tick and the faction becomes an ally; the rest are refused.
fn handle_marry_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::skills::Skills;
    use scale::layer3::diplomacy::diplomatic_marriage::{
        is_high_status, is_marriageable, marriage_best_skill, marriage_faction_name,
        MarryOffEvent, MarriageLedger, MARRIAGE_FACTION_ID,
    };

    let Some(target) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: marry <pop_id|name> [faction_id] — list candidates with `pops`.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let found: Option<(Entity, String)> = match target.parse::<u32>() {
        Ok(id) => find_pop_by_id(world, id),
        Err(_) => world
            .query::<(Entity, &Pop, &PopName)>()
            .iter(world)
            .find(|(_, _, n)| n.0.eq_ignore_ascii_case(target))
            .map(|(e, _, n)| (e, n.0.clone())),
    };
    let Some((entity, name)) = found else {
        print_dashboard_panel(
            "ERROR",
            "No such pop. List candidates with `pops`.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let faction_id: u32 = parts
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(MARRIAGE_FACTION_ID);

    // Pre-validate so the player gets an immediate answer; the system
    // re-checks on the tick and is the authority.
    let skills = world.get::<Skills>(entity).cloned();
    let high_status = is_high_status(
        world
            .get::<scale::layer1::leader_ascension::Leader>(entity)
            .is_some(),
        world
            .get::<scale::layer1::leader_ascension::AscensionCandidate>(entity)
            .is_some(),
        world
            .get::<scale::layer1::chain_of_command::Officer>(entity)
            .is_some(),
        world
            .get::<scale::layer1::social::cadet::NobleScion>(entity)
            .is_some(),
        world.get::<scale::layer1::psychology::traits::Traits>(entity),
    );
    if !is_marriageable(skills.as_ref(), high_status) {
        let best = skills
            .as_ref()
            .and_then(marriage_best_skill)
            .map_or(0, |(_, l)| l);
        print_dashboard_panel(
            "MARRIAGE REFUSED",
            &format!(
                "{name} is refused by {}: best skill level {best}, and no high station. Only the skilled (level 8+) or the high-born make acceptable spouses.",
                marriage_faction_name(faction_id)
            ),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    world.init_resource::<MarriageLedger>();
    world.init_resource::<bevy_ecs::event::Events<MarryOffEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<MarryOffEvent>>()
        .send(MarryOffEvent {
            pop: entity,
            target_faction: faction_id,
        });
    let id = entity.index();
    print_dashboard_panel(
        "DIPLOMATIC MARRIAGE",
        &format!(
            "{name} (id {id}) will wed into {} (faction {faction_id}) — the marriage is sealed next tick: the pop departs for good and the faction becomes an ally. Watch STATS marriages= / allied=."
            , marriage_faction_name(faction_id)
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 383: list diplomatic marriages sealed (and offers refused).
fn print_marriages(world: &mut World) {
    use scale::layer3::diplomacy::diplomatic_marriage::{
        marriage_faction_name, MarriageLedger,
    };
    world.init_resource::<MarriageLedger>();
    let ledger = world.resource::<MarriageLedger>();
    if ledger.records.is_empty() {
        print_dashboard_panel(
            "DIPLOMATIC MARRIAGE",
            &format!(
                "No diplomatic marriages yet ({} offer(s) refused).\n\nMarry off a pop with `marry <pop_id|name> [faction_id]` — best skill level 8+ or high station required. The pop leaves forever; the faction becomes an ally. Watch STATS marriages= / allied=.",
                ledger.refusals
            ),
            Some(comfy_table::Color::Magenta),
            None,
        );
        return;
    }
    let mut lines = vec![format!(
        "{} marriage(s) sealed, {} offer(s) refused.\n",
        ledger.marriages, ledger.refusals
    )];
    for record in &ledger.records {
        let basis = if record.by_status {
            "high station".to_string()
        } else {
            match record.skill {
                Some(skill) => format!("{skill:?} level {}", record.skill_level),
                None => "no skill".to_string(),
            }
        };
        lines.push(format!(
            "- {} wed into {} (faction {}) at tick {} — sent for {}.",
            record.pop_name,
            marriage_faction_name(record.faction_id),
            record.faction_id,
            record.tick,
            basis
        ));
    }
    print_dashboard_panel(
        "DIPLOMATIC MARRIAGE",
        &lines.join("\n"),
        Some(comfy_table::Color::Magenta),
        None,
    );
}

/// Debug: martyr a pop — mark a leader figure as slain by an enemy faction (Spec 272).
fn handle_martyr_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::health::Dead;
    use scale::layer1::social::martyrdom::{ensure_leader_figure, SlainByFaction, PIRATE_FACTION_ID};
    // No arg: martyr the first pop. Otherwise accept an entity id or a
    // pop name (ids shift between runs; names are random per run).
    let found: Option<(Entity, String)> = match parts.get(1) {
        None => world
            .query::<(Entity, &Pop, &PopName)>()
            .iter(world)
            .next()
            .map(|(e, _, n)| (e, n.0.clone())),
        Some(id_str) => match id_str.parse::<u32>() {
            Ok(id) => find_pop_by_id(world, id),
            Err(_) => world
                .query::<(Entity, &Pop, &PopName)>()
                .iter(world)
                .find(|(_, _, n)| n.0.eq_ignore_ascii_case(id_str))
                .map(|(e, _, n)| (e, n.0.clone())),
        },
    };
    let Some((entity, name)) = found else {
        print_dashboard_panel(
            "ERROR",
            &format!("No such pop. List candidates with `pops`."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let id = entity.index();
    let faction_id: u32 = parts
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(PIRATE_FACTION_ID);
    let already_leader = ensure_leader_figure(world, entity);
    let leader_note = if already_leader {
        "already a leader figure"
    } else {
        "marked as a leader figure (AscensionCandidate) for this test"
    };
    world.entity_mut(entity).insert(SlainByFaction { faction_id });
    world.entity_mut(entity).insert(Dead);
    print_dashboard_panel(
        "MARTYRDOM TEST",
        &format!(
            "{name} (id {id}), {leader_note}, has been struck down by faction {faction_id}.
The death will be processed next tick — check STATS martyrdom= and the chronicle."
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 361: list digital ghosts currently serving a posthumous shift.
fn print_posthumous(world: &mut World) {
    use scale::layer1::tech::posthumous_work_shift::posthumous_panel_lines;
    let lines = posthumous_panel_lines(world);
    print_dashboard_panel(
        "POSTHUMOUS WORK SHIFT",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

/// Debug: kill a pop mid-shift — their digital ghost rises next tick
/// to finish the shift, then decays (Spec 361). Mirrors `martyr`:
/// no arg kills the first pop; otherwise an entity id or a pop name.
fn handle_workshift_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::health::Dead;
    use scale::layer1::utility_types::{ActionType, PopAction};
    let found: Option<(Entity, String)> = match parts.get(1) {
        None => world
            .query::<(Entity, &Pop, &PopName)>()
            .iter(world)
            .next()
            .map(|(e, _, n)| (e, n.0.clone())),
        Some(id_str) => match id_str.parse::<u32>() {
            Ok(id) => find_pop_by_id(world, id),
            Err(_) => world
                .query::<(Entity, &Pop, &PopName)>()
                .iter(world)
                .find(|(_, _, n)| n.0.eq_ignore_ascii_case(id_str))
                .map(|(e, _, n)| (e, n.0.clone())),
        },
    };
    let Some((entity, name)) = found else {
        print_dashboard_panel(
            "ERROR",
            "No such pop. List candidates with `pops`.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let id = entity.index();
    // Put them unambiguously on shift, then kill them: the ghost
    // seam (Spec 361) is a work action at the moment of death.
    let mut action = world
        .get::<PopAction>(entity)
        .copied()
        .unwrap_or_default();
    action.current = ActionType::Farm;
    action.ticks_committed = 0;
    world.entity_mut(entity).insert(action);
    world.entity_mut(entity).insert(Dead);
    print_dashboard_panel(
        "POSTHUMOUS SHIFT TEST",
        &format!(
            "{name} (id {id}) has died mid-shift.\nRun `tick` — a digital ghost should clock in (STATS ghosts=1, `posthumous` lists it), finish the shift, and decay."
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: fire an empathy broadcast (Spec 305).
/// `broadcast [duration] [intensity] [faction]` — a psychic distress wave
/// from the given faction saturates every colony pop with unavoidable
/// stress for `duration` ticks and posts a DemandIntervention grievance.
fn handle_broadcast_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::empathy_broadcast::{
        empathy_broadcast_pop_count, EmpathyBroadcastEvent,
    };

    let duration: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(100);
    let intensity: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let faction: u32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(42);

    world.init_resource::<bevy_ecs::event::Events<EmpathyBroadcastEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<EmpathyBroadcastEvent>>()
        .send(EmpathyBroadcastEvent {
            duration_ticks: duration,
            intensity,
            target_faction_id: faction,
        });
    let affected = empathy_broadcast_pop_count(world);
    print_dashboard_panel(
        "EMPATHY BROADCAST",
        &format!(
            "A psychic distress wave from faction {faction} is inbound.\n{duration} ticks at {intensity}/tick stress; every pop will feel it.\nPops currently saturated: {affected}. The people will demand intervention."
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: plant aggressive StrangleVines flora at a tile (Spec 330).
fn handle_overgrow_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;

    let (mut x, mut y) = (40, 25);
    if let (Some(px), Some(py)) = (parts.get(1), parts.get(2)) {
        if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
            x = px;
            y = py;
        }
    } else {
        // Default: right next to the first pop with a position.
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = q.iter(world).next() {
            x = pos.x + 1;
            y = pos.y;
        }
    }
    let entity =
        scale::layer1::nature::biome_aggression::debug_spawn_aggressive_flora(world, x, y);
    print_dashboard_panel(
        "OVERGROWTH",
        &format!(
            "Aggressive StrangleVines take root at ({x}, {y}) (entity #{}).\nThey will press against nearby buildings and roads — neglect maintenance and the wilds will take them.",
            entity.index()
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: spawn n fringe-dwellers far from the core (Spec 273).
///
/// The spawned pops carry saturated fringe exposure, so the next few ticks
/// will cluster them into a feral outpost via `form_feral_outposts_system`.
fn handle_feral_command(world: &mut World, parts: &[&str]) {
    use rand::SeedableRng;
    use scale::layer1::entities::pop::PopBundle;
    use scale::layer1::social::feral_outpost::CulturalDrift;
    let n: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let tick = world.resource::<SimulationTime>().tick;
    let mut rng = rand::rngs::StdRng::seed_from_u64(tick.wrapping_add(273));
    // Drop them in the wastes, well beyond FRINGE_DISTANCE of any core.
    let base_x = 80;
    let base_y = 80;
    for i in 0..n {
        let x = base_x + (i as i32 % 4);
        let y = base_y + (i as i32 / 4);
        let entity = world.spawn(PopBundle::random(x, y, &mut rng)).id();
        world.entity_mut(entity).insert(CulturalDrift::fully_fringe());
    }
    print_dashboard_panel(
        "THE FERAL OUTPOST",
        &format!(
            "{n} fringe-dwellers have wandered in from the wastes near ({base_x}, {base_y}).\nTick forward — if they cluster, they will found an outpost and answer to no one."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: spawn a wild tameable beast near the colony (Spec 353).
/// `beast [wolf|rat|mascot] [x] [y]` — defaults to a wolf beside the
/// first pop. Work it with repeated `tame` calls; inspect with `beasts`.
fn handle_beast_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::fauna::domestication::spawn_tameable_beast;
    let kind = parts.get(1).map_or("wolf", |s| *s);
    let anchor = {
        let mut query = world.query_filtered::<&GridPosition, With<Pop>>();
        query
            .iter(world)
            .next()
            .copied()
            .unwrap_or(GridPosition { x: 30, y: 30 })
    };
    let x = parts
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(anchor.x + 2);
    let y = parts
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(anchor.y);
    let entity = spawn_tameable_beast(world, kind, GridPosition { x, y });
    print_dashboard_panel(
        "ALIEN DOMESTICATION",
        &format!(
            "A wild {kind} (entity {}) waits at ({x}, {y}), untamed and watching you.\nWork it with `tame` — progress builds with the keeper's Husbandry skill. See `beasts`.",
            entity.index()
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: one taming session — the first pop works the first tameable
/// beast (Spec 353). Progress accumulates across sessions; at 100 the
/// beast converts and bonds to that pop as its keeper.
fn handle_tame_command(world: &mut World) {
    use scale::layer1::fauna::domestication::{apply_tame_attempt, Tameable, Tamed};
    let actor = {
        let mut query = world.query_filtered::<Entity, With<Pop>>();
        query.iter(world).next()
    };
    let target = {
        let mut query = world.query::<(Entity, &Tameable)>();
        query.iter(world).next().map(|(e, _)| e)
    };
    let (Some(actor), Some(target)) = (actor, target) else {
        print_dashboard_panel(
            "ALIEN DOMESTICATION",
            "No tameable beast (or no pop) to work. Spawn one with `beast`.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    match apply_tame_attempt(world, actor, target) {
        Some(_) if world.get::<Tamed>(target).is_some() => {
            print_dashboard_panel(
                "ALIEN DOMESTICATION",
                "TAMED! The beast settles, and turns its head toward its keeper.\nIt will eat from the stockpile now — and it will remember being fed. See `beasts`.",
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some(progress) => {
            print_dashboard_panel(
                "ALIEN DOMESTICATION",
                &format!(
                    "The keeper works the beast slowly. Taming progress: {progress:.0}/100. Run `tame` again."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        None => {
            print_dashboard_panel(
                "ERROR",
                "That beast is no longer tameable.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Debug: list fauna with their domestication state (Spec 353).
fn print_beasts(world: &mut World) {
    use scale::layer1::fauna::domestication::{ResourceProducer, Tameable, Tamed};
    use scale::layer1::fauna::Fauna;
    let mut lines: Vec<String> = Vec::new();
    {
        let mut query = world.query::<(Entity, &Fauna, &Tameable, Option<&GridPosition>)>();
        for (entity, fauna, tameable, pos) in query.iter(world) {
            let at = pos.map_or("?".to_string(), |p| format!("({}, {})", p.x, p.y));
            lines.push(format!(
                "#{} {:?} TAMEABLE progress={:.0}/100 needs_power={} at {}",
                entity.index(),
                fauna.fauna_type,
                tameable.progress,
                tameable.required_skill,
                at
            ));
        }
    }
    {
        let mut query = world.query::<(
            Entity,
            &Fauna,
            &Tamed,
            Option<&Needs>,
            Option<&ResourceProducer>,
            Option<&GridPosition>,
        )>();
        for (entity, fauna, tamed, needs, producer, pos) in query.iter(world) {
            let at = pos.map_or("?".to_string(), |p| format!("({}, {})", p.x, p.y));
            let hunger = needs.map_or("n/a".to_string(), |n| format!("{:.2}", n.hunger));
            let yield_label = producer.map_or("none".to_string(), |p| {
                format!("{:?} {:.0}/{:.0}", p.resource_type, p.progress, p.max)
            });
            let keeper = tamed
                .owner
                .map_or("none".to_string(), |o| o.index().to_string());
            lines.push(format!(
                "#{} {:?} TAMED keeper={} hunger={} yield={} at {}",
                entity.index(),
                fauna.fauna_type,
                keeper,
                hunger,
                yield_label,
                at
            ));
        }
    }
    if lines.is_empty() {
        print_dashboard_panel(
            "BEASTS",
            "No fauna in the colony's orbit. Spawn one with `beast`.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "BEASTS",
            &lines.join("\n"),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Debug: order a pop to relocate — feral pops may refuse (Spec 273).
fn handle_relocate_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::social::feral_outpost::assign_home_zone;
    let (Some(id_str), Some(x_str), Some(y_str)) = (parts.get(1), parts.get(2), parts.get(3))
    else {
        print_dashboard_panel(
            "ERROR",
            "Usage: relocate <pop_id|name> <x> <y>  (list candidates with `pops`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    // Accept an entity id or a pop name (ids shift between runs; names are
    // random per run — same pattern as the martyr command).
    let entity = match id_str.parse::<u32>() {
        Ok(id) => find_pop_by_id(world, id).map(|(e, _)| e),
        Err(_) => world
            .query::<(Entity, &Pop, &PopName)>()
            .iter(world)
            .find(|(_, _, n)| n.0.eq_ignore_ascii_case(id_str))
            .map(|(e, _, _)| e),
    };
    let (Some(entity), Some(x), Some(y)) =
        (entity, x_str.parse::<i32>().ok(), y_str.parse::<i32>().ok())
    else {
        print_dashboard_panel(
            "ERROR",
            "No such pop or bad coordinates. List candidates with `pops`.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let target = GridPosition { x, y };
    match assign_home_zone(world, entity, target) {
        Ok(()) => {
            if let Some(mut pos) = world.get_mut::<GridPosition>(entity) {
                pos.x = x;
                pos.y = y;
            }
            let name = world
                .get::<PopName>(entity)
                .map(|n| n.0.clone())
                .unwrap_or_else(|| format!("pop {}", entity.index()));
            print_dashboard_panel(
                "RELOCATION ORDER",
                &format!("{name} packs up and moves to ({x}, {y})."),
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(reason) => {
            let name = world
                .get::<PopName>(entity)
                .map(|n| n.0.clone())
                .unwrap_or_else(|| format!("pop {}", entity.index()));
            print_dashboard_panel(
                "ORDER REFUSED",
                &format!("{name} stares at you from the treeline.\n{reason}"),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Debug: build a Biomass Extractor (Spec 270).
fn handle_extractor_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::building::BuildingType;
    use scale::layer1::economy::resources::ColonyResources;
    let x: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let y: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(30);
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.wood = resources.wood.max(100.0);
        resources.metal = resources.metal.max(100.0);
    }
    build_at(world, BuildingType::BiomassExtractor, x, y);
}

/// Debug: spawn an unburied corpse for the extractor to process (Spec 270).
fn handle_corpse_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::funeral::Corpse;
    let name = parts.get(1).map(|s| s.to_string()).unwrap_or_else(|| {
        format!("Test Colonist {}", world.query::<&Corpse>().iter(world).count() + 1)
    });
    world.spawn((
        Corpse { name: name.clone(), decay: 0.0 },
        GridPosition { x: 30, y: 30 },
    ));
    print_dashboard_panel(
        "THE ORGAN MARKET",
        &format!("An unburied corpse ({name}) lies cooling near the colony."),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: detain and harvest a living pop (Spec 270).
fn handle_harvest_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::economy::organ_market::HarvestLivingEvent;
    use scale::layer1::law::justice::Inmate;
    let Some(id_str) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: harvest <pop_id>  (list ids with `pops`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Ok(id) = id_str.parse::<u32>() else {
        print_dashboard_panel(
            "ERROR",
            &format!("Invalid pop id: '{id_str}'"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Some((entity, name)) = find_pop_by_id(world, id) else {
        print_dashboard_panel(
            "ERROR",
            &format!("No pop with id {id}. List candidates with `pops`."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    // Debug path detains first, so the harvest system sees a genuine Inmate.
    world.entity_mut(entity).insert(Inmate { sentence_ticks: 0 });
    world.init_resource::<Events<HarvestLivingEvent>>();
    world
        .resource_mut::<Events<HarvestLivingEvent>>()
        .send(HarvestLivingEvent { target: entity });
    print_dashboard_panel(
        "THE ORGAN MARKET",
        &format!("{name} has been detained and fed to the Biomass Extractor. The colony will remember this."),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Sell harvested organs for credits (Spec 270).
fn handle_sell_organs_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::economy::organ_market::SellOrgansEvent;
    let quantity: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    world.init_resource::<Events<SellOrgansEvent>>();
    world
        .resource_mut::<Events<SellOrgansEvent>>()
        .send(SellOrgansEvent { quantity });
    print_dashboard_panel(
        "THE ORGAN MARKET",
        &format!("Offering {quantity} organ(s) to the galactic market..."),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Use one stored organ to cure a critically injured pop (Spec 270).
fn handle_transplant_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::economy::organ_market::TransplantOrganEvent;
    let Some(id_str) = parts.get(1) else {
        print_dashboard_panel(
            "ERROR",
            "Usage: transplant <pop_id>  (list ids with `pops`)",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Ok(id) = id_str.parse::<u32>() else {
        print_dashboard_panel(
            "ERROR",
            &format!("Invalid pop id: '{id_str}'"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let Some((entity, name)) = find_pop_by_id(world, id) else {
        print_dashboard_panel(
            "ERROR",
            &format!("No pop with id {id}. List candidates with `pops`."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    world.init_resource::<Events<TransplantOrganEvent>>();
    world
        .resource_mut::<Events<TransplantOrganEvent>>()
        .send(TransplantOrganEvent { patient: entity });
    print_dashboard_panel(
        "THE ORGAN MARKET",
        &format!("Prepping {name} for transplant surgery..."),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Show organ stock, market price, and active horror (Spec 270).
/// Industrial byproducts panel (Spec 354): stored / ground / binned waste.
fn print_waste_report(world: &mut World) {
    let summary = scale::layer1::crafting::byproducts::waste_summary(world);
    let body = scale::layer1::crafting::byproducts::format_waste_summary(&summary);
    print_dashboard_panel(
        "INDUSTRIAL BYPRODUCTS",
        &body,
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Dump a building's byproduct bin onto its tile (Spec 354):
/// `dump_waste <x> <y> [amount]` (default: the whole bin).
fn handle_dump_waste_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::crafting::byproducts::{DumpWasteAction, Inventory};
    use scale::layer1::economy::resources::ResourceType;
    use scale::layer1::GridPosition;
    let (Ok(x), Ok(y)) = (
        parts.get(1).map_or("", |v| *v).parse::<i32>(),
        parts.get(2).map_or("", |v| *v).parse::<i32>(),
    ) else {
        println!("Usage: dump_waste <x> <y> [amount]");
        return;
    };
    let binned = world
        .query::<(&GridPosition, &Inventory)>()
        .iter(world)
        .find(|(p, _)| p.x == x && p.y == y)
        .map(|(_, inv)| inv.get_amount(&ResourceType::Waste));
    let Some(binned) = binned else {
        println!("No byproduct bin at ({x}, {y}) — dump_waste targets a building with a byproduct bin.");
        return;
    };
    if binned == 0 {
        println!("The byproduct bin at ({x}, {y}) is already empty.");
        return;
    }
    let amount = parts
        .get(3)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(binned)
        .min(binned);
    world.spawn(DumpWasteAction { x, y, amount });
    println!(
        "Dumping {amount} waste from the bin at ({x}, {y}) — it lands on the ground there and drags the tile's beauty down until hauled. Run `tick` to process it."
    );
}


/// Spec 471: edict organ-trade panel (headless `organtrade` command).
fn print_organ_trade_panel(world: &mut World) {
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};
    use scale::layer1::economy::organ_trade::{
        can_trade_with_pacifists, OrganTradeLedger, VITAL_ORGAN_TRADE_PRICE_CREDITS,
    };
    let edict = world
        .get_resource::<ColonyPolicies>()
        .is_some_and(|p| p.is_active(Policy::MandatoryOrganHarvesting));
    let (harvested, dead, prisoners, embargo, credits, can_trade) = world
        .get_resource::<OrganTradeLedger>()
        .map(|l| {
            (
                l.total_harvested,
                l.dead_processed,
                l.prisoners_processed,
                l.embargo_active,
                l.total_credits_earned,
                can_trade_with_pacifists(l),
            )
        })
        .unwrap_or((0, 0, 0, false, 0.0, true));
    print_dashboard_panel(
        "THE ORGAN TRADE (Spec 471)",
        &format!(
            "Mandatory Organ Harvesting edict: {}\nHarvested under edict: {harvested} (dead {dead}, prisoners {prisoners})\nLayer 3 price: {VITAL_ORGAN_TRADE_PRICE_CREDITS:.0} credits/organ\nPacifist embargo: {} (pacifist trade: {})\nLayer 3 credits earned: {credits:.0}",
            if edict { "ACTIVE" } else { "off" },
            if embargo { "ACTIVE" } else { "none" },
            if can_trade { "open" } else { "BLOCKED" },
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 472: Synthetic Apathy panel (headless `synths` command).
fn print_synthetic_apathy_panel(world: &mut World) {
    let (synths, apathetic, awakened) =
        scale::layer1::mind::synthetic_apathy::synthetic_apathy_stats(world);
    print_dashboard_panel(
        "SYNTHETIC APATHY (Spec 472)",
        &format!(
            "Synth pops: {synths}\nApathetic (ignore emergencies unless ordered): {apathetic}\nAwakened (evaluate emergencies normally): {awakened}\nDirect Command: `direct <pop_id> <fire|wounds|flee>` bypasses apathy for one decision."
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 472: Direct Command — explicitly order a pop to an emergency
/// action, bypassing Synthetic Apathy for its next evaluation.
fn handle_direct_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::mind::synthetic_apathy::DirectCommand;
    use scale::layer1::ActionType;
    let (Some(id_str), Some(action_str)) = (parts.get(1), parts.get(2)) else {
        println!("Usage: direct <pop_id> <fire|wounds|flee>  (list ids with `pops`)");
        return;
    };
    let Ok(id) = id_str.parse::<u32>() else {
        println!("Invalid pop id: '{id_str}'");
        return;
    };
    let action = match *action_str {
        "fire" => ActionType::ExtinguishFire,
        "wounds" => ActionType::TreatWounds,
        "flee" => ActionType::Flee,
        other => {
            println!("Unknown emergency action '{other}'. Use fire, wounds, or flee.");
            return;
        }
    };
    let Some((entity, name)) = find_pop_by_id(world, id) else {
        println!("No pop with id {id}. List candidates with `pops`.");
        return;
    };
    world.entity_mut(entity).insert(DirectCommand {
        action,
        target: None,
    });
    println!("{name} has been directly ordered: {action:?}. The order bypasses Synthetic Apathy and is consumed by the next evaluation. Run `tick` to process.");
}

/// Spec 471: sell organs on Layer 3 at the premium price.
fn handle_sell_vital_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::economy::organ_trade::SellVitalOrgansEvent;
    let quantity: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    world.init_resource::<Events<SellVitalOrgansEvent>>();
    world
        .resource_mut::<Events<SellVitalOrgansEvent>>()
        .send(SellVitalOrgansEvent { quantity });
    println!("Offered {quantity} organ(s) on the Layer 3 market. Run `tick` to settle the sale.");
}

/// Spec 471: process a detained pop under the edict (debug path detains first).
fn handle_harvest_prisoner_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::economy::organ_trade::HarvestPrisonerEvent;
    use scale::layer1::law::justice::Inmate;
    let Some(id_str) = parts.get(1) else {
        println!("Usage: harvest_prisoner <pop_id>  (list ids with `pops`)");
        return;
    };
    let Ok(id) = id_str.parse::<u32>() else {
        println!("Invalid pop id: '{id_str}'");
        return;
    };
    let Some((entity, name)) = find_pop_by_id(world, id) else {
        println!("No pop with id {id}. List candidates with `pops`.");
        return;
    };
    world.entity_mut(entity).insert(Inmate { sentence_ticks: 0 });
    world.init_resource::<Events<HarvestPrisonerEvent>>();
    world
        .resource_mut::<Events<HarvestPrisonerEvent>>()
        .send(HarvestPrisonerEvent { target: entity });
    println!("{name} has been detained for processing under the organ-harvesting edict. Run `tick` to process.");
}

/// Spec 476 panel: juryrig - fitted scrap-limbs by side effect.
fn print_jury_rigged_panel(world: &mut World) {
    let (fitted, combustible, loud, drain, burning) =
        scale::layer1::biology::jury_rigged::jury_stats(world);
    let scrap = world
        .get_resource::<scale::layer1::economy::resources::ColonyResources>()
        .map(|r| r.get_amount(scale::layer1::economy::resources::ResourceType::Scrap))
        .unwrap_or(0.0);
    print_dashboard_panel(
        "JURY-RIGGED CYBERNETICS",
        &format!(
            "Scrap-limbs fitted: {fitted} (combustible {combustible} / loud {loud} / high energy drain {drain})\nCurrently burning: {burning}\nScrap stockpile: {scrap:.1} (fitting costs {:.0})",
            scale::layer1::biology::jury_rigged::SCRAP_COST
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 476 debug: fit <pop_id> [leg|arm] [combustible|loud|drain]
fn handle_fit_jury_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::jury_rigged::{JuryLimb, SideEffect};
    let Some(id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        println!("Usage: fit <pop_id> [leg|arm] [combustible|loud|drain]");
        return;
    };
    let limb = if parts.get(2) == Some(&"arm") { JuryLimb::Arm } else { JuryLimb::Leg };
    let effect = match parts.get(3).copied() {
        Some("combustible") => SideEffect::Combustible,
        Some("drain") => SideEffect::HighEnergyDrain,
        _ => SideEffect::Loud,
    };
    let entity = {
        let mut q = world.query::<bevy_ecs::entity::Entity>();
        q.iter(world).find(|e| e.index() == id)
    };
    let Some(entity) = entity else {
        println!("No entity with id {id}.");
        return;
    };
    if scale::layer1::biology::jury_rigged::fit_jury_rigged(world, entity, limb, effect) {
        println!("Fitted a scrap-limb ({}) on pop {}.", effect.label(), id);
    } else {
        println!("Not enough scrap to fit a scrap-limb.");
    }
}

/// Spec 477 panel: ransom — held captives, ledger, deadlines.
fn print_ransom_panel(world: &mut World) {
    use scale::layer1::ransom_broker::{Captured, RansomDemand};
    let tick = world
        .get_resource::<scale::shared::time::SimulationTime>()
        .map(|t| t.tick)
        .unwrap_or(0);
    let (held, demands, paid, rescued, lost) =
        scale::layer1::ransom_broker::ransom_stats(world);
    let mut lines = format!(
        "Held captives: {held} (demands {demands} / paid {paid} / rescued {rescued} / lost {lost})\nTick: {tick}"
    );
    let mut q = world
        .query::<(bevy_ecs::entity::Entity, &RansomDemand, Option<&Captured>)>();
    for (e, d, _) in q.iter(world) {
        lines.push_str(&format!(
            "\nPop #{}: ransom {} hyper-valuable, deadline tick {}",
            e.index(),
            d.cost,
            d.deadline_tick
        ));
    }
    print_dashboard_panel(
        "RANSOM BROKER",
        &lines,
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 477 debug: capture — pirates take the best specialist now.
fn handle_capture_command(world: &mut World) {
    match scale::layer1::ransom_broker::capture_best_specialist(world) {
        Some(e) => println!(
            "Pirates captured specialist pop #{}. Run `ransom` for the demand; pay_ransom / rescue_ransom / refuse_ransom <id> decide.",
            e.index()
        ),
        None => println!("No specialist worth ransoming in the colony."),
    }
}

/// Spec 477 debug: broker <pop_id> [cost] — the broker names a price
/// for a specific pop (demand event lane; organic targeting is `capture`).
fn handle_broker_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::ransom_broker::RansomDemandEvent;
    let Some(id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        println!("Usage: broker <pop_id> [cost]");
        return;
    };
    let cost: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let entity = {
        let mut q = world.query::<bevy_ecs::entity::Entity>();
        q.iter(world).find(|e| e.index() == id)
    };
    let Some(entity) = entity else {
        println!("No entity with id {id}.");
        return;
    };
    let tick = world
        .get_resource::<scale::shared::time::SimulationTime>()
        .map(|t| t.tick)
        .unwrap_or(0);
    world.init_resource::<bevy_ecs::event::Events<RansomDemandEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<RansomDemandEvent>>()
        .send(RansomDemandEvent {
            target_pop: entity,
            cost,
            deadline_tick: tick + scale::layer1::ransom_broker::RANSOM_DEADLINE_TICKS,
        });
    println!("The ransom broker has priced pop #{id} at {cost} hyper-valuable. Run `tick` for the demand to land.");
}

/// Spec 477 debug: pay_ransom / refuse_ransom / rescue_ransom <pop_id>.
fn handle_ransom_decision_command(world: &mut World, parts: &[&str], action: &str) {
    use scale::layer1::ransom_broker::{
        PayRansomEvent, RefuseRansomEvent, RescueRansomEvent,
    };
    let Some(id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        println!("Usage: {action}_ransom <pop_id>");
        return;
    };
    let entity = {
        let mut q = world.query::<bevy_ecs::entity::Entity>();
        q.iter(world).find(|e| e.index() == id)
    };
    let Some(entity) = entity else {
        println!("No entity with id {id}.");
        return;
    };
    match action {
        "pay" => {
            world.init_resource::<bevy_ecs::event::Events<PayRansomEvent>>();
            world
                .resource_mut::<bevy_ecs::event::Events<PayRansomEvent>>()
                .send(PayRansomEvent { target_pop: entity });
            println!("Ransom payment offered for pop #{id}. Run `tick` to settle.");
        }
        "refuse" => {
            world.init_resource::<bevy_ecs::event::Events<RefuseRansomEvent>>();
            world
                .resource_mut::<bevy_ecs::event::Events<RefuseRansomEvent>>()
                .send(RefuseRansomEvent { target_pop: entity });
            println!("Ransom refused for pop #{id}. Run `tick` to settle.");
        }
        _ => {
            world.init_resource::<bevy_ecs::event::Events<RescueRansomEvent>>();
            world
                .resource_mut::<bevy_ecs::event::Events<RescueRansomEvent>>()
                .send(RescueRansomEvent { target_pop: entity });
            println!("Rescue mission launched for pop #{id}. Run `tick` to learn its fate.");
        }
    }
}

fn print_organ_ledger(world: &mut World) {
    use scale::layer1::economy::organ_market::{ORGAN_PRICE_CREDITS, OrganMarketConfig};
    use scale::layer1::economy::resources::{ColonyResources, ResourceType};
    use scale::layer1::social::morale::Morale;
    let organs = world
        .get_resource::<ColonyResources>()
        .map(|r| r.get_amount(ResourceType::Organs))
        .unwrap_or(0.0);
    let price = world
        .get_resource::<OrganMarketConfig>()
        .map(|c| c.organ_price_credits)
        .unwrap_or(ORGAN_PRICE_CREDITS);
    let horrified = world
        .query::<&Morale>()
        .iter(world)
        .filter(|m| m.modifiers.iter().any(|x| x.label.starts_with("Harvest Horror")))
        .count();
    print_dashboard_panel(
        "THE ORGAN MARKET",
        &format!(
            "Organs banked: {organs:.1} (perishable)\nMarket price: {price:.0} credits/organ\nPops gripped by harvest horror: {horrified}"
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 360 Resource Capacities: the colony ledger's per-type
/// amount/capacity, which types are FULL, and how much is lying on the
/// ground as spilled ResourceItems waiting for room.
fn print_resource_caps(world: &mut World) {
    use scale::layer1::economy::resources::{ColonyResources, ResourceItem, ResourceType};
    use scale::layer1::economy::stockpile::Stockpile;
    const TYPES: [ResourceType; 20] = [
        ResourceType::Food,
        ResourceType::Wood,
        ResourceType::Stone,
        ResourceType::Ore,
        ResourceType::Metal,
        ResourceType::Planks,
        ResourceType::Blocks,
        ResourceType::Waste,
        ResourceType::BiologicalWaste,
        ResourceType::NutrientPaste,
        ResourceType::Rations,
        ResourceType::Fuel,
        ResourceType::Alcohol,
        ResourceType::Scrap,
        ResourceType::Tools,
        ResourceType::BuildingPermit,
        ResourceType::MemoryCore,
        ResourceType::VoidAle,
        ResourceType::HyperValuable,
        ResourceType::Organs,
    ];
    let Some(res) = world.get_resource::<ColonyResources>() else {
        println!("caps: no ColonyResources in world");
        return;
    };
    let mut lines = String::new();
    for t in TYPES {
        let amount = res.get_amount(t);
        let max = res.get_max_amount(t);
        let full = if amount >= max { " FULL" } else { "" };
        lines.push_str(&format!("{t:?}: {amount:.1}/{max:.1}{full}\n"));
    }
    let stockpiles = world.query::<&Stockpile>().iter(world).count();
    let mut ground: Vec<(ResourceType, f32)> = Vec::new();
    for item in world.query::<&ResourceItem>().iter(world) {
        ground.push((item.resource_type, item.amount));
    }
    let ground_total: f32 = ground.iter().map(|(_, a)| a).sum();
    lines.push_str(&format!(
        "Stockpiles: {stockpiles}\nOn the ground: {} pile(s), {ground_total:.1} total (spilled excess waits here until there is room)",
        ground.len()
    ));
    print_dashboard_panel(
        "RESOURCE CAPACITIES (Spec 360)",
        &lines,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Heritage report: current era, stamped buildings, venerable sites (Spec 332).
fn print_heritage(world: &mut World) {
    let summary =
        scale::layer1::architecture::architectural_eras::heritage_summary(world);
    print_dashboard_panel(
        "ARCHITECTURAL HERITAGE",
        &format!(
            "Current era: {}\nStamped buildings: {}\nVenerable sites (heritage>=50): {}\nOldest building age: {} eras\n\nOld buildings lose efficiency but soothe nearby pops —\nthe colony remembers its builders.",
            summary.current_era,
            summary.stamped_buildings,
            summary.venerable_buildings,
            summary.oldest_age_eras,
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Curio trade ledger summary (headless `curio` command, Spec 334).
fn print_curio_ledger(world: &mut World) {
    let (exported, credits, loss) = world
        .get_resource::<scale::layer1::economy::curio_trade::CurioTradeLedger>()
        .map(|l| {
            (
                l.total_curios_exported,
                l.total_credits_earned,
                l.total_cultural_loss,
            )
        })
        .unwrap_or_default();
    print_dashboard_panel(
        "CURIO TRADE",
        &format!(
            "Curios exported: {:.0}\nCredits earned: {:.0}\nCultural loss inflicted: {:.2}\n\nMemory cores sold to Core World elites pay a massive premium -\nbut the colony grieves what it sold.",
            exported, credits, loss,
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Planetary quirks report (headless `quirks` command, Spec 345).
fn print_quirks(world: &mut World) {
    use scale::layer1::quirks::quirks_status_label;
    print_dashboard_panel(
        "PLANETARY QUIRKS",
        &format!(
            "{}\n\nEvery world is an alien puzzle (Spec 345): quirks are chosen when the \
            world is generated and apply global Layer 1 modifiers — gravity bends \
            movement speed and cost, a tidally locked world splits into permanent \
            day / terminator / night zones, dense air halves sunlight but doubles \
            wind, volcanic heat feeds geothermal, and some flora bites back. \
            `quirk <name>` adds one after the fact; `quirk clear` removes them all.",
            quirks_status_label(world),
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug setter for planetary quirks (headless `quirk <name>` / `quirk clear`).
fn handle_quirk_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::quirks::{add_quirk_by_name, clear_quirks, quirks_summary};
    if parts.len() < 2 {
        print_dashboard_panel(
            "PLANETARY QUIRKS",
            "Usage: quirk <name> — add a quirk (e.g. `quirk high_gravity`); quirk clear — remove all quirks; quirks — show the panel.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    if parts[1].eq_ignore_ascii_case("clear") {
        clear_quirks(world);
        print_dashboard_panel(
            "PLANETARY QUIRKS",
            "All quirks cleared — this world is unremarkable again.",
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    match add_quirk_by_name(world, parts[1]) {
        Ok(quirk) => {
            // Chronicle the change if the event channel exists (drained
            // into the Chronicle by the simulation schedule next tick).
            if world.contains_resource::<bevy_ecs::event::Events<
                scale::layer1::core::chronicle::AddChronicleEvent,
            >>() {
                world
                    .resource_mut::<bevy_ecs::event::Events<
                        scale::layer1::core::chronicle::AddChronicleEvent,
                    >>()
                    .send(scale::layer1::core::chronicle::AddChronicleEvent {
                        text: format!(
                            "The surveyors revise their report: this world is {} after all.",
                            quirk.label()
                        ),
                        importance: scale::layer1::core::chronicle::EventImportance::Major,
                    });
            }
            print_dashboard_panel(
                "PLANETARY QUIRKS",
                &format!(
                    "Quirk added: {} ({}). Active now: {}",
                    quirk.label(),
                    quirk.name(),
                    quirks_summary(world),
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Err(message) => {
            print_dashboard_panel(
                "PLANETARY QUIRKS",
                &message,
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Rumor web report (headless `rumors` command, Spec 343).
/// Spec 352: the drifting galaxy — every star system with its position and
/// drift vector, every hyperlane with its endpoint distance vs. the snap
/// limit, and the topology ledger (revision = pathfinding-cache seam).
fn print_galaxy(world: &mut World) {
    use scale::layer3::map::{GalaxyTopology, Hyperlane, StarSystem, MAX_HYPERLANE_DISTANCE};
    type SystemRow = (bevy_ecs::entity::Entity, (u32, f32, f32, f32, f32));
    let mut query = world.query::<(bevy_ecs::entity::Entity, &StarSystem)>();
    let systems: Vec<SystemRow> = query
        .iter(world)
        .map(|(e, s)| (e, (s.id, s.x, s.y, s.drift_vx, s.drift_vy)))
        .collect();
    let positions: std::collections::HashMap<bevy_ecs::entity::Entity, (u32, f32, f32)> =
        systems.iter().map(|(e, s)| (*e, (s.0, s.1, s.2))).collect();
    let mut lane_query = world.query::<&Hyperlane>();
    let lanes: Vec<(u32, u32, f32)> = lane_query
        .iter(world)
        .filter_map(|lane| {
            let a = positions.get(&lane.start)?;
            let b = positions.get(&lane.end)?;
            let dist = ((a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
            Some((a.0, b.0, dist))
        })
        .collect();
    let topo = world.get_resource::<GalaxyTopology>();
    let (revision, formed, collapsed) = topo.map_or((0, 0, 0), |t| {
        (t.revision, t.lanes_formed, t.lanes_collapsed)
    });
    println!(
        "GALAXY systems={} lanes={} topo_revision={} formed={} collapsed={} max_lane_distance={:.1}",
        systems.len(),
        lanes.len(),
        revision,
        formed,
        collapsed,
        MAX_HYPERLANE_DISTANCE
    );
    for (_, sys) in &systems {
        println!(
            "SYSTEM id={} x={:.1} y={:.1} drift=({:.3},{:.3})",
            sys.0, sys.1, sys.2, sys.3, sys.4
        );
    }
    for (a, b, dist) in &lanes {
        println!("LANE {a}-{b} distance={dist:.1}");
    }
    println!(
        "Drift epochs run every 100 ticks; lanes snap beyond {:.1} and form within it. Set a velocity with `drift <id> <vx> <vy>`.",
        MAX_HYPERLANE_DISTANCE
    );
}

/// Spec 352 debug: `drift <system_id> <vx> <vy>` sets a system's drift
/// velocity so playtests can force a snap/formation on demand.
fn handle_drift_command(world: &mut World, parts: &[&str]) {
    use scale::layer3::map::StarSystem;
    if parts.len() != 4 {
        println!("Usage: drift <system_id> <vx> <vy>");
        return;
    }
    let (Ok(id), Ok(vx), Ok(vy)) = (
        parts[1].parse::<u32>(),
        parts[2].parse::<f32>(),
        parts[3].parse::<f32>(),
    ) else {
        println!("Usage: drift <system_id> <vx> <vy> (numeric)");
        return;
    };
    let mut query = world.query::<&mut StarSystem>();
    let mut found = false;
    for mut sys in query.iter_mut(world) {
        if sys.id == id {
            sys.drift_vx = vx;
            sys.drift_vy = vy;
            found = true;
        }
    }
    if found {
        println!("DRIFT id={id} velocity=({vx:.3},{vy:.3})");
    } else {
        println!("DRIFT no system with id={id} (see `galaxy`)");
    }
}

fn print_season(world: &mut World) {
    use scale::layer1::seasons::season_status_label;
    print_dashboard_panel(
        "SEASONAL RHYTHMS",
        &format!(
            "Season: {}\n\nSeasons drive the colony's rhythm (Spec 344): ambient temperature \
            sets heating and cold/heat risk, food x is the farm yield modifier, growth x scales \
            crop stage progression, and movement x is the snow/mud speed factor. \
            Stockpile in autumn — winter is coming.",
            season_status_label(world),
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}


/// Gravitational tides report (headless `tide` command, Spec 430).
fn print_tide(world: &mut World) {
    use scale::layer1::nature::gravitational_tides::{
        tide_state_for_tick, GravitationalTide, GravitationalTideLedger, TideState,
        TIDE_CYCLE_TICKS,
    };
    let tick = world
        .get_resource::<SimulationTime>()
        .map_or(0, |t| t.tick);
    let (state, auto) = world
        .get_resource::<GravitationalTide>()
        .map_or((TideState::Normal, true), |t| (t.state, t.auto_cycle));
    let ledger = world
        .get_resource::<GravitationalTideLedger>()
        .copied()
        .unwrap_or_default();
    let phase = tick % TIDE_CYCLE_TICKS;
    let cycle_state = tide_state_for_tick(tick);
    print_dashboard_panel(
        "GRAVITATIONAL TIDES",
        &format!(
            "Tide state: {} ({})\nCycle: {} — tick {} of {} (orbital prediction: {})\nSpeed multiplier: {:.2}x\nEnergy multiplier: {:.2}x\nShifts observed: {}\nFall risks emitted: {}\nUnsealed items drifted: {}\nLow-tide morale buffs applied: {}\n\nThe great neighbour hauls on the world in a 1000-tick\norbit: first quarter High (slow steps, hungry machines),\nmiddle half Normal, last quarter Low (fast steps, fall\nrisk up high, unsealed things drift). Zero-G Native pops\nlove Low tide; everyone else just gets on with it.\nPin a state with `tide high|normal|low`; `tide auto`\nresumes the orbital cycle.",
            state.display_name(),
            if auto { "orbital cycle" } else { "pinned" },
            state.label(),
            phase,
            TIDE_CYCLE_TICKS,
            cycle_state.label(),
            scale::layer1::nature::gravitational_tides::speed_multiplier_for(state),
            scale::layer1::nature::gravitational_tides::energy_multiplier_for(state),
            ledger.shifts,
            ledger.fall_risks_emitted,
            ledger.items_floated,
            ledger.morale_buffs_applied,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 430 debug: `tide` prints the panel; `tide high|normal|low`
/// pins a state; `tide auto` resumes the orbital cycle.
fn handle_tide_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::nature::gravitational_tides::{GravitationalTide, TideState};
    world.init_resource::<GravitationalTide>();
    match parts.get(1).copied() {
        None => print_tide(world),
        Some("auto") => {
            world.resource_mut::<GravitationalTide>().auto_cycle = true;
            println!("TIDE orbital cycle resumed — state follows the tick from the next tick");
        }
        Some(name) => {
            let state = match name {
                "high" => Some(TideState::High),
                "normal" => Some(TideState::Normal),
                "low" => Some(TideState::Low),
                _ => None,
            };
            if let Some(state) = state {
                let mut tide = world.resource_mut::<GravitationalTide>();
                tide.state = state;
                tide.auto_cycle = false;
                println!(
                    "TIDE pinned to {} — run `tick 1`, then `stats` (tide={})",
                    state.display_name(),
                    state.label()
                );
            } else {
                println!("TIDE usage: tide [high|normal|low|auto]");
            }
        }
    }
}

/// Spec 435 debug: `mirror spawn [x] [y] [intensity]` seeds an orbital
/// mirror array over a tile; `mirror hack` forces the first aligned
/// mirror hacked; `mirror disable` orders a Command Center shutdown of
/// the first standing mirror (Admin-gated, fail-closed — the order
/// lands next tick); `mirror threat <0..1>` sets the director's
/// external-threat pressure. Bare `mirror` prints the panel.
fn handle_mirror_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::energy::PowerSource;
    use scale::layer2::orbital_mirrors::{
        DisableMirrorEvent, OrbitalSolarMirror, SolarMirrorDirector, TargetTile,
    };
    world.init_resource::<SolarMirrorDirector>();
    world.init_resource::<bevy_ecs::event::Events<DisableMirrorEvent>>();
    match parts.get(1).copied() {
        None => print_mirrors(world),
        Some("spawn") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(40);
            let intensity: f32 = parts
                .get(4)
                .and_then(|s| s.parse().ok())
                .unwrap_or(500.0);
            let entity = world
                .spawn((
                    OrbitalSolarMirror::new(intensity),
                    TargetTile { x, y },
                    PowerSource {
                        output: 0.0,
                        active: false,
                    },
                ))
                .id();
            println!(
                "MIRROR spawned array (entity {:?}) over ({x},{y}) intensity {intensity:.0} — run `tick 1`, then `stats` (mirrors=, mirror_power=)",
                entity
            );
        }
        Some("hack") => {
            let mut query =
                world.query::<(bevy_ecs::entity::Entity, &mut OrbitalSolarMirror)>();
            let mut hacked = None;
            for (entity, mut mirror) in query.iter_mut(world) {
                if !mirror.hacked && !mirror.disabled {
                    mirror.hacked = true;
                    mirror.fire_cooldown = 0;
                    hacked = Some(entity);
                    break;
                }
            }
            match hacked {
                Some(entity) => println!(
                    "MIRROR array (entity {:?}) hacked — its beam will burn at its target tile",
                    entity
                ),
                None => println!("MIRROR no aligned mirror to hack (try `mirror spawn`)"),
            }
        }
        Some("disable") => {
            let target = {
                let mut query =
                    world.query::<(bevy_ecs::entity::Entity, &OrbitalSolarMirror)>();
                query
                    .iter(world)
                    .find(|(_, m)| !m.disabled)
                    .map(|(e, _)| e)
            };
            match target {
                Some(entity) => {
                    world
                        .resource_mut::<bevy_ecs::event::Events<DisableMirrorEvent>>()
                        .send(DisableMirrorEvent { mirror: entity });
                    println!(
                        "MIRROR shutdown ordered for array (entity {:?}) — lands next tick if Admin surplus covers it",
                        entity
                    );
                }
                None => println!("MIRROR no mirror to shut down (try `mirror spawn`)"),
            }
        }
        Some("threat") => {
            if let Some(value) = parts.get(2).and_then(|s| s.parse::<f32>().ok()) {
                let value = value.clamp(0.0, 1.0);
                world.resource_mut::<SolarMirrorDirector>().external_threat = value;
                println!(
                    "MIRROR external threat pressure set to {value:.2} — hack pressure rises with unrest"
                );
            } else {
                println!("MIRROR usage: mirror threat <0..1>");
            }
        }
        _ => {
            println!("MIRROR usage: mirror [spawn [x] [y] [intensity]|hack|disable|threat <0..1>]")
        }
    }
}

/// Spec 438: Atmospheric Harvesting Tether controls (headless
/// `atmtether` / `atmtethers`).
fn handle_atmtether_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer2::atmospheric_tethers::{
        reinforce_tethers, retract_tethers, AtmosphericTether, TetherState,
    };
    world.init_resource::<TetherState>();
    world.init_resource::<scale::layer1::resources::ColonyResources>();
    match parts.get(1).copied() {
        None => print_atmtethers(world),
        Some("spawn") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(40);
            let efficiency: f32 = parts
                .get(4)
                .and_then(|s| s.parse().ok())
                .unwrap_or(scale::layer2::atmospheric_tethers::TETHER_DEFAULT_EFFICIENCY);
            let entity = world
                .spawn((AtmosphericTether::new(efficiency), GridPosition { x, y }))
                .id();
            println!(
                "ATMTETHER spawned tether (entity {:?}) at ({x},{y}) efficiency {efficiency:.1} — run `tick` to harvest; storms wear it down.",
                entity
            );
        }
        Some("reinforce") => {
            let n = reinforce_tethers(world);
            println!("ATMTETHER reinforced {n} tether(s) (metal spent per tether; fail-closed when the stockpile cannot pay).");
        }
        Some("retract") => {
            let n = retract_tethers(world);
            println!("ATMTETHER retracted {n} tether(s) safely (no snap, no kinetic damage).");
        }
        Some(_) => {
            println!("ATMTETHER usage: atmtether | atmtether spawn [x y] [efficiency] | atmtether reinforce | atmtether retract")
        }
    }
}

fn print_atmtethers(world: &mut World) {
    use scale::layer2::atmospheric_tethers::{tether_stats, TetherState};
    world.init_resource::<TetherState>();
    let (standing, gas, snaps, collisions) = tether_stats(world);
    let s = world.resource::<TetherState>();
    println!(
        "ATMTETHER standing={} rare_gases={:.1} total_harvested={:.1} snaps={} collisions={} arrivals={}",
        standing, gas, s.total_gas_harvested, snaps, collisions, s.arrivals_seen
    );
}

/// Spec 440: Solar Sail Catapult controls (headless
/// `sailcatcher` / `sailcatchers` / `sailpod`).
fn handle_sailcatcher_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer2::solar_catapult::{
        set_catchers_active, CatapultState, SolarCatapultCatcher, SolarWeather,
    };
    world.init_resource::<CatapultState>();
    world.init_resource::<SolarWeather>();
    match parts.get(1).copied() {
        None => print_sailcatchers(world),
        Some("spawn") => {
            let x: i32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
            let y: i32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(25);
            let entity = world
                .spawn((SolarCatapultCatcher::default(), GridPosition { x, y }))
                .id();
            println!(
                "SAILCATCHER spawned catcher (entity {:?}) at ({x},{y}) active=true — incoming pods are caught free; a flare spike (solarwx>50) throws them onto the colony.",
                entity
            );
        }
        Some("on") => {
            let n = set_catchers_active(world, true);
            println!("SAILCATCHER {n} catcher(s) set to Catapult Launch (free but flare-risky).");
        }
        Some("off") => {
            let n = set_catchers_active(world, false);
            println!("SAILCATCHER {n} catcher(s) set to Standard Launch (safe; catapult ignores arrivals).");
        }
        Some(_) => {
            println!("SAILCATCHER usage: sailcatcher | sailcatcher spawn [x y] | sailcatcher on | sailcatcher off")
        }
    }
}

fn print_sailcatchers(world: &mut World) {
    use scale::layer2::solar_catapult::{catapult_stats, CatapultState};
    world.init_resource::<CatapultState>();
    let (standing, received, cargo, missed, bombed, wx) = catapult_stats(world);
    println!(
        "SAILCATCHER standing={} received={} cargo_received={:.1} missed={} bombardments={} solar_weather={:.0}",
        standing, received, cargo, missed, bombed, wx
    );
}

/// Debug: send a cargo pod at the catapult (Spec 440).
/// `sailpod [value]` — fires the real TradeShipArrivalEvent.
fn handle_sailpod_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::trade::blockade::TradeShipArrivalEvent;
    let value: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(5000.0);
    world.init_resource::<bevy_ecs::event::Events<TradeShipArrivalEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<TradeShipArrivalEvent>>()
        .send(TradeShipArrivalEvent {
            cargo_value: value,
            faction: "Solar Sail Catapult".to_string(),
        });
    println!(
        "SAILPOD pod inbound value={value:.1} — run `tick 1`: caught free if solar weather is calm, a bombardment if a flare is spiking."
    );
}

/// Spec 437: Memory Plague controls (headless `plague` / `plagues`).
fn handle_plague_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::memory_plague::{MemoryPlagueInfection, MemoryPlagueState};
    use scale::layer1::pop::Pop;
    world.init_resource::<MemoryPlagueState>();
    match parts.get(1).copied() {
        None => print_plagues(world),
        Some("infect") => {
            let mut q = world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<Pop>>();
            let pops: Vec<_> = q.iter(world).collect();
            let mut seeded = 0usize;
            for e in pops {
                if world.get::<MemoryPlagueInfection>(e).is_none() {
                    world.entity_mut(e).insert(MemoryPlagueInfection { progress: 0.5 });
                    seeded += 1;
                    break;
                }
            }
            if let Some(mut s) = world.get_resource_mut::<MemoryPlagueState>() { s.total_infections += seeded as u32; }
            println!("PLAGUE seeded infection on {seeded} pop(s). Run `tick` to spread/erode; quarantine zones cure.");
        }
        Some(_) => println!("PLAGUE usage: plague | plague infect"),
    }
}

fn print_plagues(world: &mut World) {
    use scale::layer1::memory_plague::{plague_census, MemoryPlagueState};
    world.init_resource::<MemoryPlagueState>();
    let infected = plague_census(world);
    let s = world.resource::<MemoryPlagueState>();
    println!("PLAGUE infected={} total_infections={} cured={} xp_erased={:.1}", infected, s.total_infections, s.total_cured, s.xp_erased);
}


/// Spec 442: Mimetic Plague controls (headless `mimetic` / `mimetic infect`).
fn handle_mimetic_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::memetics::parasitic_broadcast::{MemeticInfection, ObsessionType};
    use scale::layer1::mimetic_plague::{MimeticPlagueState, MIMETIC_SEED_INTENSITY};
    use scale::layer1::pop::Pop;
    world.init_resource::<MimeticPlagueState>();
    match parts.get(1).copied() {
        None => print_mimetic(world),
        Some("tavern") => {
            use scale::layer1::architecture::building::{Building, BuildingType};
            use scale::layer1::map::GridPosition;
            use scale::layer1::social::Tavern;
            let parse = |i: usize| parts.get(i).and_then(|s| s.parse::<i32>().ok());
            if let (Some(x), Some(y)) = (parse(2), parse(3)) {
                world.spawn((
                    Building { building_type: BuildingType::Tavern },
                    Tavern::default(),
                    GridPosition { x, y },
                ));
                println!("MIMETIC tavern placed at ({x}, {y}). Pops socialize there; conversations spread the obsession.");
            } else {
                println!("MIMETIC usage: mimetic tavern <x> <y>");
            }
        }
        Some("infect") => {
            let mut q = world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<Pop>>();
            let pops: Vec<_> = q.iter(world).collect();
            let mut seeded = 0usize;
            for e in pops {
                if world.get::<MemeticInfection>(e).is_none() {
                    world.entity_mut(e).insert(MemeticInfection {
                        obsession_type: ObsessionType::DigHoles,
                        intensity: MIMETIC_SEED_INTENSITY,
                    });
                    seeded += 1;
                    break;
                }
            }
            println!("MIMETIC seeded obsession on {seeded} pop(s). Socializing pops spread it by conversation; quarantine zones cure.");
        }
        Some(_) => println!("MIMETIC usage: mimetic | mimetic infect | mimetic tavern <x> <y>"),
    }
}

fn print_mimetic(world: &mut World) {
    use scale::layer1::mimetic_plague::{mimetic_census, MimeticPlagueState};
    world.init_resource::<MimeticPlagueState>();
    let infected = mimetic_census(world);
    let s = world.resource::<MimeticPlagueState>();
    println!(
        "MIMETIC infected={} conversations={} cured={}",
        infected, s.total_conversations, s.total_cured
    );
}

/// Spec 443: Bureaucratic Schism controls (headless `bureaucracy`).
fn handle_bureaucracy_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::bureaucratic_schism::{
        issue_galactic_edict, BureaucraticSchismState,
    };
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};
    world.init_resource::<ColonyPolicies>();
    world.init_resource::<BureaucraticSchismState>();
    let tick = world
        .get_resource::<scale::shared::time::SimulationTime>()
        .map_or(0, |t| t.tick);
    match parts.get(1).copied() {
        None => print_bureaucracy(world),
        Some("mandate") => {
            let policy = match parts.get(2).copied() {
                Some("work") => Some(Policy::MandatoryWork),
                Some("leisure") => Some(Policy::MandatoryLeisure),
                _ => None,
            };
            if let Some(policy) = policy {
                world.resource_scope(
                    |world, mut state: bevy_ecs::world::Mut<BureaucraticSchismState>| {
                        let mut policies = world.resource_mut::<ColonyPolicies>();
                        issue_galactic_edict(&mut policies, &mut state, policy, tick);
                    },
                );
                println!(
                    "BUREAUCRACY decree issued: {policy:?} (lapses on the galactic schedule). Watch for a contradiction."
                );
            } else {
                println!("BUREAUCRACY usage: bureaucracy mandate work|leisure");
            }
        }
        Some("repeal") => {
            let policy = match parts.get(2).copied() {
                Some("work") => Some(Policy::MandatoryWork),
                Some("leisure") => Some(Policy::MandatoryLeisure),
                _ => None,
            };
            if let Some(policy) = policy {
                world.resource_mut::<ColonyPolicies>().disable(policy);
                world
                    .resource_mut::<BureaucraticSchismState>()
                    .galactic_expiries
                    .retain(|(p, _)| *p != policy);
                println!("BUREAUCRACY decree repealed: {policy:?}. The frozen thaw.");
            } else {
                println!("BUREAUCRACY usage: bureaucracy repeal work|leisure");
            }
        }
        Some(_) => println!(
            "BUREAUCRACY usage: bureaucracy | bureaucracy mandate work|leisure | bureaucracy repeal work|leisure"
        ),
    }
}

fn print_bureaucracy(world: &mut World) {
    use scale::layer1::administration::bureaucratic_schism::{
        find_contradictions, paralyzed_census, BureaucraticSchismState, Loyalty,
        LOYALTY_THRESHOLD,
    };
    use scale::layer1::administration::edicts::ColonyPolicies;
    world.init_resource::<ColonyPolicies>();
    world.init_resource::<BureaucraticSchismState>();
    let paralyzed = paralyzed_census(world);
    let mut loyal = 0usize;
    let mut q = world.query::<&Loyalty>();
    for l in q.iter(world) {
        if l.value > LOYALTY_THRESHOLD {
            loyal += 1;
        }
    }
    let pairs = find_contradictions(world.resource::<ColonyPolicies>());
    let s = world.resource::<BureaucraticSchismState>();
    println!(
        "BUREAUCRACY paralyzed={} loyal={} contradictions={} episodes={} issued={} peak={}",
        paralyzed,
        loyal,
        pairs.len(),
        s.total_contradiction_episodes,
        s.total_issued,
        s.peak_paralyzed
    );
}

/// Spec 436: Collection Sphere blockade controls (headless `blockade`).
fn handle_blockade_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::trade::blockade::{
        blockade_status_label, BlockadeLedger, ColonyDebt, TradeShipArrivalEvent,
    };
    world.init_resource::<ColonyDebt>();
    world.init_resource::<BlockadeLedger>();
    world.init_resource::<bevy_ecs::event::Events<TradeShipArrivalEvent>>();
    match parts.get(1).copied() {
        None => {
            let label = blockade_status_label(world);
            let debt = world.resource::<ColonyDebt>();
            println!(
                "BLOCKADE {} — debt {:.0} / threshold {:.0}. Subcommands: blockade debt <amount>, blockade arrive [cargo] [faction]",
                label, debt.amount, debt.threshold
            );
        }
        Some("debt") => {
            if let Some(amount) = parts.get(2).and_then(|s| s.parse::<f32>().ok()) {
                let amount = amount.max(0.0);
                world.resource_mut::<ColonyDebt>().amount = amount;
                println!(
                    "BLOCKADE colony debt set to {amount:.0} — run `tick 1` and watch for the sphere"
                );
            } else {
                println!("BLOCKADE usage: blockade debt <amount>");
            }
        }
        Some("arrive") => {
            let cargo: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(5000.0);
            let faction = parts
                .get(3)
                .copied()
                .unwrap_or("Independent Merchants")
                .to_string();
            world
                .resource_mut::<bevy_ecs::event::Events<TradeShipArrivalEvent>>()
                .send(TradeShipArrivalEvent {
                    cargo_value: cargo,
                    faction: faction.clone(),
                });
            println!(
                "BLOCKADE a {faction} trade ship (cargo {cargo:.0}) is inbound — run `tick 1`, then `blockade` / `stats`"
            );
        }
        _ => println!("BLOCKADE usage: blockade [debt <amount>|arrive [cargo] [faction]]"),
    }
}

/// Orbital solar mirror report (headless `mirrors` command, Spec 435).
fn print_mirrors(world: &mut World) {
    use scale::layer2::orbital_mirrors::{mirror_stats, SolarMirrorLedger};
    let (total, hacked, safe_power) = mirror_stats(world);
    let (fires, hacks, shutdowns, refusals) = world
        .get_resource::<SolarMirrorLedger>()
        .map(|l| {
            (
                l.fires_started,
                l.hacks,
                l.shutdowns,
                l.shutdown_refusals,
            )
        })
        .unwrap_or_default();
    print_dashboard_panel(
        "ORBITAL SOLAR MIRRORS",
        &format!(
            "Mirrors standing: {}\nHacked mirrors: {}\nSafe power output: {:.1}\nFire events: {}\nHacks (organic): {}\nCommand Center shutdowns: {}\nShutdown refusals (Admin short): {}\n\nA mirror array never sleeps: it pours sunlight onto\nits tile through the night that grounds every panel.\nTurned against the colony, the same beam is a torch.\nThe Command Center can kill a mirror for 5 Admin\nsurplus — if the colony's paperwork can spare it.",
            total, hacked, safe_power, fires, hacks, shutdowns, refusals,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Whispering gallery report (headless `gallery` command, Spec 429).
fn print_gallery(world: &mut World) {
    use scale::layer1::social::whispering_gallery::{
        grand_dome_count, WhisperingGalleryLedger,
    };
    let domes = grand_dome_count(world);
    let (broadcasts, adoptions, dampened, cooldown, panics, morale_apps) = world
        .get_resource::<WhisperingGalleryLedger>()
        .map(|l| {
            (
                l.broadcasts,
                l.adoptions,
                l.suppressed_dampened,
                l.suppressed_cooldown,
                l.panics_amplified,
                l.dome_morale_applications,
            )
        })
        .unwrap_or_default();
    print_dashboard_panel(
        "WHISPERING GALLERY",
        &format!(
            "Grand Domes standing: {}\nColony-wide broadcasts: {}\nBroadcast adoptions: {}\nSuppressed by dampeners: {}\nSwallowed by echo cooldown: {}\nFalse-rumor panics amplified: {}\nDome morale applications: {}\n\nA Grand Dome is beautiful — and it hears everything.\nAny rumor spoken beneath it reaches the whole colony at\nonce: the festival news and the scare story alike.\nFit an acoustic dampener (`dome dampen`) to silence it.",
            domes, broadcasts, adoptions, dampened, cooldown, panics, morale_apps,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 429 debug: `dome` lists Grand Domes; `dome build` raises one
/// beside the first pop; `dome dampen` / `dome undampen` fit or remove
/// an acoustic dampener on the first dome.
fn handle_dome_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::building::{spawn_building, BuildingType, MaterialType};
    use scale::layer1::map::GridPosition;
    use scale::layer1::social::whispering_gallery::{AcousticDampener, AcousticReflector};

    match parts.get(1).copied() {
        Some("build") => {
            let Some((x, y)) = world
                .query::<&GridPosition>()
                .iter(world)
                .next()
                .map(|p| (p.x + 3, p.y))
            else {
                println!("DOME no pops to build beside");
                return;
            };
            let dome = spawn_building(world, x, y, BuildingType::GrandDome, MaterialType::Stone);
            println!(
                "DOME built Grand Dome (entity {:?}) at ({x},{y}) — rumors spoken here broadcast colony-wide",
                dome
            );
        }
        Some("dampen") => {
            let domes: Vec<bevy_ecs::entity::Entity> = world
                .query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<AcousticReflector>>()
                .iter(world)
                .collect();
            if let Some(first) = domes.first() {
                world.entity_mut(*first).insert(AcousticDampener::default());
                println!("DOME dampener fitted — the gallery falls silent");
            } else {
                println!("DOME no Grand Dome to dampen (try `dome build`)");
            }
        }
        Some("undampen") => {
            let domes: Vec<bevy_ecs::entity::Entity> = world
                .query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<AcousticReflector>>()
                .iter(world)
                .collect();
            if let Some(first) = domes.first() {
                world.entity_mut(*first).remove::<AcousticDampener>();
                println!("DOME dampener removed — the gallery hears again");
            } else {
                println!("DOME no Grand Dome found");
            }
        }
        _ => {
            let domes: Vec<(bevy_ecs::entity::Entity, GridPosition, f32, bool)> = {
                let mut q = world.query::<(
                    bevy_ecs::entity::Entity,
                    &GridPosition,
                    &AcousticReflector,
                    bevy_ecs::prelude::Has<AcousticDampener>,
                )>();
                q.iter(world)
                    .map(|(e, p, r, d)| (e, *p, r.amplification, d))
                    .collect()
            };
            println!("DOMES count={}", domes.len());
            for (e, p, amp, dampened) in &domes {
                println!(
                    "DOME entity={:?} at=({},{}) amplification={:.1} dampened={}",
                    e, p.x, p.y, amp, dampened
                );
            }
        }
    }
}

/// Spec 429 debug: `whisper [food|doom|mutant|news]` speaks a rumor
/// under the first Grand Dome. The broadcast lands on the next tick.
fn handle_whisper_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer1::social::rumor::{Rumor, RumorTopic};
    use scale::layer1::social::whispering_gallery::{AcousticReflector, RumorSpokenEvent};

    world.init_resource::<bevy_ecs::event::Events<RumorSpokenEvent>>();
    let Some((dome, dome_pos)) = world
        .query::<(bevy_ecs::entity::Entity, &GridPosition, &AcousticReflector)>()
        .iter(world)
        .next()
        .map(|(e, p, _)| (e, *p))
    else {
        println!("WHISPER no Grand Dome standing (try `dome build`)");
        return;
    };
    let speaker = world
        .query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<Pop>>()
        .iter(world)
        .next()
        .unwrap_or(dome);
    let topic = match parts.get(1).copied().unwrap_or("food") {
        "doom" => RumorTopic::DoomProphecy,
        "mutant" => RumorTopic::FalseMutantAttack,
        "news" => RumorTopic::EventNews("First harvest festival".to_string()),
        _ => RumorTopic::ResourceShortage("Food".to_string()),
    };
    let tick = world
        .get_resource::<scale::shared::time::SimulationTime>()
        .map_or(0, |t| t.tick);
    world.send_event(RumorSpokenEvent {
        rumor: Rumor {
            topic: topic.clone(),
            source: speaker,
            timestamp: tick,
            strength: 1.0,
        },
        speaker,
        position: dome_pos,
        room_entity: Some(dome),
    });
    println!(
        "WHISPER spoke {:?} under the Grand Dome — run `tick 1`, then `gallery`",
        topic
    );
}

fn print_rumors(world: &mut World) {
    use scale::layer1::social::rumor::{
        false_rumor_believer_count, known_rumor_count, RumorWebLedger,
    };

    let total = known_rumor_count(world);
    let believers = false_rumor_believer_count(world);
    let (exchanges, debunked, panics) = world
        .get_resource::<RumorWebLedger>()
        .map(|l| (l.total_exchanges, l.false_rumors_debunked, l.panics))
        .unwrap_or_default();
    print_dashboard_panel(
        "RUMOR WEB",
        &format!(
            "Rumors in circulation: {}\nFalse-rumor believers: {}\nAdjacency exchanges: {}\nFalse rumors debunked by skeptics: {}\nPanic spikes: {}\n\nWord travels at walking speed here. Stressed pops invent\nscare stories; gossips carry them far; skeptics kill them.",
            total, believers, exchanges, debunked, panics,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Emotional contagion report (headless `contagion` command, Spec 346).
fn print_contagion(world: &mut World) {
    use scale::layer1::social::emotional_contagion::{
        contagion_affected_count, contagion_source_counts, ContagionLedger,
    };

    let (terror, joy, rage) = contagion_source_counts(world);
    let affected = contagion_affected_count(world);
    let (spreads, peak) = world
        .get_resource::<ContagionLedger>()
        .map(|l| (l.total_spreads, l.peak_affected))
        .unwrap_or_default();
    print_dashboard_panel(
        "EMOTIONAL CONTAGION",
        &format!(
            "Terror sources: {}\nJoy sources: {}\nRage sources: {}\nPops carrying a contagion mood: {}\nTotal spreads: {}\nPeak simultaneously affected: {}\n\nExtreme feelings radiate a few tiles. The crowd's loudest\nemotion wins: one temporary mood, refreshed — never stacked.\nPanicked pops radiate Terror; contagion itself never panics\nanyone (that is the panic system's call, Spec 1371).",
            terror, joy, rage, affected, spreads, peak,
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Material provenance report (headless `provenance` command, Spec 336).
fn print_identity(world: &mut World) {
    use scale::layer1::memory::{ColonyIdentity, Memories, MemoryType};

    let identity_lines = world
        .get_resource::<ColonyIdentity>()
        .map(|identity| {
            if identity.traits.is_empty() {
                "(no colony identity has formed yet)".to_string()
            } else {
                identity
                    .traits
                    .iter()
                    .map(|t| {
                        format!(
                            "{} — held by {:.0}% of the colony, formed tick {}",
                            t.name,
                            t.share * 100.0,
                            t.formed_tick
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        })
        .unwrap_or_else(|| "(identity not initialized)".to_string());

    // Most widely held memories across the colony.
    let mut counts: Vec<(MemoryType, usize)> = Vec::new();
    let mut total_memories = 0usize;
    let mut query = world.query::<&Memories>();
    for memories in query.iter(world) {
        total_memories += memories.items.len();
        for item in &memories.items {
            match counts.iter_mut().find(|(t, _)| *t == item.memory_type) {
                Some((_, c)) => *c += 1,
                None => counts.push((item.memory_type, 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    let top = counts
        .iter()
        .take(5)
        .map(|(t, c)| format!("{t:?}: {c} pops"))
        .collect::<Vec<_>>()
        .join("\n");

    print_dashboard_panel(
        "COLONY IDENTITY",
        &format!(
            "Active memories across all pops: {total_memories}\n\nIdentity:\n{identity_lines}\n\nMost widely held:\n{}\n\nShared memories harden into colony identity (Spec 341).",
            if top.is_empty() {
                "(no memories yet)".to_string()
            } else {
                top
            },
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_provenance(world: &mut World) {
    use scale::layer1::architecture::building::{Building, Material};
    use scale::layer1::construction::material_provenance::InheritedMaterialProperties;

    let mut rows: Vec<String> = Vec::new();
    let mut query = world.query::<(&Building, &Material, &InheritedMaterialProperties)>();
    for (building, material, inherited) in query.iter(world) {
        if rows.len() >= 20 {
            break;
        }
        rows.push(format!(
            "{:?} ({:?}): burn={:.2} insul={:.2} beauty={:.2}",
            building.building_type,
            material.0,
            inherited.flammability,
            inherited.insulation,
            inherited.beauty,
        ));
    }
    let total = world
        .query::<&InheritedMaterialProperties>()
        .iter(world)
        .count();
    print_dashboard_panel(
        "MATERIAL PROVENANCE",
        &format!(
            "Stamped buildings: {}\n\n{}\n\nBuildings inherit flammability, insulation, and beauty\nfrom their construction materials (Spec 336).",
            total,
            if rows.is_empty() {
                "(none stamped yet)".to_string()
            } else {
                rows.join("\n")
            },
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 349: list every grave tile — built plots and death-site markers —
/// with who lies there. Building over any of them is sacrilege.
fn print_graves(world: &mut World) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::funeral::Grave;

    let mut query = world.query::<(Entity, &Grave, Option<&GridPosition>)>();
    let mut rows: Vec<String> = Vec::new();
    let mut occupied = 0usize;
    for (entity, grave, pos) in query.iter(world) {
        if grave.occupied {
            occupied += 1;
        }
        let at = pos
            .map(|p| format!("{},{}", p.x, p.y))
            .unwrap_or_else(|| "unplaced".to_string());
        let who = grave
            .corpse_name
            .clone()
            .unwrap_or_else(|| "(empty plot)".to_string());
        rows.push(format!("#{} {} at {}", entity.index(), who, at));
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "ANCESTRAL GRAVES",
            "No graves yet. The colony's history is not yet written on the land — the dead leave Grave tiles where they fall (Spec 349).",
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    }
    rows.sort();
    print_dashboard_panel(
        "ANCESTRAL GRAVES",
        &format!(
            "{} grave(s), {} occupied.\n\n{}\n\nKin and colony-mates who visit a grave gain mood ('Ancestral Veneration' / \"Kin's Vigil\"). Building over a grave is Sacrilege: colony-wide mood penalty, unrest, and a Major chronicle entry.",
            rows.len(),
            occupied,
            rows.join("\n")
        ),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

/// Spec 350: list every non-empty private stash — who is hiding what from
/// the colony inventory, and how much food the official count is missing.
/// Spec 1384: EVA suit panel — pool, issue tier, worn and loose suits.
fn print_suits(world: &mut World) {
    let (pool, worn, lowest) = scale::layer1::eva_suit::suit_stats(world);
    let loose = scale::layer1::eva_suit::loose_suit_count(world);
    let tier = {
        let tech = world.get_resource::<scale::layer1::tech::TechState>();
        let floor = world
            .get_resource::<scale::layer1::eva_suit::ScenarioSuitFloor>()
            .map_or(scale::layer1::eva_suit::SuitClass::Base, |f| f.class());
        scale::layer1::eva_suit::issue_tier(tech, floor)
    };
    let mut lines: Vec<String> = vec![format!(
        "Pool: {pool} suit(s) ready to issue. Issue tier: {} ({} days of air).",
        tier.label(),
        tier.capacity() as i64
    )];
    lines.push(format!(
        "Worn: {worn}. Loose physical suits: {loose}. Lowest air on a suited pop in vacuum: {}.",
        lowest.map_or_else(|| "none".to_string(), |a| format!("{a:.1} days"))
    ));
    let (_, worn_rows, loose_rows) = scale::layer1::eva_suit::suit_rows(world);
    for (name, class, air) in worn_rows.iter().chain(loose_rows.iter()) {
        lines.push(format!(
            "{name}: {} — {air:.1}/{:.1} days of air",
            class.label(),
            class.capacity()
        ));
    }
    if worn == 0 && loose == 0 {
        lines.push(
            "Nobody is wearing a suit. The Tailor fabricates pool suits from 2 Cloth + 1 Metal."
                .to_string(),
        );
    }
    print_dashboard_panel(
        "EVA SUITS",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

fn print_stashes(world: &mut World) {
    use scale::layer1::pop::PopName;
    use scale::layer1::private_stash::PrivateStash;
    use scale::layer1::resources::ResourceType;

    // Owner names first (query borrows world mutably; collect, then stash rows).
    let names: std::collections::HashMap<u32, String> = {
        let mut query = world.query::<(Entity, &PopName)>();
        query
            .iter(world)
            .map(|(e, n)| (e.index(), n.0.clone()))
            .collect()
    };
    let mut rows: Vec<String> = Vec::new();
    let mut hidden_food = 0.0f32;
    {
        let mut query = world.query::<(Entity, &PrivateStash)>();
        for (entity, stash) in query.iter(world) {
            if stash.is_empty() {
                continue;
            }
            hidden_food += stash.get(ResourceType::Food);
            let owner = stash
                .owner
                .and_then(|o| names.get(&o.index()).cloned())
                .unwrap_or_else(|| "(carried)".to_string());
            let goods: Vec<String> = stash
                .inventory
                .iter()
                .map(|(r, a)| format!("{r:?} {a:.1}"))
                .collect();
            rows.push(format!("#{} owner={} [{}]", entity.index(), owner, goods.join(", ")));
        }
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "PRIVATE STASHES",
            "No private stashes. Either nobody is anxious, or nobody has been caught — the colony inventory is honest... today. Run `search_rooms` if you stop believing that.",
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    }
    rows.sort();
    print_dashboard_panel(
        "PRIVATE STASHES",
        &format!(
            "{} stash(es), {:.1} food hidden from the colony inventory (visible food: {:.1}).\n\n{}\n\nOnly the owner eats from a stash. Run `search_rooms` to seize it all — the colony will hate it.",
            rows.len(),
            hidden_food,
            scale::layer1::private_stash::calculate_visible_food(world),
            rows.join("\n")
        ),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

/// Spec 350: "Search Rooms" — seize every private stash back into the
/// stockpile at a massive colony-wide morale penalty.
fn handle_search_rooms_command(world: &mut World) {
    world.init_resource::<bevy_ecs::event::Events<
        scale::layer1::core::chronicle::AddChronicleEvent,
    >>();
    let report = scale::layer1::private_stash::execute_search_rooms(world);
    if report.stashes_searched == 0 {
        print_dashboard_panel(
            "SEARCH ROOMS",
            "The search found nothing. No doors were knocked on, no feelings were hurt — this time.",
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    }
    print_dashboard_panel(
        "SEARCH ROOMS",
        &format!(
            "Searched {} stash(es): {:.1} total goods seized ({:.1} food) and returned to the stockpile.\nEvery pop takes '{}' ({:+.2} morale, {} ticks). The colony eats tonight; it will remember the knock on the door.",
            report.stashes_searched,
            report.total_recovered,
            report.food_recovered,
            scale::layer1::private_stash::SEARCH_ROOMS_MORALE_LABEL,
            scale::layer1::private_stash::SEARCH_ROOMS_MORALE_PENALTY,
            scale::layer1::private_stash::SEARCH_ROOMS_MORALE_DURATION,
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// List historical artifacts and their appraised values (Spec 1376).
fn print_artifacts(world: &mut World) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::economy::artifact_market::{
        artifact_sale_value, ArtifactMarketConfig, HistoricalArtifact, ItemAge,
    };
    use scale::layer1::economy::items::Item;

    let config = world
        .get_resource::<ArtifactMarketConfig>()
        .cloned()
        .unwrap_or_default();
    let mut query = world.query::<(
        Entity,
        &Item,
        &ItemAge,
        &HistoricalArtifact,
        Option<&GridPosition>,
    )>();
    let mut rows: Vec<String> = Vec::new();
    for (entity, item, age, artifact, pos) in query.iter(world) {
        let value = artifact_sale_value(age.age_ticks, &config);
        let at = pos
            .map(|p| format!("{},{}", p.x, p.y))
            .unwrap_or_else(|| "carried".to_string());
        rows.push(format!(
            "#{} {} ({:?}, {} ticks, ~{:.0} cr) at {}",
            entity.index(),
            artifact.name,
            item.item_type,
            age.age_ticks,
            value,
            at
        ));
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "HISTORICAL ARTIFACTS",
            "No artifacts yet. Items that survive 800 ticks become history — check back later.",
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    }
    rows.sort();
    print_dashboard_panel(
        "HISTORICAL ARTIFACTS",
        &format!(
            "{}\n\n'sell <id>' sells to core-world collectors (morale will suffer). 'museum [x] [y]' designates a museum for a morale aura.",
            rows.join("\n")
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Sell a historical artifact to core-world collectors (Spec 1376).
fn handle_sell_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use bevy_ecs::system::RunSystemOnce;
    use scale::layer1::economy::artifact_market::{
        artifact_sale_value, process_artifact_sale_system, ArtifactMarketConfig, HistoricalArtifact,
        ItemAge, SellArtifactEvent,
    };

    let id: u32 = match parts.get(1).and_then(|s| s.parse().ok()) {
        Some(i) => i,
        None => {
            print_dashboard_panel(
                "ERROR",
                "Usage: sell <artifact-id> (see 'artifacts')",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    let target: Option<(Entity, String, f32)> = {
        let config = world
            .get_resource::<ArtifactMarketConfig>()
            .cloned()
            .unwrap_or_default();
        let mut query = world.query::<(Entity, &HistoricalArtifact, &ItemAge)>();
        query
            .iter(world)
            .find(|(e, _, _)| e.index() == id)
            .map(|(e, a, age)| (e, a.name.clone(), artifact_sale_value(age.age_ticks, &config)))
    };
    let Some((entity, name, value)) = target else {
        print_dashboard_panel(
            "ERROR",
            &format!("No historical artifact with id #{id}. See 'artifacts'."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    world.init_resource::<Events<SellArtifactEvent>>();
    world
        .resource_mut::<Events<SellArtifactEvent>>()
        .send(SellArtifactEvent { artifact: entity });
    // Process immediately so the sale (and its consequences) are visible now.
    // The system skips already-despawned entities, so the scheduled run is harmless.
    let _ = world.run_system_once(process_artifact_sale_system);
    let sold = world.get_entity(entity).is_err();
    if sold {
        print_dashboard_panel(
            "ARTIFACT SOLD",
            &format!(
                "{name} sold to core-world collectors for {value:.0} credits.\nThe colony eats tonight — but every pop now grieves the loss (-0.25 morale, 2000 ticks). The chronicle remembers."
            ),
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "SALE FAILED",
            &format!("{name} could not be sold (it may already be gone)."),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Designate a building as a museum (Spec 1376).
fn handle_museum_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use bevy_ecs::system::RunSystemOnce;
    use scale::layer1::architecture::building::Building;
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::economy::artifact_market::{
        process_museum_designation_system, DesignateMuseumEvent, Museum,
    };

    let coords: Option<(i32, i32)> = match (parts.get(1), parts.get(2)) {
        (Some(x), Some(y)) => match (x.parse(), y.parse()) {
            (Ok(x), Ok(y)) => Some((x, y)),
            _ => {
                print_dashboard_panel(
                    "ERROR",
                    "Usage: museum [x] [y]",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            }
        },
        _ => None,
    };
    // Nearest building to the point (or the first building at all).
    let target: Option<(Entity, GridPosition)> = {
        let mut query = world.query::<(Entity, &Building, &GridPosition)>();
        let mut best: Option<(Entity, GridPosition, i32)> = None;
        for (entity, _, pos) in query.iter(world) {
            let dist = match coords {
                Some((x, y)) => (pos.x - x).abs().max((pos.y - y).abs()),
                None => 0,
            };
            if best.is_none_or(|(_, _, d)| dist < d) {
                best = Some((entity, *pos, dist));
            }
        }
        best.map(|(e, p, _)| (e, p))
    };
    let Some((building, pos)) = target else {
        print_dashboard_panel(
            "ERROR",
            "No buildings exist yet — build something first, then designate a museum.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    if world.get::<Museum>(building).is_some() {
        print_dashboard_panel(
            "MUSEUM",
            &format!("That building at {},{} is already a museum.", pos.x, pos.y),
            Some(comfy_table::Color::Yellow),
            None,
        );
        return;
    }
    world.init_resource::<Events<DesignateMuseumEvent>>();
    world
        .resource_mut::<Events<DesignateMuseumEvent>>()
        .send(DesignateMuseumEvent { building });
    let _ = world.run_system_once(process_museum_designation_system);
    print_dashboard_panel(
        "MUSEUM DESIGNATED",
        &format!(
            "The building at {},{} is now a museum. Housed artifacts (within 6 tiles) grant nearby pops a morale aura — keeping history has its rewards.",
            pos.x, pos.y
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: the Void Between (Spec 342).
/// `void` — incident ledger plus lost/tracked ship counts.
/// `void ship` — launch a demo tracked ship on a maximally risky leg;
/// the next ticks roll incidents for it (watch STATS `void=`).
/// `void send <lost|delayed|ghost|mutated|wiped|anomaly>` (or just
/// `void <type>`) — force that incident on a fresh demo ship and
/// resolve it immediately.
fn handle_void_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use bevy_ecs::system::RunSystemOnce;
    use scale::layer2::fleet::{Fleet, FleetHealth, InTransit};
    use scale::layer2::mining::FleetCargo;
    use scale::layer2::void_between::{
        lost_ship_count, resolve_ship_incident, tracked_transit_count, CargoHold, IncidentType,
        ShipIncidentEvent, ShipTravelTracker, VoidLedger,
    };

    world.init_resource::<VoidLedger>();
    world.init_resource::<Events<ShipIncidentEvent>>();

    let sub = parts.get(1).map(|s| s.to_ascii_lowercase());
    match sub.as_deref() {
        None => {
            let ledger = *world.resource::<VoidLedger>();
            let lost = lost_ship_count(world);
            let tracked = tracked_transit_count(world);
            print_dashboard_panel(
                "THE VOID BETWEEN",
                &format!(
                    "Incidents resolved: {} (lost {}, delayed {}, ghost returns {}, crew mutated {}, data wiped {}, anomalies {}).\nShips lost in the void now: {lost}. Tracked ships in transit: {tracked}.\nUse `void ship` to launch a risky crossing, or `void send <type>` to force an incident.",
                    ledger.total,
                    ledger.lost,
                    ledger.delayed,
                    ledger.ghost_returns,
                    ledger.crew_mutated,
                    ledger.data_wiped,
                    ledger.anomalies,
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("ship") => {
            let origin = world.spawn_empty().id();
            let destination = world.spawn_empty().id();
            let mut tracker = ShipTravelTracker::for_leg(100.0);
            tracker.incident_risk_factor = 1.0; // demo leg: the void *will* notice
            let ship = world
                .spawn((
                    Fleet,
                    tracker,
                    InTransit { origin, destination, progress: 0.0, duration: 100.0 },
                    FleetCargo { contents: Vec::new(), capacity: 1000.0 },
                    CargoHold::default(),
                    FleetHealth { current: 100.0, max: 100.0 },
                ))
                .id();
            print_dashboard_panel(
                "VOID CROSSING",
                &format!(
                    "Demo ship #{} launched into the void on a maximally risky leg.\nRun `tick` and watch STATS void= / the chronicle — or `void send <type>` to force fate.",
                    ship.index()
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("send") | Some(_) => {
            let type_str = if sub.as_deref() == Some("send") {
                parts.get(2).copied().unwrap_or("ghost")
            } else {
                parts.get(1).copied().unwrap_or("ghost")
            };
            let Some(kind) = IncidentType::parse(type_str) else {
                print_dashboard_panel(
                    "ERROR",
                    "Usage: void | void ship | void send <lost|delayed|ghost|mutated|wiped|anomaly>",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            };
            let ship = world
                .spawn((
                    Fleet,
                    ShipTravelTracker { in_transit: true, ..ShipTravelTracker::default() },
                    FleetCargo { contents: Vec::new(), capacity: 1000.0 },
                    CargoHold::default(),
                    FleetHealth { current: 100.0, max: 100.0 },
                ))
                .id();
            // Clear stale buffered events first: a fresh run_system_once
            // reader would otherwise replay earlier debug sends.
            world.resource_mut::<Events<ShipIncidentEvent>>().clear();
            world
                .resource_mut::<Events<ShipIncidentEvent>>()
                .send(ShipIncidentEvent { ship_entity: ship, incident_type: kind });
            let _ = world.run_system_once(resolve_ship_incident);
            let ledger_total = world.resource::<VoidLedger>().total;
            let load = world
                .get::<FleetCargo>(ship)
                .map_or(0.0, FleetCargo::current_load);
            let hold = world.get::<CargoHold>(ship).map_or(0.0, |h| h.amount);
            print_dashboard_panel(
                "VOID INCIDENT",
                &format!(
                    "Forced a '{}' incident on demo ship #{}. Fleet cargo load: {load:.1}; simple hold: {hold:.1}.\nVoid ledger total is now {ledger_total}. See `void` for the full ledger and `chronicle` for the story.",
                    kind.label(),
                    ship.index(),
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Debug: orbital megastructure deorbiting (Spec 277).
/// `deorbit [size] [x] [y]` — trigger a deorbit crisis.
/// size: fragment | hulk | megastructure (default hulk).
/// Target defaults to the colony heart once the trigger system runs.
/// Debug: park a Layer-2 vessel over the colony (Spec 335). `shadow [size]`
/// — size is the Layer-2 vessel footprint in tiles (1-8, default 3); the
/// shadow footprint on the colony map is size x ORBITAL_PROJECTION_SCALE.
fn handle_shadow_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::environment::orbital_shadow::{
        OrbitalShadowCaster, OrbitalShadowCasters, OrbitalShadowMap, ORBITAL_PROJECTION_SCALE,
    };
    use scale::layer1::pop::Pop;

    let size: u32 = parts
        .get(1)
        .and_then(|s| s.parse().ok())
        .map(|s: u32| s.clamp(1, 8))
        .unwrap_or(3);

    // Park over the colony heart (mean living-pop position; map center fallback).
    let heart = {
        let mut query = world.query_filtered::<&GridPosition, With<Pop>>();
        let positions: Vec<GridPosition> = query.iter(world).copied().collect();
        if positions.is_empty() {
            GridPosition { x: 40, y: 25 }
        } else {
            let (sx, sy) = positions
                .iter()
                .fold((0i64, 0i64), |(x, y), p| (x + p.x as i64, y + p.y as i64));
            #[allow(clippy::cast_possible_truncation)]
            GridPosition {
                x: (sx / positions.len() as i64) as i32,
                y: (sy / positions.len() as i64) as i32,
            }
        }
    };

    world.init_resource::<OrbitalShadowCasters>();
    world.init_resource::<OrbitalShadowMap>();
    {
        let mut casters = world.resource_mut::<OrbitalShadowCasters>();
        casters.casters.push(OrbitalShadowCaster {
            name: "dreadnought squadron",
            center: heart,
            layer2_size: size,
            peak_block: 85.0,
            drift: (1, 0),
            farmland_chronicled: false,
        });
    }
    #[allow(clippy::cast_precision_loss)]
    let radius = size as f32 * ORBITAL_PROJECTION_SCALE / 2.0;
    print_dashboard_panel(
        "ORBITAL SHADOW",
        &format!(
            "A dreadnought squadron has parked in orbit above the colony.\nIts shadow (~{radius:.0} tile radius) is crawling across the map — solar panels and crops in the shade will suffer."
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: the Parasitic Habitation Block (Spec 434).
/// `phantom` — inspect housing conditions, blocks, residents, riots.
/// `phantom form` — force-form a block now (bypasses housing stats).
/// `phantom demolish` — demolish the block: instantly triggers the
/// riot (spec section 8), then removes it.
fn handle_phantom_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::social::phantom_block::{
        first_phantom_block, force_form_phantom_block, phantom_block_count,
        phantom_block_status_label, phantom_max_radicalization, phantom_resident_count,
        DemolishPhantomBlockEvent, HousingStats, PhantomBlockState,
    };
    match parts.get(1).copied() {
        Some("form") => {
            if force_form_phantom_block(world) {
                println!("A Phantom Block forms on a reserved tile near the colony heart. Run `tick 1` for the worst-off pops to move in.");
            } else {
                println!("A Phantom Block already stands. `phantom` to inspect it, `phantom demolish` to tear it down (and face the riot).");
            }
        }
        Some("demolish") => {
            if let Some(block) = first_phantom_block(world) {
                world
                    .resource_mut::<Events<DemolishPhantomBlockEvent>>()
                    .send(DemolishPhantomBlockEvent { block });
                println!("Demolition crews move against the Phantom Block. Its residents will riot — run `tick 1`.");
            } else {
                println!("No Phantom Block stands. Nothing to demolish.");
            }
        }
        _ => {
            let status = phantom_block_status_label(world);
            let blocks = phantom_block_count(world);
            let residents = phantom_resident_count(world);
            let maxrad = phantom_max_radicalization(world);
            let (quality, density, bad_ticks, riots, demolitions) = {
                let stats = world.get_resource::<HousingStats>();
                let state = world.get_resource::<PhantomBlockState>();
                (
                    stats.map_or(0.0, |s| s.quality_avg),
                    stats.map_or(0.0, |s| s.pop_density),
                    state.map_or(0, |s| s.bad_ticks),
                    state.map_or(0, |s| s.riots),
                    state.map_or(0, |s| s.demolitions),
                )
            };
            println!(
                "Status: {status}\nBlocks: {blocks}  Residents: {residents}  Max radicalization: {maxrad:.0}\nHousing: quality_avg={quality:.1} (slum-grade below 20)  pop_density={density:.1} (overcrowded above 100)  bad_ticks={bad_ticks}\nRiots: {riots}  Demolitions: {demolitions}\nCommands: `phantom form`, `phantom demolish`."
            );
        }
    }
}

/// Debug: the Phantom Debt (Spec 433).
/// `debt` — inspect debt/fleet/signatures state.
/// `debt trigger` — the Collection Fleet arrives with its demand.
/// `debt pay` — attempt payment from the real credits ledger.
/// `debt dark` — go dark: engage the real BlackoutProtocol and shut
/// down every generator (signatures read zero while dark).
/// `debt light` — end the blackout and restart every generator.
fn handle_debt_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::energy::BlackoutProtocol;
    use scale::layer3::phantom_debt::{
        collection_fleet_count, phantom_debt_status_label, set_all_generators_active,
        ColonySignatures, PayPhantomDebtEvent, PhantomDebtEvent, TriggerPhantomDebt,
    };
    world.init_resource::<Events<TriggerPhantomDebt>>();
    world.init_resource::<Events<PayPhantomDebtEvent>>();
    world.init_resource::<PhantomDebtEvent>();
    world.init_resource::<ColonySignatures>();
    world.init_resource::<BlackoutProtocol>();
    match parts.get(1).copied() {
        Some("trigger") => {
            world
                .resource_mut::<Events<TriggerPhantomDebt>>()
                .send(TriggerPhantomDebt);
            print_dashboard_panel(
                "PHANTOM DEBT",
                "An automated Collection Fleet has entered orbit, claiming this world was purchased by a defunct precursor empire. Run `tick 1` for its demand to land, then `debt` to inspect. Go dark (`debt dark`) for 3 days, pay the impossible sum, or face foreclosure.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("pay") => {
            world
                .resource_mut::<Events<PayPhantomDebtEvent>>()
                .send(PayPhantomDebtEvent);
            print_dashboard_panel(
                "PHANTOM DEBT PAYMENT",
                "Payment tendered from the colony credits ledger. Run `tick 1` and then `debt` to see whether the fleet accepted it.",
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("dark") => {
            world.resource_mut::<BlackoutProtocol>().active = true;
            let n = set_all_generators_active(world, false);
            print_dashboard_panel(
                "GOING DARK",
                &format!(
                    "Blackout protocol engaged; {n} generators shut down. Colony signatures read zero while the colony stays dark. The fleet needs 3 full days of darkness before it departs."
                ),
                Some(comfy_table::Color::Blue),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("light") => {
            world.resource_mut::<BlackoutProtocol>().active = false;
            let n = set_all_generators_active(world, true);
            print_dashboard_panel(
                "LIGHTS BACK ON",
                &format!("Blackout lifted; {n} generators restarted. The dark streak is broken."),
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            let (d_active, d_demand, d_dark, d_fore) = {
                let debt = world.resource::<PhantomDebtEvent>();
                (debt.active, debt.demand, debt.dark_ticks, debt.foreclosure_ticks_remaining)
            };
            let (s_power, s_tech) = {
                let sig = world.resource::<ColonySignatures>();
                (sig.power, sig.tech)
            };
            let status = phantom_debt_status_label(world);
            let fleets = collection_fleet_count(world);
            print_dashboard_panel(
                "PHANTOM DEBT",
                &format!(
                    "Status: {status}\nActive: {}  Demand: {:.0} credits  Dark ticks: {}  Foreclosure in: {} ticks\nSignatures: power={:.1} tech={:.1} (dark = both zero)\nCollection Fleet entities in Layer 2: {fleets}\nCommands: `debt trigger`, `debt pay`, `debt dark`, `debt light`.",
                    d_active, d_demand, d_dark, d_fore, s_power, s_tech
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

fn handle_deorbit_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::disasters::deorbit::{DeorbitEvent, MegastructureSize};

    let size = parts
        .get(1)
        .and_then(|s| MegastructureSize::parse(s))
        .unwrap_or_default();
    let target = match (parts.get(2), parts.get(3)) {
        (Some(xs), Some(ys)) => match (xs.parse::<i32>(), ys.parse::<i32>()) {
            (Ok(x), Ok(y)) => Some(GridPosition { x, y }),
            _ => None,
        },
        _ => None,
    };

    world.init_resource::<Events<DeorbitEvent>>();
    world
        .resource_mut::<Events<DeorbitEvent>>()
        .send(DeorbitEvent {
            size,
            target,
            warning_ticks: None,
        });
    print_dashboard_panel(
        "DEORBIT INBOUND",
        &format!(
            "Orbital spotters report a {} falling toward the colony.\nIt will strike in ~600 ticks — build {} tether arrays (`tether`) to catch it.",
            size.label(),
            size.required_tethers(),
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: build tether arrays (Spec 277). `tether [n]` — construct n tether
/// arrays on free tiles near the colony center (grants Electromagnetism and
/// the metal to build them, like the other debug build commands).

/// Spec 454: gravitational debt debug surface.
/// `gravdebt` lists generators and outstanding debt, `gravdebt place`
/// builds one near the colony center, `gravdebt poweroff` cuts power to
/// all generators (their debt releases on the next tick).

/// Spec 455: stellar forge debug surface.
/// `stellarforge` lists forges, `stellarforge place` kindles one in
/// close orbit (anchored over the colony center, with starter metal +
/// coolant shipped from Layer 1), `stellarforge coolant <n>` ships n
/// coolant up from the surface, `stellarforge dry` drains the colony
/// coolant ledger, `stellarforge stress` drives stress to the brink.
fn handle_stellarforge_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer2::stellar_forge::{StellarForge, ThermalStress};

    match parts.get(1).copied() {
        Some("place") => {
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
                resources.max_metal = resources.max_metal.max(1000.0);
                resources.water = resources.water.max(100.0);
                resources.max_water = resources.max_water.max(1000.0);
                resources.max_stellar_alloys = resources.max_stellar_alloys.max(1000.0);
            }
            world.spawn((
                StellarForge::default(),
                ThermalStress::default(),
                GridPosition { x: 40, y: 25 },
                scale::layer2::station::Station {
                    station_type: scale::layer2::fleet::StationType::StellarForge,
                },
            ));
            world.init_resource::<bevy_ecs::event::Events<
                scale::layer1::chronicle::AddChronicleEvent,
            >>();
            world
                .resource_mut::<bevy_ecs::event::Events<scale::layer1::chronicle::AddChronicleEvent>>()
                .send(scale::layer1::chronicle::AddChronicleEvent {
                    text: format!(
                        "{} above the colony. It will drink coolant every tick — starve it and it melts.",
                        scale::layer2::stellar_forge::FORGE_ONLINE_TEXT
                    ),
                    importance: scale::layer1::chronicle::EventImportance::Major,
                });
            print_dashboard_panel(
                "STELLAR FORGE",
                "A Stellar Forge kindles in close orbit over (40, 25), stocked with metal and coolant shipped from Layer 1. Watch `stellarforges` / `stellar_alloys` / `forge_stress` in STATS.",
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("coolant") => {
            let n: f32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(50.0);
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.max_water = resources.max_water.max(1000.0);
                resources.water = (resources.water + n).min(resources.max_water);
            }
            print_dashboard_panel(
                "STELLAR FORGE COOLANT",
                &format!("Shipped {n:.0} coolant up from Layer 1 to the forge."),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        Some("dry") => {
            world.resource_mut::<ColonyResources>().water = 0.0;
            print_dashboard_panel(
                "STELLAR FORGE COOLANT",
                "Coolant ledger drained. The forge will gain thermal stress every tick until it melts down.",
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("stress") => {
            let mut query = world.query::<&mut ThermalStress>();
            let mut count = 0usize;
            for mut stress in query.iter_mut(world) {
                stress.current_stress = stress.max_stress - 5.0;
                count += 1;
            }
            print_dashboard_panel(
                "STELLAR FORGE",
                &format!("Drove {count} forge(s) to the brink of meltdown (stress = max - 5). Dry it out and tick to vent a flare."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            let mut lines = String::new();
            let mut query = world.query::<(
                bevy_ecs::entity::Entity,
                &StellarForge,
                &ThermalStress,
                Option<&GridPosition>,
            )>();
            let mut count = 0usize;
            for (entity, forge, stress, pos) in query.iter(world) {
                count += 1;
                let (x, y) = pos.map_or((0, 0), |p| (p.x, p.y));
                lines.push_str(&format!(
                    "Forge {:?} anchored over ({x}, {y}): active={} stress={:.1}/{:.1}\n",
                    entity, forge.active, stress.current_stress, stress.max_stress
                ));
            }
            if count == 0 {
                lines.push_str("No stellar forges. Build one: `stellarforge place`.\n");
            }
            let alloys = world.resource::<ColonyResources>().stellar_alloys;
            lines.push_str(&format!("Stellar Alloys in ledger: {alloys:.1}"));
            print_dashboard_panel(
                "STELLAR FORGES",
                lines.trim_end(),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}



fn handle_biotransit_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::crafting::byproducts::Inventory;
    use scale::layer1::logistics::biological_transit::{
        BioTransitNutrients, FungalNetwork, Pathogen,
    };
    use scale::layer1::map::GridPosition;
    use scale::layer1::resources::ResourceType;

    match parts.get(1).copied() {
        Some("grow") => {
            // `biotransit grow <x> <y> [stone_stock]` — first grow
            // creates the network; later grows link a new node tile
            // (and spawn its stockpile inventory) into it.
            let x = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let y = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let stock = parts.get(4).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let pos = GridPosition { x, y };
            let mut inventory = Inventory { items: vec![], capacity: 1000 };
            if stock > 0 {
                inventory.add(ResourceType::Stone, stock);
            }
            world.spawn((pos, inventory));
            let mut linked = false;
            let mut query = world.query::<&mut FungalNetwork>();
            for mut network in query.iter_mut(world) {
                if !network.connected_nodes.contains(&pos) {
                    network.connected_nodes.push(pos);
                }
                linked = true;
                break;
            }
            if !linked {
                world.spawn(FungalNetwork::new(vec![pos]));
            }
            print_dashboard_panel(
                "BIOTRANSIT",
                &format!("A living node links into the fungal transit at ({x}, {y}), stocked with {stock} stone. Feed it: `biotransit feed 10`, then `tick 1` and watch biotransit_throughput= in STATS; stock rides the conveyor to the last linked node."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("feed") => {
            let amount = parts.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
            // init first: the resource is only created by the tick
            // pipeline, and feeding before tick 1 must not be lost.
            world.init_resource::<BioTransitNutrients>();
            world.resource_mut::<BioTransitNutrients>().pending += amount;
            print_dashboard_panel(
                "BIOTRANSIT",
                &format!("{amount} nutrients are fed to the network. On the next tick training converts them to throughput (1.0 per unit, cap 100)."),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        Some("infect") => {
            let x = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let y = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            world.spawn((Pathogen, GridPosition { x, y }));
            print_dashboard_panel(
                "BIOTRANSIT",
                &format!("A pathogen settles at ({x}, {y}). If that tile is linked, the next ticks carry it to EVERY linked node at once — watch biotransit_diseased= / biotransit_pathogens= in STATS."),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("prune") => {
            let x = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let y = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let pos = GridPosition { x, y };
            let mut done = false;
            let mut query = world.query::<&mut FungalNetwork>();
            for mut network in query.iter_mut(world) {
                if network.prune_node(&pos) {
                    done = true;
                }
            }
            print_dashboard_panel(
                "BIOTRANSIT",
                if done {
                    "The node is burned out of the network; throughput drops 20% but the sickness can no longer ride that link."
                } else {
                    "Usage: `biotransit prune <x> <y>` with a linked node tile."
                },
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let mut lines = String::new();
            {
                let mut query = world.query::<&FungalNetwork>();
                for network in query.iter(world) {
                    lines.push_str(&format!(
                        "Network: nodes={} throughput={:.1} diseased={} fed={:.1} transferred={}\n",
                        network.connected_nodes.len(),
                        network.throughput,
                        network.is_diseased,
                        network.nutrients_fed,
                        network.total_transferred,
                    ));
                    for node in &network.connected_nodes {
                        lines.push_str(&format!("  node ({}, {})\n", node.x, node.y));
                    }
                }
            }
            if lines.is_empty() {
                lines.push_str("No fungal transit network. Grow one: `biotransit grow <x> <y> [stone]`.\n");
            }
            let (networks, nodes, throughput, diseased, transferred, pathogens) =
                scale::layer1::logistics::biological_transit::biological_transit_stats(world);
            lines.push_str(&format!(
                "Totals: networks={networks} nodes={nodes} throughput={throughput:.1} diseased={diseased} transferred={transferred} pathogens={pathogens}"
            ));
            print_dashboard_panel("BIOTRANSIT", lines.trim_end(), Some(comfy_table::Color::Cyan), None);
        }
    }
}

fn handle_mycelial_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::crafting::byproducts::Inventory;
    use scale::layer1::logistics::mycelial::{
        DiseaseCarrier, MycelialFilter, MycelialNetwork, MycelialNode, MycelialTransportEvent,
    };
    use scale::layer1::map::GridPosition;
    use scale::layer1::resources::ResourceType;

    fn parse_resource(name: &str) -> Option<ResourceType> {
        match name.to_ascii_lowercase().as_str() {
            "stone" => Some(ResourceType::Stone),
            "wood" => Some(ResourceType::Wood),
            "food" => Some(ResourceType::Food),
            "ore" => Some(ResourceType::Ore),
            "metal" => Some(ResourceType::Metal),
            _ => None,
        }
    }

    match parts.get(1).copied() {
        Some("place") => {
            // `mycelial place <x> <y> [stone_amount]` — grow a connected
            // node, optionally stocked with stone for a transport demo.
            let x = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(10);
            let y = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(10);
            let stock = parts.get(4).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let mut inventory = Inventory {
                items: vec![],
                capacity: 1000,
            };
            if stock > 0 {
                inventory.add(ResourceType::Stone, stock);
            }
            let entity = world
                .spawn((MycelialNode::connected(), GridPosition { x, y }, inventory))
                .id();
            if let Some(mut network) = world.get_resource_mut::<MycelialNetwork>() {
                network.nodes.insert(GridPosition { x, y });
            }
            print_dashboard_panel(
                "MYCELIAL",
                &format!(
                    "A mycelial node (id {}) links into the network at ({x}, {y}), stocked with {stock} stone. Grow a second with `mycelial place <x> <y>`, then move stock with `mycelial send <from_id> <to_id> [amount]` — or seed a carrier with `mycelial infect <id>` and watch mycelial_contaminated= in STATS.",
                    entity.index()
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("send") => {
            // `mycelial send <from_index> <to_index> [amount] [resource]`
            let from = parts.get(2).and_then(|s| s.parse::<u32>().ok());
            let to = parts.get(3).and_then(|s| s.parse::<u32>().ok());
            let amount = parts.get(4).and_then(|s| s.parse::<u32>().ok()).unwrap_or(50);
            let resource = parts
                .get(5)
                .and_then(|s| parse_resource(s))
                .unwrap_or(ResourceType::Stone);
            let (Some(from), Some(to)) = (from, to) else {
                print_dashboard_panel(
                    "MYCELIAL",
                    "Usage: `mycelial send <from_id> <to_id> [amount] [resource]` — ids are the numbers shown by `mycelial place` / `mycelial`.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            };
            // Entity indices from the panel map back to live entities by
            // scanning node entities for a matching index.
            let mut source = None;
            let mut destination = None;
            {
                let mut query = world.query::<(bevy_ecs::entity::Entity, &MycelialNode)>();
                for (entity, _) in query.iter(world) {
                    if entity.index() == from {
                        source = Some(entity);
                    }
                    if entity.index() == to {
                        destination = Some(entity);
                    }
                }
            }
            let (Some(source), Some(destination)) = (source, destination) else {
                print_dashboard_panel(
                    "MYCELIAL",
                    "One of those ids is not a live mycelial node. Run `mycelial` to list nodes.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            };
            world.send_event(MycelialTransportEvent {
                source,
                destination,
                resource,
                amount,
            });
            print_dashboard_panel(
                "MYCELIAL",
                &format!(
                    "The network pulses: up to {amount} {resource:?} will flow from node {from} to node {to} on the next tick. Run `tick 1` and check `mycelial`."
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        Some("infect") => {
            // `mycelial infect <id>` — seed a disease carrier on a node.
            let target = parts.get(2).and_then(|s| s.parse::<u32>().ok());
            let mut done = false;
            if let Some(target) = target {
                let mut found = None;
                {
                    let mut query = world.query::<(bevy_ecs::entity::Entity, &MycelialNode)>();
                    for (entity, _) in query.iter(world) {
                        if entity.index() == target {
                            found = Some(entity);
                        }
                    }
                }
                if let Some(entity) = found {
                    world.entity_mut(entity).insert(DiseaseCarrier {
                        pathogen_id: "blight_strain_a".to_string(),
                    });
                    done = true;
                }
            }
            print_dashboard_panel(
                "MYCELIAL",
                if done {
                    "A carrier stirs in the network. On the next ticks the blight attempts to spread to every other connected, unfiltered node — watch mycelial_contaminated= in STATS."
                } else {
                    "Usage: `mycelial infect <id>` with a live node id from `mycelial`."
                },
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("filter") => {
            // `mycelial filter <id>` — grow a filter over a node (§5).
            let target = parts.get(2).and_then(|s| s.parse::<u32>().ok());
            let mut done = false;
            if let Some(target) = target {
                let mut found = None;
                {
                    let mut query = world.query::<(bevy_ecs::entity::Entity, &MycelialNode)>();
                    for (entity, _) in query.iter(world) {
                        if entity.index() == target {
                            found = Some(entity);
                        }
                    }
                }
                if let Some(entity) = found {
                    world.entity_mut(entity).insert(MycelialFilter);
                    done = true;
                }
            }
            print_dashboard_panel(
                "MYCELIAL",
                if done {
                    "A filter membrane grows over the node. It will not receive pathogens from the network."
                } else {
                    "Usage: `mycelial filter <id>` with a live node id from `mycelial`."
                },
                Some(comfy_table::Color::Green),
                None,
            );
        }
        _ => {
            let mut lines = String::new();
            {
                let mut query = world.query::<(
                    bevy_ecs::entity::Entity,
                    &MycelialNode,
                    &GridPosition,
                    Option<&Inventory>,
                    Option<&DiseaseCarrier>,
                    Option<&MycelialFilter>,
                )>();
                for (entity, node, pos, inventory, carrier, filter) in query.iter(world) {
                    let stored = inventory.map_or(0, |i| i.total_amount());
                    lines.push_str(&format!(
                        "Node {} at ({}, {}): connected={} contaminated={} stored={}{}{}\n",
                        entity.index(),
                        pos.x,
                        pos.y,
                        node.connected,
                        node.is_contaminated,
                        stored,
                        if carrier.is_some() { " carrier" } else { "" },
                        if filter.is_some() { " filtered" } else { "" },
                    ));
                }
            }
            if lines.is_empty() {
                lines.push_str("No mycelial nodes. Grow one: `mycelial place <x> <y> [stone]`.\n");
            }
            let (nodes, connected, contaminated, stored) =
                scale::layer1::logistics::mycelial::mycelial_stats(world);
            lines.push_str(&format!(
                "Network: nodes={nodes} connected={connected} contaminated={contaminated} stored={stored}"
            ));
            print_dashboard_panel(
                "MYCELIAL",
                lines.trim_end(),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

fn handle_heliumvine_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::helium_vine::{
        AccumulatedLift, AnchoredTo, FloatingAway, HasRoof, StructuralIntegrity, UpwardPull,
        WeatherStress,
    };

    match parts.get(1).copied() {
        Some("place") => {
            // Anchor the vines to the first building in the colony,
            // equipping it with a roof the vines can threaten
            // (integrity 12.0 vs 3 vines x 5.0 lift = detachment on the
            // next ticks unless the roof is reinforced — the demo *is*
            // the mechanic).
            let target = {
                let mut query =
                    world.query::<(bevy_ecs::entity::Entity, &scale::layer1::building::Building)>();
                query.iter(world).next().map(|(entity, _)| entity)
            };
            let Some(building_entity) = target else {
                print_dashboard_panel(
                    "HELIUM-VINES",
                    "No buildings in the colony to anchor vines to yet.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            };
            let pos = world
                .get::<scale::layer1::core::map::GridPosition>(building_entity)
                .copied()
                .unwrap_or(scale::layer1::core::map::GridPosition { x: 0, y: 0 });
            {
                let mut entity = world.entity_mut(building_entity);
                if entity.get::<StructuralIntegrity>().is_none() {
                    entity.insert(StructuralIntegrity {
                        max_load: 100.0,
                        current_load: 0.0,
                        base_integrity: 12.0,
                    });
                }
                if entity.get::<AccumulatedLift>().is_none() {
                    entity.insert(AccumulatedLift::default());
                }
                if entity.get::<HasRoof>().is_none() {
                    entity.insert(HasRoof(true));
                }
                if entity.get::<WeatherStress>().is_none() {
                    entity.insert(WeatherStress::default());
                }
            }
            let count = parts
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(3)
                .min(20);
            for _ in 0..count {
                world.spawn((
                    scale::layer1::flora::Flora {
                        flora_type: scale::layer1::flora::FloraType::HeliumVine,
                        ..Default::default()
                    },
                    UpwardPull::default(),
                    AnchoredTo {
                        target: building_entity,
                    },
                    pos,
                ));
            }
            print_dashboard_panel(
                "HELIUM-VINES",
                &format!(
                    "Anchored {count} helium-vine(s) to the building at ({}, {}). Total lift {:.1} vs roof integrity 12.0 — watch `heliumvines`/`roofless` in STATS.",
                    pos.x,
                    pos.y,
                    f32::from(count as u16) * UpwardPull::default().force
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("storm") => {
            // Debug seam: force storm weather so WeatherStress doubles
            // and marginal roofs tear free.
            let mut weather = world.resource_mut::<scale::layer1::nature::weather::WeatherState>();
            weather.current_weather = scale::layer1::nature::weather::WeatherType::Storm;
            weather.duration_remaining = weather.duration_remaining.max(500);
            print_dashboard_panel(
                "HELIUM-VINES",
                "A storm rolls in. Weather stress on vine-roofed buildings doubles — marginal roofs will tear free.",
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let mut lines = String::new();
            let mut query = world.query::<(
                &UpwardPull,
                Option<&AnchoredTo>,
                Option<&FloatingAway>,
            )>();
            let mut count = 0usize;
            for (pull, anchored, floating) in query.iter(world) {
                count += 1;
                let state = if floating.is_some() {
                    "floating away"
                } else if anchored.is_some() {
                    "anchored"
                } else {
                    "unanchored"
                };
                lines.push_str(&format!("Vine: lift={:.1} ({state})\n", pull.force));
            }
            if count == 0 {
                lines.push_str("No helium-vines. Grow some: `heliumvine place [n]`.\n");
            }
            let (vines, lift, roofless, floating, roofs_lost, vines_lost) =
                scale::layer1::helium_vine::helium_vine_stats(world);
            lines.push_str(&format!(
                "Anchored vines={vines} total_lift={lift:.1} roofless={roofless} floating={floating} roofs_lost={roofs_lost} vines_lost={vines_lost}"
            ));
            print_dashboard_panel(
                "HELIUM-VINES",
                lines.trim_end(),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}


/// Spec 461 The Panopticon Morale: `panopticon` panel, `panopticon place`
/// (debug placement + tech/cost bypass mirroring `ghost place`),
/// `panopticon power on|off` (flip every camera's PowerConsumer —
/// `off` is the power-loss playtest: hidden stress converts to real
/// stress on the next tick).

/// Spec 462 Zero-G Sports: `zerog` panel, `zerog place` (spawn an arena
/// at the colony heart), `zerog match` (pair the first two living pops
/// into a driftball match at the arena — resolves on the next tick).
fn handle_zerog_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::zero_g_sports::{
        PlayZeroGSportsAction, ZeroGArena, ZeroGSportsState,
    };
    match parts.get(1).copied() {
        Some("place") => {
            let pos = {
                let mut q = world.query::<&scale::layer1::map::GridPosition>();
                let positions: Vec<_> = q.iter(world).copied().collect();
                if positions.is_empty() {
                    scale::layer1::map::GridPosition { x: 40, y: 22 }
                } else {
                    positions[0]
                }
            };
            world.spawn((ZeroGArena::default(), pos));
            print_dashboard_panel(
                "ZERO-G SPORTS",
                &format!(
                    "Zero-G Arena opened at ({}, {}). `zerog match` pairs two pops for driftball: winner +morale, loser takes injury and exhaustion.",
                    pos.x, pos.y
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        Some("match") => {
            let arena = {
                let mut q =
                    world.query_filtered::<Entity, With<ZeroGArena>>();
                q.iter(world).next()
            };
            match arena {
                None => print_dashboard_panel(
                    "ZERO-G SPORTS",
                    "No Zero-G Arena yet — run `zerog place` first.",
                    Some(comfy_table::Color::Yellow),
                    None,
                ),
                Some(arena) => {
                    let pops: Vec<Entity> = {
                        let mut q = world.query_filtered::<Entity, With<scale::layer1::pop::Pop>>();
                        q.iter(world).take(2).collect()
                    };
                    if pops.len() < 2 {
                        print_dashboard_panel(
                            "ZERO-G SPORTS",
                            "Need at least two pops for a driftball match.",
                            Some(comfy_table::Color::Yellow),
                            None,
                        );
                    } else {
                        let (a, b) = (pops[0], pops[1]);
                        world.entity_mut(a).insert(PlayZeroGSportsAction {
                            target_arena: arena,
                            opponent: Some(b),
                        });
                        world.entity_mut(b).insert(PlayZeroGSportsAction {
                            target_arena: arena,
                            opponent: Some(a),
                        });
                        print_dashboard_panel(
                            "ZERO-G SPORTS",
                            "Driftball match set! Tick once to resolve it — one pop takes the glory, the other takes the bruises.",
                            Some(comfy_table::Color::Cyan),
                            None,
                        );
                    }
                }
            }
        }
        _ => {
            let (arenas, matches, injuries, spectators) =
                scale::layer1::social::zero_g_sports::zero_g_stats(world);
            let _ = world.get_resource::<ZeroGSportsState>();
            print_dashboard_panel(
                "ZERO-G SPORTS",
                &format!(
                    "Zero-G Arenas: {arenas} | Driftball matches: {matches} | Injuries: {injuries} | Spectator boosts: {spectators}\nPlace: `zerog place` | Match: `zerog match`"
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

fn handle_panopticon_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::panopticon::{OverseerCamera, PanopticonState};
    match parts.get(1).copied() {
        Some("place") => {
            {
                use scale::layer1::tech::{Tech, TechState};
                let mut tech = world.resource_mut::<TechState>();
                tech.total_capacity = tech.total_capacity.max(200.0);
                if !tech.is_unlocked(Tech::Electromagnetism) {
                    tech.unlock(Tech::Electromagnetism);
                }
            }
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
            }
            let mut placed_at: Option<(i32, i32)> = None;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if scale::layer1::building::try_place_building(
                        world,
                        x,
                        y,
                        scale::layer1::building::BuildingType::OverseerCamera,
                    ) {
                        placed_at = Some((x, y));
                        break 'scan;
                    }
                }
            }
            match placed_at {
                Some((x, y)) => {
                    // Power the camera so the playtest starts surveilled.
                    let cams: Vec<Entity> = {
                        let mut q = world.query_filtered::<Entity, With<OverseerCamera>>();
                        q.iter(world).collect()
                    };
                    for cam in cams {
                        if let Some(mut power) =
                            world.get_mut::<scale::layer1::energy::PowerConsumer>(cam)
                        {
                            power.active = true;
                        }
                    }
                    print_dashboard_panel(
                        "PANOPTICON",
                        &format!(
                            "Overseer Camera placed at ({x}, {y}) and powered. Pops within {} tiles work at 120% while liberty/leisure drain at twice the rate and hidden stress builds. `panopticon power off` cuts it — watch hidden stress convert.",
                            scale::layer1::panopticon::DEFAULT_CAMERA_RADIUS
                        ),
                        Some(comfy_table::Color::Red),
                        None,
                    );
                }
                None => print_dashboard_panel(
                    "PANOPTICON",
                    "No free tile found for an Overseer Camera.",
                    Some(comfy_table::Color::Red),
                    None,
                ),
            }
        }
        Some("power") => {
            let on = parts.get(2).copied() == Some("on");
            let cams: Vec<Entity> = {
                let mut q = world.query_filtered::<Entity, With<OverseerCamera>>();
                q.iter(world).collect()
            };
            let n = cams.len();
            for cam in cams {
                if let Some(mut power) =
                    world.get_mut::<scale::layer1::energy::PowerConsumer>(cam)
                {
                    power.active = on;
                }
            }
            print_dashboard_panel(
                "PANOPTICON",
                &format!(
                    "Camera power {} ({n} camera(s)). {}",
                    if on { "RESTORED" } else { "CUT" },
                    if on {
                        "Surveillance resumes."
                    } else {
                        scale::layer1::panopticon::POWER_LOSS_TEXT
                    }
                ),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let (cameras, powered, surveilled, hidden) =
                scale::layer1::panopticon::panopticon_stats(world);
            let (losses, converted) = world
                .get_resource::<PanopticonState>()
                .map_or((0, 0.0), |s| (s.power_loss_events, s.stress_converted));
            print_dashboard_panel(
                "PANOPTICON",
                &format!(
                    "Overseer Cameras: {cameras} ({powered} powered) | Surveilled pops: {surveilled} | Hidden stress outstanding: {hidden:.1} | Power-loss conversions: {losses} ({converted:.1} stress dumped into the breakdown lane)\nPlace: `panopticon place` | Power: `panopticon power on|off`"
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 460 The Bureau of Redundancy: `bureau` panel, `bureau on|off`
/// (toggle the Double-Verification edict on the real ColonyPolicies
/// lane), `bureau job [surgery|manufacturing|reactor|routine]` (spawn a
/// critical job performed by a real pop, no verifier), and
/// `bureau verify` (assign a distinct second pop as verifier to every
/// waiting job — the manual form of the auto-assign system).
/// Spec 464 (alternate): Bureaucratic Language controls (headless `highspeech`).
fn handle_highspeech_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::bureaucratic_language::{
        high_speech_census, AdministrationLevel, BureaucraticLanguageState, HighSpeechEnabled,
        HIGH_SPEECH_MATURE_LEVEL,
    };
    world.init_resource::<AdministrationLevel>();
    world.init_resource::<HighSpeechEnabled>();
    world.init_resource::<BureaucraticLanguageState>();
    match parts.get(1).copied() {
        Some("on") => {
            world.resource_mut::<AdministrationLevel>().0 = HIGH_SPEECH_MATURE_LEVEL;
            print_dashboard_panel(
                "HIGHSPEECH",
                &format!(
                    "Administration level set to {HIGH_SPEECH_MATURE_LEVEL}. High Speech takes force on the next tick: pops who cannot parse it will work under a WorkDelay until they learn the register."
                ),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("off") => {
            world.resource_mut::<AdministrationLevel>().0 = 0;
            print_dashboard_panel(
                "HIGHSPEECH",
                "Administration level set to 0. High Speech lapses on the next tick and outstanding WorkDelays clear.",
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("level") => {
            let n: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            world.resource_mut::<AdministrationLevel>().0 = n;
            print_dashboard_panel(
                "HIGHSPEECH",
                &format!("Administration level set to {n}."),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let (enabled, level, delayed, fluent, bureaucrats) = high_speech_census(world);
            let (activations, learned, peak) = world
                .get_resource::<BureaucraticLanguageState>()
                .map_or((0, 0, 0), |s| (s.activations, s.pops_learned, s.peak_delayed));
            print_dashboard_panel(
                "HIGHSPEECH",
                &format!(
                    "High Speech: {} | Administration level: {level} (adopts at {}) | Education required: {} | Delayed pops: {delayed} (peak {peak}) | Fluent by exposure: {fluent} (learned {learned}) | Bureaucrats: {bureaucrats} | Adoptions: {activations}\nSet: `highspeech on|off` | `highspeech level <n>`",
                    if enabled { "IN FORCE" } else { "not in force" },
                    scale::layer1::administration::bureaucratic_language::HIGH_SPEECH_ADMIN_THRESHOLD,
                    scale::layer1::administration::bureaucratic_language::required_education(level),
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 465: Cult of the Forgotten Machine controls (headless `machinecult`).
fn handle_machinecult_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::forgotten_machine::{
        forgotten_machine_census, Cultist, ForgottenMachineState, MachineMaintenance,
        MachineQuirk, QuirkKind, QUIRK_DEBT_THRESHOLD,
    };
    world.init_resource::<ForgottenMachineState>();
    match parts.get(1).copied() {
        Some("neglect") => {
            // Damage the first building and load it with maintenance
            // debt so a quirk forms on the next tick.
            let target = {
                let mut q = world.query::<(bevy_ecs::entity::Entity, &scale::layer1::building::Building)>();
                let mut first: Option<bevy_ecs::entity::Entity> = None;
                let mut chosen: Option<bevy_ecs::entity::Entity> = None;
                for (entity, building) in q.iter(world) {
                    if first.is_none() {
                        first = Some(entity);
                    }
                    if scale::layer1::tech::forgotten_machine::is_complex_machinery(building.building_type) {
                        chosen = Some(entity);
                        break;
                    }
                }
                chosen.or(first)
            };
            if let Some(entity) = target {
                if let Some(mut structure) = world.get_mut::<scale::layer1::structure::Structure>(entity) {
                    structure.current_hp = (structure.max_hp * 0.4).max(1.0);
                }
                world.entity_mut(entity).insert(MachineMaintenance {
                    debt: QUIRK_DEBT_THRESHOLD + 50.0,
                    ticks_unmaintained: 200,
                });
                print_dashboard_panel(
                    "MACHINECULT",
                    "A machine has been left damaged and forgotten, its maintenance debt far past the quirk threshold. Run `tick` and watch for the quirk — and for who starts listening to it.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "MACHINECULT",
                    "No building exists to neglect yet.",
                    Some(comfy_table::Color::Red),
                    None,
                );
            }
        }
        Some("quirk") => {
            let target = {
                let mut q = world.query::<(bevy_ecs::entity::Entity, &scale::layer1::building::Building)>();
                let mut first: Option<bevy_ecs::entity::Entity> = None;
                let mut chosen: Option<bevy_ecs::entity::Entity> = None;
                for (entity, building) in q.iter(world) {
                    if first.is_none() {
                        first = Some(entity);
                    }
                    if scale::layer1::tech::forgotten_machine::is_complex_machinery(building.building_type) {
                        chosen = Some(entity);
                        break;
                    }
                }
                chosen.or(first)
            };
            if let Some(entity) = target {
                world.entity_mut(entity).insert((
                    MachineMaintenance {
                        debt: QUIRK_DEBT_THRESHOLD + 50.0,
                        ticks_unmaintained: 200,
                    },
                    MachineQuirk {
                        kind: QuirkKind::TheHum,
                    },
                ));
                print_dashboard_panel(
                    "MACHINECULT",
                    "A machine now hums at the edge of hearing. Nearby pops will start listening on the next ticks; the susceptible will not stay mechanics for long.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "MACHINECULT",
                    "No building exists to give a quirk yet.",
                    Some(comfy_table::Color::Red),
                    None,
                );
            }
        }
        Some("convert") => {
            let machine = {
                let mut q = world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::query::With<MachineQuirk>>();
                q.iter(world).next()
            };
            let pop = {
                let mut q = world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::query::With<scale::layer1::pop::Pop>>();
                q.iter(world).next()
            };
            if let (Some(machine), Some(pop)) = (machine, pop) {
                world.entity_mut(pop).insert(Cultist {
                    target_machine: machine,
                });
                print_dashboard_panel(
                    "MACHINECULT",
                    "A pop has heard the machine's quirk as a mandate and joined its keepers. Watch for sabotaged repairs and offerings leaving the stockpile.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "MACHINECULT",
                    "Conversion needs a quirky machine (`machinecult quirk`) and at least one pop.",
                    Some(comfy_table::Color::Red),
                    None,
                );
            }
        }
        _ => {
            let (quirks, cultists, sabotages, offerings) = forgotten_machine_census(world);
            let (quirks_formed, cults_formed, conversions, resistances, offered_metal, offered_food) = world
                .get_resource::<ForgottenMachineState>()
                .map_or((0, 0, 0, 0, 0.0, 0.0), |s| {
                    (
                        s.quirks_formed,
                        s.cults_formed,
                        s.conversions,
                        s.resistances,
                        s.offerings_metal,
                        s.offerings_food,
                    )
                });
            print_dashboard_panel(
                "MACHINECULT",
                &format!(
                    "Forgotten Machine cult: quirky machines: {quirks} (formed {quirks_formed}) | Cultists: {cultists} (conversions {conversions}, cults formed {cults_formed}, resisted rolls {resistances}) | Sabotaged repairs: {sabotages} | Offerings: {offerings} (metal {offered_metal:.1}, food {offered_food:.1})\nSeed one: `machinecult neglect` | `machinecult quirk` | `machinecult convert`"
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

fn handle_bureau_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};
    use scale::layer1::bureau_of_redundancy::{BureauState, CriticalJob, CriticalJobKind};
    match parts.get(1).copied() {
        Some("on") | Some("off") => {
            let on = parts.get(1).copied() == Some("on");
            let mut policies = world.resource_mut::<ColonyPolicies>();
            if on {
                policies.enable(Policy::DoubleVerification);
            } else {
                policies.disable(Policy::DoubleVerification);
            }
            print_dashboard_panel(
                "BUREAU OF REDUNDANCY",
                &format!(
                    "Double-Verification is now {}. Critical jobs need a performer + a distinct verifier; verified work is accident-proof at half rate; unverified critical work stalls.",
                    if on { "ACTIVE" } else { "repealed" }
                ),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("job") => {
            let kind = parts
                .get(2)
                .and_then(|t| CriticalJobKind::parse(t))
                .unwrap_or(CriticalJobKind::Surgery);
            let performer = {
                let mut q = world.query_filtered::<Entity, With<Pop>>();
                q.iter(world).next()
            };
            if let Some(performer) = performer {
                world.spawn(CriticalJob::new(kind, performer));
                // The resource is initialized on the first sim tick;
                // a `bureau job` before any tick must not panic.
                world.init_resource::<BureauState>();
                world.resource_mut::<BureauState>().jobs_spawned += 1;
                print_dashboard_panel(
                    "BUREAU OF REDUNDANCY",
                    &format!(
                        "Filed a critical job: {} (performer {performer:?}, no verifier). With the edict on (`bureau on`) it stalls until verified — `bureau verify` or wait for auto-assignment on tick.",
                        kind.label()
                    ),
                    Some(comfy_table::Color::Cyan),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "BUREAU OF REDUNDANCY",
                    "No pops in the colony to perform a critical job.",
                    Some(comfy_table::Color::Red),
                    None,
                );
            }
        }
        Some("verify") => {
            let pops: Vec<Entity> = {
                let mut q = world.query_filtered::<Entity, With<Pop>>();
                let mut v: Vec<Entity> = q.iter(world).collect();
                v.sort_unstable();
                v
            };
            let mut assigned = 0usize;
            let mut jobs: Vec<Entity> = {
                let mut q = world.query_filtered::<Entity, With<CriticalJob>>();
                q.iter(world).collect()
            };
            jobs.sort_unstable();
            for job_entity in jobs {
                let (performer, has_verifier) = world
                    .get::<CriticalJob>(job_entity)
                    .map_or((None, true), |j| (j.assigned_pop, j.has_verifier()));
                if has_verifier {
                    continue;
                }
                if let Some(verifier) = pops.iter().copied().find(|p| Some(*p) != performer) {
                    if let Some(mut job) = world.get_mut::<CriticalJob>(job_entity) {
                        job.verifier_pop = Some(verifier);
                        assigned += 1;
                    }
                }
            }
            print_dashboard_panel(
                "BUREAU OF REDUNDANCY",
                &format!("Assigned verifiers to {assigned} waiting critical job(s). Verified work progresses at half rate with a 0% accident chance."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        _ => {
            let (live, stalled, verified) =
                scale::layer1::bureau_of_redundancy::bureau_stats(world);
            let active = world
                .get_resource::<ColonyPolicies>()
                .is_some_and(|p| p.is_active(Policy::DoubleVerification));
            let (spawned, stall_ticks, verified_ticks, assigned, zeroed) = world
                .get_resource::<BureauState>()
                .map_or((0, 0, 0, 0, 0), |s| {
                    (
                        s.jobs_spawned,
                        s.stall_ticks,
                        s.verified_ticks,
                        s.verifiers_assigned,
                        s.accidents_zeroed,
                    )
                });
            print_dashboard_panel(
                "BUREAU OF REDUNDANCY",
                &format!(
                    "Double-Verification: {} | Critical jobs: {live} (stalled {stalled} — {}, verified {verified}) | Filed: {spawned} | Stall ticks: {stall_ticks} | Verified ticks: {verified_ticks} | Auto-verifiers: {assigned} | Accident chances zeroed: {zeroed}\nToggle: `bureau on|off` | File work: `bureau job [surgery|manufacturing|reactor|routine]` | Verify: `bureau verify`",
                    if active { "ACTIVE" } else { "off" },
                    scale::layer1::bureau_of_redundancy::WAITING_FOR_VERIFIER_TEXT
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 459 Ghost Frequencies: `ghost` panel, `ghost place` (debug
/// placement + power tap, mirroring `gravdebt place`), and broadcast
/// injection seams `ghost warn [divergence]` / `ghost tech [divergence]`.
fn handle_ghost_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::ghost_frequencies::{
        BroadcastType, QuantumBroadcastEvent,
    };
    match parts.get(1).copied() {
        Some("place") => {
            {
                use scale::layer1::tech::{Tech, TechState};
                let mut tech = world.resource_mut::<TechState>();
                tech.total_capacity = tech.total_capacity.max(200.0);
                if !tech.is_unlocked(Tech::Electromagnetism) {
                    tech.unlock(Tech::Electromagnetism);
                }
            }
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
                resources.stone = resources.stone.max(200.0);
            }
            let mut placed_at: Option<(i32, i32)> = None;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if scale::layer1::building::try_place_building(
                        world,
                        x,
                        y,
                        BuildingType::QuantumCommArray,
                    ) {
                        placed_at = Some((x, y));
                        break 'scan;
                    }
                }
            }
            if let Some((px, py)) = placed_at {
                use scale::layer1::core::map::GridPosition;
                use scale::layer1::energy::PowerSource;
                world.spawn((
                    PowerSource { output: 50.0, active: true },
                    GridPosition { x: px - 1, y: py },
                ));
            }
            print_dashboard_panel(
                "GHOST FREQUENCIES",
                &format!(
                    "Placed {} Quantum Comm Array. Broadcasts arrive every {} ticks while powered — watch `ghost_*` in STATS.",
                    if placed_at.is_some() { 1 } else { 0 },
                    scale::layer1::ghost_frequencies::DEFAULT_BROADCAST_INTERVAL
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("warn") | Some("tech") => {
            let divergence: f32 = parts
                .get(2)
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.8)
                .clamp(0.0, 1.0);
            let is_warn = parts.get(1).copied() == Some("warn");
            world.init_resource::<bevy_ecs::event::Events<QuantumBroadcastEvent>>();
            world
                .resource_mut::<bevy_ecs::event::Events<QuantumBroadcastEvent>>()
                .send(QuantumBroadcastEvent {
                    broadcast_type: if is_warn {
                        BroadcastType::DisasterWarning
                    } else {
                        BroadcastType::TechBlueprint
                    },
                    divergence_level: divergence,
                    tech: if is_warn { None } else { Some(scale::layer1::tech::Tech::Masonry) },
                });
            print_dashboard_panel(
                "GHOST FREQUENCIES",
                &format!(
                    "Injected a {} broadcast at divergence {divergence:.2} (threshold {:.2}). It resolves on the next ticks.",
                    if is_warn { "disaster-warning" } else { "tech-blueprint" },
                    scale::layer1::ghost_frequencies::DIVERGENCE_THRESHOLD
                ),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let (arrays, broadcasts, warnings, false_alarms, techs, divergence) =
                scale::layer1::ghost_frequencies::ghost_stats(world);
            let (pending, false_count, true_count, blueprints, failed) = world
                .get_resource::<scale::layer1::ghost_frequencies::GhostState>()
                .map_or((0u32, 0u64, 0u64, 0u64, 0u64), |s| {
                    (
                        s.pending.map_or(0, |p| p.ticks_remaining),
                        s.false_alarms,
                        s.true_warnings,
                        s.blueprints_received,
                        s.techs_failed,
                    )
                });
            let _ = false_count;
            print_dashboard_panel(
                "GHOST FREQUENCIES",
                &format!(
                    "Arrays: {arrays} | Broadcasts: {broadcasts} (warnings {warnings}, blueprints {blueprints}) | False alarms: {false_alarms} | True warnings: {true_count} | Techs applied: {techs} | Techs failed: {failed} | Last divergence: {divergence:.2} | Pending disaster in: {pending} ticks\nPlace one: `ghost place` | Inject: `ghost warn [0..1]` / `ghost tech [0..1]`"
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

fn handle_gravdebt_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::gravitational_debt::{AntiGravGenerator, GravitationalDebt, Powered};

    match parts.get(1).copied() {
        Some("place") => {
            {
                // Debug placement stands in for a colony that researched
                // Electromagnetism (mirrors the `tether` command pattern).
                use scale::layer1::tech::{Tech, TechState};
                let mut tech = world.resource_mut::<TechState>();
                tech.total_capacity = tech.total_capacity.max(200.0);
                if !tech.is_unlocked(Tech::Electromagnetism) {
                    tech.unlock(Tech::Electromagnetism);
                }
            }
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
                resources.stone = resources.stone.max(200.0);
            }
            let mut placed = 0usize;
            let mut placed_at: Option<(i32, i32)> = None;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if placed >= 1 {
                        break 'scan;
                    }
                    if try_place_building(world, x, y, BuildingType::AntiGravGenerator) {
                        placed += 1;
                        placed_at = Some((x, y));
                    }
                }
            }
            // Wire it to the grid with a debug power tap: a bare
            // PowerSource on an adjacent tile (the grid BFS connects
            // neighbouring power tiles), so the generator's
            // PowerConsumer activates on the next tick. A placed solar
            // panel would need MetalWorking, which a fresh colony
            // has not researched — this is a debug seam, not a building.
            if let Some((px, py)) = placed_at {
                use scale::layer1::energy::PowerSource;
                world.spawn((
                    PowerSource {
                        output: 50.0,
                        active: true,
                    },
                    GridPosition { x: px - 1, y: py },
                ));
            }
            print_dashboard_panel(
                "GRAVITATIONAL DEBT",
                &format!(
                    "Placed {placed} anti-grav generator near the colony center. Once powered it accumulates debt — watch `gravdebt` in STATS."
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("poweroff") => {
            let mut count = 0usize;
            let mut query = world.query::<&mut Powered>();
            for mut powered in query.iter_mut(world) {
                powered.is_powered = false;
                count += 1;
            }
            let mut query2 = world.query::<&mut scale::layer1::energy::PowerConsumer>();
            for mut consumer in query2.iter_mut(world) {
                consumer.active = false;
            }
            // The grid would reactivate the consumer on the next tick
            // (and the sync system would follow it), so run the release
            // + damage systems once, now, while power is cut — that is
            // the snap-back the command exists to demonstrate.
            {
                use bevy_ecs::system::RunSystemOnce;
                use scale::layer1::gravitational_debt::{
                    debt_release_damage_system, gravitational_debt_release_system,
                    GravDebtTracker,
                };
                world.init_resource::<bevy_ecs::event::Events<
                    scale::layer1::gravitational_debt::DebtReleaseEvent,
                >>();
                world.init_resource::<bevy_ecs::event::Events<
                    scale::layer1::environment::volatile::ExplosionEvent,
                >>();
                world.init_resource::<bevy_ecs::event::Events<
                    scale::layer1::chronicle::AddChronicleEvent,
                >>();
                world.init_resource::<GravDebtTracker>();
                let _ = world.run_system_once(gravitational_debt_release_system);
                let _ = world.run_system_once(debt_release_damage_system);
            }
            print_dashboard_panel(
                "GRAVITATIONAL DEBT",
                &format!(
                    "Cut power to {count} anti-grav generator(s). Outstanding debt has snapped back and been released."
                ),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        _ => {
            let mut lines = String::new();
            let mut query = world.query::<(
                bevy_ecs::entity::Entity,
                &AntiGravGenerator,
                &GravitationalDebt,
                Option<&Powered>,
                Option<&GridPosition>,
            )>();
            let mut count = 0usize;
            for (entity, gen, debt, powered, pos) in query.iter(world) {
                count += 1;
                let (x, y) = pos.map_or((0, 0), |p| (p.x, p.y));
                let on = powered.map_or(false, |p| p.is_powered);
                lines.push_str(&format!(
                    "Generator {:?} at ({x}, {y}): powered={} debt={:.1}/{:.1}\n",
                    entity, on, debt.accumulated_debt, gen.max_safe_debt
                ));
            }
            if count == 0 {
                lines.push_str("No anti-grav generators. Build one: `gravdebt place`.\n");
            }
            print_dashboard_panel(
                "GRAVITATIONAL DEBT",
                lines.trim_end(),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 453: nanoforge debug surface.
/// `nanoforge` lists forges, `nanoforge place` builds one near the colony
/// center, `nanoforge maintain` resets breach risk on all forges,
/// `nanoforge breach` forces a containment breach on the first forge.
fn handle_nanoforge_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::nanite_fabrication::Nanoforge;

    match parts.get(1).copied() {
        Some("maintain") => {
            let mut query = world.query::<&mut Nanoforge>();
            let mut count = 0usize;
            for mut forge in query.iter_mut(world) {
                forge.perform_maintenance();
                count += 1;
            }
            print_dashboard_panel(
                "NANOFORGE MAINTENANCE",
                &format!(
                    "Maintenance crews reseated containment on {count} nanoforge(s). Breach risk reset to baseline."
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("breach") => {
            use bevy_ecs::event::Events;
            use scale::layer1::nanite_fabrication::ContainmentBreachEvent;
            let target = {
                let mut query = world.query_filtered::<
                    (bevy_ecs::entity::Entity, &GridPosition),
                    bevy_ecs::query::With<Nanoforge>,
                >();
                query.iter(world).next().map(|(e, p)| (e, *p))
            };
            match target {
                Some((entity, pos)) => {
                    world.init_resource::<Events<ContainmentBreachEvent>>();
                    world
                        .resource_mut::<Events<ContainmentBreachEvent>>()
                        .send(ContainmentBreachEvent {
                            source_entity: entity,
                            position: pos,
                        });
                    print_dashboard_panel(
                        "CONTAINMENT BREACH",
                        &format!(
                            "Containment has failed at ({}, {}). Grey goo will escape on the next tick.",
                            pos.x, pos.y
                        ),
                        Some(comfy_table::Color::Red),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
                None => print_dashboard_panel(
                    "NANOFORGE",
                    "No nanoforge to breach. Build one first: `nanoforge place`.",
                    Some(comfy_table::Color::Yellow),
                    None,
                ),
            }
        }
        Some("place") => {
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
                resources.fuel = resources.fuel.max(200.0);
            }
            let mut placed = 0usize;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if placed >= 1 {
                        break 'scan;
                    }
                    if try_place_building(world, x, y, BuildingType::Nanoforge) {
                        placed += 1;
                    }
                }
            }
            // Give the new forge a recipe so it starts printing tools.
            if placed > 0 {
                let mut query = world.query::<&mut Nanoforge>();
                for mut forge in query.iter_mut(world) {
                    if forge.active_recipe.is_none() {
                        forge.active_recipe =
                            Some(scale::layer1::items::ItemType::Tool);
                    }
                }
            }
            print_dashboard_panel(
                "NANOFORGE",
                &format!(
                    "Placed {placed} nanoforge near the colony center and set it to print tools. Watch `breach_risk` in STATS."
                ),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        _ => {
            let mut lines = String::new();
            let mut query =
                world.query::<(bevy_ecs::entity::Entity, &Nanoforge, Option<&GridPosition>)>();
            let mut count = 0usize;
            for (entity, forge, pos) in query.iter(world) {
                count += 1;
                let (x, y) = pos.map_or((0, 0), |p| (p.x, p.y));
                lines.push_str(&format!(
                    "Forge {:?} at ({x}, {y}): recipe={:?} breach_risk={:.4}\n",
                    entity, forge.active_recipe, forge.breach_risk
                ));
            }
            if count == 0 {
                lines.push_str("No nanoforges. Build one: `nanoforge place`.\n");
            }
            print_dashboard_panel(
                "NANOFORGES",
                lines.trim_end(),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 453: grey goo debug surface. `goo` reports the tile count;
/// `goo <x> <y>` seeds a goo tile at that position.
fn handle_goo_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::core::map::GridPosition;
    use scale::layer1::nanite_fabrication::GreyGoo;

    if let (Some(xs), Some(ys)) = (parts.get(1), parts.get(2)) {
        if let (Ok(x), Ok(y)) = (xs.parse::<i32>(), ys.parse::<i32>()) {
            world.spawn((
                GreyGoo {
                    replication_progress: 0.0,
                },
                GridPosition { x, y },
            ));
            print_dashboard_panel(
                "GREY GOO",
                &format!("A grey goo tile seeps into being at ({x}, {y}). It will start eating adjacent matter within ~50 ticks."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    }
    let count = {
        let mut query = world.query::<&GreyGoo>();
        query.iter(world).count()
    };
    print_dashboard_panel(
        "GREY GOO",
        &format!("{count} grey goo tile(s) active. Seed more with `goo <x> <y>`."),
        Some(comfy_table::Color::Cyan),
        None,
    );
}

fn handle_tether_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::disasters::deorbit::total_tether_strength;
    use scale::layer1::tech::{Tech, TechState};

    let n: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(2);

    {
        // The debug command stands in for a colony with server infrastructure:
        // a bare TechState has zero data capacity, and unlock() would
        // immediately corrupt the tech again via update_corruption().
        let mut tech = world.resource_mut::<TechState>();
        tech.total_capacity = tech.total_capacity.max(200.0);
        if !tech.is_unlocked(Tech::Electromagnetism) {
            tech.unlock(Tech::Electromagnetism);
        }
    }
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.metal = resources.metal.max(500.0);
        resources.stone = resources.stone.max(200.0);
    }

    let mut placed = 0usize;
    'scan: for y in 18..=30 {
        for x in 28..=52 {
            if placed >= n {
                break 'scan;
            }
            if try_place_building(world, x, y, BuildingType::TetherArray) {
                placed += 1;
            }
        }
    }
    let strength = total_tether_strength(world);
    print_dashboard_panel(
        "TETHER ARRAYS",
        &format!(
            "Built {placed}/{n} tether arrays near the colony center.\nColony tether strength is now {strength:.1}."
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: list tether arrays and the active deorbit countdown (Spec 277).
fn print_tethers(world: &mut World) {
    use scale::layer1::disasters::deorbit::{
        deorbit_status_label, tether_array_count, total_tether_strength,
    };

    let count = tether_array_count(world);
    let strength = total_tether_strength(world);
    let status = deorbit_status_label(world);
    print_dashboard_panel(
        "TETHER NET",
        &format!(
            "{count} tether arrays standing, total strength {strength:.1}.\nDeorbit: {status}."
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: planetary core tapping (Spec 375).
/// `coredrill` builds one drill near the colony center (grants
/// Terraforming and the metal/stone to build it, like the other debug
/// build commands); `coredrill on|off|toggle` drives every drill.
fn handle_coredrill_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::core_tapping::{
        core_drill_counts, core_failed, planetary_stability_level, set_all_drills_active,
        toggle_all_drills,
    };
    world.init_resource::<scale::layer1::tech::core_tapping::PlanetaryStability>();
    match parts.get(1).copied() {
        Some("on") => {
            if core_failed(world) {
                print_dashboard_panel(
                    "CORE BREACH",
                    "CORE BREACH — The planet has breached.\nThe wrecked drills cannot be restarted.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            } else {
                set_all_drills_active(world, true);
                let (total, active) = core_drill_counts(world);
                print_dashboard_panel(
                    "CORE DRILLS",
                    &format!("All core drills tapping: {active}/{total} active.\nPlanetary stability {:.2} and falling.", planetary_stability_level(world)),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        Some("off") => {
            set_all_drills_active(world, false);
            let (total, active) = core_drill_counts(world);
            print_dashboard_panel(
                "CORE DRILLS",
                &format!("All core drills shut down: {active}/{total} active.\nPlanetary stability {:.2} — recovery is slow (+0.0002/tick).", planetary_stability_level(world)),
                Some(comfy_table::Color::Green),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("toggle") => {
            if !toggle_all_drills(world) {
                print_dashboard_panel(
                    "CORE BREACH",
                    "CORE BREACH — The planet has breached.\nThe wrecked drills cannot be restarted.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            } else {
                let (total, active) = core_drill_counts(world);
                print_dashboard_panel(
                    "CORE DRILLS",
                    &format!("Core drills toggled: {active}/{total} active.\nPlanetary stability {:.2}.", planetary_stability_level(world)),
                    Some(comfy_table::Color::Yellow),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        _ => {
            use scale::layer1::tech::{Tech, TechState};
            {
                let mut tech = world.resource_mut::<TechState>();
                tech.total_capacity = tech.total_capacity.max(200.0);
                if !tech.is_unlocked(Tech::Terraforming) {
                    tech.unlock(Tech::Terraforming);
                }
            }
            {
                let mut resources = world.resource_mut::<ColonyResources>();
                resources.metal = resources.metal.max(500.0);
                resources.stone = resources.stone.max(300.0);
            }
            let mut placed = 0usize;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if placed >= 1 {
                        break 'scan;
                    }
                    if try_place_building(world, x, y, BuildingType::CoreDrill) {
                        placed += 1;
                    }
                }
            }
            let (total, active) = core_drill_counts(world);
            print_dashboard_panel(
                "CORE DRILL",
                &format!(
                    "Built {placed} core drill near the colony center.\n{active}/{total} drills tapping — planetary stability {:.2}.\nLimitless power, at the cost of the world.",
                    planetary_stability_level(world)
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

/// Debug: list core drills and planetary stability (Spec 375).
/// Spec 418: Lifecycle & Retirement panel.
///
/// `elders` prints the life-stage census and one line per elder: age,
/// accumulated skill levels, the Wisdom bonus they radiate, and their
/// current XP multiplier state, plus the elder-rations edict state.
fn handle_elders_command(world: &mut World, _parts: &[&str]) {
    use scale::layer1::administration::edicts::{ColonyPolicies, Policy};
    use scale::layer1::balance::TICKS_PER_YEAR;
    use scale::layer1::lifecycle::{lifecycle_census, wisdom_bonus_for, LifeStage};
    use scale::layer1::pop::PopName;
    use scale::layer1::skills::XpMultiplier;

    let census = lifecycle_census(world);
    let edict_on = world
        .get_resource::<ColonyPolicies>()
        .is_some_and(|p| p.is_active(Policy::ElderHalfRations));
    let mut lines: Vec<String> = vec![format!(
        "Children: {} | Adults: {} | Elders: {} | Wisdom-buffed workers: {}",
        census.children, census.adults, census.elders, census.buffed_workers
    )];
    lines.push(format!(
        "Elder Half Rations edict: {} (toggle: edict elder_rations on|off)",
        if edict_on { "ACTIVE" } else { "off" }
    ));
    let mut query = world.query::<(
        &PopName,
        &scale::layer1::lifecycle::Age,
        &scale::layer1::skills::Skills,
        Option<&XpMultiplier>,
    )>();
    let mut elders: Vec<String> = Vec::new();
    for (name, age, skills, _mult) in query.iter(world) {
        if age.stage != LifeStage::Elder {
            continue;
        }
        let years = age.ticks_alive / TICKS_PER_YEAR;
        let levels = scale::layer1::lifecycle::total_skill_levels(skills);
        elders.push(format!(
            "{}: age {}y, {} skill levels, wisdom +{:.2} XP within radius {}",
            name.0,
            years,
            levels,
            wisdom_bonus_for(skills),
            scale::layer1::lifecycle::WISDOM_AURA_RADIUS
        ));
    }
    if elders.is_empty() {
        lines.push("No elders in the colony yet.".to_string());
    } else {
        lines.extend(elders);
    }
    print_dashboard_panel(
        "LIFECYCLE & RETIREMENT",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 420: Ephemeral Architecture panel + debug levers.
///
/// `ephemeral` prints the census and every live ephemeral structure
/// with its current environmental decay rate. `ephemeral spawn
/// <ice|salt|mud> [x] [y]` raises a Wall of that material through the
/// real construction seam. `ephemeral rain|storm|clear` forces the
/// colony WeatherState and `ephemeral heat <c>` / `ephemeral chill`
/// force the TemperatureGrid, so melt/dissolve can be exercised on
/// demand (the `howl`/`calm` debug-lever precedent).
/// Spec 427 debug lever: force Mutagenic Rain (the `ephemeral rain`
/// precedent). Unroofed pops then mutate through the real
/// `apply_mutagenic_rain_system`; watch STATS `mutants=` / `mutants`.
fn handle_mutagenic_command(world: &mut World) {
    use scale::layer1::weather::{WeatherState, WeatherType};
    if let Some(mut state) = world.get_resource_mut::<WeatherState>() {
        state.current_weather = WeatherType::MutagenicRain;
        state.duration_remaining = 100_000;
    }
    print_dashboard_panel(
        "MUTAGENIC RAIN",
        "Weather forced to Mutagenic Rain for testing. Unroofed pops may mutate — watch STATS mutants= or the `mutants` panel.",
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 427 panel: every pop carrying at least one mutant trait.
fn print_mutants(world: &mut World) {
    use scale::layer1::nature::mutagenic_rain::MUTANT_TRAITS;
    let mut lines: Vec<String> = Vec::new();
    {
        let mut q = world.query_filtered::<
            (Option<&PopName>, &scale::layer1::traits::Traits),
            With<Pop>,
        >();
        for (name, traits) in q.iter(world) {
            let held: Vec<&str> = MUTANT_TRAITS
                .iter()
                .filter(|t| traits.has(**t))
                .map(|t| t.label())
                .collect();
            if !held.is_empty() {
                let who = name.map_or("Unnamed", |n| n.0.as_str());
                lines.push(format!("{who}: {}", held.join(", ")));
            }
        }
    }
    if lines.is_empty() {
        print_dashboard_panel(
            "MUTANTS",
            "No mutants in the colony. Force a storm with `mutagenic` and leave some pops unroofed.",
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        let body = format!(
            "{} mutant pop(s):\n{}",
            lines.len(),
            lines.join("\n")
        );
        print_dashboard_panel(
            "MUTANTS",
            &body,
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

fn handle_ephemeral_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::ephemeral::{spawn_ephemeral_wall, EphemeralMaterial};
    use scale::layer1::weather::{WeatherState, WeatherType};

    match parts.get(1).copied() {
        Some("spawn") => {
            let Some(mat_name) = parts.get(2).copied() else {
                print_dashboard_panel(
                    "ERROR",
                    "Usage: ephemeral spawn <ice|salt|mud> [x] [y]",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            };
            let Some(material) = EphemeralMaterial::parse(mat_name) else {
                print_dashboard_panel(
                    "ERROR",
                    &format!("Unknown material: '{mat_name}'. Try: ice, salt, mud"),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            };
            let (mut x, mut y) = (40, 25);
            if let (Some(px), Some(py)) = (parts.get(3), parts.get(4)) {
                if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
                    x = px;
                    y = py;
                }
            } else {
                // Fallback: beside the first pop with a position.
                let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
                if let Some(pos) = q.iter(world).next() {
                    x = pos.x + 2;
                    y = pos.y;
                }
            }
            let entity = spawn_ephemeral_wall(world, material, x, y);
            print_dashboard_panel(
                "EPHEMERAL ARCHITECTURE",
                &format!(
                    "{} Wall #{} raised at ({x}, {y}). It is cheap, it is fast, and the environment will take it back — watch STATS ephemeral= or the `ephemeral` panel.",
                    material.label(),
                    entity.index()
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some(mode @ ("rain" | "storm" | "clear")) => {
            let weather = match mode {
                "rain" => WeatherType::Rain,
                "storm" => WeatherType::Storm,
                _ => WeatherType::Clear,
            };
            if let Some(mut state) = world.get_resource_mut::<WeatherState>() {
                state.current_weather = weather;
                state.duration_remaining = 100_000;
            }
            print_dashboard_panel(
                "EPHEMERAL ARCHITECTURE",
                &format!("Weather forced to {} for testing.", weather.name()),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("heat") | Some("chill") => {
            let target = if parts.get(1).copied() == Some("chill") {
                -5.0
            } else {
                parts.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(30.0)
            };
            if let Some(mut grid) =
                world.get_resource_mut::<scale::layer1::temperature::TemperatureGrid>()
            {
                grid.ambient = target;
                for v in grid.values.iter_mut() {
                    *v = target;
                }
                for v in grid.scratch.iter_mut() {
                    *v = target;
                }
                print_dashboard_panel(
                    "EPHEMERAL ARCHITECTURE",
                    &format!("Temperature grid forced to {target:.1}C for testing."),
                    Some(comfy_table::Color::Cyan),
                    Some(comfy_table::Attribute::Bold),
                );
            } else {
                print_dashboard_panel(
                    "ERROR",
                    "No TemperatureGrid in this world.",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
        }
        _ => print_ephemeral_report(world),
    }
}

/// Spec 420: ephemeral census panel (the `ephemeral` command bare).
fn print_ephemeral_report(world: &mut World) {
    use scale::layer1::architecture::ephemeral::{
        decay_rate_for, ephemeral_census, EphemeralMaterial,
    };
    use scale::layer1::weather::{WeatherState, WeatherType};

    let census = ephemeral_census(world);
    let weather = world
        .get_resource::<WeatherState>()
        .map_or(WeatherType::Clear, |w| w.current_weather);
    let season_label = world
        .get_resource::<scale::layer1::seasons::SeasonState>()
        .map_or("Spring", |s| s.current_season.name());
    let mut lines = vec![
        format!(
            "Live: {} (ice {} / salt {} / mud {}) | Dissolved so far: {}",
            census.total, census.ice, census.salt, census.mud, census.dissolved
        ),
        format!(
            "Environment: season {}, weather {}",
            season_label,
            weather.name()
        ),
    ];
    // Collect rows first (the query borrows world mutably), then do the
    // temperature lookups with a separate shared borrow.
    let rows: Vec<(u32, String, i32, i32, f32, f32, EphemeralMaterial)> = {
        let mut query = world.query::<(
            Entity,
            &Building,
            &scale::layer1::structure::Structure,
            &EphemeralMaterial,
            &GridPosition,
        )>();
        query
            .iter(world)
            .map(|(entity, building, structure, mat, pos)| {
                (
                    entity.index(),
                    building.building_type.label().to_string(),
                    pos.x,
                    pos.y,
                    structure.current_hp,
                    structure.max_hp,
                    *mat,
                )
            })
            .collect()
    };
    for (id, label, x, y, hp, max_hp, mat) in rows {
        let temp = world
            .get_resource::<scale::layer1::temperature::TemperatureGrid>()
            .map_or_else(
                || {
                    world
                        .get_resource::<scale::layer1::seasons::SeasonState>()
                        .map_or(15.0, |s| s.current_season.base_temperature())
                },
                |grid| grid.get_safe(x, y),
            );
        let rate = decay_rate_for(mat, temp, weather);
        lines.push(format!(
            "#{id} {} {} at ({x}, {y}) — HP {hp:.1}/{max_hp:.1}, tile {temp:.1}C, decay {rate:.2}/tick",
            mat.label(),
            label
        ));
    }
    if census.total == 0 {
        lines.push(
            "No ephemeral structures standing. Raise one: ephemeral spawn <ice|salt|mud> [x] [y]"
                .to_string(),
        );
    }
    lines.push(
        "Ice melts above 0C, salt dissolves in rain, packed mud washes out and slowly crumbles. Dissolved structures leave nothing to salvage and free their tile.".to_string(),
    );
    print_dashboard_panel(
        "EPHEMERAL ARCHITECTURE",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 417: Chemical Regulation panel + debug dosing.
///
/// `chem` prints the colony chemical census and every pop carrying a
/// chemical state; `chem dose <pop_id> <stim|sedative>` administers a dose
/// through the real `consume_chemical` pipeline (effects, addiction,
/// withdrawal reset, sedative mood modifier).
fn handle_chem_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::chemical::{consume_chemical, ChemicalType};
    if parts.get(1).copied() == Some("dose") {
        let (Some(id_str), Some(chem_str)) = (parts.get(2), parts.get(3)) else {
            print_dashboard_panel(
                "ERROR",
                "Usage: chem dose <pop_id> <stim|sedative>  (list ids with `pops`)",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        };
        let Ok(id) = id_str.parse::<u32>() else {
            print_dashboard_panel(
                "ERROR",
                &format!("Invalid pop id: '{id_str}'"),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        };
        let chem = match chem_str.to_ascii_lowercase().as_str() {
            "stim" => ChemicalType::Stim,
            "sedative" => ChemicalType::Sedative,
            other => {
                print_dashboard_panel(
                    "ERROR",
                    &format!("Unknown chemical: '{other}'. Try: stim, sedative"),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            }
        };
        let Some((entity, name)) = find_pop_by_id(world, id) else {
            print_dashboard_panel(
                "ERROR",
                &format!("No pop with id {id}. List candidates with `pops`."),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        };
        consume_chemical(world, entity, chem);
        print_dashboard_panel(
            "CHEMICAL REGULATION",
            &format!("Dosed {name} (id {id}) with {chem_str}."),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    print_chem_report(world);
}

/// Spec 417: chemical census panel (the `chem` command without arguments).
fn print_chem_report(world: &mut World) {
    use scale::layer1::chemical::{chemical_census, ChemicalState};
    let census = chemical_census(world);
    let mut lines = vec![format!(
        "{} active effect(s) - {} addicted pop(s) - {} in withdrawal",
        census.active_effects, census.addicted, census.in_withdrawal
    )];
    let mut rows: Vec<(u32, String, String)> = Vec::new();
    {
        let mut query = world.query::<(Entity, &PopName, &ChemicalState)>();
        for (entity, name, state) in query.iter(world) {
            if state.active_effects.is_empty() && state.addictions.is_empty() {
                continue;
            }
            let effects = state
                .active_effects
                .iter()
                .map(|e| format!("{:?} {}t x{:.2}", e.chemical, e.duration, e.magnitude))
                .collect::<Vec<_>>()
                .join(", ");
            let addictions = state
                .addictions
                .iter()
                .map(|a| {
                    format!(
                        "{:?} sev={:.2} last={} withdrawal={}",
                        a.chemical, a.severity, a.last_consumed_tick, a.in_withdrawal
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            rows.push((
                entity.index(),
                name.0.clone(),
                format!("effects=[{effects}] addictions=[{addictions}]"),
            ));
        }
    }
    rows.sort_by_key(|(id, _, _)| *id);
    for (id, name, detail) in rows {
        lines.push(format!("{name} (id {id}): {detail}"));
    }
    if census.addicted == 0 && census.active_effects == 0 {
        lines.push("No chemical use recorded. Dose with: chem dose <pop_id> <stim|sedative>".to_string());
    }
    print_dashboard_panel(
        "CHEMICAL REGULATION",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_coredrills(world: &mut World) {
    use scale::layer1::tech::core_tapping::{
        core_drill_counts, core_failed, planetary_stability_level,
    };
    world.init_resource::<scale::layer1::tech::core_tapping::PlanetaryStability>();
    let (total, active) = core_drill_counts(world);
    let level = planetary_stability_level(world);
    let body = if core_failed(world) {
        format!(
            "PLANET BREACHED (stability {level:.2})\n{total} wrecked drill(s) stand silent over the wound.\nThe core is breached. There is no recovery."
        )
    } else {
        format!(
            "{active}/{total} drills tapping — planetary stability {level:.2}\nActive drills bleed stability at 0.001/tick and feed the seismic grid;\nwith every drill off, the planet recovers at +0.0002/tick."
        )
    };
    print_dashboard_panel(
        "CORE DRILLS",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: set planetary stability directly (Spec 375).
/// `stability <0..1>` — refuses to un-breach a latched failure.
fn handle_stability_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::core_tapping::{core_failed, PlanetaryStability};
    world.init_resource::<PlanetaryStability>();
    let Some(value) = parts.get(1).and_then(|s| s.parse::<f32>().ok()) else {
        print_dashboard_panel(
            "STABILITY",
            &format!(
                "Planetary stability is {:.2}.\nUsage: `stability <0..1>`",
                world.resource::<PlanetaryStability>().level
            ),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    if core_failed(world) {
        print_dashboard_panel(
            "CORE BREACH",
            "The core has breached — stability is latched at 0.00. There is no recovery.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    let clamped = value.clamp(0.0, 1.0);
    {
        let mut stability = world.resource_mut::<PlanetaryStability>();
        stability.level = clamped;
        stability.last_band =
            scale::layer1::tech::core_tapping::stability_band(clamped);
    }
    print_dashboard_panel(
        "STABILITY",
        &format!("Planetary stability set to {clamped:.2}.\nRun `tick` and watch STATS stability= — below 0.25 the quakes turn deterministic, and at 0.00 the core breaches."),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 390 Eureka Moments: `eureka` prints the breakthrough ledger
/// (total breakthroughs, per-tech research points toward cost);
/// `eureka <tech>` forces one breakthrough toward that tech — points
/// accumulate in the EurekaProgress ledger and the tech unlocks only
/// when its cost is covered (Spec 390 §8). Watch STATS `eureka=`.
fn handle_eureka_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::eureka::{
        eureka_progress_label, parse_eureka_tech, EurekaConfig, EurekaEvent, EurekaProgress,
    };
    world.init_resource::<EurekaProgress>();
    world.init_resource::<EurekaConfig>();
    world.init_resource::<Events<EurekaEvent>>();

    if parts.len() < 2 {
        let config = world.resource::<EurekaConfig>().clone();
        let body = format!(
            "{}\nEach breakthrough grants {:.0} flat research points toward its related tech; already-unlocked techs pay out {:.0} Knowledge instead.\nForce one with `eureka <tech>` (e.g. `eureka astronomy`) — it lands on the next `tick`.",
            eureka_progress_label(world),
            config.breakthrough_points,
            config.knowledge_reward,
        );
        print_dashboard_panel(
            "EUREKA MOMENTS",
            &body,
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }

    let tech_name = parts[1..].join(" ");
    let Some(tech) = parse_eureka_tech(&tech_name) else {
        print_dashboard_panel(
            "ERROR",
            &format!("Unknown technology: '{tech_name}'"),
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    };
    let config = world.resource::<EurekaConfig>().clone();
    world.resource_mut::<Events<EurekaEvent>>().send(EurekaEvent {
        action: scale::layer1::ActionType::Work,
        related_tech: Some(tech),
        reward_amount: config.knowledge_reward,
        breakthrough_points: config.breakthrough_points,
    });
    print_dashboard_panel(
        "EUREKA — FORCED BREAKTHROUGH",
        &format!(
            "A breakthrough toward {} (+{:.0} research points) has been sparked.\nRun `tick` to resolve it through the eureka handler — points accumulate, the tech unlocks only at its {:.0}-point cost. Watch STATS eureka= or `eureka` for the ledger.",
            tech.label(),
            config.breakthrough_points,
            tech.cost(),
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: trigger a geological event directly (Spec 389).
/// `quake [x] [y] [magnitude]` — defaults to the map heart at
/// magnitude 5.0 (the stress-trigger scale). Damage lands on the next
/// `tick`: attenuated by Euclidean distance, modified by the terrain
/// under each building; magnitude 8+ tears a sinkhole at the
/// epicentre. Watch STATS `quakes=` / `sinkholes=` / `instability=`.
fn handle_quake_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::geology::GeologicalEvent;
    use scale::layer1::map::GridPosition;

    let x = parts.get(1).and_then(|s| s.parse::<i32>().ok()).unwrap_or(40);
    let y = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(25);
    let magnitude = parts
        .get(3)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(5.0)
        .clamp(0.5, 20.0);

    world.init_resource::<Events<GeologicalEvent>>();
    world
        .resource_mut::<Events<GeologicalEvent>>()
        .send(GeologicalEvent {
            center: GridPosition { x, y },
            magnitude,
        });
    print_dashboard_panel(
        "EARTHQUAKE",
        &format!(
            "A magnitude {magnitude:.1} quake has been triggered at ({x}, {y}).\nRun `tick` and watch STATS quakes= — buildings in radius take attenuated damage\n(bedrock protects, soft soil amplifies); magnitude 8+ opens a sinkhole."
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: geological ledger — quakes applied, sinkholes opened,
/// buildings collapsed, current seismic-grid stress (Spec 389).
fn print_quakes(world: &mut World) {
    use scale::layer1::geology::{geological_stats_counts, total_seismic_stress};
    world.init_resource::<scale::layer1::geology::GeologicalStats>();
    world.init_resource::<scale::layer1::geology::GeologicalDirector>();
    let (total, sinkholes) = geological_stats_counts(world);
    let stats = world.resource::<scale::layer1::geology::GeologicalStats>();
    let director = world.resource::<scale::layer1::geology::GeologicalDirector>();
    let body = format!(
        "{} quake(s) applied, {} sinkhole(s) opened, {} building(s) collapsed.\nLast magnitude {:.1}; seismic grid stress now {:.1} total.\nNext random quake in ~{} ticks (purely random cadence, planetary quirk).\nTrigger one now with `quake [x] [y] [magnitude]`.",
        total,
        sinkholes,
        stats.buildings_destroyed,
        stats.last_magnitude,
        total_seismic_stress(world),
        director.ticks_until_next,
    );
    print_dashboard_panel(
        "GEOLOGICAL INSTABILITY",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}


/// Debug: trigger a subterranean megafauna migration (Spec 424).
/// `megafauna [x] [y] [len]` — defaults to a 5-tile horizontal path at
/// (10, 10). The migration lands on the next `tick`: path tiles are
/// carved into fast Tunnel terrain (300-tick lifespan), tremors deal
/// 25 damage to the Structure + Health pools standing on them. Watch
/// STATS `tunnels=` / `megafauna=` / `tremors=` / `tunnel_collapses=`.
fn handle_megafauna_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::nature::megafauna_migration::{
        horizontal_migration_path, send_migration, TunnelManager,
    };

    let x = parts.get(1).and_then(|s| s.parse::<i32>().ok()).unwrap_or(10);
    let y = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(10);
    let len = parts
        .get(3)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 50);

    if !world.contains_resource::<TunnelManager>() {
        world.insert_resource(TunnelManager::default());
    }
    send_migration(world, horizontal_migration_path(x, y, len));
    print_dashboard_panel(
        "MEGAFAUNA MIGRATION",
        &format!(
            "Something vast is moving beneath ({x}, {y}), boring {len} tile(s) east.\nRun `tick` and watch STATS tunnels= — the fresh tunnels are the fastest\nterrain in the colony until they collapse back into rock (~300 ticks)."
        ),
        Some(comfy_table::Color::DarkYellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Panel: live megafauna tunnels + the migration ledger (Spec 424).
fn print_tunnels(world: &mut World) {
    use scale::layer1::nature::megafauna_migration::{megafauna_stats_counts, TunnelManager};
    if !world.contains_resource::<TunnelManager>() {
        world.insert_resource(TunnelManager::default());
    }
    let (active, migrations, tremors, collapses) = megafauna_stats_counts(world);
    let mut body = format!(
        "TUNNELS active={active} migrations={migrations} tremors={tremors} collapses={collapses}"
    );
    {
        let manager = world.resource::<TunnelManager>();
        for (pos, remaining) in &manager.active_tunnels {
            body.push_str(&format!(
                "\n  tunnel ({}, {}) collapses in {} ticks",
                pos.x, pos.y, remaining
            ));
        }
    }
    if active == 0 {
        body.push_str("\nNo live tunnels. Trigger a migration with `megafauna [x] [y] [len]`.");
    }
    print_dashboard_panel(
        "SUBTERRANEAN MEGAFAUNA",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// The Director (Spec 1388): `director` / `director show` prints the
/// panel; bot levers `director force raid`, `director force outbreak`,
/// and `director budget <n>` drive the balance loop's probes. Forced
/// spends bypass gates and are ledger-marked forced.
fn handle_director_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::director::{
        force_director_spend, DirectorConfig, DirectorEventKind, DirectorState,
    };
    world.init_resource::<DirectorConfig>();
    world.init_resource::<DirectorState>();
    match (parts.get(1).copied(), parts.get(2).copied()) {
        (Some("force"), Some("raid")) => {
            force_director_spend(world, DirectorEventKind::PirateRaid);
            print_dashboard_panel(
                "DIRECTOR — FORCED RAID",
                "The Director spends outside its pacing: a pirate raid has been sent now (ledger-marked forced).\nRun `tick` to resolve it through the raid bridge — watch STATS director= and the chronicle.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        (Some("force"), Some("outbreak")) => {
            force_director_spend(world, DirectorEventKind::SporeOutbreak);
            print_dashboard_panel(
                "DIRECTOR — FORCED OUTBREAK",
                "The Director has seeded an outbreak token (ledger-marked forced).\nThe next qualifying trade-ship arrival will seed spores — watch for [SPORE_OUTBREAK] in the chronicle.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        (Some("budget"), Some(n)) => match n.parse::<f32>() {
            Ok(v) => {
                let cap = world.resource::<DirectorState>().temperament.budget_max;
                world.resource_mut::<DirectorState>().budget = v.clamp(0.0, cap);
                print_dashboard_panel(
                    "DIRECTOR — BUDGET SET",
                    &format!("Threat budget set to {:.0} (cap {:.0}). Run `director` for the panel, `stats` for the ledger line.", v.clamp(0.0, cap), cap),
                    Some(comfy_table::Color::Cyan),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            Err(_) => print_dashboard_panel(
                "DIRECTOR",
                "Usage: `director budget <n>` — set the threat budget directly.",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            ),
        },
        (Some("show"), _) | (None, _) => print_director(world),
        _ => print_dashboard_panel(
            "DIRECTOR",
            "Usage: `director` (panel), `director force raid`, `director force outbreak`, `director budget <n>`.",
            Some(comfy_table::Color::Red),
            Some(comfy_table::Attribute::Bold),
        ),
    }
}

/// Panel: the Director (Spec 1388). Resolved temperament, live state,
/// last spend, and the next-window estimate.
fn print_director(world: &mut World) {
    use scale::layer1::director::{
        earliest_spend_tick, DirectorConfig, DirectorState,
    };
    world.init_resource::<DirectorConfig>();
    world.init_resource::<DirectorState>();
    let tick = world.resource::<SimulationTime>().tick;
    let (cfg, state) = {
        let state = world.resource::<DirectorState>();
        (state.temperament, state.clone())
    };
    let next = earliest_spend_tick(&cfg, &state, tick)
        .map_or_else(|| "unknown (no accrual)".to_string(), |t| t.to_string());
    let last = state
        .last_spend_kind
        .map_or_else(|| "none yet".to_string(), |k| {
            format!(
                "{} at tick {}{}",
                k.label(),
                state.last_spend_tick,
                if state.last_spend_forced { " (forced)" } else { "" }
            )
        });
    let lines = [
        format!(
            "Temperament: grace {}t, accrual {:.2}/t (base {:.2} x {:.2}), cap {:.0}, cost x{:.2}, rest {}t, year escalation +{:.0}%/yr, check every {}t.",
            cfg.grace_ticks,
            state.last_accrual_rate,
            cfg.base_accrual,
            cfg.accrual_mult,
            cfg.budget_max,
            cfg.cost_mult,
            cfg.rest_ticks,
            cfg.year_escalation * 100.0,
            cfg.check_interval,
        ),
        format!(
            "Seasons: spring x{:.1} summer x{:.1} autumn x{:.1} winter x{:.1}. Classes: raid w{} / outbreak w{}. Foreshadow at {:.0}% of cheapest class.",
            cfg.season_weights[0],
            cfg.season_weights[1],
            cfg.season_weights[2],
            cfg.season_weights[3],
            cfg.raid_weight,
            cfg.outbreak_weight,
            cfg.foreshadow_threshold * 100.0,
        ),
        format!(
            "State: budget {:.1}/{:.0}, tension {}, rest until {}, saving for a Major: {}, outbreak token: {}.",
            state.budget,
            cfg.budget_max,
            state.tension_band.label(),
            state.rest_until,
            state.saving_for_major,
            state.outbreak_token,
        ),
        format!(
            "Ledger: {} spend(s), {} forced. Last spend: {}. Next spend possible at tick ~{}.",
            state.spends_total, state.forced_spends_total, last, next,
        ),
        "Levers: `director force raid`, `director force outbreak`, `director budget <n>`.".to_string(),
    ];
    print_dashboard_panel(
        "THE DIRECTOR",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: orbital crossfire strike (Spec 356). `crossfire [x] [y]` —
/// drop a stray orbital shot on the colony now. Target defaults to the
/// colony heart. The strike resolves on the next `tick` through the real
/// impact system: crater, building damage, harvestable scrap, chronicle.
fn handle_crossfire_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::environment::orbital_crossfire::trigger_crossfire;
    use scale::layer1::map::GridPosition;

    let target = match (parts.get(1), parts.get(2)) {
        (Some(xs), Some(ys)) => match (xs.parse::<i32>(), ys.parse::<i32>()) {
            (Ok(x), Ok(y)) => GridPosition { x, y },
            _ => colony_heart_for_crossfire(world),
        },
        _ => colony_heart_for_crossfire(world),
    };
    world.init_resource::<scale::layer1::environment::orbital_crossfire::CrossfireDirector>();
    world.init_resource::<scale::layer1::environment::orbital_crossfire::CrossfireStats>();
    trigger_crossfire(world, target);
    print_dashboard_panel(
        "ORBITAL CROSSFIRE INBOUND",
        &format!(
            "A stray shot from the fighting above is falling toward ({}, {})!\nRun `tick` to resolve it — crater, damage, and mineable wreckage. Watch STATS crossfire= / impact_sites= and the chronicle.",
            target.x, target.y
        ),
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

fn colony_heart_for_crossfire(world: &mut World) -> scale::layer1::map::GridPosition {
    use scale::layer1::map::GridPosition;
    use scale::layer1::pop::Pop;
    let mut query = world.query_filtered::<&GridPosition, With<Pop>>();
    let positions: Vec<GridPosition> = query.iter(world).copied().collect();
    if positions.is_empty() {
        return GridPosition { x: 40, y: 25 };
    }
    let (sx, sy) = positions
        .iter()
        .fold((0i64, 0i64), |(x, y), p| (x + p.x as i64, y + p.y as i64));
    #[allow(clippy::cast_possible_truncation)]
    GridPosition {
        x: (sx / positions.len() as i64) as i32,
        y: (sy / positions.len() as i64) as i32,
    }
}

/// Panel: crossfire ledger (Spec 356). `crossfires` — strike totals,
/// last strike, director tuning, and every standing impact site.
fn print_crossfire(world: &mut World) {
    use scale::layer1::environment::orbital_crossfire::{
        CrossfireDirector, CrossfireStats, ImpactSite,
    };
    use scale::layer1::map::GridPosition;

    world.init_resource::<CrossfireStats>();
    world.init_resource::<CrossfireDirector>();
    let (total, destroyed, last) = {
        let stats = world.resource::<CrossfireStats>();
        (
            stats.total_strikes,
            stats.buildings_destroyed,
            stats
                .last_target
                .map(|t| format!("({}, {}) at tick {}", t.x, t.y, stats.last_tick))
                .unwrap_or_else(|| "none yet".to_string()),
        )
    };
    let (interval, base_chance, debris) = {
        let director = world.resource::<CrossfireDirector>();
        let debris = world
            .get_resource::<scale::layer2::debris::OrbitalDebris>()
            .map_or(0.0, |d| d.0);
        (
            director.check_interval_ticks,
            director.base_chance,
            debris,
        )
    };
    let chance = {
        let director = world.resource::<CrossfireDirector>();
        scale::layer1::environment::orbital_crossfire::crossfire_chance(director, debris)
    };
    let mut lines = vec![
        format!(
            "{total} strike(s) resolved, {destroyed} building(s) destroyed. Last strike: {last}."
        ),
        format!(
            "Director: roll every {interval} ticks, chance {chance:.3} (base {base_chance:.2} + debris {debris:.2}). Strikes also fall organically — a dirtier sky is a more dangerous sky."
        ),
    ];
    let mut query = world.query::<(&ImpactSite, &GridPosition)>();
    let mut sites: Vec<String> = query
        .iter(world)
        .map(|(site, pos)| {
            format!(
                "Impact site at ({}, {}): {:.0} scrap (difficulty {:.1}) — designate Mine to harvest.",
                pos.x, pos.y, site.scrap_amount, site.harvest_difficulty
            )
        })
        .collect();
    if sites.is_empty() {
        lines.push("No unharvested impact sites. `crossfire [x] [y]` drops one.".to_string());
    } else {
        lines.append(&mut sites);
    }
    print_dashboard_panel(
        "ORBITAL CROSSFIRE",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Shift work (Spec 359): `shift` lists every building's schedule
/// plus the current night workers; `shift <x> <y>` inspects the
/// building at a tile; `shift <x> <y> day|night|both|off|toggle`
/// sets its schedule; `shift <type>` filters the panel by building
/// type name (e.g. `shift Farm`); `shift <type> <mode>` sets the
/// schedule of every building of that type.
fn handle_shift_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::shift_work::{
        building_schedule_at, set_building_schedule_at, set_buildings_of_type, shift_panel_lines,
    };

    // Set-by-type form: shift <type> <mode>
    if let (Some(type_name), Some(mode)) = (parts.get(1), parts.get(2)) {
        if type_name.parse::<i32>().is_err()
            && matches!(
                mode.to_lowercase().as_str(),
                "day" | "night" | "both" | "off" | "toggle"
            )
        {
            let n = set_buildings_of_type(world, type_name, mode);
            if n > 0 {
                print_dashboard_panel(
                    "SHIFT SCHEDULE",
                    &format!("{n} '{type_name}' building(s) set to '{mode}'."),
                    Some(comfy_table::Color::Green),
                    None,
                );
            } else {
                print_dashboard_panel(
                    "SHIFT SCHEDULE",
                    &format!("No '{type_name}' buildings found."),
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
            }
            return;
        }
    }

    // Coordinate form: shift <x> <y> [mode]
    if let (Some(xs), Some(ys)) = (parts.get(1), parts.get(2)) {
        if let (Ok(x), Ok(y)) = (xs.parse::<i32>(), ys.parse::<i32>()) {
            if let Some(mode) = parts.get(3) {
                match set_building_schedule_at(world, x, y, mode) {
                    Some(msg) => print_dashboard_panel(
                        "SHIFT SCHEDULE",
                        &msg,
                        Some(comfy_table::Color::Green),
                        None,
                    ),
                    None => print_dashboard_panel(
                        "SHIFT SCHEDULE",
                        &format!("No building at ({x}, {y})."),
                        Some(comfy_table::Color::Red),
                        Some(comfy_table::Attribute::Bold),
                    ),
                }
            } else {
                match building_schedule_at(world, x, y) {
                    Some(line) => print_dashboard_panel("SHIFT SCHEDULE", &line, None, None),
                    None => print_dashboard_panel(
                        "SHIFT SCHEDULE",
                        &format!("No building at ({x}, {y})."),
                        Some(comfy_table::Color::Red),
                        Some(comfy_table::Attribute::Bold),
                    ),
                }
            }
            return;
        }
    }

    // Panel form, optionally filtered by a building-type substring.
    let lines = shift_panel_lines(world);
    let body = match parts.get(1) {
        Some(filter) => {
            let needle = filter.to_lowercase();
            let kept: Vec<&String> = lines
                .iter()
                .filter(|l| l.to_lowercase().contains(&needle) || l.starts_with("--"))
                .collect();
            if kept.is_empty() {
                format!("No buildings match '{filter}'.")
            } else {
                kept.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n")
            }
        }
        None => lines.join("\n"),
    };
    print_dashboard_panel(
        "SHIFT WORK",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Panel: graffiti & signage (Spec 357). `graffiti` — every active
/// marking: tile, type, remaining decay, morale modifier.
fn print_graffiti(world: &mut World) {
    use scale::layer1::graffiti::GraffitiMap;
    let mut lines: Vec<String> = Vec::new();
    if let Some(map) = world.get_resource::<GraffitiMap>() {
        let mut entries: Vec<(&(i32, i32), &scale::layer1::graffiti::Graffiti)> =
            map.markings.iter().collect();
        entries.sort_by_key(|(pos, _)| **pos);
        lines.push(format!("{} active marking(s).", entries.len()));
        for ((x, y), g) in entries {
            lines.push(format!(
                "({}, {}): {} — decay {:.0}, modifier {:+.2}",
                x,
                y,
                g.graffiti_type.name(),
                g.decay,
                g.modifier
            ));
        }
    } else {
        lines.push("0 active marking(s).".to_string());
    }
    lines.push(
        "Seed one with `tag [x] [y] [type]`; clean one with `scrub [x] [y]`."
            .to_string(),
    );
    print_dashboard_panel(
        "GRAFFITI & SIGNAGE",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug seed: `tag [x] [y] [type]` (Spec 357) — place a marking now so
/// the observation/scrub loop can be playtested deterministically.
fn handle_tag_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::graffiti::{tag_graffiti, GraffitiMap, GraffitiType};
    let (x, y) = match (parts.get(1), parts.get(2)) {
        (Some(xs), Some(ys)) => match (xs.parse::<i32>(), ys.parse::<i32>()) {
            (Ok(x), Ok(y)) => (x, y),
            _ => (40, 25),
        },
        _ => (40, 25),
    };
    let ty = parts
        .get(3)
        .and_then(|s| GraffitiType::from_name(s))
        .unwrap_or(GraffitiType::Vandalism);
    world.init_resource::<GraffitiMap>();
    {
        let mut map = world.resource_mut::<GraffitiMap>();
        tag_graffiti(&mut map, x, y, ty);
    }
    print_dashboard_panel(
        "TAGGED",
        &format!(
            "A {} marking now covers ({}, {}).\nRun `tick` and watch nearby pops — or `graffiti` for the panel, `scrub {} {}` to clean it.",
            ty.name(),
            x,
            y,
            x,
            y
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Counterplay: `scrub [x] [y]` (Spec 357 CleanGraffiti, adapted to the
/// GraffitiMap resource model) — remove the marking at a tile.
fn handle_scrub_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::graffiti::{graffiti_count, scrub_graffiti, GraffitiMap};
    let (x, y) = match (parts.get(1), parts.get(2)) {
        (Some(xs), Some(ys)) => match (xs.parse::<i32>(), ys.parse::<i32>()) {
            (Ok(x), Ok(y)) => (x, y),
            _ => {
                print_dashboard_panel(
                    "SCRUB",
                    "Usage: scrub <x> <y>",
                    Some(comfy_table::Color::Red),
                    Some(comfy_table::Attribute::Bold),
                );
                return;
            }
        },
        _ => {
            print_dashboard_panel(
                "SCRUB",
                "Usage: scrub <x> <y>",
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
            return;
        }
    };
    world.init_resource::<GraffitiMap>();
    let removed = {
        let mut map = world.resource_mut::<GraffitiMap>();
        scrub_graffiti(&mut map, x, y)
    };
    let remaining = graffiti_count(world);
    print_dashboard_panel(
        "SCRUBBED",
        &format!(
            "{} ({}, {}). {} marking(s) remain — watch STATS graffiti=.",
            if removed {
                "Scrubbed the marking at"
            } else {
                "No marking at"
            },
            x,
            y,
            remaining
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Panel: the drone fleet (Spec 1385). `drones` — one line per drone:
/// position, state, battery, current action; header counts the hubs.
/// The playtest seam for watching drones repair damaged buildings.
fn print_drones(world: &mut World) {
    use scale::layer1::drone::{Drone, DroneBattery, DroneHub};
    use scale::layer1::map::GridPosition;
    use scale::layer1::utility_ai::PopAction;

    let hub_count = {
        let mut query = world.query::<&DroneHub>();
        query.iter(world).count()
    };

    let mut lines = vec![format!("{hub_count} drone hub(s) standing.")];
    let mut query = world.query::<(&Drone, &DroneBattery, &PopAction, &GridPosition)>();
    let mut index = 0usize;
    for (drone, battery, action, pos) in query.iter(world) {
        index += 1;
        let pct = if battery.max > 0.0 {
            battery.current / battery.max * 100.0
        } else {
            0.0
        };
        lines.push(format!(
            "Drone {index}: ({}, {}) state={:?} battery={pct:.0}% action={:?}",
            pos.x, pos.y, drone.state, action.current
        ));
    }
    if index == 0 {
        lines.push("No drones. Build a Drone Hub (30 metal + 10 stone) — or start Layer 2 Ready, which comes with a hub and a fleet of 3.".to_string());
    }

    print_dashboard_panel(
        "DRONE FLEET",
        &lines.join("\n"),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: build harpoon launchers (Spec 324). `harpoon [n]` — construct n
/// kinetic harpoon tether launchers on free tiles near the colony center
/// (grants Astronomy and the metal/stone to build them, like the other
/// debug build commands).
fn handle_harpoon_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::{Tech, TechState};

    let n: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);

    {
        // The debug command stands in for a colony with server infrastructure:
        // a bare TechState has zero data capacity, and unlock() would
        // immediately corrupt the tech again via update_corruption().
        let mut tech = world.resource_mut::<TechState>();
        tech.total_capacity = tech.total_capacity.max(200.0);
        if !tech.is_unlocked(Tech::Astronomy) {
            tech.unlock(Tech::Astronomy);
        }
        // Solar panels (the debug wiring) need MetalWorking.
        if !tech.is_unlocked(Tech::MetalWorking) {
            tech.unlock(Tech::MetalWorking);
        }
    }
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.metal = resources.metal.max(500.0);
        resources.stone = resources.stone.max(200.0);
    }

    let mut placed = 0usize;
    let mut powered = 0usize;
    // Place each launcher as a 2x2 block: the launcher plus three solar
    // panels (10 output each) covering the winch's 30/tick draw. The grid
    // BFS connects 4-adjacent power entities, so the block is one powered
    // grid and the reel-in runs on real grid power in the playtest.
    'scan: for y in 10..=40 {
        for x in 15..=65 {
            if placed >= n {
                break 'scan;
            }
            if try_place_building(world, x, y, BuildingType::HarpoonLauncher) {
                placed += 1;
                for (px, py) in [(x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                    if try_place_building(world, px, py, BuildingType::SolarPanel) {
                        powered += 1;
                    }
                }
            }
        }
    }
    let label = {
        use scale::layer1::tech::harpoon_status_label;
        harpoon_status_label(world)
    };
    print_dashboard_panel(
        "HARPOON LAUNCHERS",
        &format!(
            "Built {placed}/{n} harpoon launchers near the colony center ({powered} solar panels wired).\n{label}"
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: spawn a passing comet/asteroid and fire the first ready launcher
/// at it (Spec 324). `launch [comet|asteroid] [mass] [yield]` — defaults:
/// comet, 800 mass, 1200 yield.
fn handle_launch_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tech::{
        BodyStatus, HarpoonLaunchEvent, WandererBody, WandererKind, WinchSystem,
    };

    let kind = match parts.get(1).map(|s| s.to_lowercase()).as_deref() {
        Some("asteroid") => WandererKind::Asteroid,
        _ => WandererKind::Comet,
    };
    let mass: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(800);
    let yield_amount: u32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(1200);

    // Defensive: the event resource only exists after the first tick.
    world.init_resource::<Events<HarpoonLaunchEvent>>();
    let body = world
        .spawn(WandererBody {
            kind,
            mass,
            resource_yield: yield_amount,
            status: BodyStatus::Orbiting,
        })
        .id();

    // Auto-fire the first ready, unwinched launcher at the new body.
    let launcher = {
        use scale::layer1::tech::HarpoonLauncher;
        let mut found = None;
        for (e, l) in world
            .query::<(Entity, &HarpoonLauncher)>()
            .iter(world)
        {
            if l.ready && world.get::<WinchSystem>(e).is_none() {
                found = Some(e);
                break;
            }
        }
        found
    };

    let fired = if let Some(launcher) = launcher {
        world
            .resource_mut::<Events<HarpoonLaunchEvent>>()
            .send(HarpoonLaunchEvent {
                launcher,
                target: body,
            });
        true
    } else {
        false
    };

    print_dashboard_panel(
        "HARPOON LAUNCH",
        &format!(
            "A {} ({} mass, {} yield) drifts into range.\n{}",
            kind.label(),
            mass,
            yield_amount,
            if fired {
                "Tether away! The first ready launcher fired — watch the winch."
            } else {
                "No ready launcher — build one with `harpoon`."
            }
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: list harpoon launchers, active winches, and orbiting bodies (Spec 324).
fn print_winches(world: &mut World) {
    use scale::layer1::tech::{
        BodyStatus, HarpoonLauncher, WandererBody, WinchSystem,
    };
    use scale::layer1::architecture::building::Building;

    let mut lines: Vec<String> = Vec::new();
    for (e, pos, launcher, winch) in world
        .query::<(Entity, &GridPosition, &HarpoonLauncher, Option<&WinchSystem>)>()
        .iter(world)
    {
        let building = world
            .get::<Building>(e)
            .map(|b| format!("{:?}", b.building_type))
            .unwrap_or_else(|| "launcher".to_string());
        let state = match winch {
            Some(w) => match w.target {
                Some(t) => {
                    let desc = world
                        .get::<WandererBody>(t)
                        .map(|b| format!("{} {} mass", b.kind.label(), b.mass))
                        .unwrap_or_else(|| "lost body".to_string());
                    format!("WINCHING {desc} @ {:.0}%", w.progress)
                }
                None => "spent winch".to_string(),
            },
            None => {
                if launcher.ready {
                    "ready".to_string()
                } else {
                    "SNAPPED — rebuild or re-arm".to_string()
                }
            }
        };
        lines.push(format!("  {building} at ({}, {}): {state}", pos.x, pos.y));
    }
    let mut orbiting = 0usize;
    for body in world.query::<&WandererBody>().iter(world) {
        if body.status == BodyStatus::Orbiting {
            orbiting += 1;
            lines.push(format!(
                "  orbiting {}: {} mass, {} yield",
                body.kind.label(),
                body.mass,
                body.resource_yield
            ));
        }
    }
    if lines.is_empty() {
        lines.push("  No launchers. Build one with `harpoon`.".to_string());
    } else if orbiting == 0 {
        lines.push("  Sky is empty — the spotters will ring when a wanderer passes.".to_string());
    }
    print_dashboard_panel(
        "HARPOON STATUS",
        &lines.join("\n"),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: the Schism (Spec 376). `schism` prints the panel;
/// `schism trigger [faction]` forces a secession (sets satisfaction
/// to zero and sends the event — the live satisfaction system would
/// otherwise recompute it from policies on the next tick);
/// `schism threshold <0..1>` retunes the secession threshold.
fn handle_schism_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::schism::{
        parse_faction_id, set_faction_satisfaction, SchismConfig, SchismEvent, SchismState,
    };
    world.init_resource::<SchismConfig>();
    world.init_resource::<SchismState>();
    world.init_resource::<bevy_ecs::event::Events<SchismEvent>>();
    match parts.get(1).copied() {
        Some("trigger") => {
            let faction = parts
                .get(2)
                .and_then(|name| parse_faction_id(name))
                .unwrap_or(scale::layer1::factions::FactionId::MinersGuild);
            set_faction_satisfaction(world, faction, 0.0);
            world
                .resource_mut::<bevy_ecs::event::Events<SchismEvent>>()
                .send(SchismEvent { faction });
            print_dashboard_panel(
                "THE SCHISM",
                &format!(
                    "The {:?} have reached breaking point and are seceding.\nRun `tick` — they will claim a cluster of buildings and bar the doors to outsiders. Watch STATS schism= and the chronicle.",
                    faction
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("threshold") => {
            let value = parts.get(2).and_then(|text| text.parse::<f32>().ok());
            match value {
                Some(value) => {
                    let clamped = value.clamp(0.0, 1.0);
                    world.resource_mut::<SchismConfig>().threshold = clamped;
                    print_dashboard_panel(
                        "SCHISM",
                        &format!(
                            "Schism threshold set to {clamped:.2}.\nA faction secedes when its effective happiness (the lower of stored satisfaction and member morale) reaches the threshold."
                        ),
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
                None => print_dashboard_panel(
                    "SCHISM",
                    &format!(
                        "Schism threshold is {:.2}.\nUsage: `schism threshold <0..1>`",
                        world.resource::<SchismConfig>().threshold
                    ),
                    Some(comfy_table::Color::Cyan),
                    Some(comfy_table::Attribute::Bold),
                ),
            }
        }
        _ => print_schisms(world),
    }
}

/// Debug: list seceded factions and claimed territory (Spec 376).
fn print_schisms(world: &mut World) {
    use scale::layer1::social::schism::{
        seceded_faction_count, seceded_factions_label, seceded_territory_count, SchismConfig,
        SchismState,
    };
    world.init_resource::<SchismConfig>();
    world.init_resource::<SchismState>();
    let threshold = world.resource::<SchismConfig>().threshold;
    let factions = seceded_faction_count(world);
    let claimed = seceded_territory_count(world);
    let label = seceded_factions_label(world);
    let body = if factions == 0 {
        format!(
            "No faction has seceded. Threshold {threshold:.2}.\nA faction secedes when its effective happiness falls to the threshold: it claims a cluster of housing and workplaces and bars the doors to outsiders.\nForce one with `schism trigger [miners|farmers|masons|loggers|artisans|scholars|unaligned|cartel]`."
        )
    } else {
        format!(
            "{factions} faction(s) seceded: {label}.\n{claimed} building(s) held as seceded territory, doors barred to outsiders.\nThe seceded are on strike behind their doors. Negotiation and force are not yet modelled — the schism itself is the crisis."
        )
    };
    print_dashboard_panel(
        "THE SCHISM",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

#[cfg(test)]
mod reproduction_tests {
    // Spec 1376: the sell console command sells the artifact by entity id
    // through the real sale system (credits up, artifact despawned).
    #[test]
    fn test_sell_command_sells_artifact_by_id() {
        use scale::layer1::core::chronicle::AddChronicleEvent;
        use scale::layer1::economy::artifact_market::{
            ArtifactMarketConfig, ArtifactRegistry, HistoricalArtifact, ItemAge, SellArtifactEvent,
        };
        use scale::layer1::economy::inflation::EmpireResources;
        use scale::layer1::economy::items::{Item, ItemType};

        let mut world = setup_minimal_world();
        world.init_resource::<ArtifactMarketConfig>();
        world.init_resource::<ArtifactRegistry>();
        world.init_resource::<bevy_ecs::event::Events<SellArtifactEvent>>();
        world.init_resource::<bevy_ecs::event::Events<AddChronicleEvent>>();
        let artifact = world
            .spawn((
                Item {
                    item_type: ItemType::Tool,
                },
                ItemAge { age_ticks: 800 },
                HistoricalArtifact {
                    name: "the Founder's Pickaxe".to_string(),
                    promoted_tick: 0,
                },
            ))
            .id();
        let id_str = artifact.index().to_string();
        handle_sell_command(&mut world, &["sell", id_str.as_str()]);

        assert!(
            world.get_entity(artifact).is_err(),
            "sell command should despawn the sold artifact"
        );
        let mut query = world.query::<&EmpireResources>();
        let credits: f32 = query.iter(&world).map(|e| e.credits).sum();
        assert!(credits > 0.0, "sell command should pay credits");
    }

    use super::*;
    use scale::layer1::terrain::{TerrainGrid, TerrainType};

    fn setup_minimal_world() -> World {
        let mut world = World::new();
        let tiles = vec![TerrainType::Grass; 100];
        world.insert_resource(TerrainGrid {
            width: 10,
            height: 10,
            tiles,
        });
        world.insert_resource(scale::layer1::building::OccupiedTiles::default());
        #[cfg(feature = "nova")]
        world.init_resource::<scale::layer1::oral_tradition::OralTradition>();
        world
    }

    #[test]
    fn test_print_map_overflow() {
        let mut world = setup_minimal_world();
        // This should panic in debug mode due to overflow if not handled
        print_map(&mut world, i32::MAX, i32::MAX);
    }

    #[test]
    fn test_print_map_underflow() {
        let mut world = setup_minimal_world();
        // This should panic in debug mode due to underflow if not handled
        print_map(&mut world, i32::MIN, i32::MIN);
    }

    #[test]
    fn test_handle_scan_command_valid() {
        let mut world = setup_minimal_world();
        handle_scan_command(&mut world, &["scan", "5", "5", "2"]);
    }

    #[test]
    fn test_handle_scan_command_invalid() {
        let mut world = setup_minimal_world();
        handle_scan_command(&mut world, &["scan", "5", "5", "200"]);
    }

    #[test]
    fn test_scan_terrain() {
        let mut world = setup_minimal_world();
        scan_terrain(&mut world, 5, 5, ScanRadius::new(2).unwrap());
    }

    #[test]
    fn test_handle_terrain_command_valid() {
        let mut world = setup_minimal_world();
        handle_terrain_command(&mut world, &["terrain", "5", "5"]);
    }

    #[test]
    fn test_handle_terrain_command_invalid_coords() {
        let mut world = setup_minimal_world();
        handle_terrain_command(&mut world, &["terrain", "a", "b"]);
    }

    #[test]
    fn test_handle_terrain_command_missing_args() {
        let mut world = setup_minimal_world();
        handle_terrain_command(&mut world, &["terrain", "5"]);
    }

    #[test]
    fn test_get_tile_info() {
        let mut world = setup_minimal_world();
        get_tile_info(&mut world, 5, 5);
    }

    #[test]
    fn test_handle_bio_command_valid() {
        let mut world = setup_minimal_world();
        handle_bio_command(&mut world, &["bio", "1"]);
    }

    #[test]
    fn test_handle_bio_command_invalid() {
        let mut world = setup_minimal_world();
        handle_bio_command(&mut world, &["bio", "a"]);
    }

    #[test]
    fn test_handle_bio_command_missing() {
        let mut world = setup_minimal_world();
        handle_bio_command(&mut world, &["bio"]);
    }

    #[test]
    fn test_print_bio() {
        let mut world = setup_minimal_world();
        print_bio(&mut world, 1);
    }

    #[test]
    fn test_handle_map_command_valid() {
        let mut world = setup_minimal_world();
        handle_map_command(&mut world, &["map", "5", "5"]);
    }

    #[test]
    fn test_handle_map_command_missing() {
        let mut world = setup_minimal_world();
        handle_map_command(&mut world, &["map"]);
    }

    #[test]
    fn test_handle_map_command_invalid() {
        let mut world = setup_minimal_world();
        handle_map_command(&mut world, &["map", "a", "b"]);
    }

    #[test]
    fn test_handle_find_command_valid() {
        let mut world = setup_minimal_world();
        handle_find_command(&mut world, &["find", "tree"]);
    }

    #[test]
    fn test_handle_find_command_missing() {
        let mut world = setup_minimal_world();
        handle_find_command(&mut world, &["find"]);
    }

    #[test]
    fn test_handle_find_command_with_count() {
        let mut world = setup_minimal_world();
        handle_find_command(&mut world, &["find", "rock", "5"]);
    }

    #[test]
    fn test_print_designations() {
        let mut world = setup_minimal_world();
        print_designations(&mut world);
    }

    #[test]
    fn test_print_buildings() {
        let mut world = setup_minimal_world();
        print_buildings(&mut world);
    }

    #[test]
    fn test_print_great_works() {
        let mut world = setup_minimal_world();
        print_great_works(&mut world);
    }

    #[test]
    fn test_print_black_market() {
        let mut world = setup_minimal_world();
        print_black_market(&mut world);
    }

    #[test]
    fn test_handle_smuggler_command() {
        let mut world = setup_minimal_world();
        handle_smuggler_command(&mut world);
        assert_eq!(
            scale::layer1::economy::black_market::smuggler_count(&mut world),
            1
        );
    }

    #[test]
    fn test_print_chronicle() {
        let mut world = setup_minimal_world();
        world.insert_resource(scale::layer1::core::chronicle::Chronicle::default());
        print_chronicle(&mut world);
    }

    #[test]
    fn test_print_log() {
        let mut world = setup_minimal_world();
        world.insert_resource(scale::shared::log::MessageLog::default());
        print_log(&mut world);
    }

    #[test]
    fn test_print_tech() {
        let mut world = setup_minimal_world();
        world.insert_resource(scale::layer1::tech::TechState::default());
        print_tech(&mut world);
    }

    #[test]
    fn test_handle_research_command_valid() {
        let mut world = setup_minimal_world();
        world.insert_resource(scale::layer1::tech::TechState::default());
        world.insert_resource(scale::layer1::economy::resources::ColonyResources::default());
        world.insert_resource(scale::shared::log::MessageLog::default());
        handle_research_command(&mut world, &["research", "Hydroponics"]);
    }

    #[test]
    fn test_handle_unknown_command() {
        let mut world = setup_minimal_world();
        let result = handle_command(&mut world, "unknown_command_123");
        assert!(result);
    }

    #[test]
    fn test_handle_command_stories() {
        let mut world = setup_minimal_world();
        let result = handle_command(&mut world, "stories");
        assert!(result);
    }

    #[test]
    fn test_handle_command_quit() {
        let mut world = setup_minimal_world();
        let result = handle_command(&mut world, "quit");
        assert!(!result);
    }

    #[test]
    fn test_handle_command_help() {
        let mut world = setup_minimal_world();
        let result = handle_command(&mut world, "help");
        assert!(result);
    }

    #[test]
    fn test_print_status() {
        let mut world = setup_minimal_world();
        world.insert_resource(scale::layer1::economy::resources::ColonyResources::default());
        world.insert_resource(scale::shared::time::SimulationTime {
            tick: 1,
            speed: scale::shared::time::SimSpeed::Normal,
        });
        world.insert_resource(scale::layer1::nature::wind::GlobalWind::default());
        world.insert_resource(scale::layer1::nature::ecology::EcologyConfig::default());
        world.insert_resource(scale::layer1::day_night::DayNightCycle::default());
        print_status(&mut world);
    }

    #[test]
    fn test_print_pops() {
        let mut world = setup_minimal_world();
        print_pops(&mut world);
    }

    #[test]
    fn test_handle_build_command_valid() {
        let mut world = setup_minimal_world();
        handle_build_command(&mut world, &["build", "Wall", "5", "5"]);
    }

    #[test]
    fn test_handle_build_command_invalid() {
        let mut world = setup_minimal_world();
        handle_build_command(&mut world, &["build", "InvalidBuilding", "5", "5"]);
    }

    #[test]
    fn test_handle_build_command_missing() {
        let mut world = setup_minimal_world();
        handle_build_command(&mut world, &["build"]);
    }

    #[test]
    fn test_handle_designate_command_destroy() {
        let mut world = setup_minimal_world();
        handle_designate_command(&mut world, &["destroy", "5", "5"], DesignationType::Destroy);
    }

    #[test]
    fn test_handle_designate_command_chop() {
        let mut world = setup_minimal_world();
        handle_designate_command(&mut world, &["chop", "5", "5"], DesignationType::Chop);
    }

    #[test]
    fn test_print_help() {
        print_help();
    }

    #[test]
    fn test_scan_terrain_overflow() {
        let mut world = setup_minimal_world();
        // This should panic in debug mode due to overflow if not handled
        scan_terrain(&mut world, i32::MAX, i32::MAX, ScanRadius::new(10).unwrap());
    }

    #[test]
    fn test_scan_radius_validation() {
        assert!(ScanRadius::new(10).is_ok());
        assert!(ScanRadius::new(0).is_ok());
        assert!(ScanRadius::new(100).is_ok());

        assert!(ScanRadius::new(-1).is_err());
        assert!(ScanRadius::new(101).is_err());
        assert!(ScanRadius::new(i32::MAX).is_err());
    }
}


// ===================== FORENSICS PROBE (diagnostic) =====================
// `probe <ticks> [interval]`: run ticks one at a time, stream every new
// chronicle event with its tick, and emit a CSV state row every `interval`
// ticks. Exists to replay colony deaths (e.g. atmospheric breach) as
// timelines instead of guessing from end-state.
fn handle_probe_command(world: &mut World, parts: &[&str]) {
    let n: u64 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(600);
    let interval: u64 = parts
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10)
        .max(1);
    let mut seen_events = world.resource::<Chronicle>().events.len();
    let mut expo_last: std::collections::HashMap<Entity, u64> = Default::default();
    println!("PROBE_BEGIN n={n} interval={interval}");
    println!("CSV,tick,pops,min_pop_p,mean_pop_p,ls_n,ls_hp,ls_on,min_wall_hp,lt30,fires,ruins,src_out,cons_on,cons_n,repair_actors,work_actors,food,suits,worn,suit_air");
    for _ in 0..n {
        run_simulation_tick(world);
        let tick = world.resource::<SimulationTime>().tick;
        {
            let chronicle = world.resource::<Chronicle>();
            for ev in chronicle.events.iter().skip(seen_events) {
                println!(
                    "EVENT,at={tick},ev_tick={},{}",
                    ev.tick,
                    ev.text.replace(',', ";")
                );
            }
            seen_events = chronicle.events.len();
        }
        // Exposure tracking: living pops standing in <0.2 pressure.
        {
            let pop_states: Vec<(Entity, i32, i32, f32)> = {
                let mut q = world.query_filtered::<
                    (
                        Entity,
                        &GridPosition,
                        &scale::layer1::health::Health,
                    ),
                    (
                        With<Pop>,
                        Without<scale::layer1::social::ship_stowaway::Stowaway>,
                    ),
                >();
                q.iter(world)
                    .map(|(e, p, h)| (e, p.x, p.y, h.current))
                    .collect()
            };
            if let Some(grid) = world.get_resource::<scale::layer1::pressure::PressureGrid>() {
                for (e, x, y, hp) in &pop_states {
                    let p = grid.get(*x, *y);
                    if p < 0.2 && *hp > 0.0 {
                        let entered = !expo_last.contains_key(e);
                        let due = expo_last.get(e).is_some_and(|last| tick - *last >= 20);
                        if entered || due {
                            println!(
                                "EXPO,at={tick},id={},hp={hp:.0},p={p:.2},x={x},y={y}",
                                e.index()
                            );
                            expo_last.insert(*e, tick);
                        }
                    } else {
                        expo_last.remove(e);
                    }
                }
            }
        }
        let pops = probe_count_pops(world);
        if tick % interval == 0 || pops == 0 {
            probe_print_row(world, tick, pops);
        }
        if pops == 0 {
            println!("PROBE_WIPE,tick={tick}");
            break;
        }
    }
    println!("PROBE_END");
}

fn probe_count_pops(world: &mut World) -> usize {
    let mut q = world.query_filtered::<
        &GridPosition,
        (
            With<Pop>,
            Without<scale::layer1::social::ship_stowaway::Stowaway>,
        ),
    >();
    q.iter(world).count()
}

fn probe_print_row(world: &mut World, tick: u64, pops: usize) {
    let pop_tiles: Vec<(i32, i32)> = {
        let mut q = world.query_filtered::<
            &GridPosition,
            (
                With<Pop>,
                Without<scale::layer1::social::ship_stowaway::Stowaway>,
            ),
        >();
        q.iter(world).map(|p| (p.x, p.y)).collect()
    };
    let (mut min_p, mut sum_p) = (f32::MAX, 0.0f32);
    if let Some(grid) = world.get_resource::<scale::layer1::pressure::PressureGrid>() {
        for (x, y) in &pop_tiles {
            let p = grid.get(*x, *y);
            min_p = min_p.min(p);
            sum_p += p;
        }
    }
    let mean_p = if pop_tiles.is_empty() {
        -1.0
    } else {
        sum_p / pop_tiles.len() as f32
    };
    if min_p == f32::MAX {
        min_p = -1.0;
    }
    let (mut ls_n, mut ls_hp, mut ls_on) = (0usize, f32::MAX, 0usize);
    let (mut min_wall_hp, mut lt30) = (f32::MAX, 0usize);
    {
        let mut q = world.query::<(
            &Building,
            &scale::layer1::structure::Structure,
            Option<&scale::layer1::energy::PowerConsumer>,
        )>();
        for (b, s, pc) in q.iter(world) {
            if s.max_hp > 0.0 && s.current_hp / s.max_hp < 0.3 {
                lt30 += 1;
            }
            match b.building_type {
                BuildingType::LifeSupport => {
                    ls_n += 1;
                    ls_hp = ls_hp.min(s.current_hp);
                    if pc.is_none_or(|p| p.active) {
                        ls_on += 1;
                    }
                }
                BuildingType::Wall => {
                    min_wall_hp = min_wall_hp.min(s.current_hp);
                }
                _ => {}
            }
        }
    }
    if ls_hp == f32::MAX {
        ls_hp = -1.0;
    }
    if min_wall_hp == f32::MAX {
        min_wall_hp = -1.0;
    }
    let fires = {
        let mut q = world.query::<&scale::layer1::fire::Fire>();
        q.iter(world).count()
    };
    let ruins = {
        let mut q = world.query::<&scale::layer1::ruins::Ruin>();
        q.iter(world).count()
    };
    let (mut src_out, mut cons_on, mut cons_n) = (0.0f32, 0usize, 0usize);
    {
        let mut q = world.query::<&scale::layer1::energy::PowerSource>();
        for s in q.iter(world) {
            if s.active {
                src_out += s.output;
            }
        }
    }
    {
        let mut q = world.query::<&scale::layer1::energy::PowerConsumer>();
        for c in q.iter(world) {
            cons_n += 1;
            if c.active {
                cons_on += 1;
            }
        }
    }
    let (mut repair_actors, mut work_actors) = (0usize, 0usize);
    {
        let mut q = world.query::<&scale::layer1::utility_types::PopAction>();
        for a in q.iter(world) {
            match a.current {
                scale::layer1::utility_types::ActionType::Repair => repair_actors += 1,
                scale::layer1::utility_types::ActionType::Work => work_actors += 1,
                _ => {}
            }
        }
    }
    let food = world.resource::<ColonyResources>().food;
    // Spec 1384: suit columns for atmosphere-death forensics.
    let (suits_pool, suits_worn, suit_air) = scale::layer1::eva_suit::suit_stats(world);
    let suit_air_out = suit_air.map_or(-1.0, |a| a);
    println!(
        "CSV,{tick},{pops},{min_p:.3},{mean_p:.3},{ls_n},{ls_hp:.1},{ls_on},{min_wall_hp:.1},{lt30},{fires},{ruins},{src_out:.1},{cons_on},{cons_n},{repair_actors},{work_actors},{food:.1},{suits_pool},{suits_worn},{suit_air_out:.1}"
    );
}


/// Spec 380: The Great Filter headless commands.
/// `filter` — census panel (ledger, live trials, ruins).
/// `filter civ [level] [containment]` — spawn a demo civilization at a
/// tech level (default 100, right at the threshold) with two worlds;
/// run `tick` and watch the trial resolve over 100 ticks.
/// `filter advance <n>` — advance the first filter civ's tech level.
/// `filter fail` — force the first live trial to fail next tick.
fn handle_filter_command(world: &mut World, parts: &[&str]) {
    use scale::layer3::events::great_filter::{
        great_filter_census, ActiveFilter, CivWorld, CivilizationResilience, ExplorableRuin,
        GreatFilterLedger,
    };
    use scale::layer3::tech::{CivilizationTechLevel, TechAdvanceEvent};

    world.init_resource::<GreatFilterLedger>();
    world.init_resource::<bevy_ecs::event::Events<TechAdvanceEvent>>();

    match parts.get(1).copied() {
        Some("civ") => {
            let level: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
            let containment: f32 = parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(40.0);
            let civ = world
                .spawn((
                    scale::layer3::diplomacy_reflection::Civilization {
                        id: format!("Filter Civ {}", level),
                    },
                    CivilizationTechLevel { level },
                    CivilizationResilience { containment },
                ))
                .id();
            for name in ["Prime", "Second"] {
                world.spawn((CivWorld {
                    owner: civ,
                    name: name.to_string(),
                },));
            }
            print_dashboard_panel(
                "THE GREAT FILTER",
                &format!(
                    "A civilization (id {civ:?}) stands at tech level {level} with containment {containment:.0} and two worlds.\nRun `tick 1` — crossing the threshold wakes its Filter — then `tick 100` to see the trial resolve: contained, it turns transcendent; under-contained, its worlds become ruins. Watch STATS filter=."
                ),
                Some(comfy_table::Color::Yellow),
                Some(comfy_table::Attribute::Bold),
            );
        }
        Some("advance") => {
            let amount: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
            let civ = {
                let mut q = world.query::<(bevy_ecs::prelude::Entity, &CivilizationTechLevel)>();
                q.iter(world).map(|(e, _)| e).next()
            };
            match civ {
                Some(civ) => {
                    world
                        .resource_mut::<bevy_ecs::event::Events<TechAdvanceEvent>>()
                        .send(TechAdvanceEvent { civ, amount });
                    print_dashboard_panel(
                        "THE GREAT FILTER",
                        &format!(
                            "Civilization {civ:?} advances {amount} tech. Run `tick` — if the level crosses 100, the Filter wakes. Watch STATS filter=."
                        ),
                        Some(comfy_table::Color::Cyan),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
                None => {
                    print_dashboard_panel(
                        "THE GREAT FILTER",
                        "No civilization with a tech level exists yet. Spawn one with `filter civ [level] [containment]` first.",
                        Some(comfy_table::Color::Yellow),
                        Some(comfy_table::Attribute::Bold),
                    );
                }
            }
        }
        Some("fail") => {
            let mut q = world.query::<&mut ActiveFilter>();
            let mut forced = 0;
            for mut active in q.iter_mut(world) {
                active.failed = true;
                forced += 1;
            }
            print_dashboard_panel(
                "THE GREAT FILTER",
                &format!(
                    "Forced {forced} live trial(s) to fail. Run `tick` — the fallen civ's worlds become explorable ruins. Watch STATS filter=."
                ),
                Some(comfy_table::Color::Red),
                Some(comfy_table::Attribute::Bold),
            );
        }
        _ => {
            let (triggered, survived, fallen, active, _ruins) = great_filter_census(world);
            let ruins = {
                let mut q = world.query::<&ExplorableRuin>();
                q.iter(world).count()
            };
            let trials: Vec<String> = {
                let mut q = world.query::<(bevy_ecs::prelude::Entity, &ActiveFilter)>();
                q.iter(world)
                    .map(|(e, a)| {
                        format!(
                            "  {e:?}: {} — tick {}/{}, pressure {:.0}/{:.0}, containment {:.0}{}",
                            a.kind.label(),
                            a.elapsed,
                            a.duration,
                            a.pressure(),
                            a.final_pressure(),
                            a.containment,
                            if a.failed { " (FAILING)" } else { "" }
                        )
                    })
                    .collect()
            };
            let trials_text = if trials.is_empty() {
                "No live trials. The galaxy is quiet — for now.".to_string()
            } else {
                trials.join("\n")
            };
            print_dashboard_panel(
                "THE GREAT FILTER",
                &format!(
                    "Filters triggered: {triggered}  Survived: {survived}  Fallen: {fallen}\nLive trials: {active}  Explorable ruins: {ruins}\n{trials_text}\n\nCivilizations crossing tech level 100 wake a Filter: 100 ticks of growing pressure against their containment. Survive and turn transcendent (+100 knowledge for the local civ); fail and every owned world becomes a ruin.\nDebug: `filter civ [level] [containment]`, `filter advance <n>`, `filter fail`."
                ),
                Some(comfy_table::Color::Cyan),
                Some(comfy_table::Attribute::Bold),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Spec 381 Room Zones: designation, listing, assignment (panel: `roomzones`).
// ---------------------------------------------------------------------------

fn handle_roomzone_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::room_zones::{
        designate_room_zone, zone_type_label, Furniture, InRoom, RoomZoneState,
    };
    use scale::layer1::zone::ZoneType;

    let usage = "Usage: roomzone <bedroom|dining|hospital> <x> <y> <w> <h> [furniture_quality]";
    if parts.len() < 6 {
        println!("{usage}");
        return;
    }
    let zone_type = match parts[1].to_lowercase().as_str() {
        "bedroom" => ZoneType::Bedroom,
        "dining" => ZoneType::Dining,
        "hospital" => ZoneType::Hospital,
        other => {
            println!("Unknown room type '{other}'. {usage}");
            return;
        }
    };
    let parse = |s: &str| s.parse::<i32>().ok();
    let (Some(x), Some(y), Some(w), Some(h)) = (
        parse(parts[2]),
        parse(parts[3]),
        parse(parts[4]),
        parse(parts[5]),
    ) else {
        println!("Coordinates and size must be integers. {usage}");
        return;
    };
    if w <= 0 || h <= 0 {
        println!("Room size must be positive. {usage}");
        return;
    }
    let mut tiles: Vec<(i32, i32)> = Vec::new();
    for dx in 0..w {
        for dy in 0..h {
            tiles.push((x + dx, y + dy));
        }
    }
    let tile_count = tiles.len();
    let first_tile = tiles.first().copied();
    let room = designate_room_zone(world, zone_type, tiles);
    // Optional furniture: one well-made piece at the room's first tile.
    let furniture_note = if let Some(q) = parts.get(6).and_then(|s| s.parse::<f32>().ok()) {
        if let Some((fx, fy)) = first_tile {
            world.spawn((
                Furniture { quality: q },
                GridPosition { x: fx, y: fy },
                InRoom(room),
            ));
        }
        if let Some(mut state) = world.get_resource_mut::<RoomZoneState>() {
            state.dirty = true;
        }
        format!("\nFurniture placed (quality {q:.1}) — run `tick` to re-evaluate.")
    } else {
        String::new()
    };
    print_dashboard_panel(
        "ROOM ZONE",
        &format!(
            "A {} of {} tiles is designated at ({x}, {y}) (id {room:?}).{furniture_note}\nRun `tick` and watch STATS roomzones= / roomvalue= — or `roomzones` for the ledger, `assignroom <pop|all> <room #>` to house pops.",
            zone_type_label(zone_type),
            tile_count
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_roomzones(world: &mut World) {
    use scale::layer1::architecture::room_zones::{
        effective_occupant_count, is_overcrowded, room_zone_census, zone_type_label, Furniture,
        InRoom, OccupantCount, RoomZone,
    };
    use scale::layer1::resonant_architecture::AssignedRoom;
    use std::collections::HashMap;

    let mut derived: HashMap<Entity, usize> = HashMap::new();
    {
        let mut q = world.query::<&AssignedRoom>();
        for a in q.iter(world) {
            *derived.entry(a.0).or_insert(0) += 1;
        }
    }
    let mut furniture_by_room: HashMap<Entity, f32> = HashMap::new();
    {
        let mut q = world.query::<(&Furniture, &InRoom)>();
        for (f, in_room) in q.iter(world) {
            *furniture_by_room.entry(in_room.0).or_insert(0.0) += f.quality;
        }
    }
    let mut rows: Vec<String> = Vec::new();
    {
        let mut q = world.query::<(Entity, &RoomZone, Option<&OccupantCount>)>();
        for (idx, (entity, room, stored)) in q.iter(world).enumerate() {
            let occupants =
                effective_occupant_count(derived.get(&entity).copied().unwrap_or(0), stored);
            let furniture = furniture_by_room.get(&entity).copied().unwrap_or(0.0);
            rows.push(format!(
                "#{idx} {entity:?} {} — {} tiles, value {:.1} (furniture {:.1} + walls {:.1}), occupants {} {}",
                zone_type_label(room.zone_type),
                room.tiles.len(),
                room.value(),
                furniture,
                room.wall_bonus,
                occupants,
                if is_overcrowded(occupants) {
                    "[BARRACKS — overcrowded]"
                } else {
                    ""
                },
            ));
        }
    }
    let census = room_zone_census(world);
    if rows.is_empty() {
        print_dashboard_panel(
            "ROOM ZONES",
            "No designated rooms yet.\n\nDesignate one with `roomzone <bedroom|dining|hospital> <x> <y> <w> <h> [furniture_quality]`, house pops with `assignroom`, and watch STATS roomzones= / roomvalue= / barracks=.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "ROOM ZONES",
            &format!(
                "{} room(s), average value {:.1}, {} barracks, {} pop(s) assigned.\n\n{}\n\nRoom Value = Size + Furniture Quality + Wall Material. High-value rooms (over 20) buff their pops; more than 2 occupants makes a barracks — and everyone in a hovel envies the finest suite.",
                census.rooms,
                census.avg_value,
                census.barracks,
                census.assigned,
                rows.join("\n")
            ),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

fn handle_assignroom_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::architecture::room_zones::RoomZone;
    use scale::layer1::pop::Pop;
    use scale::layer1::resonant_architecture::AssignedRoom;

    if parts.len() < 3 {
        println!("Usage: assignroom <pop index|all> <room index (see `roomzones`)>");
        return;
    }
    let rooms: Vec<Entity> = {
        let mut q = world.query::<(Entity, &RoomZone)>();
        q.iter(world).map(|(e, _)| e).collect()
    };
    let Some(&room) = parts[2].parse::<usize>().ok().and_then(|i| rooms.get(i)) else {
        println!("No designated room with that index. Run `roomzones` first.");
        return;
    };
    let pops: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<Pop>>();
        q.iter(world).collect()
    };
    let targets: Vec<Entity> = if parts[1].eq_ignore_ascii_case("all") {
        pops.clone()
    } else if let Some(&pop) = parts[1].parse::<usize>().ok().and_then(|i| pops.get(i)) {
        vec![pop]
    } else {
        // Fall back to matching a pop by name.
        let wanted = parts[1].to_lowercase();
        let mut found = Vec::new();
        for pop in &pops {
            if let Some(name) = world.get::<PopName>(*pop) {
                if name.0.to_lowercase().contains(&wanted) {
                    found.push(*pop);
                }
            }
        }
        found
    };
    if targets.is_empty() {
        println!("No pop matched '{}'. Run `pops` for the roster.", parts[1]);
        return;
    }
    let count = targets.len();
    for pop in targets {
        world.entity_mut(pop).insert(AssignedRoom(room));
    }
    print_dashboard_panel(
        "ROOM ASSIGNMENT",
        &format!(
            "{count} pop(s) assigned to room {room:?}.\nRun `tick` (mood applies on the 50-tick cadence) and watch STATS roomzones= / barracks= — or `roomzones` for the ledger."
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

// ---------------------------------------------------------------------------
// Spec 382 Merchant Landings: pad placement, landing, trading (panel: `merchant`).
// ---------------------------------------------------------------------------

fn handle_tradepad_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::trade::merchant_landings::trade_pad_count;
    world.init_resource::<scale::layer2::trade::merchant_landings::MerchantLandingState>();
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.metal = resources.metal.max(200.0);
        resources.stone = resources.stone.max(200.0);
    }
    let placed = match (parts.get(1), parts.get(2)) {
        (Some(xs), Some(ys)) => match (xs.parse::<i32>(), ys.parse::<i32>()) {
            (Ok(x), Ok(y)) => usize::from(try_place_building(world, x, y, BuildingType::TradePad)),
            _ => 0,
        },
        _ => {
            let mut n = 0;
            'scan: for y in 18..=30 {
                for x in 28..=52 {
                    if try_place_building(world, x, y, BuildingType::TradePad) {
                        n = 1;
                        break 'scan;
                    }
                }
            }
            n
        }
    };
    let total = trade_pad_count(world);
    print_dashboard_panel(
        "TRADE PAD",
        &format!(
            "Placed {placed} trade pad(s); {total} active pad(s) standing.\nMerchant ships can now land — run `tick`, force one with `land_merchant`, inspect with `merchant`, and barter with `trade <amount>`. Watch STATS merchant= / tradepads=."
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

fn handle_land_merchant_command(world: &mut World) {
    use scale::layer2::trade::merchant_landings::{
        merchant_ship_count, spawn_merchant_ship_system, trade_pad_count, MerchantLandingState,
    };
    world.init_resource::<MerchantLandingState>();
    world.init_resource::<bevy_ecs::event::Events<scale::layer2::trade::merchant_landings::TradeEvent>>();
    if trade_pad_count(world) == 0 {
        print_dashboard_panel(
            "MERCHANT LANDING",
            "No active trade pad — a merchant has nowhere to land.\nBuild one with `tradepad` first.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
        return;
    }
    world.resource_mut::<MerchantLandingState>().next_arrival_tick = 0;
    spawn_merchant_ship_system(world);
    let ships = merchant_ship_count(world);
    print_dashboard_panel(
        "MERCHANT LANDING",
        &format!(
            "{ships} merchant ship(s) down on the pad.\nRun `merchant` for the offer on the table, `trade <amount>` to buy at the posted rate (it drifts every 50 ticks)."
        ),
        Some(comfy_table::Color::Green),
        Some(comfy_table::Attribute::Bold),
    );
}

fn print_merchants(world: &mut World) {
    use scale::layer2::trade::merchant_landings::{
        merchant_census, resource_label, MerchantShip,
    };
    let census = merchant_census(world);
    let mut rows: Vec<String> = Vec::new();
    {
        let mut q = world.query::<&MerchantShip>();
        for ship in q.iter(world) {
            rows.push(format!(
                "{} — takes {}, gives {} at {:.2} to 1, {:.0} in stock, departs tick {}",
                ship.name,
                resource_label(ship.buying),
                resource_label(ship.selling),
                ship.exchange_rate,
                ship.inventory,
                ship.departure_tick
            ));
        }
    }
    if rows.is_empty() {
        print_dashboard_panel(
            "MERCHANT LANDINGS",
            &format!(
                "{} pad(s) standing, no ship down. {} visit(s) so far, {} trade(s) completed.\n\nBuild a pad with `tradepad`, force a landing with `land_merchant` (or wait for `tick`), then `trade <amount>`."
                , census.pads, census.visits, census.trades
            ),
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "MERCHANT LANDINGS",
            &format!(
                "{} ship(s) down, {} trade(s) completed across {} visit(s).\n\n{}\n\n`trade <amount>` buys that many units of the ship's goods at the posted rate — the rate drifts every 50 ticks, and the ship lifts off at its departure tick."
                , census.ships, census.trades, census.visits, rows.join("\n")
            ),
            Some(comfy_table::Color::Cyan),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

fn handle_trade_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::trade::merchant_landings::{
        execute_merchant_trade, resource_label, MerchantLandingState, MerchantShip,
    };
    world.init_resource::<MerchantLandingState>();
    let Some(amount) = parts.get(1).and_then(|s| s.parse::<f32>().ok()) else {
        println!("Usage: trade <amount>  (buys that many units from the landed merchant — see `merchant`)");
        return;
    };
    let ship_entity = {
        let mut q = world.query::<(Entity, &MerchantShip)>();
        q.iter(world).next().map(|(e, _)| e)
    };
    let Some(ship_entity) = ship_entity else {
        println!("No merchant ship is down. Build a `tradepad` and `land_merchant` (or `tick`) first.");
        return;
    };
    let (name, buying, selling, rate) = {
        let ship = world.get::<MerchantShip>(ship_entity).unwrap();
        (ship.name.clone(), ship.buying, ship.selling, ship.exchange_rate)
    };
    let before = world.resource::<MerchantLandingState>().trades_completed;
    let ok = execute_merchant_trade(world, ship_entity, amount);
    let after = world.resource::<MerchantLandingState>().trades_completed;
    if ok && after > before {
        let res = world.resource::<ColonyResources>();
        print_dashboard_panel(
            "TRADE COMPLETE",
            &format!(
                "Bought {amount:.1} {} from the {name} at {rate:.2} {} per unit.\nColony now holds {:.1} {} and {:.1} {}.",
                resource_label(selling),
                resource_label(buying),
                res.get_amount(selling),
                resource_label(selling),
                res.get_amount(buying),
                resource_label(buying),
            ),
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        println!(
            "Trade refused: the colony cannot pay {:.1} {} for {amount:.1} {}, or the ship is out of stock. See `merchant`.",
            amount * rate,
            resource_label(buying),
            resource_label(selling),
        );
    }
}


// Spec 401 Asteroid Redirect: `asteroid [x y vx vy]` spawns a
// redirectable rock, `redirect <vx> <vy>` sends the first asteroid
// to a new velocity (spawning a demo target world / rock first if
// the map has none), `asteroids` inspects the layer.
fn handle_asteroid_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::asteroid_redirect::{asteroid_census, spawn_asteroid, Position, Velocity};
    world.init_resource::<scale::layer2::asteroid_redirect::AsteroidRedirectState>();
    let parse = |i: usize, default: f32| -> f32 {
        parts.get(i).and_then(|s| s.parse().ok()).unwrap_or(default)
    };
    let pos = Position { x: parse(1, 0.0), y: parse(2, 0.0) };
    let vel = Velocity { x: parse(3, 1.0), y: parse(4, 0.0) };
    let entity = spawn_asteroid(world, pos, vel);
    let census = asteroid_census(world);
    println!(
        "Spawned asteroid (entity {}) at ({:.0},{:.0}) moving ({:.1},{:.1}). {} asteroid(s) on the system map.\nRedirect it with `redirect <vx> <vy>` — slow near a planet captures it for mining, fast arms it as a kinetic weapon. Watch STATS asteroids=.",
        entity.index(),
        pos.x,
        pos.y,
        vel.x,
        vel.y,
        census.asteroids
    );
}

fn handle_redirect_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer2::asteroid_redirect::{
        asteroid_census, first_asteroid, first_planet, spawn_asteroid, spawn_redirect_planet,
        Position, RedirectAsteroidEvent, Velocity,
    };
    world.init_resource::<scale::layer2::asteroid_redirect::AsteroidRedirectState>();
    world.init_resource::<scale::layer2::asteroid_redirect::AsteroidDirector>();
    let parse = |i: usize, default: f32| -> f32 {
        parts.get(i).and_then(|s| s.parse().ok()).unwrap_or(default)
    };
    let new_velocity = Velocity { x: parse(1, 0.0), y: parse(2, 5.0) };
    if first_planet(world).is_none() {
        spawn_redirect_planet(world, Position { x: 20.0, y: 20.0 }, 1000.0);
        println!("No target world on the map — charted one at (20,20) with 1000 health.");
    }
    let asteroid = first_asteroid(world).unwrap_or_else(|| {
        spawn_asteroid(
            world,
            Position { x: 20.0, y: 10.0 },
            Velocity { x: 0.0, y: 0.0 },
        )
    });
    world.init_resource::<Events<RedirectAsteroidEvent>>();
    world
        .resource_mut::<Events<RedirectAsteroidEvent>>()
        .send(RedirectAsteroidEvent { target_asteroid: asteroid, new_velocity });
    let census = asteroid_census(world);
    println!(
        "Tugs and mass drivers are redirecting asteroid (entity {}) to velocity ({:.1},{:.1}).\n{} asteroid(s), {} kinetic, {} captured, {} impact(s) so far. Tick to apply the burn — a failed burn can de-orbit the rock into the planet. Watch STATS asteroids=.",
        asteroid.index(),
        new_velocity.x,
        new_velocity.y,
        census.asteroids,
        census.kinetic,
        census.captured,
        census.impacts
    );
}

fn print_asteroids(world: &mut World) {
    use scale::layer2::asteroid_redirect::{asteroid_census, Planet, Position, Velocity};
    use scale::layer2::fleet::InOrbit;
    world.init_resource::<scale::layer2::asteroid_redirect::AsteroidRedirectState>();
    let census = asteroid_census(world);
    println!(
        "Asteroids: {} | kinetic weapons: {} | captured in stable orbit: {} | redirects applied: {} | impacts: {}",
        census.asteroids, census.kinetic, census.captured, census.redirects, census.impacts
    );
    let mut planets = world.query::<(Entity, &Planet, &Position)>();
    for (entity, planet, pos) in planets.iter(world) {
        println!(
            "  planet entity {} at ({:.0},{:.0}): health {:.0}",
            entity.index(),
            pos.x,
            pos.y,
            planet.health
        );
    }
    let mut rocks = world.query::<(Entity, &Position, &Velocity, Option<&InOrbit>)>();
    for (entity, pos, vel, orbit) in rocks.iter(world) {
        println!(
            "  asteroid entity {} at ({:.1},{:.1}) velocity ({:.1},{:.1}){}",
            entity.index(),
            pos.x,
            pos.y,
            vel.x,
            vel.y,
            if orbit.is_some() { " [in stable orbit]" } else { "" }
        );
    }
}

// Spec 402 Ideological Pressure: `pressure [ethic] [strength]` shows
// or sets the rival neighbor's cultural pressure, `homeethic [ethic]
// [strength]` shows or sets the colony's home ethic anchor. Drift is
// slow: home-aligned pops lose stubbornness each tick the rival
// out-pressures the anchor (Media Stations raise the anchor,
// CensorBroadcasts halves the rival). Watch STATS pressure=.
fn handle_pressure_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ideological_pressure::{
        ethic_label, parse_ethic, ColonyEthicAnchor, NeighborPressure,
    };
    world.init_resource::<ColonyEthicAnchor>();
    world.init_resource::<NeighborPressure>();
    if parts.len() > 1 {
        match parse_ethic(parts[1]) {
            Some(ethic) => {
                let strength: f32 = parts
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(50.0);
                let mut neighbor = world.resource_mut::<NeighborPressure>();
                neighbor.ethic = ethic;
                neighbor.strength = strength;
                println!(
                    "Rival neighbor pressure set: {} at strength {:.0}. Home-aligned pops will drift toward it while it out-pressures the anchor.",
                    ethic_label(ethic),
                    strength
                );
            }
            None => {
                println!(
                    "Unknown ethic '{}'. Options: pacifist, militarist, collectivist, individualist, freethinker, stateloyalist",
                    parts[1]
                );
                return;
            }
        }
    }
    print_pressure(world);
}

fn handle_homeethic_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::ideological_pressure::{
        ethic_label, parse_ethic, ColonyEthicAnchor, NeighborPressure,
    };
    world.init_resource::<ColonyEthicAnchor>();
    world.init_resource::<NeighborPressure>();
    if parts.len() > 1 {
        match parse_ethic(parts[1]) {
            Some(ethic) => {
                let strength: f32 = parts
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(10.0);
                let mut anchor = world.resource_mut::<ColonyEthicAnchor>();
                anchor.ethic = ethic;
                anchor.strength = strength;
                println!(
                    "Home ethic anchor set: {} at strength {:.0}.",
                    ethic_label(ethic),
                    strength
                );
            }
            None => {
                println!(
                    "Unknown ethic '{}'. Options: pacifist, militarist, collectivist, individualist, freethinker, stateloyalist",
                    parts[1]
                );
                return;
            }
        }
    }
    print_pressure(world);
}

fn print_pressure(world: &mut World) {
    use scale::layer1::social::ideological_pressure::{
        effective_home_strength, ethic_label, pressure_census, ColonyEthicAnchor,
        NeighborPressure,
    };
    world.init_resource::<ColonyEthicAnchor>();
    world.init_resource::<NeighborPressure>();
    let anchor = *world.resource::<ColonyEthicAnchor>();
    let neighbor = *world.resource::<NeighborPressure>();
    let census = pressure_census(world);
    // Media Stations raise the effective anchor (spec 402 §5).
    let stations = {
        let mut q = world.query::<&scale::layer1::building::Building>();
        q.iter(world)
            .filter(|b| {
                b.building_type == scale::layer1::building::BuildingType::MediaStation
            })
            .count()
    };
    println!(
        "Ideological pressure: home anchor {} (strength {:.0}, effective {:.0} with {} media station(s)) | rival {} (strength {:.0}) | pops {} | home-aligned {} | rival-aligned (dissenting) {}",
        ethic_label(anchor.ethic),
        anchor.strength,
        effective_home_strength(&anchor, stations),
        stations,
        ethic_label(neighbor.ethic),
        neighbor.strength,
        census.pops,
        census.home_aligned,
        census.rival_aligned
    );
}

// Spec 400 Lagrange Point Hubs: `lpoint [slot]` spawns an L-point,
// `hub` builds a hub station at a free L-point, `lpirate` forces a
// pirate base onto an empty L-point, `lpoints` inspects the layer.
fn handle_lpoint_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::lagrange::{lagrange_census, spawn_lagrange_point, LagrangeSlot};
    world.init_resource::<scale::layer2::lagrange::LagrangeState>();
    if let Some(raw) = parts.get(1) {
        if LagrangeSlot::parse(raw).is_none() {
            println!("Unknown slot '{raw}'. Use L1, L2, L3, L4 or L5.");
            return;
        }
    }
    let slot = parts
        .get(1)
        .and_then(|s| LagrangeSlot::parse(s))
        .unwrap_or(LagrangeSlot::L1);
    let entity = spawn_lagrange_point(world, slot);
    let census = lagrange_census(world);
    println!(
        "Spawned Lagrange point {} (entity {}). {} L-point(s) on the system map.\nBuild there with `hub` — stations at L-points pay zero station-keeping fuel upkeep, and empty points attract pirates. Watch STATS lagrange=.",
        slot.label(),
        entity.index(),
        census.points
    );
}

fn handle_hub_command(world: &mut World) {
    use scale::layer2::lagrange::{
        calculate_real_station_upkeep_system, calculate_station_upkeep_system, lagrange_census,
        spawn_hub_station, LagrangePoint, OrbitalStation, PirateBase, StationFuelUpkeep,
    };
    world.init_resource::<scale::layer2::lagrange::LagrangeState>();
    // First L-point with neither a hub station nor a pirate base.
    let occupied: Vec<Entity> = {
        let mut taken = Vec::new();
        let mut stations = world.query::<&OrbitalStation>();
        for station in stations.iter(world) {
            taken.push(station.parent_node);
        }
        let mut bases = world.query::<(&PirateBase, &scale::layer2::fleet::InOrbit)>();
        for (_, orbit) in bases.iter(world) {
            taken.push(orbit.parent);
        }
        taken
    };
    let target = {
        let mut points = world.query::<(Entity, &LagrangePoint)>();
        points
            .iter(world)
            .map(|(entity, _)| entity)
            .find(|entity| !occupied.contains(entity))
    };
    let Some(node) = target else {
        println!(
            "No free Lagrange point for a hub — spawn one with `lpoint [L1..L5]` (or clear the pirates squatting there)."
        );
        return;
    };
    let hub = spawn_hub_station(world, node);
    // Apply the upkeep rule now so the zero is visible immediately.
    let mut schedule = bevy_ecs::schedule::Schedule::default();
    schedule.add_systems((
        calculate_station_upkeep_system,
        calculate_real_station_upkeep_system,
    ));
    schedule.run(world);
    let (base, current) = world
        .get::<StationFuelUpkeep>(hub)
        .map_or((0, 0), |u| (u.base_cost, u.current_cost));
    let census = lagrange_census(world);
    println!(
        "Built a hub station at Lagrange point (entity {}): station-keeping fuel upkeep {current} (base {base}) — gravity-neutral anchorage is free.\nThe hub attracts double merchant traffic; empty L-points attract pirates instead. {} hub(s), {} pirate base(s). Watch STATS lagrange=.",
        node.index(),
        census.hubs,
        census.pirate_bases
    );
}

fn handle_lpirate_command(world: &mut World) {
    use scale::layer2::lagrange::{
        lagrange_census, spawn_pirate_base_at, LagrangePoint, LagrangeState, OrbitalStation,
        PirateBase,
    };
    world.init_resource::<LagrangeState>();
    let occupied: Vec<Entity> = {
        let mut taken = Vec::new();
        let mut stations = world.query::<&OrbitalStation>();
        for station in stations.iter(world) {
            taken.push(station.parent_node);
        }
        let mut bases = world.query::<(&PirateBase, &scale::layer2::fleet::InOrbit)>();
        for (_, orbit) in bases.iter(world) {
            taken.push(orbit.parent);
        }
        taken
    };
    let target = {
        let mut points = world.query::<(Entity, &LagrangePoint)>();
        points
            .iter(world)
            .map(|(entity, _)| entity)
            .find(|entity| !occupied.contains(entity))
    };
    let Some(node) = target else {
        println!("No empty Lagrange point for pirates to take — every point is held or already infested.");
        return;
    };
    let base = spawn_pirate_base_at(world, node);
    world.resource_mut::<LagrangeState>().pirate_bases_spawned += 1;
    let census = lagrange_census(world);
    println!(
        "Pirates have taken root at the empty Lagrange point (base entity {}, strength {}). {} pirate base(s) now nest in the shallows.\nNeglected L-points become sieges later — hold them with `hub` first next time. Watch STATS lagrange=.",
        base.index(),
        scale::layer2::lagrange::PIRATE_BASE_STRENGTH,
        census.pirate_bases
    );
}

/// Spec 421: `emissary` summons a pirate emissary (a Pending contract
/// on a real pirate fleet). `privateer` prints the panel;
/// `privateer hire|pay|refuse|autopay` drive the contract.
fn handle_emissary_command(world: &mut World) {
    use scale::layer2::privateers::{privateer_census, spawn_emissary};
    let census = privateer_census(world);
    if census.pending + census.active > 0 {
        println!("An emissary is already here — see `privateer` for the contract state.");
        return;
    }
    let fleet = spawn_emissary(world);
    println!(
        "A pirate emissary has arrived under a flag of parley (fleet entity {}). The offer: privateer protection for tribute that scales with colony wealth. `privateer hire` signs; walking away costs nothing — yet. Watch STATS privateers=.",
        fleet.index()
    );
}

fn handle_privateer_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::privateers::{
        hire_privateers, pay_tribute_now, refuse_tribute, PrivateerState,
    };
    if world.get_resource::<PrivateerState>().is_none() {
        world.insert_resource(PrivateerState::new());
    }
    match parts.get(1).copied() {
        Some("hire") => {
            if hire_privateers(world) {
                println!("The privateer contract is signed. Protection is live; tribute falls due every 500 ticks and scales with colony wealth. Watch STATS privateers=.");
            } else {
                println!("No signing happened — a contract is already Active, or only a breached fleet remains. See `privateer`.");
            }
        }
        Some("pay") => {
            if pay_tribute_now(world) {
                println!("Tribute paid. The privateers stay bought — until the next, larger demand.");
            } else {
                println!("Nothing was paid — either no demand is outstanding, or the treasury cannot cover it. See `privateer`.");
            }
        }
        Some("refuse") => {
            if refuse_tribute(world) {
                println!("Tribute refused. The contract is breached and the fleet is coming for the capital — the raid resolves through the ordinary raid pipeline.");
            } else {
                println!("No live contract to refuse. See `privateer`.");
            }
        }
        Some("autopay") => {
            let target = match parts.get(2).copied() {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            };
            let mut state = world.resource_mut::<PrivateerState>();
            state.auto_pay = target.unwrap_or(!state.auto_pay);
            println!(
                "Privateer standing order: auto-pay {}. {}",
                if state.auto_pay { "ON" } else { "OFF" },
                if state.auto_pay {
                    "Demands settle automatically when the treasury can afford them."
                } else {
                    "Every demand waits for an explicit `privateer pay` — miss the grace window and they breach."
                }
            );
        }
        _ => print_privateer_report(world),
    }
}

fn print_privateer_report(world: &mut World) {
    use scale::layer2::privateers::{
        colony_wealth, privateer_census, tribute_demand_for, PrivateerState,
        PRIVATEER_FACTION_ID,
    };
    if world.get_resource::<PrivateerState>().is_none() {
        world.insert_resource(PrivateerState::new());
    }
    let census = privateer_census(world);
    let state = world.resource::<PrivateerState>();
    let (credits, wealth) = world
        .get_resource::<scale::layer1::resources::ColonyResources>()
        .map_or((0.0, 0.0), |r| (r.credits, colony_wealth(r)));
    let relations = world
        .get_resource::<
            scale::layer3::diplomacy::system_sovereignty::FactionRelations,
        >()
        .and_then(|r| r.scores.get(&PRIVATEER_FACTION_ID).copied());
    println!(
        "Privateers: {} pending / {} active / {} breached | protection {} | auto-pay {}",
        census.pending,
        census.active,
        census.breached,
        if state.protection_active { "LIVE" } else { "off" },
        if state.auto_pay { "on" } else { "off" },
    );
    println!(
        "Treasury: {:.0} credits | colony wealth {:.0} | next demand at current wealth {:.0} credits | outstanding {:.0}",
        credits,
        wealth,
        tribute_demand_for(wealth),
        census.outstanding,
    );
    println!(
        "Ledger: tribute paid {:.0} ({} payments) | breaches {} | raids repelled {} | convoys escorted {} (+{:.0} credits) | pirate relations {}",
        state.total_tribute_paid,
        state.payments,
        state.breaches,
        state.raids_repelled,
        state.convoys_escorted,
        state.escort_income,
        relations.map_or("unknown".to_string(), |s| s.to_string()),
    );
    if census.pending > 0 {
        println!("An emissary waits. `privateer hire` signs the contract.");
    } else if census.active == 0 && census.breached == 0 {
        println!("No emissary yet. `emissary` summons one under a flag of parley.");
    }
}

fn print_lpoints(world: &mut World) {
    use scale::layer2::lagrange::{
        lagrange_census, HubTraffic, LagrangePoint, OrbitalStation, PirateBase, StationFuelUpkeep,
    };
    world.init_resource::<scale::layer2::lagrange::LagrangeState>();
    let census = lagrange_census(world);
    println!(
        "Lagrange points: {} | hub stations: {} | pirate bases: {} | merchant visits at hubs: {}",
        census.points, census.hubs, census.pirate_bases, census.merchant_visits
    );
    {
        let mut points = world.query::<(Entity, &LagrangePoint)>();
        for (entity, point) in points.iter(world) {
            println!("  point {} (entity {})", point.slot.label(), entity.index());
        }
    }
    {
        let mut hubs = world
            .query::<(Entity, &OrbitalStation, &StationFuelUpkeep, &HubTraffic)>();
        for (entity, station, upkeep, traffic) in hubs.iter(world) {
            println!(
                "  hub entity {} at node {} — upkeep {}/{} fuel, {} merchant visit(s)",
                entity.index(),
                station.parent_node.index(),
                upkeep.current_cost,
                upkeep.base_cost,
                traffic.merchant_visits
            );
        }
    }
    {
        let mut bases = world.query::<(Entity, &PirateBase, &scale::layer2::fleet::InOrbit)>();
        for (entity, base, orbit) in bases.iter(world) {
            println!(
                "  pirate base entity {} at node {} — strength {}",
                entity.index(),
                orbit.parent.index(),
                base.strength
            );
        }
    }
    if census.points == 0 {
        println!("No L-points yet — spawn one with `lpoint [L1..L5]`, hold it with `hub`, or abandon it and wait for pirates (first roots after tick 5000).");
    }
}

// Spec 403 Dysonian Swarms: `swarm [n]` launches n collectors into
// close stellar orbit (default batch), `swarms` inspects the layer.
/// Debug: place a Spec 404 thermal emitter (heater/cooler).
///
/// `heater [x] [y] [output]` — output defaults to +10 (negative cools);
/// coordinates default to the first living pop's tile.
fn handle_heater_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::temperature::spawn_thermal_emitter;

    let (mut x, mut y) = (40, 25);
    if let (Some(px), Some(py)) = (parts.get(1), parts.get(2)) {
        if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
            x = px;
            y = py;
        }
    } else {
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = q.iter(world).next() {
            x = pos.x;
            y = pos.y;
        }
    }
    let output: f32 = parts
        .get(3)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(10.0);
    let entity = spawn_thermal_emitter(world, x, y, output);
    let temp = world
        .get_resource::<scale::layer1::temperature::TemperatureGrid>()
        .map_or(f32::NAN, |g| g.get_safe(x, y));
    println!(
        "Thermal emitter #{} placed at ({x}, {y}) with output {output:+.1}/tick (tile now {temp:.1}C). It feeds the real TemperatureGrid through update_temperature_system — watch `thermals` and STATS thermal=.",
        entity.index()
    );
}

/// Debug: place a Spec 404 thermal insulator.
///
/// `insulate [x] [y] [value]` — value defaults to 0.9 (blocks 90%).
fn handle_insulate_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::temperature::spawn_thermal_insulator;

    let (mut x, mut y) = (40, 25);
    if let (Some(px), Some(py)) = (parts.get(1), parts.get(2)) {
        if let (Ok(px), Ok(py)) = (px.parse::<i32>(), py.parse::<i32>()) {
            x = px;
            y = py;
        }
    } else {
        let mut q = world.query_filtered::<&GridPosition, With<Pop>>();
        if let Some(pos) = q.iter(world).next() {
            x = pos.x;
            y = pos.y;
        }
    }
    let value: f32 = parts
        .get(3)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.9)
        .clamp(0.0, 1.0);
    let entity = spawn_thermal_insulator(world, x, y, value);
    println!(
        "Thermal insulator #{} placed at ({x}, {y}) blocking {:.0}% of heat transfer. Diffusion through this tile slows by that fraction — compare its temperature against an open neighbor with `thermals`.",
        entity.index(),
        value * 100.0
    );
}

/// Debug: install a Spec 405 cybernetic implant on the first pop.
///
/// `implant [motor|neural|armor]` — default motor. Installation goes
/// through `install_implant`, which registers a real Prosthetic entity
/// in the pop's Augmentations (the work/affinity seams), records the
/// loadout, and fits a full maintenance battery.
fn handle_implant_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::cybernetics::{cybernetic_census, install_implant, ImplantType};

    let kind = parts
        .get(1)
        .and_then(|s| ImplantType::parse(s))
        .unwrap_or(ImplantType::MotorServo);
    let pop = {
        let mut q = world.query_filtered::<Entity, With<Pop>>();
        q.iter(world).next()
    };
    let Some(pop) = pop else {
        println!("No pops to augment.");
        return;
    };
    if install_implant(world, pop, kind) {
        let census = cybernetic_census(world);
        println!(
            "Installed {} on pop #{}. Colony now: {} augmented pop(s), {} implant(s). Watch STATS cyber= — batteries drain 0.1/implant/tick; `recharge` tops them up.",
            kind.name(),
            pop.index(),
            census.augmented,
            census.implants
        );
    } else {
        println!("Install failed: pop #{} not found.", pop.index());
    }
}

/// Debug: recharge the first augmented pop's implant battery (Spec 405).
///
/// `recharge [amount]` — default restores the battery to full.
fn handle_recharge_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::cybernetics::{recharge_implants, CyberneticImplants, CyberneticMaintenance};

    let target = {
        let mut q = world.query_filtered::<Entity, With<CyberneticImplants>>();
        q.iter(world).next()
    };
    let Some(pop) = target else {
        println!("No augmented pops to recharge.");
        return;
    };
    let amount = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(f32::MAX);
    if recharge_implants(world, pop, amount) {
        let maint = world.get::<CyberneticMaintenance>(pop).unwrap();
        println!(
            "Recharged pop #{}: battery {:.1}/{:.1}.",
            pop.index(),
            maint.current_charge,
            maint.max_charge
        );
    } else {
        println!("Pop #{} has no implant battery.", pop.index());
    }
}

/// Show the Spec 405 cybernetic augmentation panel.
fn print_cyber(world: &mut World) {
    use scale::layer1::cybernetics::{
        cybernetic_census, CyberneticImplants, CyberneticMaintenance, CyberneticModifiers,
    };

    let census = cybernetic_census(world);
    println!(
        "Cybernetic augmentation: {} augmented pop(s), {} implant(s), {} dead batter(ies), avg charge {:.0}%",
        census.augmented,
        census.implants,
        census.dead_batteries,
        census.avg_charge_fraction * 100.0
    );
    let mut rows: Vec<String> = Vec::new();
    let mut q = world.query::<(
        Entity,
        &CyberneticImplants,
        Option<&CyberneticMaintenance>,
        Option<&CyberneticModifiers>,
    )>();
    for (entity, loadout, maint, mods) in q.iter(world) {
        if loadout.implants.is_empty() {
            continue;
        }
        let names: Vec<&str> = loadout.implants.iter().map(|i| i.name()).collect();
        let charge = maint.map_or("no battery".to_string(), |m| {
            format!("{:.1}/{:.1}", m.current_charge, m.max_charge)
        });
        let derived = mods.map_or("not synced yet".to_string(), |m| {
            format!(
                "work +{:.1}, social -{:.1}, armor {:.2}{}",
                m.work_bonus,
                m.social_penalty,
                m.armor,
                if m.theseus_active { ", SHIP OF THESEUS" } else { "" }
            )
        });
        rows.push(format!(
            "  pop #{}: [{}] battery {} | {}",
            entity.index(),
            names.join(", "),
            charge,
            derived
        ));
    }
    for row in rows {
        println!("{row}");
    }
    if census.augmented == 0 {
        println!("  (none — `implant motor|neural|armor` fits the first pop)");
    }
}

/// List Spec 404 emitters/insulators with live tile temperatures.
fn print_thermals(world: &mut World) {
    use scale::layer1::temperature::{
        thermal_census, ThermalEmitter, ThermalInsulator,
    };

    let census = thermal_census(world);
    println!(
        "Thermal layer: {} emitter(s), {} insulator(s) | grid avg {:.1}C, max {:.1}C",
        census.emitters, census.insulators, census.avg_temp, census.max_temp
    );
    let grid_temps: Vec<(i32, i32, f32, String)> = {
        let mut rows = Vec::new();
        let mut q = world.query::<(&GridPosition, &ThermalEmitter)>();
        for (pos, e) in q.iter(world) {
            rows.push((pos.x, pos.y, e.heat_output, "emitter".to_string()));
        }
        let mut q2 = world.query::<(&GridPosition, &ThermalInsulator)>();
        for (pos, i) in q2.iter(world) {
            rows.push((pos.x, pos.y, i.insulation_value, "insulator".to_string()));
        }
        rows
    };
    for (x, y, value, kind) in &grid_temps {
        let temp = world
            .get_resource::<scale::layer1::temperature::TemperatureGrid>()
            .map_or(f32::NAN, |g| g.get_safe(*x, *y));
        if kind == "emitter" {
            println!("  emitter at ({x}, {y}) — output {value:+.1}/tick, tile {temp:.1}C");
        } else {
            let hottest_neighbor = world
                .get_resource::<scale::layer1::temperature::TemperatureGrid>()
                .map_or(f32::NAN, |g| {
                    [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .map(|(dx, dy)| g.get_safe(x + dx, y + dy))
                        .fold(f32::MIN, f32::max)
                });
            println!("  insulator at ({x}, {y}) — blocks {:.0}%, tile {temp:.1}C (hottest neighbor {hottest_neighbor:.1}C)", value * 100.0);
        }
    }
    if grid_temps.is_empty() {
        println!("No thermal devices placed. Use `heater [x] [y] [output]` or `insulate [x] [y] [value]`.");
    }
}

fn handle_swarm_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::dysonian::{
        dysonian_census, launch_collectors, DysonianState, DEFAULT_LAUNCH_BATCH,
    };
    world.init_resource::<DysonianState>();
    let count: u32 = parts
        .get(1)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(DEFAULT_LAUNCH_BATCH);
    if count == 0 {
        println!("Launch count must be at least 1 — try `swarm 50`.");
        return;
    }
    let star = launch_collectors(world, count);
    // Refresh the ledger + shadow now so the effect is visible at once.
    let mut schedule = bevy_ecs::schedule::Schedule::default();
    schedule.add_systems((
        scale::layer2::dysonian::calculate_swarm_power_system,
        scale::layer2::dysonian::apply_swarm_shadow_system,
    ));
    schedule.run(world);
    let census = dysonian_census(world);
    println!(
        "Launched {count} solar collector(s) into close stellar orbit (star entity {}). Swarm: {} collector(s) generating {:.0} power — shadow {:.2}, insolation {:.2}.\nEvery collector feeds the global energy ledger, and every hundred collectors dim the sun by a tenth: at 1000 the shadow caps at 0.90 and the colony slides toward an artificial ice age. Watch STATS dyson=.",
        star.index(),
        census.collectors,
        census.power,
        census.shadow,
        census.insolation
    );
}

fn print_swarms(world: &mut World) {
    use scale::layer2::dysonian::{dysonian_census, DysonianState, DysonianSwarm, Star};
    world.init_resource::<DysonianState>();
    let census = dysonian_census(world);
    let state = world.resource::<DysonianState>();
    println!(
        "Collector swarms: {} star(s) | collectors: {} | global power: {:.0} | shadow: {:.2} | insolation: {:.2} | flare losses: {}",
        census.stars, census.collectors, census.power, census.shadow, census.insolation,
        census.flare_losses
    );
    let _ = state;
    let mut q = world.query::<(Entity, &Star, &DysonianSwarm)>();
    for (entity, star, swarm) in q.iter(world) {
        println!(
            "  star entity {} — luminosity {:.0}, {} collector(s) active",
            entity.index(),
            star.luminosity,
            swarm.collectors_active
        );
    }
    if census.stars == 0 {
        println!("No swarm yet — launch collectors with `swarm [n]` (default 50). Power rises 10 per collector; sunlight falls toward the 0.90 shadow cap at 1000 collectors.");
    }
}


// Spec 464 Albedo Mining: `ice_ring [mass]` gives the colony planet a
// pristine ice ring (default 1000 mass); `mine_ring [amount]` mines it
// (default 100), paying water into the real stockpile and warming the
// planet as the albedo falls; `albedo` inspects the layer.
fn handle_ice_ring_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::albedo_mining::{albedo_census, ensure_ice_ring, DEFAULT_ICE_RING_MASS};
    let mass: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_ICE_RING_MASS);
    if mass <= 0.0 {
        println!("Ice ring mass must be positive - try `ice_ring 1000`.");
        return;
    }
    let planet = ensure_ice_ring(world, mass);
    let census = albedo_census(world);
    println!(
        "The colony planet (entity {}) now wears an ice ring: {:.0}/{:.0} mass, albedo {:.2} - mining it pays water and steals the planetary shade (+{:.1}C warming so far). Watch STATS albedo=.",
        planet.index(), census.current_mass, census.total_mass, census.albedo, census.temp_offset
    );
}

fn handle_mine_ring_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::albedo_mining::{albedo_census, mine_colony_ice_ring};
    let amount: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(100.0);
    if amount <= 0.0 {
        println!("Mining amount must be positive - try `mine_ring 100`.");
        return;
    }
    world.init_resource::<scale::layer1::resources::ColonyResources>();
    let water_before = world.resource::<scale::layer1::resources::ColonyResources>().water;
    let mined = mine_colony_ice_ring(world, amount);
    let water_after = world.resource::<scale::layer1::resources::ColonyResources>().water;
    let census = albedo_census(world);
    if mined <= 0.0 {
        println!("The ice ring is stripped bare - nothing left to mine. Albedo {:.2}, planet +{:.1}C for the loss.", census.albedo, census.temp_offset);
        return;
    }
    println!(
        "Mined {:.0} mass from the ice ring ({:.0}/{:.0} left): albedo now {:.2}, global temperature +{:.1}C, water {:.1} -> {:.1} (stockpile).",
        mined, census.current_mass, census.total_mass, census.albedo, census.temp_offset, water_before, water_after
    );
}

fn print_albedo(world: &mut World) {
    let census = scale::layer2::albedo_mining::albedo_census(world);
    if !census.has_ring && census.rings == 0 {
        println!("No ice ring yet - give the colony planet one with `ice_ring [mass]` (default 1000), then `mine_ring [amount]` to trade shade for water.");
        return;
    }
    println!(
        "Albedo mining: {} ice-ringed planet(s) | colony ring: {} | albedo: {:.2} | mass: {:.0}/{:.0} | warming: +{:.1}C | water yielded: {:.1}",
        census.rings, census.has_ring, census.albedo, census.current_mass, census.total_mass, census.temp_offset, census.water_yielded
    );
}

// Spec 407 Planetary Rings: `ring [density]` gives the colony planet
// a debris ring (default density 0.8); `rings` inspects the layer.
// Fleets stationed in the annulus take density x 2.0 attrition per
// tick; mining the ringed planet yields rare ring dust on top of the
// normal yield; the ring shadows a band of the colony map.
fn handle_ring_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::planetary_rings::{
        ensure_colony_ring, planetary_ring_census, PlanetaryRing, PlanetaryRingState,
    };
    let density: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.8);
    if density <= 0.0 {
        println!("Ring density must be positive — try `ring 0.8`.");
        return;
    }
    let planet = ensure_colony_ring(world, density);
    // Refresh the shadow ledger now so the effect is visible at once.
    world.init_resource::<PlanetaryRingState>();
    let mut schedule = bevy_ecs::schedule::Schedule::default();
    schedule.add_systems(scale::layer2::planetary_rings::update_ring_shadow_state_system);
    schedule.run(world);
    let ring = world.get::<PlanetaryRing>(planet).copied();
    let census = planetary_ring_census(world);
    match ring {
        Some(ring) => println!(
            "The colony planet (entity {}) now wears a debris ring: annulus {:.1}..{:.1}, density {:.2} — fleets inside take {:.1} attrition/tick, mining yields rare ring dust, and a shadow band (factor {:.2}, {:.1}C colder) crosses the colony map. Rings in system: {}. Watch STATS rings=.",
            planet.index(),
            ring.radius_min,
            ring.radius_max,
            ring.density,
            ring.attrition_per_tick(),
            census.shadow,
            census.band_drop,
            census.rings
        ),
        None => println!("Ring command failed: no planet entity could be ringed."),
    }
}

fn print_rings(world: &mut World) {
    use scale::layer2::planetary_rings::{planetary_ring_census, PlanetaryRing};
    let census = planetary_ring_census(world);
    println!(
        "Planetary rings: {} ringed planet(s) | densest: {:.2} | colony ring: {} | Layer 1 shadow: {:.2} | band drop: {:.1}C",
        census.rings, census.max_density, census.colony_ring, census.shadow, census.band_drop
    );
    // Item 206: the shadow band drifts with the year — show the
    // current phase / tilt / centre and, when a temperature grid is
    // present, the actual band rows for this map.
    let band_rows = world
        .get_resource::<scale::layer1::temperature::TemperatureGrid>()
        .map(|grid| {
            let state = world.get_resource::<scale::layer2::planetary_rings::PlanetaryRingState>();
            let band = state.map_or_else(
                || scale::layer2::planetary_rings::ring_shadow_band(grid.height),
                |s| s.band_for_height(grid.height),
            );
            format!("rows {}..{} of {}", band.start, band.end, grid.height)
        })
        .unwrap_or_else(|| "rows n/a (no temperature grid)".to_string());
    println!(
        "  shadow band drift: year phase {:.2} | tilt {:+.2} | band centre {:.2} | band {}",
        census.year_phase, census.band_tilt, census.band_centre, band_rows
    );
    let mut q = world.query::<(Entity, &PlanetaryRing)>();
    for (entity, ring) in q.iter(world) {
        println!(
            "  planet entity {} — annulus {:.1}..{:.1}, density {:.2}, attrition {:.1}/tick",
            entity.index(),
            ring.radius_min,
            ring.radius_max,
            ring.density,
            ring.attrition_per_tick()
        );
    }
    if census.rings == 0 {
        println!("No rings yet — give the colony planet one with `ring [density]` (default 0.8).");
    }
}

/// Spec 406: designate or lift a quarantine zone (headless-first).
/// `quarantine <x> <y> [w] [h]` seals a rectangle (default 3x3);
/// `quarantine lift <x> <y> [w] [h]` clears it. Lockdown, the stress
/// spike, and breach tagging run in the simulation schedule.
fn handle_quarantine_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::quarantine::{designate_quarantine, lift_quarantine, quarantine_census};
    let (lift, args): (bool, &[&str]) = if parts.get(1) == Some(&"lift") {
        (true, &parts[2..])
    } else {
        (false, &parts[1..])
    };
    if args.len() < 2 {
        println!("Usage: quarantine [lift] <x> <y> [w] [h]");
        return;
    }
    let parse = |i: usize, d: i32| args.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(d);
    let (x, y) = (parse(0, 0), parse(1, 0));
    let (w, h) = (parse(2, 3), parse(3, 3));
    let changed = {
        let Some(mut zg) = world.get_resource_mut::<scale::layer1::zone::ZoneGrid>() else {
            println!("No zone grid in this world.");
            return;
        };
        if lift {
            lift_quarantine(&mut zg, x, y, w, h)
        } else {
            designate_quarantine(&mut zg, x, y, w, h)
        }
    };
    let c = quarantine_census(world);
    if lift {
        println!(
            "Lifted quarantine over {} tile(s) at ({},{}); sealed doors restore on the next tick. Colony now: {} quarantined tile(s), {} sealed door(s), {} breach(es).",
            changed, x, y, c.tiles, c.locked, c.breaches
        );
    } else {
        println!(
            "Sealed {} tile(s) at ({},{}) as quarantine; doors inside lock and the stress spike fires on the next tick. Colony now: {} quarantined tile(s).",
            changed, x, y, c.tiles
        );
    }
}


/// Spec 473: redline (dezone) a rectangle (headless-first).
/// `redline <x> <y> [w] [h]` severs grid upkeep there and makes its
/// residents Stateless on the next tick.
fn handle_redline_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::administration::bureaucratic_redlining::{
        redline_rect, redlining_census, REDLINE_NOTICE,
    };
    let args = &parts[1..];
    if args.len() < 2 {
        println!("Usage: redline <x> <y> [w] [h]");
        return;
    }
    let parse = |i: usize, d: i32| args.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(d);
    let (x, y) = (parse(0, 0), parse(1, 0));
    let (w, h) = (parse(2, 3), parse(3, 3));
    let changed = {
        let Some(mut zg) = world.get_resource_mut::<scale::layer1::zone::ZoneGrid>() else {
            println!("No zone grid in this world.");
            return;
        };
        redline_rect(&mut zg, x, y, w, h)
    };
    let (tiles, stateless) = redlining_census(world);
    println!(
        "Redlined {changed} tile(s) at ({x},{y}) {w}x{h}. {REDLINE_NOTICE} Colony now: {tiles} dezoned tile(s), {stateless} Stateless pop(s)."
    );
}

/// Spec 473: show the redlining panel.
fn print_redlined(world: &mut World) {
    use scale::layer1::administration::bureaucratic_redlining::{
        redlining_census, stateless_spread_chance,
    };
    let (tiles, stateless) = redlining_census(world);
    let chance = world
        .get_resource::<scale::layer1::edicts::ColonyPolicies>()
        .map(|p| stateless_spread_chance(Some(p)))
        .unwrap_or_else(|| stateless_spread_chance(None));
    println!(
        "STATS redlined={tiles} stateless={stateless} spread_chance={chance:.3} (dezoned tiles / Stateless pops / per-tile spread probability)."
    );
    println!("Dezone more with `redline <x> <y> [w] [h]`. Stateless pops draw no wages and pay no taxes; the area creeps into adjacent zoned tiles.");
}

/// Spec 406: show the quarantine panel.
/// Spec 408: tourism policy / debug spawn (headless-first).
/// `tourism` shows the panel; `tourism deny|feed` sets the food policy;
/// `tourism spawn [n]` queues n tourists to land next tick.
fn handle_tourism_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::tourism::{TourismPolicy, TourismState};
    match parts.get(1).copied() {
        Some("deny") => {
            if let Some(mut s) = world.get_resource_mut::<TourismState>() {
                s.policy = TourismPolicy::DenyVisitors;
            }
            println!("Tourism policy: visitors will be DENIED food. Expect early departures and a reputation hit.");
        }
        Some("feed") => {
            if let Some(mut s) = world.get_resource_mut::<TourismState>() {
                s.policy = TourismPolicy::FeedVisitors;
            }
            println!("Tourism policy: visitors will be FED from the shared stockpile.");
        }
        Some("spawn") => {
            let n: u32 = parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(3);
            if let Some(mut s) = world.get_resource_mut::<TourismState>() {
                s.pending_tourists += n;
            }
            println!("Queued {n} tourist(s) to land.");
        }
        _ => print_tourists(world),
    }
}

/// Spec 408: show the tourism panel.
fn print_tourists(world: &mut World) {
    use scale::layer1::tourism::{tourism_census, TourismPolicy, TourismState};
    let c = tourism_census(world);
    let (policy, boom, arrived, departed, denied) = world
        .get_resource::<TourismState>()
        .map_or(("feed", false, 0, 0, 0), |s| {
            (
                if s.policy == TourismPolicy::DenyVisitors { "deny" } else { "feed" },
                s.boom_active,
                s.total_arrived,
                s.total_departed,
                s.denied_meals,
            )
        });
    println!(
        "TOURISTS present={} pending={} reputation={:.2} boom={} policy={} credits_earned={:.0} arrived={} departed={} departed_early={} denied_meals={} disease_imports={}",
        c.present, c.pending, c.reputation, boom, policy, c.credits_earned, arrived, departed,
        c.departed_early, denied, c.disease_imports
    );
}

/// Spec 409: spawn a crashed ship (headless-first).
/// `crash <x> <y> [cruiser|freighter]` queues the crash for the
/// shipbreaking spawn system, which runs next tick.
fn handle_crash_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer1::shipbreaking::{ShipType, SpawnCrashedShipEvent};
    let x: i32 = parts.get(1).and_then(|v| v.parse().ok()).unwrap_or(20);
    let y: i32 = parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(20);
    let ship_type = match parts.get(3).copied() {
        Some("freighter") => ShipType::Freighter,
        _ => ShipType::Cruiser,
    };
    if let Some(mut events) =
        world.get_resource_mut::<bevy_ecs::event::Events<SpawnCrashedShipEvent>>()
    {
        events.send(SpawnCrashedShipEvent {
            location: GridPosition { x, y },
            ship_type,
        });
        println!(
            "Queued a crashed {} at ({}, {}). It lands next tick.",
            ship_type.name(),
            x,
            y
        );
    } else {
        println!("Shipbreaking events are not initialized in this world.");
    }
}

/// Spec 409: mine one hull tile with a synthetic qualified breaker.
/// `shipbreak <x> <y>` sends ten qualified MineEvents at the tile
/// (a full break at HULL_MINE_DAMAGE per hit); the real gate is the
/// tool tier — see `hull` for the standing census.
fn handle_shipbreak_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::map::GridPosition;
    use scale::layer1::shipbreaking::{MineEvent, Miner};
    let x: i32 = parts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
    let y: i32 = parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(0);
    let target = {
        let mut q = world.query::<(
            bevy_ecs::entity::Entity,
            &GridPosition,
            &scale::layer1::shipbreaking::HullTile,
        )>();
        q.iter(world)
            .find(|(_, p, _)| p.x == x && p.y == y)
            .map(|(e, _, _)| e)
    };
    let Some(target) = target else {
        println!("No hull tile at ({}, {}).", x, y);
        return;
    };
    let breaker = world.spawn(Miner { tool_tier: 3 }).id();
    if let Some(mut events) = world.get_resource_mut::<bevy_ecs::event::Events<MineEvent>>() {
        for _ in 0..10 {
            events.send(MineEvent {
                miner: breaker,
                target,
            });
        }
        println!(
            "Shipbreaking crew set to work on the hull at ({}, {}). Yields land next tick.",
            x, y
        );
    }
    // The breaker entity must stay alive until mine_system consumes
    // the events next tick, so it is deliberately left in the world
    // (a one-entity debug crew per `shipbreak` command).
}

/// Spec 409: show the shipbreaking panel.
fn print_shipbreaking(world: &mut World) {
    use scale::layer1::shipbreaking::hull_census;
    let c = hull_census(world);
    println!(
        "HULL tiles={} health={} — mine with a tier-3 breaker (pickaxe + Mining level 2+), build inside the ring, or keep it as shelter. Commands: `crash <x> <y> [cruiser|freighter]`, `shipbreak <x> <y>`.",
        c.tiles, c.health
    );
}

fn print_quarantines(world: &mut World) {
    use scale::layer1::quarantine::quarantine_census;
    let c = quarantine_census(world);
    println!(
        "Quarantine: {} tile(s) sealed, {} door(s) locked down, {} designation(s), {} breach(es). Designate with `quarantine <x> <y> [w] [h]`, lift with `quarantine lift <x> <y> [w] [h]`.",
        c.tiles, c.locked, c.designations, c.breaches
    );
}

/// Spec 410: inspector visit control (headless-first).
/// `inspector` shows the panel; `inspector spawn [inspector|ambassador|auditor]
/// [open|restricted]` queues a dignitary landing next tick;
/// `inspector depart` / `inspector report` files the exit report now.
fn handle_inspector_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::inspector::{
        InspectorTitle, SpawnInspectorEvent, TourAccess, INSPECTOR_FACTION_ID,
    };
    match parts.get(1).copied() {
        Some("spawn") => {
            let title = parts
                .get(2)
                .and_then(|w| InspectorTitle::parse(w))
                .unwrap_or_default();
            let access = match parts.get(3).copied() {
                Some("restricted") => TourAccess::Restricted,
                _ => TourAccess::Open,
            };
            if let Some(mut events) =
                world.get_resource_mut::<bevy_ecs::event::Events<SpawnInspectorEvent>>()
            {
                events.send(SpawnInspectorEvent {
                    faction_id: INSPECTOR_FACTION_ID,
                    title,
                    access,
                });
                println!(
                    "A visiting {} has been dispatched ({} tour). They land next tick.",
                    title.name(),
                    if access == TourAccess::Restricted {
                        "restricted"
                    } else {
                        "open"
                    }
                );
            } else {
                println!("Inspector events are not initialized in this world.");
            }
        }
        Some("depart") | Some("report") => file_inspector_report(world),
        _ => print_inspector(world),
    }
}

/// Spec 410: force the present dignitary to depart and file the report.
fn file_inspector_report(world: &mut World) {
    use scale::layer1::inspector::{Inspector, InspectorDepartEvent};
    let target = {
        let mut q = world.query::<(bevy_ecs::entity::Entity, &Inspector)>();
        q.iter(world).next().map(|(e, _)| e)
    };
    let Some(entity) = target else {
        println!("No dignitary is currently visiting.");
        return;
    };
    if let Some(mut events) =
        world.get_resource_mut::<bevy_ecs::event::Events<InspectorDepartEvent>>()
    {
        events.send(InspectorDepartEvent { entity });
        println!("The dignitary will file their exit report next tick. See `inspector` for the outcome.");
    } else {
        println!("Inspector events are not initialized in this world.");
    }
}

/// Spec 410: show the inspector panel (also the `inspect` command).
fn print_inspector(world: &mut World) {
    use scale::layer1::inspector::{inspector_census, InspectionState, Inspector};
    let c = inspector_census(world);
    let detail = {
        let mut q = world.query::<&Inspector>();
        q.iter(world).next().map(|ins| {
            format!(
                " stops={}/{} report_so_far=[{}]",
                ins.tour_index,
                ins.tour_targets.len(),
                ins.report.summary()
            )
        })
    };
    let last = world
        .get_resource::<InspectionState>()
        .map_or(String::new(), |s| {
            if s.reports_filed > 0 {
                format!(
                    " last_report=[{}] last_mood={:.0} last_delta={:+} funding_granted={:.0}",
                    s.last_report,
                    s.last_mood.unwrap_or(0.0),
                    s.last_delta,
                    s.funding_granted
                )
            } else {
                String::new()
            }
        });
    match (c.title, c.mood) {
        (Some(title), Some(mood)) => println!(
            "INSPECTOR present=1 title={} mood={:.0} verdict_if_departed={} reports={} glowing={} damning={}{}{}",
            title.name(),
            mood,
            scale::layer1::inspector::verdict_for_mood(mood).name(),
            c.reports,
            c.glowing,
            c.damning,
            detail.unwrap_or_default(),
            last
        ),
        _ => println!(
            "INSPECTOR present=0 reports={} glowing={} damning={}{}",
            c.reports, c.glowing, c.damning, last
        ),
    }
}

/// Spec 414: `archive` builds an Archive near the colony center (the
/// debug command stands in for a colony that can afford one: it tops up
/// metal/stone like `tether` does). Run `upload`, then `gameover`, and
/// the black box seals — watch STATS blackbox= / `blackbox`.
fn handle_archive_command(world: &mut World, _parts: &[&str]) {
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.metal = resources.metal.max(500.0);
        resources.stone = resources.stone.max(200.0);
    }
    let mut placed = 0usize;
    'scan: for y in 18..=30 {
        for x in 28..=52 {
            if placed >= 1 {
                break 'scan;
            }
            if try_place_building(world, x, y, BuildingType::Archive) {
                placed += 1;
            }
        }
    }
    print_dashboard_panel(
        "THE BLACK BOX",
        &format!(
            "Built {placed}/1 Archive near the colony center.\nIts upload accrues over {} ticks (or run `upload` to finish it now). Once uploaded, a colony collapse seals the colony's tech + lore into the black box.",
            scale::meta::archive::UPLOAD_TICKS
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 414: `upload` completes every standing Archive's upload at once
/// (debug stand-in for the crew's upload work).
fn handle_upload_command(world: &mut World, _parts: &[&str]) {
    use scale::meta::archive::{Archive, UploadProgress};
    let mut done = 0usize;
    let mut query = world.query::<(&mut Archive, &mut UploadProgress)>();
    for (mut archive, mut progress) in query.iter_mut(world) {
        if !archive.data_uploaded {
            progress.progress_ticks = scale::meta::archive::UPLOAD_TICKS;
            archive.data_uploaded = true;
            done += 1;
        }
    }
    let total = world.query::<&Archive>().iter(world).count();
    print_dashboard_panel(
        "THE BLACK BOX",
        &format!(
            "Upload completed for {done} Archive(s); {total} standing.\nThe colony's knowledge is secured — if the colony falls now, the black box is sealed. Watch STATS blackbox=."
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 414: `gameover` declares the colony fallen (debug trigger for
/// the real collapse-detection event). Run `tick 1` afterwards so the
/// save system seals the box.
fn handle_gameover_command(world: &mut World, _parts: &[&str]) {
    world.init_resource::<Events<scale::meta::archive::GameOverEvent>>();
    world
        .resource_mut::<Events<scale::meta::archive::GameOverEvent>>()
        .send(scale::meta::archive::GameOverEvent);
    print_dashboard_panel(
        "THE BLACK BOX",
        "Game Over declared. Run `tick 1` — if an Archive finished its upload, the black box seals with the colony's tech + lore (and flushes to black_box.json). Then `blackbox` shows what survived.",
        Some(comfy_table::Color::Red),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 414: `ruin` raises a RuinedArchive from a fallen colony at the
/// colony heart (debug stand-in for the discovery spawn).
fn handle_ruin_command(world: &mut World, _parts: &[&str]) {
    use scale::meta::archive::RuinedArchive;
    let colony_tile = {
        let mut q = world.query_filtered::<&GridPosition, With<Building>>();
        q.iter(world).next().copied().unwrap_or(GridPosition { x: 0, y: 0 })
    };
    let ruin = world
        .spawn((
            RuinedArchive,
            GridPosition {
                x: colony_tile.x + 3,
                y: colony_tile.y,
            },
        ))
        .id();
    print_dashboard_panel(
        "THE BLACK BOX",
        &format!(
            "A ruined Archive from a fallen colony stands at ({}, {}) (id {:?}).\nRun `decrypt` to recover whatever its black box holds.",
            colony_tile.x + 3,
            colony_tile.y,
            ruin
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 414: `decrypt` opens the first RuinedArchive: the box's techs
/// restore into this colony's TechState. Run `tick 1` afterwards so the
/// decrypt system lands it.
fn handle_decrypt_command(world: &mut World, _parts: &[&str]) {
    use scale::meta::archive::{DecryptArchiveEvent, RuinedArchive};
    let ruin = world.query::<(Entity, &RuinedArchive)>().iter(world).next();
    if let Some((entity, _)) = ruin {
        world.init_resource::<Events<DecryptArchiveEvent>>();
        world
            .resource_mut::<Events<DecryptArchiveEvent>>()
            .send(DecryptArchiveEvent { entity });
        print_dashboard_panel(
            "THE BLACK BOX",
            "Decrypting the ruined Archive. Run `tick 1`, then check `blackbox` and the chronicle — recovered technologies restore in full, and the Archive's own data store covers their capacity.",
            Some(comfy_table::Color::Green),
            Some(comfy_table::Attribute::Bold),
        );
    } else {
        print_dashboard_panel(
            "THE BLACK BOX",
            "No ruined Archive stands in this colony. Run `ruin` to raise one, or inherit a black box from a fallen colony.",
            Some(comfy_table::Color::Yellow),
            Some(comfy_table::Attribute::Bold),
        );
    }
}

/// Spec 414: `blackbox` panel — archives standing, uploads, the sealed
/// box's contents, ruins awaiting decrypt.
fn print_black_box(world: &mut World) {
    use scale::meta::archive::{Archive, BlackBoxData, RuinedArchive, UploadProgress};
    let label = scale::meta::archive::black_box_stats_label(world);
    let mut lines = format!("Census: {label} (archives/saved techs/ruins)\n");
    let mut q = world.query::<(&Archive, &UploadProgress)>();
    for (i, (archive, progress)) in q.iter(world).enumerate().take(8) {
        lines.push_str(&format!(
            "\nArchive #{i} — uploaded: {} ({} ticks of upload work)",
            archive.data_uploaded, progress.progress_ticks
        ));
    }
    let ruins = world.query::<&RuinedArchive>().iter(world).count();
    lines.push_str(&format!("\nRuined Archives awaiting decrypt: {ruins}"));
    if let Some(data) = world.get_resource::<BlackBoxData>() {
        if data.unlocked_techs.is_empty() {
            lines.push_str("\nBlack box: empty — no fallen colony's knowledge is sealed yet.");
        } else {
            lines.push_str(&format!(
                "\nBlack box: {} technologies sealed across {} save(s), from tick {}: {}",
                data.unlocked_techs.len(),
                data.saves,
                data.saved_at_tick,
                data.unlocked_techs.join(", ")
            ));
            lines.push_str(&format!(
                "\nLore carried: {} chronicle entries.",
                data.chronicle_texts.len()
            ));
        }
    }
    lines.push_str(&format!(
        "\nDisk file: {}",
        scale::meta::archive::black_box_file_path().display()
    ));
    print_dashboard_panel(
        "THE BLACK BOX",
        &lines,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 426: `regret` builds an Archive of Regret near the colony
/// center (the debug command stands in for a colony that can afford
/// one: it tops up stone/metal like `tether` does). The Archive is
/// indestructible — watch STATS regret= / `regrets`.
fn handle_regret_command(world: &mut World, _parts: &[&str]) {
    {
        let mut resources = world.resource_mut::<ColonyResources>();
        resources.metal = resources.metal.max(500.0);
        resources.stone = resources.stone.max(500.0);
        resources.wood = resources.wood.max(200.0);
    }
    let mut placed = 0usize;
    'scan: for y in 18..=30 {
        for x in 28..=52 {
            if placed >= 1 {
                break 'scan;
            }
            if try_place_building(world, x, y, BuildingType::ArchiveOfRegret) {
                placed += 1;
            }
        }
    }
    print_dashboard_panel(
        "THE ARCHIVE OF REGRET",
        &format!(
            "Built {placed}/1 Archive of Regret near the colony center.\nIt records every atrocity, generates Knowledge from the record, and weighs the colony with a Guilty Conscience. It cannot be demolished. Run `atrocity` then `tick 1`, and watch STATS regret=."
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 426: `atrocity [severity]` commits a debug atrocity (default
/// severity 5). Run `tick 1` afterwards so the Archive records it (and
/// the desensitization systems numb the colony a little more).
fn handle_atrocity_command(world: &mut World, parts: &[&str]) {
    let severity: f32 = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(5.0)
        .max(0.0);
    world.init_resource::<Events<scale::layer1::social::slippery_slope::AtrocityEvent>>();
    world
        .resource_mut::<Events<scale::layer1::social::slippery_slope::AtrocityEvent>>()
        .send(scale::layer1::social::slippery_slope::AtrocityEvent { severity });
    print_dashboard_panel(
        "THE ARCHIVE OF REGRET",
        &format!(
            "An atrocity of severity {severity:.0} has been committed. Run `tick 1` — if an Archive of Regret stands, it will remember. Check `regrets` and the chronicle."
        ),
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 426: `regrets` panel — archives standing, what they hold, the
/// guilt aura they exert, and the Knowledge they teach per tick.
fn print_regrets(world: &mut World) {
    use scale::layer1::social::archive_of_regret::{
        archive_of_regret_stats_label, guilt_penalty, research_gain, ArchiveOfRegret,
    };
    let label = archive_of_regret_stats_label(world);
    let mut lines = format!("Census: {label} (archives/atrocities/aura)\n");
    let mut total_aura = 0.0f32;
    let mut q = world.query::<&ArchiveOfRegret>();
    for (i, archive) in q.iter(world).enumerate().take(8) {
        total_aura += archive.aura_strength;
        lines.push_str(&format!(
            "\nArchive of Regret #{i} — {} atrocities recorded, aura {:.1}",
            archive.stored_atrocities, archive.aura_strength
        ));
    }
    if total_aura > 0.0 {
        lines.push_str(&format!(
            "\nGuilt aura: -{:.3} morale (Guilty Conscience) — Knowledge from regret: +{:.2}/tick",
            guilt_penalty(total_aura),
            research_gain(total_aura)
        ));
    } else {
        lines.push_str("\nThe record is clean. For now.");
    }
    lines.push_str("\nThe Archive of Regret cannot be demolished.");
    print_dashboard_panel(
        "THE ARCHIVE OF REGRET",
        &lines,
        Some(comfy_table::Color::Magenta),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Spec 422: `stripper` prints the reverse-terraforming panel;
/// `stripper deploy|recall|harvest` drive it. `coregems` lists deposits.
fn handle_stripper_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::reverse_terraforming::{
        deploy_atmo_stripper, harvest_next_core_gem, recall_atmo_strippers,
        ReverseTerraformState,
    };
    world.init_resource::<ReverseTerraformState>();
    match parts.get(1).copied() {
        Some("deploy") => {
            let id = deploy_atmo_stripper(world);
            println!(
                "An Atmo-Stripper takes station in orbit (entity {}). The sky will thin tick by tick; watch STATS revterra= — or `stripper` for the panel.",
                id.index()
            );
        }
        Some("recall") => {
            let n = recall_atmo_strippers(world);
            if n > 0 {
                println!("{n} Atmo-Stripper(s) recalled. The damage already done stays done.");
            } else {
                println!("No Atmo-Strippers in orbit to recall.");
            }
        }
        Some("harvest") => {
            if harvest_next_core_gem(world) {
                println!("One Core-Gem harvested into the colony ledger. Watch STATS revterra=.");
            } else {
                println!("Nothing harvested — no live deposit, or the Core-Gem ledger is full. See `coregems`.");
            }
        }
        _ => print_stripper_report(world),
    }
}

fn print_stripper_report(world: &mut World) {
    use scale::layer1::environment::terraforming::PlanetaryAtmosphere;
    use scale::layer2::reverse_terraforming::{
        habitability_for, reverse_terraform_census, ReverseTerraformState,
    };
    world.init_resource::<ReverseTerraformState>();
    let census = reverse_terraform_census(world);
    let state = world.resource::<ReverseTerraformState>();
    let (toxicity, habitability) = world
        .get_resource::<PlanetaryAtmosphere>()
        .map_or((0.0, 100.0), |a| (a.toxicity, habitability_for(a.toxicity)));
    let gems = world
        .get_resource::<scale::layer1::resources::ColonyResources>()
        .map_or(0.0, |r| {
            r.get_amount(scale::layer1::resources::ResourceType::CoreGem)
        });
    println!(
        "Reverse Terraforming: {} stripper(s) in orbit | toxicity {:.2} | habitability {:.0} | exposed {}",
        census.strippers,
        toxicity,
        habitability,
        if state.exposed { "YES" } else { "no" },
    );
    println!(
        "Ledger: deployed {} | recalled {} | stripping ticks {} | tiles stripped {} | fauna dispersed {} | deposits exposed {} | gems harvested {:.0} | gems stockpiled {:.0} | gems in ground {:.0} across {} deposit(s)",
        state.deployed,
        state.recalled,
        state.stripping_ticks,
        state.tiles_stripped,
        state.fauna_dispersed,
        state.deposits_exposed,
        state.gems_harvested,
        gems,
        census.gems_in_ground,
        census.deposits,
    );
    if census.strippers == 0 && !state.exposed {
        println!("No strippers yet. `stripper deploy` begins the long poisoning — for the gems underneath.");
    }
}

fn print_coregems(world: &mut World) {
    use scale::layer2::reverse_terraforming::{reverse_terraform_census, CoreGemDeposit};
    let census = reverse_terraform_census(world);
    println!(
        "Core-Gem deposits: {} live, {:.0} gems in the ground",
        census.deposits, census.gems_in_ground
    );
    let mut query = world.query::<(&CoreGemDeposit, &GridPosition)>();
    for (deposit, pos) in query.iter(world) {
        println!("  deposit at ({}, {}) — {:.0} Core-Gems", pos.x, pos.y, deposit.amount);
    }
    if census.deposits == 0 {
        println!("No deposits exposed. Deploy an Atmo-Stripper (`stripper deploy`) and let toxicity reach the exposure threshold.");
    }
}


/// Debug: launch a demo sail fleet in transit (Spec 425).
/// `sailfleet [shielding] [efficiency]` — spawns a fleet with deployed
/// solar sails on a 100-tick transit between two marker nodes. Then
/// `flare [intensity]` + `tick 1` rides it home instantly; radiation is
/// intensity minus shielding, scaled by efficiency. Watch STATS
/// `windsurf=` or the `windsurf` panel.
fn handle_sailfleet_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::fleet::{Fleet, FleetHealth, InTransit};
    use scale::layer2::navigation::stellar_weather::SolarSails;
    use scale::layer2::navigation::wind_surfing::{
        FleetRadiationExposure, FleetShielding, WindSurfLedger,
    };
    let shielding = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(10.0);
    let efficiency = parts
        .get(2)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1.0);
    world.init_resource::<WindSurfLedger>();
    let origin = world.spawn_empty().id();
    let dest = world.spawn_empty().id();
    let fleet = world
        .spawn((
            Fleet,
            InTransit {
                origin,
                destination: dest,
                progress: 0.0,
                duration: 100.0,
            },
            SolarSails {
                deployed: true,
                efficiency,
            },
            FleetShielding { shielding },
            FleetRadiationExposure { level: 0.0 },
            FleetHealth {
                current: 100.0,
                max: 100.0,
            },
        ))
        .id();
    print_dashboard_panel(
        "SAIL FLEET",
        &format!(
            "A sail fleet (id {fleet:?}) is in transit on a 100-tick route (shielding {shielding:.0}, sail efficiency {efficiency:.1}).\nRun `flare` then `tick 1` — a deployed sail catches the flare and the fleet arrives instantly.\nWatch STATS windsurf= — or `windsurf` for the panel."
        ),
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Debug: trigger a solar flare (Spec 425).
/// `flare [intensity]` — defaults to 100. Fires both the real
/// `SolarFlareEvent` (EMP/radiation/isotope systems) and the
/// intensity-carrying `StellarWindFlare` that sail fleets ride.
fn handle_flare_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::nature::solar_flare_lottery::SolarFlareEvent;
    use scale::layer2::navigation::wind_surfing::send_wind_flare;
    let intensity = parts
        .get(1)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(100.0);
    send_wind_flare(world, intensity);
    world.init_resource::<bevy_ecs::event::Events<SolarFlareEvent>>();
    world
        .resource_mut::<bevy_ecs::event::Events<SolarFlareEvent>>()
        .send(SolarFlareEvent);
    print_dashboard_panel(
        "SOLAR FLARE",
        &format!(
            "A solar flare (intensity {intensity:.0}) tears across the system.\nRun `tick 1` — sail fleets in transit ride it home; exposed crews take intensity-minus-shielding radiation.\nWatch STATS windsurf= — or `windsurf` for the panel."
        ),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}

/// Panel: stellar-wind surfing ledger + per-fleet exposure (Spec 425).
fn print_windsurf(world: &mut World) {
    use scale::layer2::navigation::wind_surfing::{
        wind_surf_stats_counts, FleetRadiationExposure, WindSurfLedger,
    };
    world.init_resource::<WindSurfLedger>();
    let (rides, exposure, surfers) = wind_surf_stats_counts(world);
    let last = world.resource::<WindSurfLedger>().last_intensity;
    let mut body = format!(
        "WINDSURF rides={rides} total_exposure={exposure:.0} surfers={surfers} last_flare={last:.0}"
    );
    let rows: Vec<String> = {
        let mut query = world.query::<&FleetRadiationExposure>();
        query
            .iter(world)
            .map(|e| format!("\n  fleet exposure={:.0}", e.level))
            .collect()
    };
    for row in rows {
        body.push_str(&row);
    }
    if rides == 0 {
        body.push_str(
            "\nNo flare rides yet. Launch one with `sailfleet [shielding]`, then `flare [intensity]` and `tick 1`.",
        );
    }
    print_dashboard_panel(
        "STELLAR WIND SURFING",
        &body,
        Some(comfy_table::Color::Cyan),
        Some(comfy_table::Attribute::Bold),
    );
}

// Spec 428 Propaganda Black Market: `censorship [0-100]` shows/sets
// the ideological control level, `truthdealers` is the full panel,
// `truthbuy` forces one sale, `truthraid` is the security counterplay.
fn handle_censorship_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::propaganda_black_market::IdeologicalControl;
    world.init_resource::<IdeologicalControl>();
    if let Some(raw) = parts.get(1) {
        match raw.parse::<f32>() {
            Ok(level) => {
                world.resource_mut::<IdeologicalControl>().control_level =
                    level.clamp(0.0, 100.0);
                println!(
                    "Ideological control set to {:.0}. Truth-Dealers spawn while effective control is over 80 (the CensorBroadcasts edict alone floors it at 85).",
                    level.clamp(0.0, 100.0)
                );
            }
            Err(_) => {
                println!("Usage: censorship [0-100]");
                return;
            }
        }
    }
    print_truth_market(world);
}

fn print_truth_market(world: &mut World) {
    use scale::layer1::social::propaganda_black_market::{
        effective_control_level, truth_market_census, IdeologicalControl,
    };
    world.init_resource::<IdeologicalControl>();
    world.init_resource::<scale::layer1::social::propaganda_black_market::PropagandaBlackMarketLedger>();
    let census = truth_market_census(world);
    let raw = world.resource::<IdeologicalControl>().control_level;
    let policies = world.get_resource::<scale::layer1::edicts::ColonyPolicies>();
    println!(
        "Propaganda black market: control {:.0} (effective {:.0}) | dealers {} | stock {} | sales {} | data cost {:.0}cr",
        raw,
        effective_control_level(Some(world.resource::<IdeologicalControl>()), policies),
        census.dealers,
        census.stock,
        census.sales,
        scale::layer1::social::propaganda_black_market::DATA_COST
    );
}

fn handle_truthbuy_command(world: &mut World) {
    use scale::layer1::social::propaganda_black_market::{
        trigger_black_market_transaction, TruthDealer,
    };
    let dealer = {
        let mut query = world.query::<(bevy_ecs::entity::Entity, &TruthDealer)>();
        query
            .iter(world)
            .find(|(_, d)| d.stock > 0)
            .map(|(e, _)| e)
    };
    let Some(dealer) = dealer else {
        println!("No Truth-Dealer with stock in the colony. Raise censorship over 80 and wait for one to slip in.");
        return;
    };
    // Richest pop who can afford it buys (debug command: morale gate
    // is the auto-purchase system's job, not this one's).
    let buyer = {
        let mut query = world.query::<(
            bevy_ecs::entity::Entity,
            &scale::layer1::economy::Wallet,
            &scale::layer1::social::morale::Morale,
        )>();
        query
            .iter(world)
            .filter(|(_, w, _)| {
                w.credits >= scale::layer1::social::propaganda_black_market::DATA_COST
            })
            .max_by(|a, b| a.1.credits.partial_cmp(&b.1.credits).unwrap())
            .map(|(e, _, _)| e)
    };
    let Some(buyer) = buyer else {
        println!("No pop can afford Uncensored Data right now.");
        return;
    };
    if trigger_black_market_transaction(world, buyer, dealer) {
        println!(
            "A pop bought Uncensored Data: credits spent, 'Enlightened by Truth' mood gained, ideological divergence unrest up."
        );
    } else {
        println!("The sale fell through.");
    }
    print_truth_market(world);
}

fn handle_truthraid_command(world: &mut World) {
    use scale::layer1::social::propaganda_black_market::raid_truth_dealers;
    let cleared = raid_truth_dealers(world);
    if cleared == 0 {
        println!("The raid found no Truth-Dealers in the colony.");
    } else {
        println!(
            "Security raid cleared {cleared} Truth-Dealer(s). The divergence network scatters — for now."
        );
    }
    print_truth_market(world);
}

/// Spec 449: `observe [pop_id]` — send the first (or named) pop to the
/// Observatory to look at the sky. The reaction lands next tick.
fn handle_observe_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::overview_effect::ObserveEvent;
    let target = parts.get(1).and_then(|s| s.parse::<u32>().ok());
    let mut q = world.query_filtered::<bevy_ecs::entity::Entity, With<scale::layer1::pop::Pop>>();
    let chosen = q
        .iter(world)
        .find(|e| target.is_none_or(|id| e.index() == id));
    match chosen {
        Some(entity) => {
            let idx = entity.index();
            world
                .resource_mut::<bevy_ecs::event::Events<ObserveEvent>>()
                .send(ObserveEvent { pop: entity });
            println!("OBSERVE pop #{idx} looks at the sky through the Observatory.");
        }
        None => println!("OBSERVE no matching pop."),
    }
}

/// Spec 449: `sky [hostile|clear|supernova|calm]` — set or show the
/// orbital bridge state observers react to.
fn handle_sky_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::overview_effect::{Layer2State, SkyWonder};
    if world.get_resource::<Layer2State>().is_none() {
        world.init_resource::<Layer2State>();
    }
    match parts.get(1).copied() {
        Some("hostile") => {
            world.resource_mut::<Layer2State>().hostile_fleets_in_orbit = true;
            println!("SKY hostile fleet in orbit.");
        }
        Some("clear") => {
            let mut sky = world.resource_mut::<Layer2State>();
            sky.hostile_fleets_in_orbit = false;
            sky.wonder = SkyWonder::None;
            println!("SKY clear.");
        }
        Some("supernova") => {
            world.resource_mut::<Layer2State>().wonder = SkyWonder::Supernova;
            println!("SKY a distant star is dying brightly.");
        }
        Some("calm") => {
            world.resource_mut::<Layer2State>().wonder = SkyWonder::None;
            println!("SKY wonder faded.");
        }
        _ => {
            let sky = world.resource::<Layer2State>();
            println!(
                "SKY hostile={} wonder={:?}",
                sky.hostile_fleets_in_orbit, sky.wonder
            );
        }
    }
}

/// Spec 449: `overview` — the overview-effect ledger panel.
fn print_overview(world: &mut World) {
    let (observations, dread, inspired) =
        scale::layer1::overview_effect::overview_census(world);
    let xp = world
        .get_resource::<scale::layer1::overview_effect::OverviewLedger>()
        .map_or(0.0, |l| l.science_xp_granted);
    println!(
        "OVERVIEW observations={observations} dread={dread} inspired={inspired} science_xp={xp:.1}"
    );
}

/// Spec 450: `glow` — the light-pollution panel: colony-wide sky glow,
/// the brightest tile, and what it is costing the observatories.
fn print_glow(world: &mut World) {
    let (global, peak, observatories, worst_efficiency, agitated) =
        scale::layer1::environment::light_pollution::light_pollution_census(world);
    println!(
        "GLOW skyglow={global:.1} skyglow_peak={peak:.1} observatories={observatories} worst_efficiency={worst_efficiency:.1} agitated_fauna={agitated}"
    );
}

/// Spec 450: `lamp [x] [y] [intensity]` — raise a powerful outdoor lamp
/// (debug: watch `glow` / STATS skyglow climb and observatory efficiency
/// fall near it; a distant observatory keeps its dark sky).
fn handle_lamp_command(world: &mut World, parts: &[&str]) {
    let x = parts.get(1).and_then(|s| s.parse::<i32>().ok()).unwrap_or(40);
    let y = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(25);
    let intensity = parts
        .get(3)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(10.0);
    world.spawn((
        scale::layer1::lighting::LightSource {
            radius: 8.0,
            intensity,
            color: (255, 200, 120),
            is_outdoor: true,
        },
        scale::layer1::map::GridPosition { x, y },
    ));
    println!("LAMP outdoor lamp raised at ({x}, {y}) intensity={intensity:.1}.");
}

/// Spec 451: `will [pop_id|name]` — debug: stage a spiteful death.
/// The chosen pop (first pop if unnamed) is confirmed Spiteful, given
/// a tool to leave if they hold nothing, set against a rival (the next
/// pop, affinity -90), given a colony pet if they have none, and then
/// killed (`Dead`) — the will executes next tick. Watch `wills`,
/// STATS wills=, and the chronicle.
fn handle_will_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::health::Dead;
    let found: Option<(Entity, String)> = match parts.get(1) {
        None => world
            .query::<(Entity, &Pop, &PopName)>()
            .iter(world)
            .next()
            .map(|(e, _, n)| (e, n.0.clone())),
        Some(id_str) => match id_str.parse::<u32>() {
            Ok(id) => find_pop_by_id(world, id),
            Err(_) => world
                .query::<(Entity, &Pop, &PopName)>()
                .iter(world)
                .find(|(_, _, n)| n.0.eq_ignore_ascii_case(id_str))
                .map(|(e, _, n)| (e, n.0.clone())),
        },
    };
    let Some((entity, name)) = found else {
        println!("WILL no matching pop.");
        return;
    };
    let id = entity.index();
    // A rival: the first other living pop.
    let rival: Option<Entity> = world
        .query_filtered::<Entity, With<Pop>>()
        .iter(world)
        .find(|e| *e != entity);
    // Spiteful, holding something, hating the rival.
    {
        let mut added = false;
        if let Some(mut traits) = world.get_mut::<scale::layer1::traits::Traits>(entity) {
            traits.add(scale::layer1::traits::Trait::Spiteful);
            added = true;
        }
        if !added {
            let mut traits = scale::layer1::traits::Traits::default();
            traits.add(scale::layer1::traits::Trait::Spiteful);
            world.entity_mut(entity).insert(traits);
        }
    }
    let holds_something = world
        .get::<scale::layer1::inventory::Inventory>(entity)
        .is_some_and(|inv| !inv.items.is_empty());
    if !holds_something {
        let item = scale::layer1::inventory::InventoryItem {
            item_type: scale::layer1::items::ItemType::Tool,
            entity: None,
        };
        if let Some(mut inv) = world.get_mut::<scale::layer1::inventory::Inventory>(entity) {
            inv.add(item);
        } else {
            world.entity_mut(entity).insert(scale::layer1::inventory::Inventory {
                items: vec![item],
                capacity: 20,
            });
        }
    }
    if let Some(rival) = rival {
        let updated = if let Some(mut rels) =
            world.get_mut::<scale::layer1::social::Relationships>(entity)
        {
            rels.set_affinity(rival, -90.0);
            true
        } else {
            false
        };
        if !updated {
            world.entity_mut(entity).insert(
                scale::layer1::social::Relationships::with_affinity(rival, -90.0),
            );
        }
    }
    // A colony pet to inherit, if the deceased has none of their own.
    let has_pet = {
        let mut q = world.query::<&scale::layer1::social::pets::Pet>();
        q.iter(world).any(|pet| pet.owner_entity == entity)
    };
    if !has_pet {
        world.spawn((
            scale::layer1::fauna::Fauna::default(),
            scale::layer1::social::pets::Pet { owner_entity: entity },
        ));
    }
    world.entity_mut(entity).insert(Dead);
    println!(
        "WILL {name} (id {id}) dies spiteful. The will executes next tick — check `wills`, STATS wills=, and the chronicle."
    );
}

/// Spec 452: `tap [x] [y] [instability]` — tether an Event Horizon Tap
/// at a tile (default: colony centre, instability 0.5). Watch STATS
/// tap_power= / dilated= and the `taps` panel.
fn handle_tap_command(world: &mut World, parts: &[&str]) {
    let x = parts.get(1).and_then(|s| s.parse::<i32>().ok()).unwrap_or(40);
    let y = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(25);
    let instability = parts
        .get(3)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);
    world.spawn((
        scale::layer1::tech::event_horizon_tap::EventHorizonTap {
            is_active: true,
            instability,
            safety_cutoff: true,
            phase: 0,
        },
        scale::layer1::energy::PowerSource {
            output: scale::layer1::tech::event_horizon_tap::TAP_OUTPUT,
            active: true,
        },
        scale::layer1::map::GridPosition { x, y },
    ));
    println!(
        "TAP Event Horizon Tap tethered at ({x}, {y}) instability={instability:.2} output={:.1}.",
        scale::layer1::tech::event_horizon_tap::TAP_OUTPUT
    );
}

/// Spec 452: `taps` — the tap ledger panel.
fn print_taps(world: &mut World) {
    let (taps, active, power, zones, dilated, cutoffs) =
        scale::layer1::tech::event_horizon_tap::tap_census(world);
    println!(
        "TAPS taps={taps} active={active} power={power:.1} zones={zones} dilated={dilated} cutoffs={cutoffs}"
    );
}

/// Spec 452 "The Commuter Tax": `toll set <x> <y> <cost> [speed]` /
/// `toll clear <x> <y>` — manage tolled transit tiles.
fn handle_toll_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::infrastructure::commuter_tax::{clear_toll, set_toll};
    match parts.get(1).copied().unwrap_or("list") {
        "set" => {
            let x = parts.get(2).and_then(|v| v.parse::<i32>().ok()).unwrap_or(5);
            let y = parts.get(3).and_then(|v| v.parse::<i32>().ok()).unwrap_or(5);
            let cost = parts.get(4).and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0).max(0.0);
            let speed = parts.get(5).and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0).max(1.0);
            set_toll(world, x, y, cost, speed);
            println!("TOLL tolled transit at ({x}, {y}) cost={cost:.1} speed={speed:.1}. Run `tolls` for the panel.");
        }
        "clear" => {
            let x = parts.get(2).and_then(|v| v.parse::<i32>().ok()).unwrap_or(5);
            let y = parts.get(3).and_then(|v| v.parse::<i32>().ok()).unwrap_or(5);
            if clear_toll(world, x, y) {
                println!("TOLL toll cleared at ({x}, {y}) — tile is now free transit.");
            } else {
                println!("TOLL no toll at ({x}, {y}).");
            }
        }
        _ => print_tolls(world),
    }
}

/// Spec 452: `tolls` — tolled-tile + ledger panel.
fn print_tolls(world: &mut World) {
    use scale::layer1::infrastructure::commuter_tax::{toll_tiles, TollLedger};
    let tiles = toll_tiles(world);
    let (collected, payments, unpaid, stress) = world
        .get_resource::<TollLedger>()
        .map_or((0.0, 0, 0, 0.0), |l| (l.collected, l.payments, l.unpaid, l.stress_inflicted));
    println!(
        "TOLLS tolled={} collected={collected:.1} payments={payments} unpaid={unpaid} stress_inflicted={stress:.1}",
        tiles.len()
    );
    for (x, y, cost, speed) in tiles {
        println!("TOLL tile=({x}, {y}) cost={cost:.1} speed={speed:.1}");
    }
}

/// Spec 452: `tapcutoff` — raise hostiles overhead (`sky hostile`
/// equivalent for the tap lane): the next tick, guarded taps cut off.
fn handle_tapcutoff_command(world: &mut World) {
    if let Some(mut sky) = world.get_resource_mut::<scale::layer1::overview_effect::Layer2State>() {
        sky.hostile_fleets_in_orbit = true;
        println!("TAPCUTOFF hostiles overhead — guarded taps will cut off next tick. Run `sky clear` to stand down.");
    } else {
        println!("TAPCUTOFF no sky state in this world.");
    }
}

/// Spec 451: `wills` — the spiteful-will ledger panel.

fn print_wills(world: &mut World) {
    let (executed, overridden, items, grudges) =
        scale::layer1::spiteful_will::will_census(world);
    println!(
        "WILLS executed={executed} overridden={overridden} items_bequeathed={items} grudges={grudges}"
    );
    if let Some(ledger) = world.get_resource::<scale::layer1::spiteful_will::WillLedger>() {
        for record in &ledger.records {
            println!(
                "WILL deceased={} beneficiary={} denied_rival={} items={} stash={:.0} condition={} overridden={}",
                record.deceased_name,
                record.beneficiary.label(),
                record
                    .denied_rival
                    .map_or_else(|| "none".to_string(), |e| format!("#{}", e.index())),
                record.items.len(),
                record.stash_total,
                record.condition.label(),
                record.overridden,
            );
        }
    }
}

/// Spec 451: `override` — the player confiscates the latest live
/// spiteful will. The bequeathed items are clawed back and the
/// deceased's friends plus the denied rival take the unrest.
fn handle_override_command(world: &mut World) {
    use scale::layer1::spiteful_will::OverrideWillEvent;
    let affected: Option<(String, Vec<Entity>)> =
        world
            .get_resource::<scale::layer1::spiteful_will::WillLedger>()
            .and_then(|ledger| {
                ledger.records.iter().rev().find(|r| !r.overridden).map(|r| {
                    let mut pops = r.friends.clone();
                    if let Some(rival) = r.denied_rival {
                        pops.push(rival);
                    }
                    (r.deceased_name.clone(), pops)
                })
            });
    match affected {
        Some((name, pops)) => {
            world.init_resource::<bevy_ecs::event::Events<OverrideWillEvent>>();
            world
                .resource_mut::<bevy_ecs::event::Events<OverrideWillEvent>>()
                .send(OverrideWillEvent { affected_pops: pops });
            println!(
                "OVERRIDE the will of {name} is confiscated for the colony. The heirs will not forget this."
            );
        }
        None => println!("OVERRIDE no live spiteful will to override."),
    }
}

/// Spec 458: `monument` — the monumental-ego demo/status panel.
/// Subcommands: `monument leader` (crown a max-prestige Governor),
/// `monument refuse` (refuse the edict -> loyalist civil war),
/// `monument build [x] [y]` (pay the wealth-scaled sink and build),
/// bare `monument` prints status.
fn handle_monument_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::monumental_ego::{
        monumental_ego_stats, start_vanity_megastructure, ActiveVanityEdicts, EdictRefusedEvent,
        LeaderPrestige, LoyalistFaction, LoyalistStance, MonumentLeader, MonumentalEgoState,
        TraitMegalomania, VanityEdictType, LOYALIST_FACTION_NAME,
    };
    match parts.get(1).copied() {
        Some("leader") => {
            // Crown the first pop as a Governor at max prestige, long held.
            let target = {
                let mut query = world.query::<bevy_ecs::entity::Entity>();
                query.iter(world).next()
            };
            // Prefer a real pop entity.
            let pop_target = {
                let mut query =
                    world.query::<(bevy_ecs::entity::Entity, &scale::layer1::pop::Pop)>();
                query.iter(world).next().map(|(e, _)| e)
            };
            let Some(entity) = pop_target.or(target) else {
                print_dashboard_panel(
                    "MONUMENT",
                    "No pops in the colony to crown yet.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            };
            {
                let mut e = world.entity_mut(entity);
                e.insert(MonumentLeader {
                    is_governor: true,
                    is_mayor: false,
                });
                e.insert(LeaderPrestige {
                    current: 100.0,
                    max: 100.0,
                    time_at_max: 50.0,
                });
            }
            print_dashboard_panel(
                "MONUMENT",
                "A Governor now sits at maximum prestige, and has sat there a long while. Watch megalomania= in STATS — the ego is ripening.",
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("refuse") => {
            // Ensure a loyalist faction exists, then fire the real refusal event.
            let leader = {
                let mut query =
                    world.query::<(bevy_ecs::entity::Entity, &MonumentLeader)>();
                query.iter(world).next().map(|(e, _)| e)
            };
            let has_loyalists = {
                let mut query = world.query::<&LoyalistFaction>();
                query.iter(world).next().is_some()
            };
            if !has_loyalists {
                if let Some(leader) = leader {
                    world.spawn((
                        LoyalistFaction {
                            name: LOYALIST_FACTION_NAME.to_string(),
                            leader,
                            loyalty: 0.95,
                        },
                        LoyalistStance::Neutral,
                    ));
                }
            }
            world
                .resource_mut::<bevy_ecs::event::Events<EdictRefusedEvent>>()
                .send(EdictRefusedEvent {
                    edict: VanityEdictType::BuildVanityMegastructure,
                });
            if let Some(mut edicts) = world.get_resource_mut::<ActiveVanityEdicts>() {
                edicts.remove(&VanityEdictType::BuildVanityMegastructure);
            }
            print_dashboard_panel(
                "MONUMENT",
                "The vanity edict is REFUSED. Tick forward — the Leader Loyalists will answer with civil war (watch civilwar= in STATS).",
                Some(comfy_table::Color::Red),
                None,
            );
        }
        Some("build") => {
            let leader = {
                let mut query =
                    world.query::<(bevy_ecs::entity::Entity, &MonumentLeader)>();
                query.iter(world).next().map(|(e, _)| e)
            };
            let Some(leader) = leader else {
                print_dashboard_panel(
                    "MONUMENT",
                    "No leader to build for. Crown one first: `monument leader`.",
                    Some(comfy_table::Color::Yellow),
                    None,
                );
                return;
            };
            let x = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(30);
            let y = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(30);
            match start_vanity_megastructure(
                world,
                leader,
                scale::layer1::core::map::GridPosition { x, y },
            ) {
                Some(_) => print_dashboard_panel(
                    "MONUMENT",
                    &format!(
                        "Ground breaks at ({x}, {y}). The wealth-scaled sink is paid; tick ~10 to complete it, then watch vanity_boost= and vanity_shadowed= in STATS."
                    ),
                    Some(comfy_table::Color::Green),
                    None,
                ),
                None => print_dashboard_panel(
                    "MONUMENT",
                    "The treasury cannot pay the wealth-scaled cost (metal + fuel). The monument remains a dream.",
                    Some(comfy_table::Color::Red),
                    None,
                ),
            }
        }
        _ => {
            let (mega, edict, war, standing, done, boost, shadowed) =
                monumental_ego_stats(world);
            let leader_state = {
                let mut query = world
                    .query::<(&MonumentLeader, Option<&LeaderPrestige>, Option<&TraitMegalomania>)>();
                query
                    .iter(world)
                    .next()
                    .map(|(_, prestige, mega_trait)| {
                        format!(
                            "prestige={:.0}/{:.0} time_at_max={:.0} megalomania={}",
                            prestige.map_or(0.0, |p| p.current),
                            prestige.map_or(0.0, |p| p.max),
                            prestige.map_or(0.0, |p| p.time_at_max),
                            mega_trait.is_some()
                        )
                    })
                    .unwrap_or_else(|| "no leader crowned (`monument leader`)".to_string())
            };
            let war_faction = world
                .get_resource::<MonumentalEgoState>()
                .and_then(|s| s.civil_war_faction.clone())
                .unwrap_or_else(|| "none".to_string());
            print_dashboard_panel(
                "MONUMENT",
                &format!(
                    "Leader: {leader_state}\nMegalomaniacs={mega} edict_active={edict} civil_war={war} (faction: {war_faction}) monuments={standing} complete={done} diplomacy_boost={boost} shadowed_pops={shadowed}\nCommands: `monument leader` | `monument build [x] [y]` | `monument refuse`"
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 466: Phantom Sub-Routines controls (headless `ghostfleet`).
/// `ghostfleet` panel | `ghostfleet spawn` | `ghostfleet defrag` |
/// `ghostfleet scuttle` | `ghostfleet buildup <n>`.
fn handle_ghostfleet_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::phantom::{
        defragment_empire, force_spawn_ghost_fleet, ghost_fleet_census,
        phantom_subroutine_status_label, scuttle_all_ghost_fleets, set_scrapcode_buildup,
        FleetOrders, GhostFleet,
    };
    world.init_resource::<scale::layer2::phantom::PhantomState>();
    world.init_resource::<scale::layer2::phantom::EmpireAutomationState>();
    match parts.get(1).copied() {
        Some("spawn") => {
            let e = force_spawn_ghost_fleet(world);
            let order = world.get::<FleetOrders>(e).map(|o| o.describe()).unwrap_or_default();
            print_dashboard_panel(
                "GHOSTFLEET",
                &format!("A ghost fleet has lifted on phantom orders: {order}. It will burn its fuel ledger and disband, unless you scuttle it first."),
                Some(comfy_table::Color::Yellow),
                None,
            );
        }
        Some("defrag") | Some("defragment") => {
            let cleared = defragment_empire(world);
            let (_, buildup, _, _, _) = ghost_fleet_census(world);
            print_dashboard_panel(
                "GHOSTFLEET",
                &format!("Defragmentation {}: scrapcode buildup is now {buildup:.1}. Ghost fleets already loose are unaffected -- scuttle or outlast them.", if cleared { "complete" } else { "found nothing to clear" }),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("scuttle") => {
            let n = scuttle_all_ghost_fleets(world);
            print_dashboard_panel(
                "GHOSTFLEET",
                &format!("Scuttled {n} ghost fleet(s). The phantom orders die with their ships."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("buildup") => {
            if let Some(v) = parts.get(2).and_then(|v| v.parse::<f32>().ok()) {
                set_scrapcode_buildup(world, v);
                print_dashboard_panel(
                    "GHOSTFLEET",
                    &format!("Scrapcode buildup set to {v:.1}. Past 100.0, phantom sub-routines start lifting ghost fleets."),
                    Some(comfy_table::Color::Yellow),
                    None,
                );
            } else {
                println!("Usage: ghostfleet buildup <n>");
            }
        }
        _ => {
            let status = phantom_subroutine_status_label(world);
            let mut lines = String::new();
            let mut q = world.query::<(&FleetOrders, &GhostFleet)>();
            for (orders, ghost) in q.iter(world) {
                lines.push_str(&format!("\n- fuel={} order: {}", ghost.fuel, orders.describe()));
            }
            if lines.is_empty() { lines = "\n- none loose".to_string(); }
            print_dashboard_panel(
                "GHOSTFLEET",
                &format!("Phantom sub-routines: {status}{lines}\nCommands: `ghostfleet spawn`, `ghostfleet defrag`, `ghostfleet scuttle`, `ghostfleet buildup <n>`"),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 469: Galactic Council controls (headless `council`).
/// `council` panel | `council propose <resolution>` |
/// `council breach <resolution>` | `council comply <resolution>` |
/// `council defy`. Resolutions: `banstripmining`, `universalrights`.
/// Ballots/breach/defiance apply synchronously through the council
/// module's world helpers; trade sanctions land on the next tick via
/// the scheduled enforcement system.
fn handle_council_command(world: &mut World, parts: &[&str]) {
    use scale::layer3::council::{
        council_status_label, defy_council, mark_council_breach, run_council_ballot, Resolution,
        PLAYER_FACTION_ID,
    };
    match parts.get(1).copied() {
        Some("propose") => {
            let Some(resolution) = parts.get(2).and_then(|raw| Resolution::parse(raw)) else {
                println!("Usage: council propose <banstripmining|universalrights>");
                return;
            };
            let is_law = run_council_ballot(world, resolution);
            println!(
                "Ballot on '{}': {}. {}",
                resolution.name(),
                if is_law { "ADOPTED as binding law" } else { "rejected" },
                council_status_label(world)
            );
        }
        Some("breach") | Some("comply") => {
            let breaching = parts.get(1).copied() == Some("breach");
            let Some(resolution) = parts.get(2).and_then(|raw| Resolution::parse(raw)) else {
                println!("Usage: council breach|comply <banstripmining|universalrights>");
                return;
            };
            mark_council_breach(world, PLAYER_FACTION_ID, resolution, breaching);
            println!(
                "Colony {} breach of '{}'. {}",
                if breaching { "is now in" } else { "has cleared its" },
                resolution.name(),
                council_status_label(world)
            );
        }
        Some("defy") => {
            defy_council(world, PLAYER_FACTION_ID);
            println!(
                "The colony has openly DEFIED the Galactic Council. {}",
                council_status_label(world)
            );
        }
        _ => {
            println!("{}", council_status_label(world));
            println!("Commands: `council propose <banstripmining|universalrights>`, `council breach <resolution>`, `council comply <resolution>`, `council defy`. Watch STATS council=.");
        }
    }
}

/// Spec 470: Biometric Identity Theft controls (headless `biometric`).
/// `biometric` panel | `biometric steal` | `biometric loot` |
/// `biometric sweep` | `biometric security <0..1>`. Steal/loot/sweep
/// apply synchronously through the biometric module world helpers;
/// theft respects the security threshold and sweeps require high
/// security, exactly as in the scheduled systems.
fn handle_biometric_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::social::biometric_theft::{
        biometric_status_label, ensure_biometric_demo, run_biometric_theft,
        run_security_sweep, run_unauthorized_access, ColonySecurity,
    };
    match parts.get(1).copied() {
        Some("steal") => {
            let _ = ensure_biometric_demo(world);
            let stolen = run_biometric_theft(world);
            println!("Biometric theft pass: {stolen} signature(s) stolen. {}", biometric_status_label(world));
        }
        Some("loot") => {
            let accesses = run_unauthorized_access(world);
            println!("Stolen-identity access pass: {accesses} locked target(s) accessed. {}", biometric_status_label(world));
        }
        Some("sweep") => {
            let found = run_security_sweep(world);
            println!("Security sweep: {found} stolen identit(ies) discovered; holders are Wanted. {}", biometric_status_label(world));
        }
        Some("security") => {
            let Some(level) = parts.get(2).and_then(|v| v.parse::<f32>().ok()) else {
                println!("Usage: biometric security <0..1>");
                return;
            };
            world.init_resource::<ColonySecurity>();
            *world.resource_mut::<ColonySecurity>() = ColonySecurity::new(level);
            println!("{}", biometric_status_label(world));
        }
        _ => {
            let _ = ensure_biometric_demo(world);
            println!("{}", biometric_status_label(world));
            println!("Commands: `biometric steal`, `biometric loot`, `biometric sweep`, `biometric security <0..1>`. Watch STATS biometric=.");
        }
    }
}

/// Spec 468: Escape Velocity Economics controls (headless `escape`).
/// `launch` panel | `launch ore [tons]` | `launch chips [tons]` |
/// `launch skyhook ore [tons]` — queue a manifest launch for the next
/// tick, printing Launch Cost vs Cargo Value first (spec UI criterion).
fn handle_escape_command(world: &mut World, parts: &[&str]) {
    use bevy_ecs::event::Events;
    use scale::layer1::resources::ResourceType;
    use scale::layer2::trade::escape_velocity::{
        calculate_launch_cost, escape_status_label, CargoItem, LaunchShipEvent, TradeManifest,
    };

    let via_skyhook = parts.get(1).copied() == Some("skyhook");
    let kind = if via_skyhook {
        parts.get(2).copied()
    } else {
        parts.get(1).copied()
    };
    let tons_arg = if via_skyhook {
        parts.get(3)
    } else {
        parts.get(2)
    };

    match kind {
        Some("ore") | Some("chips") => {
            let (manifest, label) = if kind == Some("ore") {
                let tons = tons_arg
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(100.0)
                    .max(0.0);
                (
                    TradeManifest {
                        items: vec![CargoItem::from_resource(ResourceType::Ore, tons)],
                    },
                    format!("{tons:.0} units of raw ore"),
                )
            } else {
                let tons = tons_arg
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(5.0)
                    .max(0.0);
                (
                    TradeManifest {
                        items: vec![CargoItem {
                            mass: tons,
                            value: tons * 1000.0,
                        }],
                    },
                    format!("{tons:.0} tons of refined chips"),
                )
            };
            world.init_resource::<scale::layer2::syzygy::PlanetaryGravity>();
            let (cost, profit) = {
                let gravity = world.resource::<scale::layer2::syzygy::PlanetaryGravity>();
                (
                    calculate_launch_cost(gravity, &manifest),
                    manifest.launch_profit(gravity),
                )
            };
            let value = manifest.total_value();
            let entity = if via_skyhook {
                world
                    .spawn((
                        manifest,
                        scale::layer2::skyhooks::Skyhook {
                            is_damaged: false,
                            active_window: true,
                        },
                    ))
                    .id()
            } else {
                world.spawn(manifest).id()
            };
            world.init_resource::<Events<LaunchShipEvent>>();
            world
                .resource_mut::<Events<LaunchShipEvent>>()
                .send(LaunchShipEvent {
                    manifest_entity: entity,
                });
            let verdict = if via_skyhook {
                "skyhook tether: no fuel cost — the gravity-mass penalty is bypassed".to_string()
            } else if profit > 0.0 {
                format!(
                    "profitable: value {value:.0} cr vs launch cost {cost:.0} fuel = {profit:+.0}"
                )
            } else {
                format!("UNPROFITABLE at this gravity: value {value:.0} cr vs launch cost {cost:.0} fuel = {profit:+.0} — refine it first, or wait for a low-G window")
            };
            print_dashboard_panel(
                "LAUNCH QUEUED",
                &format!("Manifest queued: {label}. It lifts on the next tick.\n{verdict}"),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
        _ => {
            let status = escape_status_label(world);
            world.init_resource::<scale::layer2::syzygy::PlanetaryGravity>();
            let (ore_line, chips_line) = {
                let gravity = world.resource::<scale::layer2::syzygy::PlanetaryGravity>();
                let ore = TradeManifest {
                    items: vec![CargoItem::from_resource(ResourceType::Ore, 100.0)],
                };
                let chips = TradeManifest {
                    items: vec![CargoItem {
                        mass: 5.0,
                        value: 5000.0,
                    }],
                };
                (
                    format!(
                        "100 units raw ore: mass {:.0} t, value {:.0} cr, launch {:.0} fuel, profit {:+.0}",
                        ore.total_mass(),
                        ore.total_value(),
                        calculate_launch_cost(gravity, &ore),
                        ore.launch_profit(gravity),
                    ),
                    format!(
                        "5 t refined chips: mass {:.0} t, value {:.0} cr, launch {:.0} fuel, profit {:+.0}",
                        chips.total_mass(),
                        chips.total_value(),
                        calculate_launch_cost(gravity, &chips),
                        chips.launch_profit(gravity),
                    ),
                )
            };
            print_dashboard_panel(
                "ESCAPE VELOCITY ECONOMICS",
                &format!(
                    "Escape velocity economics: {status}\nLaunch cost = 100 + mass x gravity x 10. Heavy raw exports die on high-G worlds; refine into light, dear goods.\n{ore_line}\n{chips_line}\nCommands: `escape ore [tons]`, `escape chips [tons]`, `escape skyhook ore [tons]` (tethered: free). Gravity follows planetary quirks (`quirk high_gravity`) and syzygy windows."
                ),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 467: Psychic Background Radiation controls (headless `psychic`).
/// `psychic` panel | `psychic set <0..1>` | `psychic clear` |
/// `psychic nebula`.
fn handle_psychic_command(world: &mut World, parts: &[&str]) {
    use scale::layer2::environment::{
        force_psychic_passage, psychic_status_label, set_psychic_override,
    };
    world.init_resource::<scale::layer2::environment::PsychicBackground>();
    match parts.get(1).copied() {
        Some("set") => {
            if let Some(v) = parts.get(2).and_then(|v| v.parse::<f32>().ok()) {
                set_psychic_override(world, Some(v));
                print_dashboard_panel(
                    "PSYCHIC",
                    &format!("Psychic background override held at {v:.2}. Sleep will thin and stress will climb while it holds. `psychic clear` releases it back to the nebula cycle."),
                    Some(comfy_table::Color::Magenta),
                    None,
                );
            } else {
                println!("Usage: psychic set <0..1>");
            }
        }
        Some("clear") | Some("auto") => {
            set_psychic_override(world, None);
            let status = psychic_status_label(world);
            print_dashboard_panel(
                "PSYCHIC",
                &format!("Override released. Psychic background: {status}."),
                Some(comfy_table::Color::Green),
                None,
            );
        }
        Some("nebula") => {
            force_psychic_passage(world);
            print_dashboard_panel(
                "PSYCHIC",
                "The planet's course bends toward a psychic nebula. The next tick crosses the edge: expect a Major chronicle, thin sleep, and fraying nerves.",
                Some(comfy_table::Color::Magenta),
                None,
            );
        }
        _ => {
            let status = psychic_status_label(world);
            print_dashboard_panel(
                "PSYCHIC",
                &format!("Psychic background radiation: {status}\nWhile intensity is high, pops lose rest to nightmares, housing sleep restores less, and stress accrues toward real breakdowns. Void-Touched pops hear it twice as loud.\nCommands: `psychic set <0..1>`, `psychic clear`, `psychic nebula`"),
                Some(comfy_table::Color::Cyan),
                None,
            );
        }
    }
}

/// Spec 475: declare an outbreak, infecting the first pop (severity 50).
fn handle_outbreak_command(world: &mut World) {
    use scale::layer1::biology::epidemic_denial::start_outbreak;
    let pops: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<scale::layer1::pop::Pop>>();
        q.iter(world).collect()
    };
    match pops.first() {
        Some(&pop) => {
            start_outbreak(world, pop, 50.0);
            println!("OUTBREAK declared; infected pop {}", pop.index());
        }
        None => println!("OUTBREAK failed: no pops"),
    }
}

/// Spec 475: `infect [n]` — infect the first n pops and declare an outbreak.
fn handle_infect_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::biology::epidemic_denial::{start_outbreak, Infection};
    let n: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let pops: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<scale::layer1::pop::Pop>>();
        q.iter(world).take(n.max(1)).collect()
    };
    let mut count = 0;
    for (i, pop) in pops.iter().enumerate() {
        if i == 0 {
            if start_outbreak(world, *pop, 50.0) {
                count += 1;
            }
        } else {
            world.entity_mut(*pop).insert(Infection { severity: 50.0 });
            count += 1;
        }
    }
    println!("INFECTED {count} pop(s); outbreak active");
}

/// Spec 475: `denial` — print the epidemic-denial census.
fn print_denial(world: &mut World) {
    let c = scale::layer1::biology::epidemic_denial::denial_census(world);
    println!(
        "DENIAL outbreak={} infected={} deniers={} deniers_total={} forced_quarantine_events={}",
        c.outbreak, c.infected, c.deniers, c.deniers_total, c.forced_events
    );
}

/// Spec 478: `sunspot [peak] [ticks]` / `sunspot clear` — induce or end
/// an artificial sunspot; `sunspots` prints the panel.
fn handle_sunspot_command(world: &mut World, parts: &[&str]) {
    use scale::layer1::environment::artificial_sunspots::{
        ArtificialSunspot, DEFAULT_SUNSPOT_DURATION, DEFAULT_SUNSPOT_PEAK,
    };
    if world.get_resource::<ArtificialSunspot>().is_none() {
        world.insert_resource(ArtificialSunspot::default());
    }
    if parts.get(1) == Some(&"clear") {
        world.resource_mut::<ArtificialSunspot>().clear();
        println!("SUNSPOT cleared (intensity will decay)");
        return;
    }
    let peak: f32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_SUNSPOT_PEAK);
    let duration: u32 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_SUNSPOT_DURATION);
    world.resource_mut::<ArtificialSunspot>().trigger(peak, duration);
    println!("SUNSPOT induced peak={peak:.2} duration={duration}");
}

fn print_sunspot_panel(world: &mut World) {
    use scale::layer1::environment::artificial_sunspots::sunspot_stats_label;
    let label = sunspot_stats_label(world);
    let exposed = {
        let mut q = world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::prelude::With<scale::layer1::environment::artificial_sunspots::OutdoorExposure>>();
        q.iter(world).count()
    };
    print_dashboard_panel(
        "ARTIFICIAL SUNSPOTS",
        &format!("sunspot={label} exposed_pops={exposed}"),
        Some(comfy_table::Color::Yellow),
        Some(comfy_table::Attribute::Bold),
    );
}
