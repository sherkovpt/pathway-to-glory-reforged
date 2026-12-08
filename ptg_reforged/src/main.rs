#![allow(dead_code)]
// Funções de desenho/combate recebem muito contexto (posição, assets, estado); tipos-tuplo usados em caches internos.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]

mod assets;
mod audio;
mod cli;
mod game;
mod hd_pipeline;
mod render;
mod ui;

use assets::gamedata::GameDatabase;
use assets::pak::PakArchive;
use assets::tee::TeeLevel;
use audio::AudioManager;
use game::ai::TacticalAi;
use game::campaign::{CampaignSave, MissionDebriefSummary};
use game::unit::{Faction, Stance};
use game::world::{BattleOutcome, BattleWorld, GameMode, SoundEvent};
use macroquad::prelude::*;
use render::battle_renderer::{
    render_battlefield, ActionMode, BattleCamera, LockUiAction, TargetLock, TerrainRenderCache,
};
use render::slideshow::SlideshowPlayer;
use render::RenderAssets;
use ui::{
    draw_battle_hud, draw_big_battle_map, draw_campaign_screen, draw_help_overlay,
    draw_hotseat_handoff_screen, draw_language_select_screen, draw_pause_menu,
    draw_skirmish_screen, draw_title_screen, HudAction, MenuAction, PauseAction,
};

fn window_conf() -> macroquad::conf::Conf {
    macroquad::conf::Conf {
        miniquad_conf: miniquad::conf::Conf {
            window_title: "Pathway to Glory — Reforged (4x HD 16:9)".to_string(),
            // Clean 16:9 windowed fallback size (fits 150% DPI desktop cleanly if F11 exits fullscreen)
            window_width: if std::env::var_os("PTG_UI_SHOTS").is_some() { 1600 } else { 1200 },
            window_height: if std::env::var_os("PTG_UI_SHOTS").is_some() { 900 } else { 675 },
            window_resizable: true,
            high_dpi: std::env::var_os("PTG_UI_SHOTS").is_none(),
            // Native 1920x1080 Full HD borderless popup avoids Windows DWM oversized-window clamping flicker!
            fullscreen: std::env::var_os("PTG_UI_SHOTS").is_none(),
            // sample_count = 0 selects the clean non-MSAA double-buffered WGL pixel format on Windows!
            sample_count: 0,
            platform: miniquad::conf::Platform {
                swap_interval: Some(1),
                ..Default::default()
            },
            // Same emblem as the exe icon (res/ptg.ico), for the title bar and taskbar.
            icon: Some(miniquad::conf::Icon {
                small: *include_bytes!("../res/icon_16.rgba"),
                medium: *include_bytes!("../res/icon_32.rgba"),
                big: *include_bytes!("../res/icon_64.rgba"),
            }),
        },
        // Generous batch buffers prevent mid-frame vertex buffer splits & draw-call flicker
        draw_call_vertex_capacity: 65536,
        draw_call_index_capacity: 98304,
        ..Default::default()
    }
}

enum AppScreen {
    LanguageSelect,
    Intro,
    Title,
    Campaign,
    Skirmish,
    Battle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
enum SlideshowNext {
    ToTitle,
    ToCampaignBattle(usize),
    ToCredits,
}

fn main() {
    // Launcher modes (`--check-data`, `--generate-hd`) run without opening the game window.
    if let Some(code) = cli::run_from_args() {
        std::process::exit(code);
    }
    macroquad::Window::from_config(window_conf(), game_main());
}

async fn game_main() {
    let pak = match PakArchive::locate_and_open() {
        Ok(p) => p,
        Err(e) => {
            loop {
                clear_background(BLACK);
                draw_text(format!("ERROR: {}", e), 40.0, 80.0, 28.0, RED);
                draw_text(
                    "Place system/apps/6r72/data.pak alongside the executable.",
                    40.0,
                    120.0,
                    22.0,
                    WHITE,
                );
                next_frame().await;
            }
        }
    };

    let mut db = GameDatabase::load(&pak);
    let mut save = CampaignSave::load_or_create(&db);
    if save.language != db.language {
        db.set_language(&pak, save.language);
    }
    let mut assets = RenderAssets::new();
    let mut audio = AudioManager::new();

    // Preload all common UI & combat SFX + Main Theme once at startup (eliminates mid-frame async flicker!)
    audio.preload_common(&pak).await;

    // Authentic Pathway to Glory boot sequence: Language & Squad Voice Select -> Original Intro Slideshow -> Title!
    let mut screen = AppScreen::LanguageSelect;
    let mut slideshow: Option<SlideshowPlayer> = None;
    let mut slideshow_next = SlideshowNext::ToTitle;
    let mut launch_campaign_battle: Option<usize> = None;
    let mut selected_campaign: usize = save
        .unlocked_mission
        .min(db.sp_missions.len().saturating_sub(1));
    let mut briefing_scroll: usize = 0;
    let mut selected_skirmish: usize = 0;
    let mut skirmish_brief_scroll: usize = 0;
    let mut skirmish_hotseat = false;
    let mut skirmish_faction = Faction::Allies;
    let mut is_fullscreen = true;

    let mut world: Option<BattleWorld> = None;
    let mut terrain: Option<TerrainRenderCache> = None;
    let mut cam = BattleCamera::new(0.0, 0.0);
    let mut ai = TacticalAi::new();
    let mut action_mode = ActionMode::Move;
    let mut target_lock: Option<TargetLock> = None;
    let mut show_big_map = false;
    let mut show_pause_menu = false;
    let mut show_help_overlay = false;
    let mut show_hotseat_handoff = false;
    let mut confirm_quit_battle = false;
    let mut outcome_recorded = false;
    let mut last_debrief: Option<MissionDebriefSummary> = None;
    let mut end_turn_confirm_timer: f32 = 0.0;

    // Deferred async audio queue (processed strictly AFTER next_frame().await so drawing NEVER stalls or flickers!)
    let mut pending_music: Option<String> = None;
    let mut pending_music_once: Option<String> = None;
    let mut pending_sounds: Vec<SoundEvent> = Vec::new();

    // Dev-only: `PTG_UI_SHOTS=<dir>` walks every menu, saves PNG screenshots and exits.
    let ui_shots_dir: Option<String> = std::env::var("PTG_UI_SHOTS").ok();
    let mut shot_frame: u32 = 0;
    let mut shot_start_skirmish = false;
    if ui_shots_dir.is_some() && !audio.muted {
        audio.toggle_mute();
    }

    let mut shot_cpu_ms: Vec<f32> = Vec::new();
    // Dev: `PTG_SHOT_REC=<dir>` (with `PTG_UI_SHOTS`) records a scripted battle scene frame by frame
    // at a fixed 1/30 s step (README GIF). Frames `REC_START..REC_END` are written as PNGs.
    let shot_rec_dir: Option<String> = ui_shots_dir.as_ref().and_then(|_| std::env::var("PTG_SHOT_REC").ok());
    const REC_START: u32 = 300;
    const REC_END: u32 = 600;
    loop {
        let frame_t0 = std::time::Instant::now();
        let dt = if shot_rec_dir.is_some() && shot_frame >= 262 { 1.0 / 30.0 } else { get_frame_time().min(0.05) };
        if ui_shots_dir.is_some() {
            match shot_frame {
                45 => screen = AppScreen::Title,
                90 => show_help_overlay = true,
                135 => {
                    show_help_overlay = false;
                    screen = AppScreen::Campaign;
                }
                180 => screen = AppScreen::Skirmish,
                225 => match std::env::var("PTG_SHOT_CAMPAIGN").ok().and_then(|v| v.parse::<usize>().ok()) {
                    Some(mi) => launch_campaign_battle = Some(mi),
                    None => shot_start_skirmish = true,
                },
                260 => {
                    // Dev: `PTG_SHOT_CAM=x,y` points the battle captures at a world position.
                    if let Some((x, y)) = std::env::var("PTG_SHOT_CAM").ok().and_then(|v| {
                        let (a, b) = v.split_once(',')?;
                        Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
                    }) {
                        cam = BattleCamera::new(x, y);
                    }
                }
                300 if shot_rec_dir.is_none() => cam.zoom = 4.5,
                314 if shot_rec_dir.is_none() => cam.zoom = render::battle_renderer::DEFAULT_ZOOM,
                320 if shot_rec_dir.is_none() => show_pause_menu = true,
                365 if shot_rec_dir.is_none() => show_pause_menu = false,
                366 if shot_rec_dir.is_none() => show_big_map = true,
                _ => {}
            }
        }

        // Global hotkeys
        if is_key_pressed(KeyCode::F2) {
            assets.filter_mode = assets.filter_mode.toggle();
        }
        if is_key_pressed(KeyCode::F3) {
            audio.toggle_mute();
        }
        if is_key_pressed(KeyCode::F11) {
            is_fullscreen = !is_fullscreen;
            set_fullscreen(is_fullscreen);
        }

        // Strict synchronous render pass (ZERO `.await` inside match!)
        let mut quit_requested = false;
        let mut desired_move_loop: Option<&'static str> = None;
        match screen {
            AppScreen::LanguageSelect => {
                let mut l_act = draw_language_select_screen(&pak, &db, &mut assets, &save);
                if matches!(l_act, MenuAction::None) {
                    if is_key_pressed(KeyCode::Escape) {
                        l_act = MenuAction::ConfirmSkipIntro;
                    } else if is_key_pressed(KeyCode::Enter) {
                        l_act = MenuAction::ConfirmStartIntro;
                    }
                }
                match l_act {
                    MenuAction::SelectLanguage(lang) => {
                        audio.play_fx_now("menu_move");
                        db.set_language(&pak, lang);
                        save.language = lang;
                        save.save_to_disk();
                    }
                    MenuAction::SelectSquadNation(nat) => {
                        audio.play_fx_now("menu_select");
                        save.apply_squad_nation(&nat, &db);
                        if let Some(first_s) = save.roster.first() {
                            pending_sounds.push(SoundEvent::Voice {
                                dir: first_s.voice_dir.clone(),
                                kind: "move".into(),
                            });
                        }
                    }
                    MenuAction::CyclePlatoonTag(delta) => {
                        audio.play_fx_now("menu_move");
                        save.cycle_platoon_tag(delta);
                    }
                    MenuAction::ConfirmStartIntro => {
                        audio.play_fx_now("menu_select");
                        audio.stop_music();
                        slideshow = SlideshowPlayer::load(&pak, "data/slideshow/ptg_intro.txt");
                        slideshow_next = SlideshowNext::ToTitle;
                        if slideshow.is_some() {
                            screen = AppScreen::Intro;
                        } else {
                            pending_music = Some("sound/music/Main_theme.spc".into());
                            screen = AppScreen::Title;
                        }
                    }
                    MenuAction::ConfirmSkipIntro => {
                        audio.play_fx_now("menu_select");
                        pending_music = Some("sound/music/Main_theme.spc".into());
                        screen = AppScreen::Title;
                    }
                    _ => {}
                }
            }

            AppScreen::Intro => {
                if let Some(ref mut sl) = slideshow {
                    let (done, trig_music) = sl.update_and_draw(dt, &pak, &mut assets, db.language);
                    if let Some((mpath, looping)) = trig_music {
                        if looping {
                            pending_music = Some(mpath);
                            pending_music_once = None;
                        } else {
                            pending_music = None;
                            pending_music_once = Some(mpath);
                        }
                    }
                    if done {
                        audio.stop_music();
                        pending_music_once = None;
                        assets.clear_slideshow_cache();
                        slideshow = None;
                        match slideshow_next {
                            SlideshowNext::ToTitle => {
                                pending_music = Some("sound/music/Main_theme.spc".into());
                                screen = AppScreen::Title;
                            }
                            SlideshowNext::ToCampaignBattle(mi) => {
                                launch_campaign_battle = Some(mi);
                            }
                            SlideshowNext::ToCredits => {
                                if let Some(cr) = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt") {
                                    slideshow = Some(cr);
                                    slideshow_next = SlideshowNext::ToTitle;
                                } else {
                                    pending_music = Some("sound/music/Main_theme.spc".into());
                                    screen = AppScreen::Title;
                                }
                            }
                        }
                    }
                } else {
                    pending_music = Some("sound/music/Main_theme.spc".into());
                    screen = AppScreen::Title;
                }
            }

            AppScreen::Title => {
                let mut t_act = draw_title_screen(&pak, &db, &mut assets, &save, audio.muted, show_help_overlay);
                if show_help_overlay {
                    t_act = MenuAction::None;
                    let closed = draw_help_overlay(&pak, &db, &mut assets);
                    if closed || is_key_pressed(KeyCode::Escape) {
                        show_help_overlay = false;
                    }
                }
                match t_act {
                    MenuAction::OpenCampaign => {
                        audio.play_fx_now("menu_select");
                        briefing_scroll = 0;
                        screen = AppScreen::Campaign;
                    }
                    MenuAction::OpenSkirmish => {
                        audio.play_fx_now("menu_select");
                        screen = AppScreen::Skirmish;
                    }
                    MenuAction::OpenLanguageSelect => {
                        audio.play_fx_now("menu_move");
                        screen = AppScreen::LanguageSelect;
                    }
                    MenuAction::CyclePlatoonTag(delta) => {
                        audio.play_fx_now("menu_move");
                        save.cycle_platoon_tag(delta);
                    }
                    MenuAction::CycleSoldierBranch(ri) => {
                        audio.play_fx_now("change_weapon");
                        save.cycle_soldier_branch(ri);
                    }
                    MenuAction::OpenHelp => {
                        audio.play_fx_now("menu_select");
                        show_help_overlay = true;
                    }
                    MenuAction::WatchIntro => {
                        audio.play_fx_now("menu_select");
                        audio.stop_music();
                        slideshow = SlideshowPlayer::load(&pak, "data/slideshow/ptg_intro.txt");
                        slideshow_next = SlideshowNext::ToTitle;
                        if slideshow.is_some() {
                            screen = AppScreen::Intro;
                        }
                    }
                    MenuAction::WatchCredits => {
                        audio.play_fx_now("menu_select");
                        audio.stop_music();
                        slideshow = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt");
                        slideshow_next = SlideshowNext::ToTitle;
                        if slideshow.is_some() {
                            screen = AppScreen::Intro;
                        }
                    }
                    MenuAction::ToggleFilter => {
                        audio.play_fx_now("menu_move");
                        assets.filter_mode = assets.filter_mode.toggle();
                    }
                    MenuAction::ToggleMute => {
                        audio.toggle_mute();
                    }
                    MenuAction::Quit => quit_requested = true,
                    _ => {}
                }
            }

            AppScreen::Campaign => {
                let mut c_act = draw_campaign_screen(
                    &pak,
                    &db,
                    &mut assets,
                    &save,
                    &mut selected_campaign,
                    &mut briefing_scroll,
                );
                if matches!(c_act, MenuAction::None) {
                    if is_key_pressed(KeyCode::Escape) {
                        c_act = MenuAction::BackToTitle;
                    } else if is_key_pressed(KeyCode::Enter) {
                        c_act = MenuAction::StartCampaignMission(selected_campaign);
                    }
                }
                match c_act {
                    MenuAction::BackToTitle => {
                        audio.play_fx_now("menu_move");
                        screen = AppScreen::Title;
                    }
                    MenuAction::StartCampaignMission(mi) => {
                        audio.play_fx_now("menu_select");
                        // Play authentic per-mission briefing slideshow (`data/slideshow/sp_level{N}.txt`) before battle!
                        let ss_path = format!("data/slideshow/sp_level{}.txt", mi + 1);
                        if let Some(sl) = SlideshowPlayer::load(&pak, &ss_path) {
                            audio.stop_music();
                            slideshow = Some(sl);
                            slideshow_next = SlideshowNext::ToCampaignBattle(mi);
                            screen = AppScreen::Intro;
                        } else {
                            launch_campaign_battle = Some(mi);
                        }
                    }
                    _ => {}
                }
            }

            AppScreen::Skirmish => {
                let mut s_act = draw_skirmish_screen(
                    &pak,
                    &db,
                    &mut assets,
                    &mut selected_skirmish,
                    &mut skirmish_hotseat,
                    &mut skirmish_faction,
                    &mut skirmish_brief_scroll,
                );
                if shot_start_skirmish {
                    shot_start_skirmish = false;
                    s_act = MenuAction::StartSkirmish {
                        map_idx: selected_skirmish,
                        hotseat: false,
                        player_faction: Faction::Allies,
                    };
                }
                if matches!(s_act, MenuAction::None) {
                    if is_key_pressed(KeyCode::Escape) {
                        s_act = MenuAction::BackToTitle;
                    } else if is_key_pressed(KeyCode::Enter) {
                        s_act = MenuAction::StartSkirmish {
                            map_idx: selected_skirmish,
                            hotseat: skirmish_hotseat,
                            player_faction: skirmish_faction,
                        };
                    }
                }
                match s_act {
                    MenuAction::BackToTitle => {
                        audio.play_fx_now("menu_move");
                        screen = AppScreen::Title;
                    }
                    MenuAction::StartSkirmish {
                        map_idx,
                        hotseat,
                        player_faction,
                    } => {
                        audio.play_fx_now("menu_select");
                        if let Some(mp) = db.mp_maps.get(map_idx) {
                            let path = format!("levels/{}", mp.level_file);
                            if let Some(raw) = pak.read_path(&path) {
                                if let Some(lvl) = TeeLevel::parse(&mp.level_file, &raw) {
                                    let mode = if hotseat {
                                        GameMode::Hotseat2P
                                    } else {
                                        GameMode::SkirmishAi
                                    };
                                    assets.clear_level_caches();
                                    let bw = BattleWorld::load(
                                        lvl,
                                        mode,
                                        player_faction,
                                        &save.roster,
                                        6,
                                        &pak,
                                        &db,
                                        &mut assets,
                                    );
                                    let tr = TerrainRenderCache::build(&bw, &pak, &mut assets);
                                    assets.reset_minimap();
                                    if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                                        cam = BattleCamera::new(su.x, su.y);
                                    }
                                    world = Some(bw);
                                    terrain = Some(tr);
                                    ai.reset();
                                    action_mode = ActionMode::Move;
                                    target_lock = None;
                                    show_big_map = false;
                                    show_pause_menu = false;
                                    show_help_overlay = false;
                                    show_hotseat_handoff = false;
                                    confirm_quit_battle = false;
                                    cam.dragging = false;
                                    outcome_recorded = false;
                                    last_debrief = None;
                                    end_turn_confirm_timer = 0.0;
                                    pending_music = Some("sound/music/Multiplayer_Act_1.spc".into());
                                    screen = AppScreen::Battle;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            AppScreen::Battle => {
                clear_background(Color::new(0.05, 0.06, 0.05, 1.0));
                let mut exit_to_menu = false;
                let mut next_mission_idx: Option<usize> = None;

                if let (Some(bw), Some(tr)) = (world.as_mut(), terrain.as_ref()) {
                    if !outcome_recorded {
                        if let BattleOutcome::Victory(winner) = bw.outcome {
                            outcome_recorded = true;
                            if let GameMode::Campaign(mi) = bw.mode {
                                last_debrief = Some(save.record_mission_result(
                                    mi,
                                    winner == Faction::Allies,
                                    &bw.units,
                                    &db,
                                ));
                            } else {
                                last_debrief = None;
                            }
                        }
                    }
                    if end_turn_confirm_timer > 0.0 {
                        end_turn_confirm_timer = (end_turn_confirm_timer - dt).max(0.0);
                    }

                    // Authentic Hotseat 2P `bg-nextturn.tc` Fog-of-War privacy handoff screen!
                    if show_hotseat_handoff && bw.outcome == BattleOutcome::Ongoing {
                        pending_sounds.append(&mut bw.sound_queue);
                        if draw_hotseat_handoff_screen(
                            &pak,
                            &db,
                            &mut assets,
                            bw.active_faction,
                            bw.turn_number,
                        ) {
                            show_hotseat_handoff = false;
                            audio.play_fx_now("turn_start");
                        }
                        // Exit Battle arm cleanly so normal `next_frame().await` & audio drain still execute!
                        desired_move_loop = None;
                    } else {

                    let modal_open = show_big_map
                        || show_pause_menu
                        || show_help_overlay
                        || bw.outcome != BattleOutcome::Ongoing;
                    if !modal_open {
                        cam.update_controls(
                            dt,
                            bw.level.min_x as f32,
                            bw.level.min_y as f32,
                            bw.level.max_x as f32,
                            bw.level.max_y as f32,
                            target_lock.is_some(),
                        );

                        bw.update(dt, &db);
                    } else {
                        cam.dragging = false;
                    }

                    // Clear stale target lock if shooter/target died or turn changed
                    if let Some(ref tl) = target_lock {
                        let invalid = bw.selected_unit != Some(tl.shooter_idx)
                            || bw.units.get(tl.shooter_idx).map(|u| !u.alive || u.faction != bw.active_faction).unwrap_or(true)
                            || tl.target_unit.and_then(|ti| bw.units.get(ti)).map(|u| !u.alive).unwrap_or(false);
                        if invalid {
                            target_lock = None;
                        }
                    }

                    let is_ai_turn = !modal_open
                        && bw.outcome == BattleOutcome::Ongoing
                        && (bw.allied_ai_phase
                            || (bw.mode != GameMode::Hotseat2P
                                && bw.active_faction != bw.player_faction));
                    let prev_active_fac = bw.active_faction;
                    let prev_ai_phase = bw.allied_ai_phase;
                    if is_ai_turn {
                        target_lock = None;
                        ai.update(bw, &db, dt);
                        if let Some((fx, fy)) = ai.focus_target {
                            cam.smooth_focus(fx, fy, dt);
                        }
                    }
                    // Auto-recover if selected soldier died (e.g. Overwatch / bleed) and smoothly focus camera when human turn starts!
                    let human_now = bw.outcome == BattleOutcome::Ongoing
                        && !bw.allied_ai_phase
                        && (bw.mode == GameMode::Hotseat2P || bw.active_faction == bw.player_faction);
                    if human_now {
                        let sel_dead = bw
                            .selected_unit
                            .and_then(|i| bw.units.get(i))
                            // A soldier that just died is re-selected by the world after the death
                            // animation (`DEAD_ANIM_DELAY`), not instantly here.
                            .map(|u| u.alive && (!u.is_operational() || u.faction != bw.active_faction || u.is_ai_controlled))
                            .unwrap_or(true);
                        if sel_dead {
                            bw.selected_unit = bw.units.iter().position(|u| {
                                u.is_operational() && u.faction == bw.active_faction && !u.is_ai_controlled
                            });
                        }
                        if bw.active_faction != prev_active_fac || prev_ai_phase {
                            if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                                cam.x = su.x;
                                cam.y = su.y;
                            }
                        }
                    }

                    pending_sounds.append(&mut bw.sound_queue);
                    if !show_pause_menu && bw.outcome == BattleOutcome::Ongoing {
                        desired_move_loop = bw.active_movement_loop_fx();
                    }

                    let (mx, my) = mouse_position();
                    let mut hover_world = cam.screen_to_world(mx, my);
                    // Dev: `PTG_SHOT_HOVER=x,y` fixes the hovered world point during UI captures.
                    if ui_shots_dir.is_some() {
                        if let Some((hx, hy)) = std::env::var("PTG_SHOT_HOVER").ok().and_then(|v| {
                        let (a, b) = v.split_once(',')?;
                        Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
                    }) {
                            hover_world = vec2(hx, hy);
                        }
                    }
                    let viewer = bw.view_faction();
                    let mut hover_unit = None;
                    let mut best_d = 24.0f32;
                    for (i, u) in bw.units.iter().enumerate() {
                        if !u.alive || u.mounted_in.is_some() || (u.faction != viewer && !u.spotted) {
                            continue;
                        }
                        let d = ((u.x - hover_world.x).powi(2) + (u.y - hover_world.y).powi(2))
                            .sqrt();
                        let pick_r = if u.is_vehicle { 34.0 } else { 20.0 };
                        if d < pick_r && d < best_d {
                            best_d = d;
                            hover_unit = Some(i);
                        }
                    }

                    let mouse_in_hud_pre = modal_open
                        || my <= 48.0
                        || my >= screen_height() - 166.0
                        || (mx >= screen_width() - 214.0
                            && mx <= screen_width() - 14.0
                            && (58.0..=288.0).contains(&my));

                    // Guarantee camera viewport NEVER reveals empty void outside the tactical map bounds!
                    cam.clamp_to_bounds(
                        bw.level.min_x as f32,
                        bw.level.min_y as f32,
                        bw.level.max_x as f32,
                        bw.level.max_y as f32,
                    );

                    let lock_ui_act = render_battlefield(
                        bw,
                        tr,
                        &cam,
                        &pak,
                        &db,
                        &mut assets,
                        action_mode,
                        target_lock.as_ref(),
                        hover_world,
                        hover_unit,
                        mouse_in_hud_pre,
                    );

                    let overlay_active = show_big_map
                        || show_pause_menu
                        || show_help_overlay
                        || bw.outcome != BattleOutcome::Ongoing;
                    let (hud_act, mouse_in_hud) = draw_battle_hud(
                        bw,
                        &mut cam,
                        &pak,
                        &db,
                        &mut assets,
                        action_mode,
                        audio.muted,
                        overlay_active,
                        target_lock.is_some(),
                        last_debrief.as_ref(),
                    );

                    let can_order = !modal_open
                        && !is_ai_turn
                        && bw.outcome == BattleOutcome::Ongoing
                        && !bw.any_unit_moving();
                    let mut just_opened_big_map = false;
                    let mut just_opened_pause = false;
                    match hud_act {
                        HudAction::SelectUnit(ui) if can_order => {
                            bw.selected_unit = Some(ui);
                            target_lock = None;
                            cam.x = bw.units[ui].x;
                            cam.y = bw.units[ui].y;
                            audio.play_fx_now("soldier_select");
                        }
                        HudAction::SetActionMode(m) if can_order => {
                            target_lock = None;
                            action_mode = m;
                        }
                        HudAction::SetStance(st) if can_order => {
                            target_lock = None;
                            if let Some(si) = bw.selected_unit {
                                bw.change_stance(si, st);
                            }
                        }
                        HudAction::SelectWeapon(wi) if can_order => {
                            target_lock = None;
                            if let Some(si) = bw.selected_unit {
                                if wi < bw.units[si].weapons.len() {
                                    bw.units[si].active_weapon = wi;
                                    bw.units[si].aim_extra_ap = 0;
                                    action_mode = ActionMode::Fire;
                                    audio.play_fx_now("change_weapon");
                                }
                            }
                        }
                        HudAction::CycleAimBonus if can_order => {
                            if let Some(ref mut tl) = target_lock {
                                if let Some(su) = bw.units.get(tl.shooter_idx) {
                                    let min_ap = su.active_weapon_def(&db).map(|w| w.min_ap).unwrap_or(2);
                                    if tl.spend_ap < su.ap {
                                        tl.spend_ap += 1;
                                    } else {
                                        tl.spend_ap = min_ap;
                                    }
                                    audio.play_fx_now("menu_move");
                                }
                            } else if let Some(si) = bw.selected_unit {
                                let u = &mut bw.units[si];
                                u.aim_extra_ap = (u.aim_extra_ap + 1) % 8;
                                action_mode = ActionMode::Fire;
                            }
                        }
                        HudAction::Reload if can_order => {
                            target_lock = None;
                            if let Some(si) = bw.selected_unit {
                                bw.reload_weapon(si);
                            }
                        }
                        HudAction::MountOrDismount if can_order => {
                            target_lock = None;
                            if let Some(si) = bw.selected_unit {
                                if let Some(next_i) = bw.mount_or_dismount(si) {
                                    bw.selected_unit = Some(next_i);
                                    action_mode = ActionMode::Move;
                                }
                            }
                        }
                        HudAction::ToggleBigMap => {
                            show_big_map = !show_big_map;
                            if show_big_map {
                                just_opened_big_map = true;
                            }
                        }
                        HudAction::EndTurn if can_order => {
                            target_lock = None;
                            bw.end_turn(&db);
                            ai.reset();
                            action_mode = ActionMode::Move;
                            if bw.mode == GameMode::Hotseat2P {
                                if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                                    cam.x = su.x;
                                    cam.y = su.y;
                                }
                                show_hotseat_handoff = true;
                            }
                        }
                        HudAction::SelectUnit(_)
                        | HudAction::SetActionMode(_)
                        | HudAction::SetStance(_)
                        | HudAction::SelectWeapon(_)
                        | HudAction::CycleAimBonus
                        | HudAction::Reload
                        | HudAction::MountOrDismount
                        | HudAction::EndTurn => {}
                        HudAction::ToggleFilter => {
                            assets.filter_mode = assets.filter_mode.toggle();
                        }
                        HudAction::ToggleMute => audio.toggle_mute(),
                        HudAction::OpenPauseMenu => {
                            target_lock = None;
                            show_big_map = false;
                            show_help_overlay = false;
                            confirm_quit_battle = false;
                            show_pause_menu = !show_pause_menu;
                            if show_pause_menu {
                                just_opened_pause = true;
                            }
                            audio.play_fx_now("menu_move");
                        }
                        HudAction::ExitBattle => {
                            target_lock = None;
                            exit_to_menu = true;
                        }
                        HudAction::NextCampaignMission => {
                            target_lock = None;
                            if let GameMode::Campaign(mi) = bw.mode {
                                next_mission_idx = Some(mi + 1);
                            }
                        }
                        HudAction::None => {}
                    }

                    if show_help_overlay {
                        let closed = draw_help_overlay(&pak, &db, &mut assets);
                        if closed || is_key_pressed(KeyCode::Escape) {
                            show_help_overlay = false;
                        }
                    } else if show_pause_menu {
                        if is_key_pressed(KeyCode::Escape) {
                            show_pause_menu = false;
                            confirm_quit_battle = false;
                        } else {
                            match draw_pause_menu(
                                &pak,
                                &db,
                                &mut assets,
                                audio.muted,
                                &mut confirm_quit_battle,
                                !just_opened_pause,
                                matches!(bw.mode, GameMode::Campaign(_)),
                            ) {
                                PauseAction::Resume => {
                                    audio.play_fx_now("menu_move");
                                    show_pause_menu = false;
                                }
                                PauseAction::OpenBigMap => {
                                    audio.play_fx_now("menu_select");
                                    show_pause_menu = false;
                                    show_big_map = true;
                                }
                                PauseAction::OpenHelp => {
                                    audio.play_fx_now("menu_select");
                                    show_pause_menu = false;
                                    show_help_overlay = true;
                                }
                                PauseAction::ToggleFilter => {
                                    audio.play_fx_now("menu_move");
                                    assets.filter_mode = assets.filter_mode.toggle();
                                }
                                PauseAction::ToggleMute => audio.toggle_mute(),
                                PauseAction::QuitToHq => {
                                    audio.play_fx_now("menu_select");
                                    show_pause_menu = false;
                                    exit_to_menu = true;
                                }
                                PauseAction::None => {}
                            }
                        }
                    } else if show_big_map {
                        let close_clicked = draw_big_battle_map(
                            bw,
                            &mut cam,
                            &pak,
                            &db,
                            &mut assets,
                            !just_opened_big_map,
                        );
                        if close_clicked || is_key_pressed(KeyCode::B) || is_key_pressed(KeyCode::Escape) {
                            show_big_map = false;
                        }
                    } else {
                        // Allow [ESC] (Pause) and [B] (Battle Map) even during AI turns or movement animations!
                        if bw.outcome == BattleOutcome::Ongoing && target_lock.is_none() {
                            if is_key_pressed(KeyCode::Escape) {
                                show_pause_menu = true;
                                confirm_quit_battle = false;
                                audio.play_fx_now("menu_move");
                            } else if is_key_pressed(KeyCode::B) {
                                show_big_map = !show_big_map;
                            }
                        }
                        if !show_pause_menu
                            && !show_big_map
                            && !is_ai_turn
                            && bw.outcome == BattleOutcome::Ongoing
                            && !bw.any_unit_moving()
                        {
                        // 1) Process active Target Lock controls FIRST (Up/Down arrows, Wheel, +/- buttons, Confirm Fire, Cancel!)
                        let mut consumed_by_lock = false;
                        if target_lock.is_some() {
                            let mut act = lock_ui_act;
                            let (_, wheel_y) = mouse_wheel();
                            if is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::Equal) || wheel_y > 0.1 {
                                act = LockUiAction::IncreaseAp;
                            } else if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::Minus) || wheel_y < -0.1 {
                                act = LockUiAction::DecreaseAp;
                            } else if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) {
                                act = LockUiAction::ConfirmFire;
                            } else if is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right) {
                                act = LockUiAction::Cancel;
                            }

                            match act {
                                LockUiAction::IncreaseAp => {
                                    if let Some(ref mut tl) = target_lock {
                                        if let Some(su) = bw.units.get(tl.shooter_idx) {
                                            let fixed_ap = su
                                                .active_weapon_def(&db)
                                                .map(|w| matches!(w.category.as_str(), "medikit" | "radio" | "flamethrower"))
                                                .unwrap_or(false);
                                            if !fixed_ap && tl.spend_ap < su.ap {
                                                tl.spend_ap += 1;
                                                audio.play_fx_now("menu_move");
                                            }
                                        }
                                    }
                                    consumed_by_lock = true;
                                }
                                LockUiAction::DecreaseAp => {
                                    if let Some(ref mut tl) = target_lock {
                                        if let Some(su) = bw.units.get(tl.shooter_idx) {
                                            let min_ap = su.active_weapon_def(&db).map(|w| w.min_ap).unwrap_or(2);
                                            if tl.spend_ap > min_ap {
                                                tl.spend_ap -= 1;
                                                audio.play_fx_now("menu_move");
                                            }
                                        }
                                    }
                                    consumed_by_lock = true;
                                }
                                LockUiAction::ConfirmFire => {
                                    if let Some(tl) = target_lock.clone() {
                                        let min_ap = bw.units[tl.shooter_idx]
                                            .active_weapon_def(&db)
                                            .map(|w| w.min_ap)
                                            .unwrap_or(2);
                                        let extra = (tl.spend_ap - min_ap).max(0);
                                        let (chance, _, req_ap) = bw.calc_hit_chance_with_extra_ap(
                                            tl.shooter_idx,
                                            tl.target_x,
                                            tl.target_y,
                                            tl.target_unit,
                                            extra,
                                            &db,
                                        );
                                        if chance > 0.0 && bw.units[tl.shooter_idx].ap >= req_ap {
                                            target_lock = None;
                                            bw.units[tl.shooter_idx].aim_extra_ap = extra;
                                            bw.execute_attack(
                                                tl.shooter_idx,
                                                tl.target_x,
                                                tl.target_y,
                                                tl.target_unit,
                                                &db,
                                                false,
                                            );
                                            action_mode = ActionMode::Move;
                                        } else {
                                            audio.play_fx_now("invalid_action");
                                        }
                                    }
                                    consumed_by_lock = true;
                                }
                                LockUiAction::Cancel => {
                                    target_lock = None;
                                    audio.play_fx_now("menu_move");
                                    consumed_by_lock = true;
                                }
                                LockUiAction::None => {}
                            }
                        }

                        if !consumed_by_lock {
                            if is_key_pressed(KeyCode::M) {
                                target_lock = None;
                                action_mode = ActionMode::Move;
                            }
                            if is_key_pressed(KeyCode::F) || is_key_pressed(KeyCode::Key6) {
                                target_lock = None;
                                action_mode = if action_mode == ActionMode::Fire {
                                    ActionMode::Move
                                } else {
                                    ActionMode::Fire
                                };
                            }
                            if is_key_pressed(KeyCode::L) || is_key_pressed(KeyCode::Key9) {
                                target_lock = None;
                                action_mode = if action_mode == ActionMode::Watch {
                                    ActionMode::Move
                                } else {
                                    ActionMode::Watch
                                };
                            }
                            if is_key_pressed(KeyCode::E) {
                                target_lock = None;
                                if let Some(si) = bw.selected_unit {
                                    if let Some(next_i) = bw.mount_or_dismount(si) {
                                        bw.selected_unit = Some(next_i);
                                        action_mode = ActionMode::Move;
                                    }
                                }
                            }
                            if is_key_pressed(KeyCode::Z) || is_key_pressed(KeyCode::Key8) {
                                target_lock = None;
                                if let Some(si) = bw.selected_unit {
                                    let target_st = if is_key_pressed(KeyCode::Key8) {
                                        match bw.units[si].stance {
                                            Stance::Prone => Stance::Crouch,
                                            _ => Stance::Stand,
                                        }
                                    } else {
                                        Stance::Stand
                                    };
                                    bw.change_stance(si, target_st);
                                }
                            }
                            if is_key_pressed(KeyCode::X) {
                                target_lock = None;
                                if let Some(si) = bw.selected_unit {
                                    bw.change_stance(si, Stance::Crouch);
                                }
                            }
                            if is_key_pressed(KeyCode::C) || is_key_pressed(KeyCode::Key0) {
                                target_lock = None;
                                if let Some(si) = bw.selected_unit {
                                    let target_st = if is_key_pressed(KeyCode::Key0) {
                                        match bw.units[si].stance {
                                            Stance::Stand => Stance::Crouch,
                                            _ => Stance::Prone,
                                        }
                                    } else {
                                        Stance::Prone
                                    };
                                    bw.change_stance(si, target_st);
                                }
                            }
                            if is_key_pressed(KeyCode::Q) {
                                if let Some(ref mut tl) = target_lock {
                                    if let Some(su) = bw.units.get(tl.shooter_idx) {
                                        let fixed_ap = su
                                            .active_weapon_def(&db)
                                            .map(|w| matches!(w.category.as_str(), "medikit" | "radio" | "flamethrower"))
                                            .unwrap_or(false);
                                        if !fixed_ap {
                                            let min_ap = su.active_weapon_def(&db).map(|w| w.min_ap).unwrap_or(2);
                                            if tl.spend_ap < su.ap {
                                                tl.spend_ap += 1;
                                            } else {
                                                tl.spend_ap = min_ap;
                                            }
                                            audio.play_fx_now("menu_move");
                                        }
                                    }
                                } else if let Some(si) = bw.selected_unit {
                                    let u = &mut bw.units[si];
                                    u.aim_extra_ap = (u.aim_extra_ap + 1) % 8;
                                    action_mode = ActionMode::Fire;
                                }
                            }
                            if is_key_pressed(KeyCode::R) {
                                target_lock = None;
                                if let Some(si) = bw.selected_unit {
                                    bw.reload_weapon(si);
                                }
                            }
                            if is_key_pressed(KeyCode::Enter) {
                                // Require 2 presses within 2.5s so accidental double-[Enter] after Confirm Fire NEVER forfeits the turn!
                                if end_turn_confirm_timer > 0.0 {
                                    end_turn_confirm_timer = 0.0;
                                    target_lock = None;
                                    bw.end_turn(&db);
                                    ai.reset();
                                    action_mode = ActionMode::Move;
                                    if bw.mode == GameMode::Hotseat2P {
                                        if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                                            cam.x = su.x;
                                            cam.y = su.y;
                                        }
                                        show_hotseat_handoff = true;
                                    }
                                } else {
                                    end_turn_confirm_timer = 2.5;
                                    bw.show_banner("PRESS [ENTER] AGAIN TO END TURN", 2.2);
                                    audio.play_fx_now("menu_move");
                                }
                            }
                            if is_key_pressed(KeyCode::Space) {
                                if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                                    cam.x = su.x;
                                    cam.y = su.y;
                                }
                            }
                            if is_key_pressed(KeyCode::Tab) {
                                target_lock = None;
                                let fac = bw.active_faction;
                                let start = bw.selected_unit.unwrap_or(0);
                                for step in 1..=bw.units.len() {
                                    let idx = (start + step) % bw.units.len();
                                    if bw.units[idx].is_operational()
                                        && !bw.units[idx].is_ai_controlled
                                        && bw.units[idx].faction == fac
                                    {
                                        bw.selected_unit = Some(idx);
                                        cam.x = bw.units[idx].x;
                                        cam.y = bw.units[idx].y;
                                        audio.play_fx_now("soldier_select");
                                        break;
                                    }
                                }
                            }
                            for (k, wi) in [
                                (KeyCode::Key1, 0),
                                (KeyCode::Key2, 1),
                                (KeyCode::Key3, 2),
                                (KeyCode::Key4, 3),
                                (KeyCode::Key5, 4),
                            ] {
                                if is_key_pressed(k) {
                                    target_lock = None;
                                    if let Some(si) = bw.selected_unit {
                                        if wi < bw.units[si].weapons.len() {
                                            bw.units[si].active_weapon = wi;
                                            bw.units[si].aim_extra_ap = 0;
                                            action_mode = ActionMode::Fire;
                                            audio.play_fx_now("change_weapon");
                                        }
                                    }
                                }
                            }

                            if !mouse_in_hud && target_lock.is_none() {
                                if is_mouse_button_pressed(MouseButton::Left) {
                                    if action_mode == ActionMode::Watch {
                                        if let Some(si) = bw.selected_unit {
                                            bw.order_look_at(si, hover_world.x, hover_world.y);
                                            action_mode = ActionMode::Move;
                                        }
                                    } else if let Some(hi) = hover_unit {
                                        if bw.units[hi].is_vehicle && bw.units[hi].passengers.is_empty() && action_mode != ActionMode::Fire {
                                            // Clicking an empty vehicle/gun mounts THAT exact vehicle if adjacent, or walks right up to it!
                                            if let Some(si) = bw.selected_unit {
                                                if !bw.units[si].is_vehicle {
                                                    if let Some(vi) = bw.mount_specific_or_approach(si, hi) {
                                                        bw.selected_unit = Some(vi);
                                                        action_mode = ActionMode::Move;
                                                    }
                                                }
                                            }
                                        } else if bw.units[hi].faction == bw.active_faction {
                                            let is_medkit = bw
                                                .selected_unit
                                                .and_then(|si| bw.units[si].active_weapon_def(&db))
                                                .map(|w| w.category == "medikit")
                                                .unwrap_or(false);
                                            if is_medkit && !bw.units[hi].is_vehicle && bw.units[hi].hp < bw.units[hi].max_hp {
                                                if let Some(si) = bw.selected_unit {
                                                    let (tx, ty) = (bw.units[hi].x, bw.units[hi].y);
                                                    bw.execute_attack(si, tx, ty, Some(hi), &db, false);
                                                    action_mode = ActionMode::Move;
                                                }
                                            } else if !bw.units[hi].is_ai_controlled && bw.units[hi].is_operational() {
                                                bw.selected_unit = Some(hi);
                                                audio.play_fx_now("soldier_select");
                                            }
                                        } else if let Some(si) = bw.selected_unit {
                                            // 1st click on enemy -> LOCK TARGET with Up/Down AP arrows!
                                            let (tx, ty) = (bw.units[hi].x, bw.units[hi].y);
                                            let min_ap = bw.units[si]
                                                .active_weapon_def(&db)
                                                .map(|w| w.min_ap)
                                                .unwrap_or(2);
                                            let fixed_ap = bw.units[si]
                                                .active_weapon_def(&db)
                                                .map(|w| matches!(w.category.as_str(), "medikit" | "radio" | "flamethrower"))
                                                .unwrap_or(false);
                                            let extra = if fixed_ap { 0 } else { bw.units[si].aim_extra_ap };
                                            let desired = (min_ap + extra).min(bw.units[si].ap.max(min_ap));
                                            bw.units[si].set_facing_toward(tx, ty);
                                            target_lock = Some(TargetLock {
                                                shooter_idx: si,
                                                target_unit: Some(hi),
                                                target_x: tx,
                                                target_y: ty,
                                                spend_ap: desired,
                                            });
                                            audio.play_fx_now("menu_select");
                                        }
                                    } else if let Some(si) = bw.selected_unit {
                                        if action_mode == ActionMode::Fire {
                                            // 1st click on ground/building in Fire mode -> LOCK TARGET (grenade/bazooka/artillery/demolition)!
                                            let is_medkit = bw.units[si]
                                                .active_weapon_def(&db)
                                                .map(|w| w.category == "medikit")
                                                .unwrap_or(false);
                                            if !is_medkit {
                                                let min_ap = bw.units[si]
                                                    .active_weapon_def(&db)
                                                    .map(|w| w.min_ap)
                                                    .unwrap_or(2);
                                                let fixed_ap = bw.units[si]
                                                    .active_weapon_def(&db)
                                                    .map(|w| matches!(w.category.as_str(), "radio" | "flamethrower"))
                                                    .unwrap_or(false);
                                                let extra = if fixed_ap { 0 } else { bw.units[si].aim_extra_ap };
                                                let desired = (min_ap + extra).min(bw.units[si].ap.max(min_ap));
                                                bw.units[si].set_facing_toward(hover_world.x, hover_world.y);
                                                target_lock = Some(TargetLock {
                                                    shooter_idx: si,
                                                    target_unit: None,
                                                    target_x: hover_world.x,
                                                    target_y: hover_world.y,
                                                    spend_ap: desired,
                                                });
                                                audio.play_fx_now("menu_select");
                                            }
                                        } else {
                                            bw.order_move(si, hover_world.x, hover_world.y);
                                        }
                                    }
                                } else if is_mouse_button_pressed(MouseButton::Right) {
                                    if action_mode == ActionMode::Fire || action_mode == ActionMode::Watch {
                                        action_mode = ActionMode::Move;
                                    } else if let Some(si) = bw.selected_unit {
                                        bw.order_move(si, hover_world.x, hover_world.y);
                                    }
                                }
                            }
                        }
                        } // end can_order block
                    }
                    } // end !show_hotseat_handoff
                }

                if let Some(nmi) = next_mission_idx {
                    world = None;
                    terrain = None;
                    target_lock = None;
                    show_big_map = false;
                    show_pause_menu = false;
                    show_help_overlay = false;
                    show_hotseat_handoff = false;
                    confirm_quit_battle = false;
                    cam.dragging = false;
                    assets.reset_minimap();
                    if nmi < db.sp_missions.len() {
                        selected_campaign = nmi;
                        let ss_path = format!("data/slideshow/sp_level{}.txt", nmi + 1);
                        if let Some(sl) = SlideshowPlayer::load(&pak, &ss_path) {
                            audio.stop_music();
                            slideshow = Some(sl);
                            slideshow_next = SlideshowNext::ToCampaignBattle(nmi);
                            screen = AppScreen::Intro;
                        } else {
                            launch_campaign_battle = Some(nmi);
                        }
                    } else {
                        // Campaign complete (SP14 beaten!) -> play authentic `sp_victory.txt` (`victory_theme.spc`) -> `credits.txt`!
                        audio.stop_music();
                        if let Some(sl) = SlideshowPlayer::load(&pak, "data/slideshow/sp_victory.txt") {
                            slideshow = Some(sl);
                            slideshow_next = SlideshowNext::ToCredits;
                            screen = AppScreen::Intro;
                        } else if let Some(cr) = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt") {
                            slideshow = Some(cr);
                            slideshow_next = SlideshowNext::ToTitle;
                            screen = AppScreen::Intro;
                        } else {
                            pending_music = Some("sound/music/Main_theme.spc".into());
                            screen = AppScreen::Title;
                        }
                    }
                } else if exit_to_menu {
                    // Aborting an unfinished campaign mission counts as a defeat: soldiers already killed stay
                    // dead and survivors keep the XP they earned (no free retreat from a losing battle).
                    if !outcome_recorded {
                        if let Some(bw) = world.as_ref() {
                            if let GameMode::Campaign(mi) = bw.mode {
                                save.record_mission_result(mi, false, &bw.units, &db);
                            }
                        }
                    }
                    outcome_recorded = true;
                    world = None;
                    terrain = None;
                    target_lock = None;
                    show_big_map = false;
                    show_pause_menu = false;
                    show_help_overlay = false;
                    show_hotseat_handoff = false;
                    confirm_quit_battle = false;
                    cam.dragging = false;
                    assets.clear_level_caches();
                    selected_campaign = save.unlocked_mission.min(db.sp_missions.len().saturating_sub(1));
                    pending_music = Some("sound/music/Main_theme.spc".into());
                    screen = AppScreen::Title;
                }
            }
        }

        if let Some(mi) = launch_campaign_battle.take() {
            if let Some(mdef) = db.sp_missions.get(mi) {
                let path = format!("levels/{}", mdef.level_file);
                if let Some(raw) = pak.read_path(&path) {
                    if let Some(lvl) = TeeLevel::parse(&mdef.level_file, &raw) {
                        assets.clear_level_caches();
                        let bw = BattleWorld::load(
                            lvl,
                            GameMode::Campaign(mi),
                            Faction::Allies,
                            &save.roster,
                            mdef.soldier_count,
                            &pak,
                            &db,
                            &mut assets,
                        );
                        let tr = TerrainRenderCache::build(&bw, &pak, &mut assets);
                        assets.reset_minimap();
                        if let Some(su) = bw.selected_unit.and_then(|i| bw.units.get(i)) {
                            cam = BattleCamera::new(su.x, su.y);
                        }
                        world = Some(bw);
                        terrain = Some(tr);
                        ai.reset();
                        action_mode = ActionMode::Move;
                        target_lock = None;
                        show_big_map = false;
                        show_pause_menu = false;
                        show_help_overlay = false;
                        show_hotseat_handoff = false;
                        confirm_quit_battle = false;
                        cam.dragging = false;
                        outcome_recorded = false;
                        last_debrief = None;
                        end_turn_confirm_timer = 0.0;
                        pending_music = Some("sound/music/Menace_low.spc".into());
                        screen = AppScreen::Battle;
                    }
                }
            }
        }

        if quit_requested {
            assets::pak::dump_access_log();
            break;
        }

        if let Some(dir) = ui_shots_dir.as_deref() {
            // Dev: `PTG_SHOT_FX=1` fires a test explosion + muzzle flash before the battle captures.
            if shot_frame == 292 && std::env::var_os("PTG_SHOT_FX").is_some() {
                if let Some(bw) = world.as_mut() {
                    if let Some(u) = bw.units.iter().find(|u| u.alive) {
                        let (ux, uy) = (u.x, u.y);
                        bw.explosions.push(game::world::ExplosionEffect { x: ux + 110.0, y: uy + 30.0, max_radius: 34.0, timer: 0.95, max_time: 1.0 });
                        bw.muzzle_flashes.push(game::world::MuzzleFlash { x: ux, y: uy, dx: 0.8, dy: 0.6, timer: 0.3, max_time: 0.3, size: 9.0, is_flame: false });
                    }
                }
            }
            // Dev: `PTG_SHOT_LOCK=1` locks the selected soldier's weapon onto a point ahead of it.
            // Dev: `PTG_SHOT_UNIT=x,y` teleports the selected unit before the battle captures.
            if shot_frame == 270 {
                if let Some((ux, uy)) = std::env::var("PTG_SHOT_UNIT").ok().and_then(|v| {
                        let (a, b) = v.split_once(',')?;
                        Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
                    }) {
                    if let Some(bw) = world.as_mut() {
                        if let Some(si) = bw.selected_unit {
                            bw.units[si].x = ux;
                            bw.units[si].y = uy;
                            bw.nav_version = bw.nav_version.wrapping_add(1);
                            bw.recompute_visibility();
                        }
                    }
                }
            }
            if shot_frame == 288 && std::env::var_os("PTG_SHOT_LOCK").is_some() {
                if let Some(bw) = world.as_mut() {
                    if let Some(si) = bw.selected_unit {
                        if std::env::var("PTG_SHOT_LOCK").as_deref() == Ok("limit") {
                            bw.units[si].note_rounds_fired(1);
                        }
                        let u = &bw.units[si];
                        let (tx, ty) = (u.x + 120.0, u.y - 40.0);
                        target_lock = Some(TargetLock { shooter_idx: si, target_unit: None, target_x: tx, target_y: ty, spend_ap: u.active_weapon_def(&db).map(|w| w.min_ap).unwrap_or(2) });
                    }
                }
            }
            if let (Some(rdir), Some(bw)) = (shot_rec_dir.as_ref(), world.as_mut()) {
                record_scene_step(bw, &db, shot_frame, REC_START, &mut cam);
                if (REC_START..REC_END).contains(&shot_frame) {
                    get_screen_data().export_png(&format!("{}/f{:04}.png", rdir, shot_frame - REC_START));
                }
            }
            if shot_frame == 412 && std::env::var_os("PTG_SHOT_DEBRIEF").is_some() {
                show_big_map = false;
                if let Some(bw) = world.as_mut() {
                    bw.outcome = game::world::BattleOutcome::Victory(bw.player_faction);
                }
            }
            let name = match shot_frame {
                _ if shot_rec_dir.is_some() => None,
                425 if std::env::var_os("PTG_SHOT_DEBRIEF").is_some() => Some("09_debrief"),
                40 => Some("01_language"),
                85 => Some("02_title"),
                130 => Some("03_help"),
                175 => Some("04_campaign"),
                220 => Some("05_skirmish"),
                296 => Some("06_battle"),
                312 => Some("06b_battle_zoom"),
                360 => Some("07_pause"),
                405 => Some("08_bigmap"),
                _ => None,
            };
            if let Some(n) = name {
                let out = get_screen_data();
                out.export_png(&format!("{}/{}.png", dir, n));
            }
            // Dev: CPU time per battle frame (update + draw submission, excluding vsync/present).
            if (300..356).contains(&shot_frame) && name.is_none() {
                shot_cpu_ms.push(frame_t0.elapsed().as_secs_f32() * 1000.0);
            }
            if shot_frame == 356 && !shot_cpu_ms.is_empty() {
                let mut v = shot_cpu_ms.clone();
                v.sort_by(f32::total_cmp);
                eprintln!(
                    "SHOT_CPU frames {} avg {:.2}ms p50 {:.2}ms max {:.2}ms",
                    v.len(),
                    v.iter().sum::<f32>() / v.len() as f32,
                    v[v.len() / 2],
                    v[v.len() - 1]
                );
            }
            shot_frame += 1;
            let last = if shot_rec_dir.is_some() {
                REC_END
            } else if std::env::var_os("PTG_SHOT_DEBRIEF").is_some() {
                430
            } else {
                410
            };
            if shot_frame > last {
                assets::pak::dump_access_log();
                break;
            }
        }

        // Present the fully drawn frame FIRST, then drain any async audio loads so a frame NEVER flickers!
        next_frame().await;

        if let Some(mpath) = pending_music.take() {
            audio.play_music_ex(&pak, &mpath, true).await;
        } else if let Some(mpath) = pending_music_once.take() {
            audio.play_music_ex(&pak, &mpath, false).await;
        }
        audio.set_move_loop(&pak, desired_move_loop).await;
        for ev in pending_sounds.drain(..) {
            match ev {
                SoundEvent::Fx(name) => audio.play_fx(&pak, &name).await,
                SoundEvent::Weapon(cat) => audio.play_weapon(&pak, &cat).await,
                SoundEvent::Voice { dir, kind } => audio.play_voice(&pak, &dir, &kind).await,
                SoundEvent::Announcer { faction, kind } => {
                    audio.play_announcer(&pak, faction == Faction::Allies, &kind).await
                }
                SoundEvent::Music(p) => audio.play_music(&pak, &p).await,
                SoundEvent::Path(p) => audio.play_sfx(&pak, &p, 0.9).await,
            }
        }
    }
}

/// Dev: scripted battle scene for `PTG_SHOT_REC` (SP1, the first Italian trench). The squad
/// advances, a grenade, a bazooka rocket and a sniper round go in; the defenders react.
fn record_scene_step(bw: &mut BattleWorld, db: &GameDatabase, frame: u32, start: u32, cam: &mut BattleCamera) {
    let allies: Vec<usize> = (0..bw.units.len())
        .filter(|&i| bw.units[i].faction == Faction::Allies && bw.units[i].alive && !bw.units[i].is_vehicle)
        .collect();
    let with_weapon = |bw: &BattleWorld, pred: &dyn Fn(&str) -> bool| -> Option<(usize, usize)> {
        allies.iter().find_map(|&i| bw.units[i].weapons.iter().position(|w| pred(&w.category)).map(|wi| (i, wi)))
    };
    let nearest_enemy = |bw: &BattleWorld, x: f32, y: f32| -> Option<usize> {
        (0..bw.units.len())
            .filter(|&i| bw.units[i].faction == Faction::Axis && bw.units[i].alive && bw.units[i].mounted_in.is_none())
            .min_by(|&a, &b| {
                let da = (bw.units[a].x - x).hypot(bw.units[a].y - y);
                let db_ = (bw.units[b].x - x).hypot(bw.units[b].y - y);
                da.total_cmp(&db_)
            })
    };
    let fire = |bw: &mut BattleWorld, shooter: Option<(usize, usize)>| {
        if let Some((si, wi)) = shooter {
            bw.units[si].active_weapon = wi;
            bw.units[si].ap = bw.units[si].max_ap;
            bw.selected_unit = Some(si);
            let (sx, sy) = (bw.units[si].x, bw.units[si].y);
            if let Some(t) = nearest_enemy(bw, sx, sy) {
                let (tx, ty) = (bw.units[t].x, bw.units[t].y);
                bw.execute_attack(si, tx, ty, Some(t), db, false);
            }
        }
    };
    // Keep the frame clean: no tutorial radio tips during the recording.
    bw.bootcamp_tip = None;
    let r = frame as i64 - start as i64;
    match r {
        -30 => {
            let spots = [(118.0, 712.0), (146.0, 700.0), (172.0, 712.0), (132.0, 732.0), (160.0, 735.0)];
            for (k, &i) in allies.iter().enumerate() {
                let (x, y) = spots[k % spots.len()];
                bw.units[i].x = x;
                bw.units[i].y = y;
                bw.units[i].ap = bw.units[i].max_ap;
                bw.units[i].facing = 1;
            }
            bw.banner_timer = 0.0;
            bw.nav_version = bw.nav_version.wrapping_add(1);
            bw.recompute_visibility();
            *cam = BattleCamera::new(185.0, 640.0);
            cam.zoom = 1.9;
        }
        6 => {
            if let Some(&a) = allies.first() {
                bw.selected_unit = Some(a);
                bw.order_move(a, 176.0, 648.0);
            }
            if let Some(&b) = allies.get(1) {
                bw.order_move(b, 130.0, 652.0);
            }
        }
        70 => fire(bw, with_weapon(bw, &|c| c == "grenade")),
        135 => fire(bw, with_weapon(bw, &|c| c.starts_with("rocketlauncher"))),
        200 => fire(bw, with_weapon(bw, &|c| c == "sniperrifle")),
        235 => {
            if let Some(&c) = allies.get(2) {
                bw.selected_unit = Some(c);
                bw.order_move(c, 196.0, 664.0);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::assets::eob::EobObject;
    use super::assets::gamedata::GameDatabase;
    use super::assets::pak::PakArchive;
    use super::assets::spc::decode_spc_to_wav;
    use super::assets::tc::TcImage;
    use super::assets::tee::TeeLevel;
    use super::assets::upscale::upscale_4x_hd;

    #[test]
    fn test_pak_and_all_26_maps_and_assets() {
        let pak = PakArchive::locate_and_open().expect("data.pak must open");
        assert_eq!(pak.entries.len(), 7281, "Expected PtG v1.03 7281 entries");

        let db = GameDatabase::load(&pak);
        assert_eq!(db.sp_missions.len(), 14, "Expected all 14 SP campaign missions");
        assert_eq!(db.mp_maps.len(), 12, "Expected all 12 MP/Skirmish maps");
        assert!(db.weapons_allies.contains_key("rifle"));
        assert!(db.weapons_allies.contains_key("rocketlauncherheavy"));
        assert!(db.weapons_axis.contains_key("submachinegun"));
        assert!(!db.strings.is_empty(), "Expected English localization strings");

        for m in &db.sp_missions {
            let raw = pak
                .read_path(&format!("levels/{}", m.level_file))
                .expect(&m.level_file);
            let lvl = TeeLevel::parse(&m.level_file, &raw).expect("SP level parse");
            assert!(!lvl.ground_meshes.is_empty());
            assert!(!lvl.instances.is_empty());
        }
        for mp in &db.mp_maps {
            let raw = pak
                .read_path(&format!("levels/{}", mp.level_file))
                .expect(&mp.level_file);
            let lvl = TeeLevel::parse(&mp.level_file, &raw).expect("MP level parse");
            assert!(!lvl.ground_meshes.is_empty());
        }

        for path in [
            "images/menu/Bg.tc",
            "images/flags/Flag-us.tc",
            "textures/dist-crater-1.tc",
            "sprites/export/soldiers/us_soldier/us_soldier_2shootbazookacrouch1.tc",
        ] {
            let raw = pak.read_path(path).expect(path);
            let img = TcImage::decode(&raw).expect("TC decode");
            assert!(!img.frames.is_empty());
            let (w4, h4, buf) =
                upscale_4x_hd(&img.frames[0], img.width as usize, img.height as usize);
            assert_eq!(w4, img.width as usize * 4);
            assert_eq!(h4, img.height as usize * 4);
            assert_eq!(buf.len(), w4 * h4 * 4);
        }

        for path in [
            "sprites/export/soldiers/us_soldier/us_soldier_2.eob",
            "sprites/export/moving_objects/usa/us_mediumtank/us_mediumtank_mb.eob",
            "sprites/export/pantelleria/lighthouse/lighthouse.eob",
        ] {
            let raw = pak.read_path(path).expect(path);
            let eob = EobObject::parse(&raw, path).expect("EOB parse");
            assert!(!eob.anims.is_empty());
        }

        for path in [
            "sound/music/Main_theme.spc",
            "sound/fx/rifle.spc",
            "sound/American/move1.spc",
        ] {
            let raw = pak.read_path(path).expect(path);
            let wav = decode_spc_to_wav(&raw).expect("SPC decode");
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert!(wav.len() > 2000);
        }

        // Verify remaining external HD assets exist alongside the game (soldiers & weapons now use authentic restored `.tc` from `data.pak`!)
        let hd_root = std::path::Path::new("../assets_hd");
        for rel in [
            "title_bg.png",
            "portraits/veh_us.png",
            "portraits/veh_ger.png",
        ] {
            let p = hd_root.join(rel);
            assert!(p.is_file(), "Missing HD asset: {}", p.display());
        }
    }

    #[test]
    fn test_tactical_combat_and_stance_mechanics() {
        use super::game::campaign::CampaignSave;
        use super::game::unit::Stance;
        use super::game::world::CoverLevel;

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        assert_eq!(save.roster.len(), 8);

        assert_eq!(Stance::change_cost(Stance::Stand, Stance::Crouch), 2);
        assert_eq!(Stance::change_cost(Stance::Stand, Stance::Prone), 3);
        assert_eq!(Stance::Stand.interrupt_range(), 150.0);
        assert_eq!(Stance::Crouch.interrupt_range(), 220.0);
        assert_eq!(Stance::Prone.interrupt_range(), 280.0);
        assert!(Stance::Prone.interrupt_half_angle_rad() < Stance::Stand.interrupt_half_angle_rad());
        // Verify authentic realistic grenade range (20m = ~155px, NOT 368px!)
        assert!(db.weapons_allies["grenade"].max_world_range() <= 160.0);
        assert!(db.weapons_allies["heavygrenade"].max_world_range() <= 125.0);
        assert!(db.weapons_allies["sniperrifle"].max_world_range() > db.weapons_allies["rifle"].max_world_range());
        assert!(db.weapons_axis["flamethrower"].max_world_range() <= 150.0);
        // Verify reserves.txt airstrikes match original N-Gage campaign data
        assert_eq!(
            db.reserves.get("sp2_operation_husky.tee").map(|r| r.airstrikes_allies),
            Some(4)
        );
        assert_eq!(
            db.reserves.get("sp1_pantelleria.tee").map(|r| r.airstrikes_allies),
            Some(0)
        );
        assert!(Stance::Prone.shooter_acc_bonus() > Stance::Crouch.shooter_acc_bonus());
        assert!(Stance::Prone.target_evasion_penalty() > Stance::Stand.target_evasion_penalty());
        // Original: a single `visibilityrange_normal 450` for every stance (no stance stealth).
        assert_eq!(Stance::Prone.visibility_factor(), Stance::Stand.visibility_factor());
        // database.txt rules, soldier_data.txt and the weaponinfo fire-rate column are loaded.
        assert_eq!(db.rule("SKILLADD_SOLDIER_KILL", 0.0), 2.0);
        assert_eq!(db.rule("SKILLADD_DEVICE_DESTROY", 0.0), 6.0);
        assert_eq!(db.rule("DEVICE_SHOOTING_SKILL", 0.0), 20.0);
        assert_eq!(db.rule("AP_MULTIPLIER", 0.0), 0.2);
        assert_eq!(db.rule("START_RESERVE", 0.0), -7.0);
        assert_eq!(db.soldier_ranges.action_points, (20, 25));
        assert_eq!(db.soldier_ranges.hit_points, (85, 100));
        assert_eq!(db.recruit_branches.iter().map(|(_, p)| *p).sum::<u32>(), 100);
        assert_eq!(db.weapons_allies["sniperrifle"].max_fire_rate, 1);
        assert_eq!(db.weapons_allies["rifle"].max_fire_rate, 4);
        assert!(db.weapons_allies["rifle"].ammo_weight > 0.0);
        assert!(db.nations.iter().any(|n| n.name == "Wales" && !n.first_names.is_empty()));
        assert!(db.nations.iter().any(|n| n.name == "New Zealand" && !n.family_names.is_empty()));
        {
            let mut dice = crate::game::unit::Dice::new(42);
            for _ in 0..50 {
                let (ap, hp, sk) = crate::game::unit::roll_soldier_attributes(&db, "sniper", &mut dice);
                assert!((20..=25).contains(&ap) && (85..=100).contains(&hp));
                assert!(sk.sniper <= 100 && sk.light <= 100);
            }
        }
        assert!((Stance::Stand.interrupt_half_angle_rad().to_degrees() - 30.9375).abs() < 0.01);
        assert!(CoverLevel::Full.hit_penalty() > CoverLevel::Half.hit_penalty());
        assert!(CoverLevel::Half.hit_penalty() > CoverLevel::Light.hit_penalty());

        let raw = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl = TeeLevel::parse("sp1_pantelleria.tee", &raw).expect("parse sp1");
        let mut eid_to_name = std::collections::HashMap::new();
        for cat in &lvl.object_catalog {
            let p = format!("sprites/export/{}.eob", cat);
            if let Some(eraw) = pak.read_path(&p) {
                if let Some(eob) = EobObject::parse(&eraw, &p) {
                    eid_to_name.insert(eob.id, cat.clone());
                }
            }
        }
        let allies_pos: Vec<(f32, f32)> = lvl
            .instances
            .iter()
            .filter(|i| {
                eid_to_name.get(&i.eob_id).map(|s| s.as_str()) == Some("misc/soldier_spawn")
                    && i.tag == 1
            })
            .map(|i| (i.x as f32, i.y as f32))
            .collect();
        let axis_pos: Vec<(f32, f32)> = lvl
            .instances
            .iter()
            .filter(|i| eid_to_name.get(&i.eob_id).map(|s| s.as_str()) == Some("misc/npc_spawn"))
            .map(|i| (i.x as f32, i.y as f32))
            .collect();
        assert!(!allies_pos.is_empty());
        assert_eq!(axis_pos.len(), 15);
        for &(ax, ay) in &allies_pos {
            for &(ex, ey) in &axis_pos {
                let d = ((ax - ex).powi(2) + (ay - ey).powi(2)).sqrt();
                assert!(d > 300.0, "No enemy may spawn near Allied beach (dist={})", d);
            }
        }
    }

    #[test]
    fn test_zero_unknown_triggers_across_all_26_maps() {
        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        assert_eq!(db.bootcamp_tips.len(), 18, "All 18 BootCamp messages must load");
        assert!(db.bootcamp_tips.iter().take(17).all(|(h, _)| !h.is_empty()));
        assert_eq!(db.mp_branches_allies.len(), 12);
        assert_eq!(db.mp_branches_axis.len(), 12);

        let all_files: Vec<String> = db
            .sp_missions
            .iter()
            .map(|m| m.level_file.clone())
            .chain(db.mp_maps.iter().map(|m| m.level_file.clone()))
            .collect();
        assert_eq!(all_files.len(), 26);

        let allowed_verbs = [
            "wingame",
            "changehotspot",
            "playsound",
            "bigexplosion",
            "artillerystrike",
            "bootcamp",
            "showfogarea",
            "triggeronce",
        ];

        for mf in &all_files {
            let raw = pak.read_path(&format!("levels/{}", mf)).expect(mf);
            let lvl = TeeLevel::parse(mf, &raw).expect("parse tee");
            for trig in &lvl.triggers {
                // 1) ZERO unknown action verbs!
                for line in trig.action.lines() {
                    let l = line.trim();
                    if l.is_empty() {
                        continue;
                    }
                    let verb = l.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                    assert!(
                        allowed_verbs.contains(&verb.as_str()),
                        "Unknown trigger action verb {:?} in {}",
                        verb,
                        mf
                    );
                }
                // 2) ZERO unknown condition clauses!
                for or_part in trig.condition.split('|') {
                    for cl in or_part.split('&') {
                        let c: String = cl
                            .trim()
                            .to_ascii_lowercase()
                            .chars()
                            .filter(|ch| !ch.is_whitespace())
                            .collect();
                        if c.is_empty() {
                            continue;
                        }
                        let recognized = c.starts_with("hp<=maxhp")
                            || c.starts_with("hp<maxhp")
                            || c.starts_with("hp(")
                            || c.starts_with("hp<")
                            || c.starts_with("hp<=")
                            || c.starts_with("groupmembers(")
                            || c.starts_with("enemyspotted(")
                            || c.starts_with("enemeyspotted(")
                            || c.starts_with("humanallies")
                            || c.starts_with("allies")
                            || c.starts_with("axis")
                            || c.starts_with("turn%")
                            || c.starts_with("turn")
                            || c.starts_with("players")
                            || c.starts_with("time=")
                            || c == "time0";
                        assert!(
                            recognized,
                            "Unrecognized trigger condition clause {:?} in {}",
                            cl,
                            mf
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_all_26_maps_world_load_parity_and_simulation() {
        use super::game::ai::TacticalAi;
        use super::game::campaign::CampaignSave;
        use super::game::unit::{build_weapons_for_branch, Faction};
        use super::game::world::{BattleOutcome, BattleWorld, GameMode};
        use super::render::RenderAssets;

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();

        // Verify scientist branch is strictly unarmed per `branchesofservices.txt`
        assert!(build_weapons_for_branch(&db, "scientist", Faction::Axis).is_empty());

        // Helper to load any SP mission
        let load_sp = |mi: usize, assets: &mut RenderAssets| -> BattleWorld {
            let mdef = &db.sp_missions[mi];
            let raw = pak.read_path(&format!("levels/{}", mdef.level_file)).unwrap();
            let lvl = TeeLevel::parse(&mdef.level_file, &raw).unwrap();
            BattleWorld::load(
                lvl,
                GameMode::Campaign(mi),
                Faction::Allies,
                &save.roster,
                mdef.soldier_count,
                &pak,
                &db,
                assets,
            )
        };

        // Load ALL 14 SP + 12 MP maps and verify zero panics & valid initial state
        for mi in 0..db.sp_missions.len() {
            let bw = load_sp(mi, &mut assets);
            assert_eq!(bw.outcome, BattleOutcome::Ongoing, "SP{} ended immediately!", mi + 1);
            assert!(bw.selected_unit.is_some(), "SP{} must have a selected player unit", mi + 1);
        }
        for mp in &db.mp_maps {
            let raw = pak.read_path(&format!("levels/{}", mp.level_file)).unwrap();
            let lvl = TeeLevel::parse(&mp.level_file, &raw).unwrap();
            let bw = BattleWorld::load(
                lvl,
                GameMode::SkirmishAi,
                Faction::Allies,
                &save.roster,
                6,
                &pak,
                &db,
                &mut assets,
            );
            assert_eq!(bw.outcome, BattleOutcome::Ongoing, "MP {} ended immediately!", mp.level_file);
            assert_eq!(bw.hotspots.len(), 4, "MP {} must have 4 Rally Points", mp.level_file);
        }

        // SP1 Pantelleria: multi-line Italian SMG in group 7, 0 grenades, watercontainer objective <= 2/3 HP wins!
        {
            let mut bw = load_sp(0, &mut assets);
            assert!(
                bw.units.iter().any(|u| u.spawn_tag == 7 && u.branch == "submachinegunner"),
                "SP1 group 7 must include Italian SMG from multi-line unit_config"
            );
            for u in bw.units.iter().filter(|u| u.faction == Faction::Axis) {
                assert!(
                    !u.weapons.iter().any(|w| w.category == "grenade"),
                    "SP1 Italians must have 0 grenades (gre 0 0)"
                );
            }
            let obj = bw.props.iter_mut().find(|p| p.tag == 14).expect("SP1 watercontainer tag 14");
            assert!(obj.is_objective);
            obj.hp = (obj.max_hp * 2) / 3;
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Allies));
        }

        // SP3 Road to Messina: multi-line group 10 (Rifle + SMG + Bazooka), crewed German Tank (300) & Armoured Car (301),
        // destroying both wins via `groupmembers(6)=0 & groupmembers(7)=0`!
        {
            let mut bw = load_sp(2, &mut assets);
            assert!(bw.units.iter().any(|u| u.spawn_tag == 10 && u.branch == "bazooka"));
            assert!(bw.units.iter().any(|u| u.spawn_tag == 10 && u.branch == "submachinegunner"));
            let v300 = bw.units.iter().position(|u| u.is_vehicle && u.map_instance_id == 300).expect("SP3 tank 300");
            let v301 = bw.units.iter().position(|u| u.is_vehicle && u.map_instance_id == 301).expect("SP3 car 301");
            assert!(!bw.units[v300].passengers.is_empty(), "SP3 German tank 300 must start crewed");
            assert!(!bw.units[v301].passengers.is_empty(), "SP3 German armoured car 301 must start crewed");
            // Empty Allied jeep/halftrack cannot move or overwatch!
            let empty_veh = bw.units.iter().position(|u| u.is_vehicle && u.passengers.is_empty()).expect("SP3 empty allied vehicle");
            assert!(!bw.units[empty_veh].is_operational());
            assert!(!bw.units[empty_veh].can_overwatch(&db));
            // Destroying both German armored vehicles kills crew & triggers SP3 victory!
            let (x0, y0) = (bw.units[v300].x, bw.units[v300].y);
            let (x1, y1) = (bw.units[v301].x, bw.units[v301].y);
            bw.apply_explosion(x0, y0, 40.0, 2000.0, 1.5, 0);
            bw.apply_explosion(x1, y1, 40.0, 2000.0, 1.5, 0);
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Allies));
        }

        // SP7 Escape: walking a human Allied soldier into extraction zone triggers immediate victory!
        {
            let mut bw = load_sp(6, &mut assets);
            let (ex0, ey0, ex1, ey1) = bw.extraction_zone.expect("SP7 extraction zone");
            let si = bw.selected_unit.unwrap();
            bw.units[si].x = (ex0 + ex1) * 0.5;
            bw.units[si].y = (ey0 + ey1) * 0.5;
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Allies));
        }

        // SP9 Sneak Through: destroying Safe House (tag 30) triggers Axis victory!
        {
            let mut bw = load_sp(8, &mut assets);
            let sh = bw.props.iter_mut().find(|p| p.tag == 30).expect("SP9 safe house tag 30");
            assert!(sh.is_protect_objective);
            sh.hp = (sh.max_hp * 2) / 3;
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Axis));
        }

        // SP10 Knock Out: 11 friendly yellow Allied AI NPCs, 4 crewed MG42s, losing human squad fails mission!
        {
            let mut bw = load_sp(9, &mut assets);
            let friendly_npcs = bw
                .units
                .iter()
                .filter(|u| !u.is_vehicle && u.faction == Faction::Allies && u.is_ai_controlled)
                .count();
            assert_eq!(friendly_npcs, 11, "SP10 must have 11 friendly AI Allied NPCs");
            let crewed_mg = bw
                .units
                .iter()
                .filter(|u| u.is_vehicle && u.is_stationary && !u.passengers.is_empty())
                .count();
            assert_eq!(crewed_mg, 4, "SP10 must have 4 crewed German MG42s");
            for u in &mut bw.units {
                if !u.is_vehicle && !u.is_ai_controlled && u.faction == Faction::Allies {
                    u.alive = false;
                    u.hp = 0;
                }
            }
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Axis));
        }

        // SP11 Bridge Hunt: `ap 0 0 hp 0 0` soldiers spawn with healthy defaults!
        {
            let bw = load_sp(10, &mut assets);
            for u in bw.units.iter().filter(|u| !u.is_vehicle && u.faction == Faction::Axis) {
                assert!(u.max_hp >= 70 && u.max_ap >= 10, "SP11 unit {} has bad stats hp={} ap={}", u.name, u.max_hp, u.max_ap);
            }
        }

        // SP12 Defend the Bridge: 3 crewed Tigers (275/276/277) + 1 crewed friendly Allied AI Sherman (280)!
        {
            let bw = load_sp(11, &mut assets);
            for iid in [275u16, 276, 277, 280] {
                let vi = bw.units.iter().position(|u| u.is_vehicle && u.map_instance_id == iid).expect("SP12 tank");
                assert!(!bw.units[vi].passengers.is_empty(), "SP12 tank {} must be crewed", iid);
            }
            let sherman = bw.units.iter().find(|u| u.map_instance_id == 280).unwrap();
            assert_eq!(sherman.faction, Faction::Allies);
            assert!(sherman.is_ai_controlled);
        }

        // SP14 Research Centre: unarmed German scientists, 2 crewed 88mm guns, bomb tag 18 < 2/3 HP wins!
        {
            let mut bw = load_sp(13, &mut assets);
            let scientists: Vec<_> = bw.units.iter().filter(|u| u.branch == "scientist").collect();
            assert!(!scientists.is_empty(), "SP14 must have scientists");
            assert!(scientists.iter().all(|s| s.weapons.is_empty()), "SP14 scientists must be unarmed");
            let bomb = bw.props.iter_mut().find(|p| p.tag == 18).expect("SP14 bomb tag 18");
            bomb.hp = (bomb.max_hp * 2) / 3 - 1;
            bw.evaluate_triggers(&db);
            assert_eq!(bw.outcome, BattleOutcome::Victory(Faction::Allies));
        }

        // Live mechanics & multi-turn AI simulation check (magazine reload, medkit, airstrike, AI turns)
        {
            let mut bw = load_sp(1, &mut assets); // SP2 has Radio Operator with 4 air strikes + Medic!
            // Verify magazine reload requirement & Overwatch block when mag == 0
            let si = bw.selected_unit.unwrap();
            bw.units[si].active_weapon = 0;
            if bw.units[si].weapons[0].mag_size > 1 {
                bw.units[si].weapons[0].mag = 0;
                assert!(!bw.units[si].can_overwatch(&db), "Empty magazine must not allow Overwatch");
                let ap_before = bw.units[si].ap;
                assert!(bw.reload_weapon(si), "Reload must succeed with >= 3 AP");
                assert_eq!(bw.units[si].ap, ap_before - 3);
                assert!(bw.units[si].weapons[0].mag > 0);
            }
            // Weaponinfo column 3: a sniper rifle fires at most once per turn.
            if let Some(sn) = bw.units.iter().position(|u| u.faction == Faction::Allies && u.weapons.iter().any(|w| w.category == "sniperrifle")) {
                let wi = bw.units[sn].weapons.iter().position(|w| w.category == "sniperrifle").unwrap();
                bw.units[sn].active_weapon = wi;
                bw.units[sn].ap = 40;
                assert_eq!(bw.units[sn].rounds_left_this_turn(&db), 1);
                bw.units[sn].note_rounds_fired(1);
                assert_eq!(bw.units[sn].rounds_left_this_turn(&db), 0);
                assert!(!bw.units[sn].can_overwatch(&db), "spent sniper must not overwatch");
                bw.units[sn].reset_turn_ap();
                assert_eq!(bw.units[sn].rounds_left_this_turn(&db), 1);
            }
            // Campaign squad members carry individually rolled AP/HP and weapon skills.
            assert!(bw.units.iter().filter(|u| u.roster_idx.is_some()).all(|u| u.skills.light > 0 && (85..=100).contains(&u.max_hp)));
            // Transports are unarmed (weapons_devices.list); tanks carry only their main gun.
            assert!(bw.units.iter().filter(|u| u.is_vehicle).all(|u| u.weapons.len() <= 1));
            // Verify Radio Operator has 4 air strikes and calling one schedules next-turn arrival
            if let Some(ri) = bw.units.iter().position(|u| u.faction == Faction::Allies && u.weapons.iter().any(|w| w.category == "radio")) {
                let wi = bw.units[ri].weapons.iter().position(|w| w.category == "radio").unwrap();
                assert_eq!(bw.units[ri].weapons[wi].ammo, 4);
                bw.units[ri].active_weapon = wi;
                let (tx, ty) = (bw.units[ri].x + 80.0, bw.units[ri].y - 80.0);
                assert!(bw.execute_attack(ri, tx, ty, None, &db, false));
                assert_eq!(bw.pending_artillery.last().map(|a| a.turns_until_impact), Some(1));
            }
            // Simulate 2 full AI turns cleanly without hanging or panicking!
            let mut ai = TacticalAi::new();
            for _turn in 0..2 {
                bw.end_turn(&db);
                ai.reset();
                for _tick in 0..120 {
                    bw.update(0.1, &db);
                    if bw.outcome != BattleOutcome::Ongoing {
                        break;
                    }
                    if bw.allied_ai_phase || bw.active_faction != bw.player_faction {
                        ai.update(&mut bw, &db, 0.1);
                    } else {
                        break;
                    }
                }
            }
            assert!(bw.turn_number >= 2, "Turn loop must advance cleanly through AI turn");
        }
    }

    #[test]
    fn test_all_6_languages_and_intro_slideshow() {
        use super::assets::gamedata::GameLanguage;
        use super::render::slideshow::SlideshowPlayer;

        let pak = PakArchive::locate_and_open().expect("data.pak");
        for &lang in &GameLanguage::ALL {
            let db = GameDatabase::load_with_language(&pak, lang);
            assert!(
                db.strings.len() >= 1000,
                "Language {:?} must load >= 1000 strings (got {})",
                lang,
                db.strings.len()
            );
            assert_eq!(db.sp_missions.len(), 14);
            assert_eq!(db.bootcamp_tips.len(), 18);
        }
        // Verify Portuguese table has real Portuguese text!
        let db_pt = GameDatabase::load_with_language(&pak, GameLanguage::Portuguese);
        assert!(
            db_pt.strings.get("id_0121").map(|s| s.as_str()) == Some("MAPA DA MISSÃO"),
            "Portuguese id_0121 mismatch: {:?}",
            db_pt.strings.get("id_0121")
        );

        // Verify original Intro Slideshow parses all slides + Main_theme.spc sample!
        let intro = SlideshowPlayer::load(&pak, "data/slideshow/ptg_intro.txt")
            .expect("ptg_intro.txt must parse");
        assert!(intro.slides.len() >= 30, "Expected 30+ intro slides, got {}", intro.slides.len());
        assert!(
            intro.samples.iter().any(|s| s.path.eq_ignore_ascii_case("sound/music/Main_theme.spc")),
            "Intro slideshow must schedule sound/music/Main_theme.spc"
        );
        for sl in &intro.slides {
            assert!(
                pak.has_path(&sl.image_path),
                "Missing intro slide image in data.pak: {}",
                sl.image_path
            );
        }
        // Verify ALL 14 per-mission briefing slideshows + authentic menu chrome assets!
        for n in 1..=14 {
            let p = format!("data/slideshow/sp_level{}.txt", n);
            let ss = SlideshowPlayer::load(&pak, &p).expect(&p);
            assert!(!ss.slides.is_empty(), "Empty mission slideshow: {}", p);
        }
        for chrome in [
            "images/menu/Bg.tc",
            "images/menu/Bg-us.tc",
            "images/menu/Bg-german.tc",
            "images/menu/gamelobby-hotseat.tc",
            "images/menu/logo.tc",
            "images/menu/Header2.tc",
            "images/menu/Horizontal-line-01.tc",
            "images/menu/2line-over-badge.tc",
            "images/menu/2line-Select-badge.tc",
            "images/menu/Soldier-grid-badge.tc",
            "images/menu/L-soft-badge.tc",
            "images/menu/R-soft-badge.tc",
            "images/menu/platoon_tags/platoontag-01.tc",
            "images/menu/platoon_tags/platoontag-20.tc",
            "images/menu/devices/Us-mediumtank.tc",
            "images/menu/devices/ger-heavytank.tc",
            "images/ranks/tall/Rank-us-01.tc",
            "images/medals/Icon-medal-us-001.tc",
        ] {
            assert!(pak.has_path(chrome), "Missing authentic menu asset: {}", chrome);
        }
    }

    #[test]
    fn test_audit_v2_all_3_phases_regressions() {
        use super::assets::gamedata::GameLanguage;
        use super::game::ai::TacticalAi;
        use super::game::campaign::CampaignSave;
        use super::game::unit::{Faction, WeaponSlot};
        use super::game::world::{BattleWorld, GameMode, Hotspot, SoundEvent};
        use super::render::slideshow::SlideshowPlayer;
        use super::render::RenderAssets;

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load_with_language(&pak, GameLanguage::Portuguese);
        let mut save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();

        // 1) Verify Phase 2 & 3 data.pak tables & assets (26 ingame battle maps + exact crop heights, 26 level times, 15 quotes, ending+credits, 17 map icons, cursors, announcer SFX!)
        assert_eq!(db.ingame_levelmaps.len(), 26, "Expected all 26 ingame battle maps");
        for (lvl_f, (tc_path, crop_h)) in &db.ingame_levelmaps {
            let raw_tc = pak.read_path(tc_path).expect("battle map tc must exist");
            let tc = TcImage::decode(&raw_tc).expect("battle map tc must decode");
            assert!(
                *crop_h >= 200 && *crop_h <= tc.height,
                "Invalid crop_h {} for {} (tc.height={})",
                crop_h,
                lvl_f,
                tc.height
            );
        }
        assert_eq!(db.level_times.len(), 26, "Expected all 26 level time titles");
        assert!(db.loadscreen_quotes.len() >= 7, "Expected localized WWII historical quotes (excluding N-Gage keypad hints)");
        assert_eq!(db.weapons_axis.get("88mmgun").map(|w| w.display_name.as_str()), Some("88mm Flak 36"));
        assert_eq!(db.weapons_axis.get("assaulttank").map(|w| w.display_name.as_str()), Some("75mm StuK 40"));

        let victory_ss = SlideshowPlayer::load(&pak, "data/slideshow/sp_victory.txt").expect("sp_victory.txt");
        assert!(!victory_ss.slides.is_empty());
        let credits_ss = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt").expect("credits.txt");
        assert!(!credits_ss.slides.is_empty());

        for asset in [
            "sound/AnnAmer/Mission_won1.spc",
            "sound/AnnAmer/Mission_lost1.spc",
            "sound/AnnAmer/Campaign_won1.spc",
            "sound/AnnAmer/Rally_point_taken1.spc",
            "sound/AnnAmer/Rally_point_lost1.spc",
            "sound/AnnAmer/Reinforcements.spc",
            "sound/AnnAmer/support.spc",
            "sound/AnnAmer/supportconfirm.spc",
            "sound/AnnGer/Mission_won1.spc",
            "sound/AnnGer/Rally_point_taken1.spc",
            "sound/fx/jeep.spc",
            "sound/fx/truck.spc",
            "sound/fx/anti_tank.spc",
            "sound/fx/aa_raid.spc",
            "sound/fx/message_arrived.spc",
            "sound/music/Main_theme_end.spc",
            "images/help/gameoverlay-help.tc",
            "images/map_icons/Icon-battlemap-own-soldier.tc",
            "images/map_icons/Icon-battlemap-allied-soldi.tc",
            "images/map_icons/Icon-battlemap-enemy-soldie.tc",
            "images/map_icons/Icon-battlemap-null-tank.tc",
            "sprites/cursors/kursor_run.tc",
            "sprites/cursors/kursor_walk.tc",
            "sprites/cursors/kursor_crawl.tc",
            "sprites/cursors/kursor_drive.tc",
            "sprites/cursors/kursor_mount.tc",
        ] {
            assert!(pak.has_path(asset), "Missing audited asset: {}", asset);
        }

        // Load SP1 Pantelleria for live gameplay regression assertions
        let raw = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl = TeeLevel::parse("sp1_pantelleria.tee", &raw).expect("parse sp1");
        let mut bw = BattleWorld::load(
            lvl,
            GameMode::Campaign(0),
            Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );

        // 2) REGRESSION: 0-AP short-move exploit is FIXED (a 12px step MUST cost at least 1 AP!)
        let si = bw.units.iter().position(|u| u.is_operational() && u.faction == Faction::Allies && !u.is_vehicle).unwrap();
        let (sx, sy) = (bw.units[si].x, bw.units[si].y);
        let mut short_dest = None;
        for deg in (0..360).step_by(30) {
            let rad = (deg as f32).to_radians();
            let cx = sx + rad.cos() * 12.0;
            let cy = sy + rad.sin() * 12.0;
            if !bw.is_point_blocked(cx, cy, Some(si)) {
                short_dest = Some((cx, cy));
                break;
            }
        }
        let (dx, dy) = short_dest.expect("must find 12px walkable step");
        let ap_before = bw.units[si].ap;
        assert!(bw.order_move(si, dx, dy));
        for _ in 0..20 {
            bw.update(0.05, &db);
        }
        assert!(
            bw.units[si].ap < ap_before,
            "Short 12px move MUST deduct at least 1 AP (before={}, after={})",
            ap_before,
            bw.units[si].ap
        );

        // 3) REGRESSION: Wounded soldier (<50 HP) emits authentic `wmove` voice event!
        bw.sound_queue.clear();
        bw.units[si].hp = 35;
        if bw.order_move(si, sx, sy) {
            assert!(
                bw.sound_queue.iter().any(|ev| matches!(ev, SoundEvent::Voice { kind, .. } if kind == "wmove")),
                "Wounded soldier (<50 HP) moving must emit wmove voice"
            );
            for _ in 0..20 {
                bw.update(0.05, &db);
            }
        }
        bw.units[si].hp = bw.units[si].max_hp;

        // 4) REGRESSION: Suppression reduces accuracy in `calc_hit_chance`!
        let ei = bw.units.iter().position(|u| u.alive && u.faction == Faction::Axis && !u.is_vehicle).unwrap();
        bw.units[ei].x = bw.units[si].x + 120.0;
        bw.units[ei].y = bw.units[si].y;
        bw.units[si].suppressed = false;
        let (ch_normal, _, _) = bw.calc_hit_chance_with_extra_ap(si, bw.units[ei].x, bw.units[ei].y, Some(ei), 0, &db);
        bw.units[si].suppressed = true;
        let (ch_suppressed, _, _) = bw.calc_hit_chance_with_extra_ap(si, bw.units[ei].x, bw.units[ei].y, Some(ei), 0, &db);
        assert!(
            ch_suppressed < ch_normal,
            "Suppressed shooter must have strictly lower hit chance ({} vs {})",
            ch_suppressed,
            ch_normal
        );
        bw.units[si].suppressed = false;

        // 5) REGRESSION: Unmanned vehicle CANNOT capture a hotspot!
        let mut empty_veh = bw.units[si].clone();
        empty_veh.id = 999;
        empty_veh.is_vehicle = true;
        empty_veh.passengers.clear();
        empty_veh.vehicle_capacity = 2;
        empty_veh.faction = Faction::Allies;
        empty_veh.x = bw.units[si].x + 300.0;
        empty_veh.y = bw.units[si].y + 300.0;
        let veh_x = empty_veh.x;
        let veh_y = empty_veh.y;
        bw.units.push(empty_veh);
        bw.hotspots.push(Hotspot { tag: 77, x: veh_x, y: veh_y, owner: None, is_sp_marker: false });
        bw.update_hotspots();
        assert_eq!(
            bw.hotspots.last().unwrap().owner,
            None,
            "Unmanned vehicle must NOT capture a hotspot!"
        );

        // 6) REGRESSION: Mounted crew receives kills & XP when their vehicle kills an enemy!
        let veh_idx = bw.units.len() - 1;
        bw.units[si].x = veh_x + 20.0;
        bw.units[si].y = veh_y;
        bw.units[si].ap = 12;
        let mounted = bw.mount_specific_or_approach(si, veh_idx);
        assert_eq!(mounted, Some(veh_idx), "Soldier within 72px must mount exact clicked vehicle");
        let kills_before = bw.units[si].kills;
        bw.units[veh_idx].weapons = vec![WeaponSlot {
            category: "rifle".into(),
            ammo: 30,
            mag: 8,
            mag_size: 8,
        }];
        bw.units[veh_idx].active_weapon = 0;
        bw.units[veh_idx].ap = 15;
        bw.units[ei].x = veh_x + 40.0;
        bw.units[ei].y = veh_y;
        bw.units[ei].hp = 1;
        // Fire until kill (or directly verify crew kill attribution)
        for _ in 0..8 {
            if !bw.units[ei].alive {
                break;
            }
            bw.units[veh_idx].ap = 15;
            let _ = bw.execute_attack(veh_idx, bw.units[ei].x, bw.units[ei].y, Some(ei), &db, false);
        }
        assert!(!bw.units[ei].alive, "Vehicle must be able to kill 1 HP enemy at 40px");
        assert!(
            bw.units[si].kills > kills_before && bw.units[si].xp_earned > 0,
            "Mounted crew soldier must receive kills & XP from vehicle kill (kills={}, xp={})",
            bw.units[si].kills,
            bw.units[si].xp_earned
        );

        // 7) REGRESSION: AI Medic heals wounded comrade & Squad branch cycling works!
        let old_br = save.roster[0].branch.clone();
        save.cycle_soldier_branch(0);
        assert_ne!(save.roster[0].branch, old_br, "cycle_soldier_branch must switch class");
        let mut ai = TacticalAi::new();
        let med_i = bw.units.iter().position(|u| u.alive && u.faction == Faction::Axis && !u.is_vehicle).unwrap();
        bw.units[med_i].weapons = vec![WeaponSlot {
            category: "medikit".into(),
            ammo: 3,
            mag: 1,
            mag_size: 1,
        }];
        bw.units[med_i].active_weapon = 0;
        bw.units[med_i].hp = 20;
        bw.units[med_i].bleeding = true;
        bw.units[med_i].ap = 12;
        bw.units[med_i].is_ai_controlled = true;
        bw.active_faction = Faction::Axis;
        ai.active_unit_cursor = med_i;
        ai.step_timer = 0.0;
        ai.update(&mut bw, &db, 0.05);
        assert!(
            bw.units[med_i].hp > 20 && !bw.units[med_i].bleeding,
            "AI Medic must heal self/comrade when wounded & bleeding (hp={})",
            bw.units[med_i].hp
        );
    }

    #[test]
    fn test_deep_bug_hunt_regressions() {
        use super::game::campaign::CampaignSave;
        use super::game::unit::{AiState, Faction};
        use super::game::world::{BattleWorld, GameMode};
        use super::render::slideshow::SlideshowPlayer;
        use super::render::RenderAssets;

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();

        // 1) Credits slideshow MUST parse authentic `TEXT` captions!
        let cr = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt").expect("credits");
        let captioned = cr.slides.iter().filter(|s| s.caption.is_some()).count();
        assert!(
            captioned >= 20,
            "Credits slideshow must parse >=20 TEXT captions (got {})",
            captioned
        );

        // 2) Hotseat 2P MUST isolate `fow_explored` per faction (Player 2 cannot see Player 1's map!)
        let raw_mp = pak.read_path("levels/mp1_primasole.tee").expect("mp1");
        let lvl_mp = TeeLevel::parse("mp1_primasole.tee", &raw_mp).expect("parse mp1");
        let mut hs = BattleWorld::load(
            lvl_mp,
            GameMode::Hotseat2P,
            Faction::Allies,
            &save.roster,
            6,
            &pak,
            &db,
            &mut assets,
        );
        let p1_explored_start: usize = hs.fow_explored.iter().filter(|&&b| b).count();
        assert!(p1_explored_start > 0);
        assert_eq!(
            hs.fow_explored_axis.iter().filter(|&&b| b).count(),
            0,
            "Axis explored map must start clean before Axis turn"
        );
        hs.end_turn(&db);
        assert_eq!(hs.active_faction, Faction::Axis);
        assert_ne!(
            hs.fow_explored_allies, hs.fow_explored_axis,
            "Hotseat 2P must keep separate explored FoW grids for Allies and Axis!"
        );

        // 3) Armored vehicles MUST protect mounted passengers from explosion blast damage (while vehicle lives!)
        let si = hs.units.iter().position(|u| u.is_operational() && u.faction == Faction::Axis && !u.is_vehicle).unwrap();
        let mut tank = hs.units[si].clone();
        tank.id = 888;
        tank.is_vehicle = true;
        tank.eob_path = "sprites/export/moving_objects/ger/ger_jeep.eob".into();
        tank.hp = 400;
        tank.max_hp = 400;
        tank.ap = 2; // exactly 2 AP!
        tank.vehicle_capacity = 2;
        tank.passengers.clear();
        let (tx, ty) = (tank.x, tank.y);
        hs.units.push(tank);
        let vi = hs.units.len() - 1;
        hs.units[si].ap = 12;
        assert_eq!(hs.mount_specific_or_approach(si, vi), Some(vi));
        let crew_hp_before = hs.units[si].hp;
        hs.apply_explosion(tx, ty, 40.0, 120.0, 0.45, usize::MAX);
        assert!(hs.units[vi].alive, "Tank with 400 HP must survive 120 dmg grenade");
        assert_eq!(
            hs.units[si].hp, crew_hp_before,
            "Mounted crew inside living armored vehicle must NOT take direct blast damage!"
        );
        // Also verify regular grenade (<55px) does NOT spawn an opaque LOS-blocking SmokeCloud!
        assert!(hs.smokes.is_empty(), "Hand grenade (<55px) must NOT create opaque LOS smoke wall");
        // And verify ALL crater textures generated exist in data.pak (never dist-crater-2.tc!)
        for _ in 0..8 {
            hs.apply_explosion(tx + 500.0, ty + 500.0, 40.0, 10.0, 0.5, usize::MAX);
        }
        for c in &hs.craters {
            let cp = format!("textures/dist-crater-{}.tc", c.tex_idx);
            assert!(pak.has_path(&cp), "Generated missing crater texture: {}", cp);
        }

        // 4) Dismounting a vehicle with exactly 2 AP MUST succeed!
        hs.units[vi].ap = 2;
        assert_eq!(
            hs.mount_or_dismount(vi),
            Some(si),
            "Vehicle with 2 AP must allow crew to dismount"
        );

        // 5) Jeep engine SFX must play `jeep`, NOT `tank`!
        hs.units[si].ap = 12;
        assert_eq!(hs.mount_specific_or_approach(si, vi), Some(vi));
        hs.units[vi].ap = 20;
        hs.sound_queue.clear();
        for deg in (0..360).step_by(30) {
            let rad = (deg as f32).to_radians();
            let cx = tx + rad.cos() * 28.0;
            let cy = ty + rad.sin() * 28.0;
            if hs.order_move(vi, cx, cy) {
                assert_eq!(
                    hs.active_movement_loop_fx(),
                    Some("jeep"),
                    "Jeep movement must activate continuous fx/jeep loop"
                );
                break;
            }
        }

        // 6) Bleeding passenger dying at turn start MUST be cleaned from `veh.passengers`!
        hs.units[si].hp = 3;
        hs.units[si].bleeding = true;
        hs.end_turn(&db); // Allies
        hs.end_turn(&db); // Axis -> si bleeds out!
        assert!(!hs.units[si].alive, "Bleeding soldier with 3 HP must die on turn start");
        assert!(
            !hs.units[vi].passengers.contains(&si),
            "Dead bled-out passenger must be removed from vehicle passengers list!"
        );

        // 7) Spotting an Inactive enemy from afar must NOT break stealth by waking them automatically!
        if let Some(en_i) = hs.units.iter().position(|u| u.alive && u.faction == Faction::Allies && !u.is_vehicle) {
            hs.units[en_i].ai_state = AiState::Inactive;
            hs.recompute_visibility();
            assert_eq!(
                hs.units[en_i].ai_state,
                AiState::Inactive,
                "Passive visibility check must not auto-wake Inactive stealth guards"
            );
        }
    }

    #[test]
    fn test_camera_clamped_strictly_inside_tactical_map_all_26_levels() {
        use super::render::battle_renderer::BattleCamera;
        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let iso_y = crate::game::world::ISO_Y;
        let mut checked = 0usize;
        for lvl_name in db.ingame_levelmaps.keys() {
            let path = format!("levels/{}", lvl_name);
            let raw = pak.read_path(&path).expect("level tee missing");
            let lvl = TeeLevel::parse(lvl_name, &raw).expect("parse tee");
            let min_x = lvl.min_x as f32;
            let min_y = lvl.min_y as f32;
            let max_x = lvl.max_x as f32;
            let max_y = lvl.max_y as f32;
            for &(sw, sh) in &[(1280.0f32, 720.0f32), (1920.0, 1080.0), (2560.0, 1440.0)] {
                for &(tx, ty, tz) in &[
                    (-9999.0f32, -9999.0f32, 0.25f32),
                    (9999.0, 9999.0, 0.5),
                    (-9999.0, 9999.0, 2.0),
                    (9999.0, -9999.0, 4.0),
                ] {
                    let mut cam = BattleCamera::new(tx, ty);
                    cam.zoom = tz;
                    cam.clamp_to_bounds_for_viewport(sw, sh, min_x, min_y, max_x, max_y);
                    let half_w = (sw * 0.5) / cam.zoom;
                    let top_ext = ((sh * 0.5 - 46.0) / cam.zoom) / iso_y;
                    let bot_ext = ((sh * 0.5 - 166.0) / cam.zoom) / iso_y;
                    let vis_left = cam.x - half_w;
                    let vis_right = cam.x + half_w;
                    let vis_top = cam.y - top_ext;
                    let vis_bot = cam.y + bot_ext;
                    assert!(
                        vis_left >= min_x - 0.5 && vis_right <= max_x + 0.5,
                        "{} ({}x{}): X viewport [{:.1}..{:.1}] escaped [{:.1}..{:.1}] (zoom={:.2})",
                        lvl_name, sw, sh, vis_left, vis_right, min_x, max_x, cam.zoom
                    );
                    assert!(
                        vis_top >= min_y - 0.5 && vis_bot <= max_y + 0.5,
                        "{} ({}x{}): Y viewport [{:.1}..{:.1}] escaped [{:.1}..{:.1}] (zoom={:.2})",
                        lvl_name, sw, sh, vis_top, vis_bot, min_y, max_y, cam.zoom
                    );
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 26, "Must verify camera clamping on all 26 SP+MP levels");
    }

    #[test]
    fn test_authentic_big_soldier_portraits_decode_and_restore() {
        use super::assets::tc::TcImage;
        use super::render::restore_authentic_soldier_portrait;
        let pak = PakArchive::locate_and_open().expect("data.pak");
        let faces = [
            ("Us-eng-23-026-006.tc", false),
            ("Us-can-23-004-003.tc", false),
            ("Us-eng-18-062-002.tc", false),
            ("Us-aust-23-114-002.tc", false),
            ("Us-fra-23-rl006-05.tc", false),
            ("Us-eng-28-071-007.tc", false),
            ("Us-can-18-014-001.tc", false),
            ("Us-Can-28-rl029-01.tc", false),
            ("Ger-ger-18-002-002.tc", true),
            ("Ger-ger-18-003-006.tc", true),
            ("Ger-ger-18-006-012.tc", true),
            ("Ger-ger-23-024-017.tc", true),
        ];
        for (fname, is_axis) in faces {
            let p = format!("images/menu/soldier_faces/big/{}", fname);
            let raw = pak.read_path(&p).unwrap_or_else(|| panic!("Missing big portrait: {}", p));
            let tc = TcImage::decode(&raw).unwrap_or_else(|| panic!("Failed decode: {}", p));
            assert_eq!((tc.width, tc.height), (176, 208), "Expected 176x208 for {}", p);
            let img = restore_authentic_soldier_portrait(&tc, is_axis);
            assert_eq!((img.width, img.height), (192, 240));
            assert_eq!(img.bytes.len(), 192 * 240 * 4);
        }

        // Verify ALL 23 original `b_guns/*.tc` studio weapon photos + authentic HUD overlays decode & restore cleanly!
        use super::render::restore_authentic_weapon_card;
        let bguns = [
            "us_rifle.tc", "us_smg.tc", "us_sniper.tc", "us_heavyrifle.tc", "us_lmg.tc",
            "us_pistol.tc", "us_grenade.tc", "us_bazooka.tc", "us_flamethrower.tc",
            "us_radio.tc", "us_mine.tc", "medkit.tc",
            "ger_rifle.tc", "ger_smg.tc", "ger_sniper.tc", "ger_heavyrifle.tc", "ger_lmg.tc",
            "ger_pistol.tc", "ger_grenade.tc", "ger_bazooka.tc", "ger_flamethrower.tc",
            "ger_radio.tc", "ger_mine.tc",
        ];
        for g in bguns {
            let p = format!("images/gear_pics/b_guns/{}", g);
            let raw = pak.read_path(&p).unwrap_or_else(|| panic!("Missing b_gun: {}", p));
            let tc = TcImage::decode(&raw).unwrap_or_else(|| panic!("Failed decode: {}", p));
            let img = restore_authentic_weapon_card(&tc);
            assert_eq!((img.width, img.height), (240, 88));
        }
        for hud_tc in [
            "images/menu/ingame/Game-overlay.tc",
            "images/menu/ingame/Game-car-overlay.tc",
            "images/menu/Header.tc",
            "images/menu/Header2.tc",
            "images/menu/1line-badge-01.tc",
            "images/menu/Soldier-grid-badge.tc",
        ] {
            let raw = pak.read_path(hud_tc).unwrap_or_else(|| panic!("Missing HUD asset: {}", hud_tc));
            assert!(TcImage::decode(&raw).is_some(), "Failed HUD decode: {}", hud_tc);
        }

        // Verify `.tee` 3D quadtree heightfield parses cleanly across ALL 26 levels and detects SP1's first trench pit!
        let db = GameDatabase::load(&pak);
        for lvl_name in db.ingame_levelmaps.keys() {
            let path = format!("levels/{}", lvl_name);
            let raw = pak.read_path(&path).expect("level tee missing");
            let lvl = TeeLevel::parse(lvl_name, &raw).expect("parse tee");
            let hm = lvl
                .heightmap
                .as_ref()
                .unwrap_or_else(|| panic!("Missing/invalid heightmap quadtree in {}", lvl_name));
            if lvl_name == "sp1_pantelleria.tee" {
                let pit_depth = hm.trench_depth_world(211.0, 588.0);
                let trench_depth = hm.trench_depth_world(260.0, 520.0);
                let beach_depth = hm.trench_depth_world(-250.0, 750.0);
                assert!(
                    pit_depth >= 6.0 && trench_depth >= 5.0,
                    "SP1 first dugout/trench must be deeply carved (got pit={:.2}, trench={:.2})",
                    pit_depth, trench_depth
                );
                assert!(
                    beach_depth < 1.5,
                    "SP1 flat beach spawn must not be a trench pit (got {:.2})",
                    beach_depth
                );
            }
        }
        // Verify initial camera zoom starts at a comfortable tactical overview (not overly zoomed in!)
        let start_cam = super::render::battle_renderer::BattleCamera::new(0.0, 0.0);
        assert!(start_cam.zoom <= 2.0, "Starting camera zoom too close: {}", start_cam.zoom);

        // Verify official Hotseat turn-handoff screen `bg-nextturn.tc` & stance footstep SFX exist!
        assert!(
            pak.read_path("images/menu/bg-nextturn.tc")
                .and_then(|r| TcImage::decode(&r))
                .is_some(),
            "bg-nextturn.tc must decode cleanly"
        );
        for sfx in ["sound/fx/move_stand.spc", "sound/fx/move_crouch.spc", "sound/fx/move_ground.spc"] {
            assert!(pak.has_path(sfx), "Missing stance footstep SFX: {}", sfx);
        }

        // Verify enterable building interiors (`*in.tc`), CoverPoly geometry, 3D elevation LOS, and Remagen `inst.z`!
        let mut assets = super::render::RenderAssets::new_headless();
        let save = super::game::campaign::CampaignSave::load_or_create(&db);
        let raw_sp1 = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl_sp1 = TeeLevel::parse("sp1_pantelleria.tee", &raw_sp1).expect("parse sp1");
        let sp1 = super::game::world::BattleWorld::load(
            lvl_sp1,
            super::game::world::GameMode::Campaign(0),
            super::game::unit::Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );
        let enterable_count = sp1.props.iter().filter(|p| p.has_interior).count();
        assert!(
            enterable_count >= 5,
            "SP1 must detect enterable buildings/bunkers with roof-off `*in.tc` (got {})",
            enterable_count
        );
        let poly_props = sp1.props.iter().filter(|p| p.cover_poly.len() >= 3).count();
        assert!(
            poly_props >= 20,
            "SP1 props must retain exact `.eob` CoverPoly geometry (got {})",
            poly_props
        );
        // Verify Remagen bridge arch retains elevated `z = 35` and does NOT block ground movement!
        let raw_rem = pak.read_path("levels/mp12_remagen.tee").expect("remagen");
        let lvl_rem = TeeLevel::parse("mp12_remagen.tee", &raw_rem).expect("parse remagen");
        let rem = super::game::world::BattleWorld::load(
            lvl_rem,
            super::game::world::GameMode::SkirmishAi,
            super::game::unit::Faction::Allies,
            &save.roster,
            6,
            &pak,
            &db,
            &mut assets,
        );
        assert!(
            rem.props.iter().any(|p| p.z >= 30.0 && !p.blocks_move),
            "Remagen elevated bridge arch (z=35) must preserve Z height and not block ground movement"
        );
    }

    #[test]
    fn test_audit_v3_phase1_fixes() {
        use super::assets::gamedata::GameLanguage;
        use super::game::ai::TacticalAi;
        use super::game::campaign::CampaignSave;
        use super::game::unit::{AiState, Faction};
        use super::game::world::{BattleWorld, GameMode};

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = super::render::RenderAssets::new_headless();

        // 1) Multi-polygon & circle collider EOB parsing (SP8 coastal artillery + SP1 lighthouse)
        let ca2 = EobObject::parse(
            &pak.read_path("sprites/export/normandy/coastal_artillery/coastal_artillery_2.eob").unwrap(),
            "sprites/export/normandy/coastal_artillery/coastal_artillery_2.eob",
        ).expect("coastal_artillery_2");
        assert_eq!(ca2.primary_polys.len(), 6, "coastal_artillery_2 must parse all 6 polygons");
        assert!(ca2.cover_height() >= 100, "coastal_artillery_2 height must be >= 100 (got {})", ca2.cover_height());
        assert!(ca2.approx_radius() > 130.0, "coastal_artillery_2 radius must not be clamped (got {})", ca2.approx_radius());

        let cat1 = EobObject::parse(
            &pak.read_path("sprites/export/normandy/coastal_artillery/coastal_artillery_turret_1.eob").unwrap(),
            "sprites/export/normandy/coastal_artillery/coastal_artillery_turret_1.eob",
        ).expect("coastal_artillery_turret_1");
        assert_eq!(cat1.primary_polys.len(), 3);
        assert!(cat1.cover_height() >= 70, "turret_1 must take max height across all polys");

        let lh = EobObject::parse(
            &pak.read_path("sprites/export/pantelleria/lighthouse/lighthouse.eob").unwrap(),
            "sprites/export/pantelleria/lighthouse/lighthouse.eob",
        ).expect("lighthouse");
        assert_eq!(lh.primary_polys.len(), 3, "lighthouse must parse all 3 circle colliders");
        assert!(lh.cover_height() >= 140, "lighthouse idle circle height must be >= 140");

        // 2) SP3 Turn 1 BigExplosion 419 must NOT hurt Player 1 squad or halftrack on Frame 0!
        let raw_sp3 = pak.read_path("levels/sp3_road_to_messina.tee").expect("sp3");
        let lvl_sp3 = TeeLevel::parse("sp3_road_to_messina.tee", &raw_sp3).expect("parse sp3");
        let sp3 = BattleWorld::load(
            lvl_sp3,
            GameMode::Campaign(2),
            Faction::Allies,
            &save.roster,
            8,
            &pak,
            &db,
            &mut assets,
        );
        for u in sp3
            .units
            .iter()
            .filter(|u| !u.is_vehicle && u.faction == Faction::Allies && !u.is_ai_controlled)
        {
            assert_eq!(
                u.hp, u.max_hp,
                "SP3 Turn 1 BigExplosion must not damage player soldier {} ({}/{})",
                u.name, u.hp, u.max_hp
            );
            assert!(!u.bleeding && !u.suppressed, "SP3 player soldier {} must start uninjured", u.name);
        }
        let p1_halftrack = sp3
            .units
            .iter()
            .find(|u| u.is_vehicle && u.map_instance_id == 397)
            .expect("SP3 Player 1 M3 Halftrack (iid 397)");
        assert_eq!(
            p1_halftrack.hp, p1_halftrack.max_hp,
            "SP3 Player 1 Halftrack (iid 397) must start at full HP ({}/{})",
            p1_halftrack.hp, p1_halftrack.max_hp
        );

        // 3) SP12 Allied Sherman (veh 280) starts Inactive off-map and deploys onto walkable road on Turn 13!
        let raw_sp12 = pak.read_path("levels/sp12_defend_the_bridge.tee").expect("sp12");
        let lvl_sp12 = TeeLevel::parse("sp12_defend_the_bridge.tee", &raw_sp12).expect("parse sp12");
        let mut sp12 = BattleWorld::load(
            lvl_sp12,
            GameMode::Campaign(11),
            Faction::Allies,
            &save.roster,
            8,
            &pak,
            &db,
            &mut assets,
        );
        let sherman_idx = sp12
            .units
            .iter()
            .position(|u| u.is_vehicle && u.map_instance_id == 280)
            .expect("SP12 Allied Sherman veh 280");
        assert_eq!(sp12.units[sherman_idx].ai_state, AiState::Inactive);
        while sp12.turn_number < 13 || sp12.active_faction != Faction::Allies {
            sp12.end_turn(&db);
        }
        assert_eq!(sp12.units[sherman_idx].ai_state, AiState::Attack);
        assert!(
            sp12.world_to_nav(sp12.units[sherman_idx].x, sp12.units[sherman_idx].y).is_some(),
            "SP12 Sherman must be deployed inside playable nav_grid on Turn 13"
        );

        // 4) Overwatch aim_extra_ap reset + Guard AI keeps primary rifle equipped (Overwatch active!)
        // + Medikit rejects invalid targets without burning AP!
        let raw_sp1 = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl_sp1 = TeeLevel::parse("sp1_pantelleria.tee", &raw_sp1).expect("parse sp1");
        let mut sp1 = BattleWorld::load(
            lvl_sp1,
            GameMode::Campaign(0),
            Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );
        // Check Medikit does not burn AP on full-HP ally
        if let Some(med_i) = sp1.units.iter().position(|u| {
            u.faction == Faction::Allies && u.weapons.iter().any(|w| w.category == "medikit")
        }) {
            let mwi = sp1.units[med_i].weapons.iter().position(|w| w.category == "medikit").unwrap();
            sp1.units[med_i].active_weapon = mwi;
            let ap_before = sp1.units[med_i].ap;
            let ok = sp1.execute_attack(med_i, sp1.units[med_i].x, sp1.units[med_i].y, Some(med_i), &db, false);
            assert!(!ok, "Medikit must reject full-HP non-bleeding target");
            assert_eq!(sp1.units[med_i].ap, ap_before, "Medikit must NOT burn AP on invalid target");
        }
        // Check Overwatch aim_extra_ap is zeroed when ending turn
        sp1.units[0].aim_extra_ap = 6;
        sp1.end_turn(&db);
        assert_eq!(sp1.units[0].aim_extra_ap, 0, "end_turn must zero aim_extra_ap on ending faction");
        // Run Axis AI turn and verify Guard units still have Overwatch-capable gun equipped (not grenade!)
        let mut ai = TacticalAi::new();
        for _ in 0..40 {
            if sp1.active_faction != Faction::Axis {
                break;
            }
            ai.update(&mut sp1, &db, 0.5);
            sp1.update(0.5, &db);
        }
        let guard_with_rifle = sp1.units.iter().any(|u| {
            u.faction == Faction::Axis
                && u.alive
                && !u.is_vehicle
                && u.active_weapon_slot()
                    .map(|s| s.category != "grenade" && s.category != "heavygrenade")
                    .unwrap_or(false)
        });
        assert!(guard_with_rifle, "Axis Guard units must retain primary firearm for Overwatch after AI turn");

        // 5) Missing `resume_btn` localization key fixed in all 6 languages
        for &lang in &GameLanguage::ALL {
            let lbl = super::ui::loc(lang, "resume_btn");
            assert_ne!(lbl, "resume_btn", "resume_btn must be localized for {:?}", lang);
        }
    }

    #[test]
    fn test_audit_v3_phase2_audio_fixes() {
        use super::audio::{resolve_sound_path, resolve_voice_variants};
        use super::game::campaign::CampaignSave;
        use super::game::unit::{Faction, Stance};
        use super::game::world::{BattleWorld, GameMode, SoundEvent};

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = super::render::RenderAssets::new_headless();

        // 1) SP1/SP6 trigger alarm paths resolve cleanly to `sound/*.spc` (not `sound/fx/*.spc`!)
        assert_eq!(
            resolve_sound_path(&pak, "ita_alarm.spc").as_deref(),
            Some("sound/ita_alarm.spc")
        );
        assert_eq!(
            resolve_sound_path(&pak, "ita_were_attacked.spc").as_deref(),
            Some("sound/ita_were_attacked.spc")
        );
        assert_eq!(
            resolve_sound_path(&pak, "ger_alarm.spc").as_deref(),
            Some("sound/ger_alarm.spc")
        );
        assert_eq!(
            resolve_sound_path(&pak, "rifle.spc").as_deref(),
            Some("sound/fx/rifle.spc")
        );

        // 2) Exact voice variant probing skips missing German2/wmove1.spc, never falls back to American for Axis,
        //    and unlocks full 10..15 variant pools for Italian/German2/American2!
        let g2_wmove = resolve_voice_variants(&pak, "German2", "wmove");
        assert!(!g2_wmove.is_empty());
        assert!(g2_wmove.iter().all(|p| pak.has_path(p) && p.contains("German2/")));
        assert!(!g2_wmove.iter().any(|p| p.ends_with("wmove1.spc")));

        let ita_move = resolve_voice_variants(&pak, "Italian", "move");
        assert!(ita_move.len() >= 12, "Italian move must expose full 13-line pool (got {})", ita_move.len());
        let a3_death = resolve_voice_variants(&pak, "American3", "death");
        assert_eq!(a3_death.len(), 5, "American3 death has exact 5 lines in data.pak");
        let unknown_axis = resolve_voice_variants(&pak, "GermanUnknown", "move");
        assert!(unknown_axis.iter().all(|p| p.contains("German/")), "Unknown Axis voice must fall back to German, not American");

        // 3) Movement loop is tracked cleanly by `active_movement_loop_fx` (ZERO stacked 0.5s footstep spam in sound_queue!)
        let raw_sp1 = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl_sp1 = TeeLevel::parse("sp1_pantelleria.tee", &raw_sp1).expect("parse sp1");
        let mut sp1 = BattleWorld::load(
            lvl_sp1,
            GameMode::Campaign(0),
            Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );
        assert_eq!(sp1.active_movement_loop_fx(), None, "Stationary squad must have no movement loop");
        let (ux0, uy0) = (sp1.units[0].x, sp1.units[0].y);
        sp1.units[0].move_queue.push((ux0 + 60.0, uy0));
        sp1.units[0].stance = Stance::Crouch;
        assert_eq!(sp1.active_movement_loop_fx(), Some("move_crouch"));
        sp1.sound_queue.clear();
        for _ in 0..15 {
            sp1.update(0.1, &db);
        }
        let spammed_steps = sp1.sound_queue.iter().any(|ev| {
            matches!(ev, SoundEvent::Fx(n) if n == "move_stand" || n == "move_crouch" || n == "move_ground")
        });
        assert!(!spammed_steps, "update() must NEVER spam one-shot move_*.spc loops into sound_queue!");

        // 4) Hotseat 2P end_turn does not queue duplicate `turn_start` SFX
        let mp_file = &db.mp_maps[0].level_file;
        let raw_mp1 = pak.read_path(&format!("levels/{}", mp_file)).expect("mp1");
        let lvl_mp1 = TeeLevel::parse(mp_file, &raw_mp1).expect("parse mp1");
        let mut hs = BattleWorld::load(
            lvl_mp1,
            GameMode::Hotseat2P,
            Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );
        hs.sound_queue.clear();
        hs.end_turn(&db);
        let queued_turn_start = hs
            .sound_queue
            .iter()
            .any(|ev| matches!(ev, SoundEvent::Fx(n) if n == "turn_start"));
        assert!(!queued_turn_start, "Hotseat 2P end_turn must defer turn_start to handoff dismissal (no double SFX)");
    }

    #[test]
    fn test_audit_v3_phase3_render_and_anim_fixes() {
        use super::assets::upscale::{XBR_HD_FRAGMENT_SHADER, XBR_HD_VERTEX_SHADER};
        use super::game::campaign::CampaignSave;
        use super::game::unit::Faction;
        use super::game::world::{BattleWorld, GameMode};
        use super::render::slideshow::{eval_tracks, SlideshowPlayer};

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = super::render::RenderAssets::new_headless();

        // 1) Officer pistol shoot & directional-preserving fallbacks (never snap to stand1 NW!)
        let off = EobObject::parse(
            &pak.read_path("sprites/export/soldiers/ger_soldier/ger_officer.eob").unwrap(),
            "sprites/export/soldiers/ger_soldier/ger_officer.eob",
        ).expect("ger_officer");
        let (pistol_tc, _, _) = off.resolve_anim("shootpistolstand5").expect("officer pistol shoot");
        assert!(pistol_tc.to_ascii_lowercase().contains("shootpistolstand5"), "got {}", pistol_tc);
        let (fb_tc, _, _) = off.resolve_anim("shootmgstand5").expect("officer fallback");
        assert!(fb_tc.contains('5'), "Officer fallback must preserve facing dir 5 (got {})", fb_tc);

        let ita = EobObject::parse(
            &pak.read_path("sprites/export/soldiers/ita_soldier/ita_soldier.eob").unwrap(),
            "sprites/export/soldiers/ita_soldier/ita_soldier.eob",
        ).expect("ita_soldier");
        let (ita_hit, _, _) = ita.resolve_anim("hitstand6").expect("ita hit fallback");
        assert!(ita_hit.contains('6'), "Italian hit fallback must preserve facing dir 6 (got {})", ita_hit);

        // 2) Destroyed mortars resolve "dead1" -> "dead" wreck sprite (NOT "idle"!)
        for mp in [
            "sprites/export/moving_objects/usa/us_mortar.eob",
            "sprites/export/moving_objects/ger/ger_mortar.eob",
        ] {
            let e = EobObject::parse(&pak.read_path(mp).unwrap(), mp).expect(mp);
            let (dead_tc, _, _) = e.resolve_anim("dead1").expect("mortar dead");
            assert!(
                dead_tc.to_ascii_lowercase().contains("dead"),
                "Destroyed mortar {} must resolve to dead sprite, got {}",
                mp, dead_tc
            );
        }

        // 3) StuG III (`ger_assaulttank`) has no dummy turret so its hull rotates to aim
        let raw_sp11 = pak.read_path("levels/sp11_bridge_hunt.tee").expect("sp11");
        let lvl_sp11 = TeeLevel::parse("sp11_bridge_hunt.tee", &raw_sp11).expect("parse sp11");
        let sp11 = BattleWorld::load(
            lvl_sp11,
            GameMode::Campaign(10),
            Faction::Allies,
            &save.roster,
            8,
            &pak,
            &db,
            &mut assets,
        );
        for stug in sp11.units.iter().filter(|u| u.eob_path.contains("ger_assaulttank")) {
            assert!(
                stug.turret_eob_path.is_none(),
                "StuG III casemate must not attach dummy 9x9 turret EOB"
            );
        }

        // 4) SlideshowPlayer zero pre-fade flash on `intro-c1.tc` & accurate LOOPING flag parsing
        let intro = SlideshowPlayer::load(&pak, "data/slideshow/ptg_intro.txt").expect("ptg_intro");
        let c1 = intro
            .slides
            .iter()
            .find(|s| s.image_path.to_ascii_lowercase().contains("intro-c1"))
            .expect("intro-c1 slide");
        if let Some(first_b) = c1.blends.first() {
            if first_b.time_s > c1.start_ms {
                let pre_blend = eval_tracks(&c1.blends, c1.start_ms + 1.0, 15.0);
                assert!(
                    pre_blend <= 0.01,
                    "intro-c1 must stay transparent before blend.time_s (got {})",
                    pre_blend
                );
            }
        }
        assert!(intro.samples.iter().all(|s| !s.looping), "ptg_intro audio is one-shot");
        let credits = SlideshowPlayer::load(&pak, "data/slideshow/credits.txt").expect("credits");
        assert!(credits.samples.iter().any(|s| s.looping), "credits.txt audio must parse LOOPING");

        // 5) Shader precision & dead micro-AA removal check
        assert!(XBR_HD_VERTEX_SHADER.contains("varying highp vec2 uv;"));
        assert!(!XBR_HD_VERTEX_SHADER.contains("luma_masked"));
        assert!(XBR_HD_FRAGMENT_SHADER.contains("varying highp vec2 uv;"));
        assert!(!XBR_HD_FRAGMENT_SHADER.contains("edge_blend"));
    }

    #[test]
    fn test_audit_v3_phase4_ui_campaign_and_cp1252() {
        use super::assets::gamedata::{decode_cp1252, GameLanguage};
        use super::game::campaign::CampaignSave;
        use super::game::unit::Faction;
        use super::game::world::{BattleWorld, GameMode};

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let mut db = GameDatabase::load(&pak);

        // 1) CP1252 decoder maps typographic punctuation cleanly & leaves ZERO C1 control chars in all 6 tables!
        let sample = decode_cp1252(&[0x85, 0x92, 0x93, 0x94, 0x99]);
        assert_eq!(sample, "…’“”™");
        for &lang in &GameLanguage::ALL {
            db.set_language(&pak, lang);
            for (k, v) in &db.strings {
                assert!(
                    !v.chars().any(|c| ('\u{0080}'..='\u{009F}').contains(&c)),
                    "Language {:?} string '{}' contains undecoded CP1252 C1 control char: {:?}",
                    lang, k, v
                );
            }
        }
        db.set_language(&pak, GameLanguage::English);

        // 2) Authentic animated 7-frame LoadIndicator.tc decodes cleanly
        let li = TcImage::decode(&pak.read_path("images/menu/LoadIndicator.tc").expect("LoadIndicator.tc"))
            .expect("decode LoadIndicator");
        assert!(li.frames.len() >= 7, "LoadIndicator must have >= 7 animated frames (got {})", li.frames.len());

        // 3) Campaign KIA replacement preserves exact slot branch (Medic -> Medic, NOT Sniper at idx 7!) & unique names
        let mut save = CampaignSave {
            language: GameLanguage::English,
            squad_nation: "U.S.A.".into(),
            platoon_tag: 1,
            squad_name: "Test Squad".into(),
            unlocked_mission: 0,
            completed_missions: Vec::new(),
            roster: Vec::new(),
            total_kills: 0,
            total_missions_won: 0,
            recruit_counter: 0,
        };
        save.ensure_full_roster(&db);
        assert_eq!(save.roster[2].branch, "medic");
        let old_medic_name = save.roster[2].name.clone();
        save.roster[2].alive = false;
        save.ensure_full_roster(&db);
        assert_eq!(save.roster[2].branch, "medic", "Fallen Medic must be replaced in-place by a Medic!");
        assert_ne!(save.roster[2].name, old_medic_name, "Replacement recruit must receive a fresh name");
        let second_name = save.roster[2].name.clone();
        save.roster[2].alive = false;
        save.ensure_full_roster(&db);
        assert_ne!(save.roster[2].name, second_name, "Consecutive KIA replacements must not clone names");

        // 4) Purple Heart survives Medic full-heal AND failed missions do NOT increment `missions_survived`!
        let mut assets = super::render::RenderAssets::new_headless();
        let raw_sp1 = pak.read_path("levels/sp1_pantelleria.tee").expect("sp1");
        let lvl_sp1 = TeeLevel::parse("sp1_pantelleria.tee", &raw_sp1).expect("parse sp1");
        let mut sp1 = BattleWorld::load(
            lvl_sp1,
            GameMode::Campaign(0),
            Faction::Allies,
            &save.roster,
            4,
            &pak,
            &db,
            &mut assets,
        );
        let ri = sp1.units[0].roster_idx.expect("Allied unit 0 must map to a roster slot");
        sp1.units[0].wounded_in_battle = true;
        sp1.units[0].hp = sp1.units[0].max_hp; // Simulated Medic full heal!
        let surv_before = save.roster[ri].missions_survived;
        save.record_mission_result(0, false, &sp1.units, &db);
        assert_eq!(
            save.roster[ri].missions_survived, surv_before,
            "Failed mission must NOT increment missions_survived (prevents medal farming)"
        );
        assert!(
            save.roster[ri].medals.iter().any(|m| m == "Purple Heart"),
            "Soldier wounded in battle & healed by Medic must still earn Purple Heart"
        );

        // 5) New localized HUD/Hotseat keys exist across all 6 languages
        for &lang in &GameLanguage::ALL {
            for key in [
                "turn_word",
                "allies_word",
                "axis_word",
                "squad_hdr",
                "bleeding_tag",
                "pinned_tag",
                "overwatch_tag",
                "ai_thinking",
                "pass_controls",
                "hotseat_sub",
            ] {
                assert_ne!(
                    super::ui::loc(lang, key),
                    key,
                    "Missing loc() translation for ({:?}, '{}')",
                    lang, key
                );
            }
        }
    }

    #[test]
    fn test_audit_v4_exhaustive_fixes() {
        use super::assets::gamedata::GameLanguage;
        use super::assets::upscale::{XBR_HD_FRAGMENT_SHADER, XBR_HD_VERTEX_SHADER};
        use super::game::campaign::CampaignSave;
        use super::game::unit::Faction;
        use super::game::world::{BattleWorld, GameMode};

        let pak = PakArchive::locate_and_open().expect("data.pak");
        let mut db = GameDatabase::load(&pak);

        // 1) All 14 SP + 12 MP maps parse the 100-slot binary AI Order Table cleanly & SP12 trig#3/#7 map to exact groups!
        let sp12_raw = pak.read_path("levels/sp12_defend_the_bridge.tee").expect("sp12");
        let sp12 = TeeLevel::parse("sp12_defend_the_bridge.tee", &sp12_raw).expect("parse sp12");
        assert_eq!(sp12.ai_orders.len(), 100, "SP12 must parse all 100 binary AI order slots");
        assert!(
            sp12.ai_orders[3].iter().any(|c| c.group_id == 10),
            "SP12 trig#3 (turn=12) must command Allied Sherman group 10, got {:?}",
            sp12.ai_orders[3]
        );
        assert!(
            !sp12.ai_orders[7].iter().any(|c| c.group_id == 10)
                && sp12.ai_orders[7].iter().any(|c| c.group_id == 5 || c.group_id == 7),
            "SP12 trig#7 (groupmembers(8)<7) must command German groups 5/7 (NOT Sherman 10!), got {:?}",
            sp12.ai_orders[7]
        );

        // 2) EOB parser reads z_base on tree canopies AND parses polygons+circles sequentially!
        let raw = pak
            .read_path("sprites/export/pantelleria/pan_tree_1_00.eob")
            .expect("SP1 tree object must exist in data.pak");
        let eob = EobObject::parse(&raw, "pan_tree_1_00.eob").expect("parse tree");
        assert!(
            eob.primary_polys.iter().any(|p| p.z_base >= 20),
            "Tree canopy must carry z_base >= 20 so ground units aren't blinded under leaves!"
        );

        // 3) Skirmish vs AI as Axis must NOT trigger `allied_ai_phase` (no 2 consecutive Allied turns!)
        let mut save = CampaignSave::load_or_create(&db);
        save.ensure_full_roster(&db);
        let mut assets = super::render::RenderAssets::new_headless();
        let mp1_raw = pak.read_path("levels/mp1_primasole.tee").expect("mp1");
        let mp1 = TeeLevel::parse("mp1_primasole.tee", &mp1_raw).expect("parse mp1");
        let mut sk = BattleWorld::load(
            mp1,
            GameMode::SkirmishAi,
            Faction::Axis,
            &save.roster,
            6,
            &pak,
            &db,
            &mut assets,
        );
        assert_eq!(sk.active_faction, Faction::Allies);
        sk.end_turn(&db);
        assert!(!sk.allied_ai_phase, "Axis Skirmish must NEVER trigger allied_ai_phase!");
        assert_eq!(sk.active_faction, Faction::Axis, "Ending Allied AI turn must immediately hand control to Axis!");

        // 4) SP9 P1 starting soldiers are snapped onto walkable cells (0 immobilized starting soldiers!)
        let sp9_raw = pak.read_path("levels/sp9_sneak_thru.tee").expect("sp9");
        let sp9_lvl = TeeLevel::parse("sp9_sneak_thru.tee", &sp9_raw).expect("parse sp9");
        let sp9 = BattleWorld::load(
            sp9_lvl,
            GameMode::Campaign(8),
            Faction::Allies,
            &save.roster,
            6,
            &pak,
            &db,
            &mut assets,
        );
        for u in sp9.units.iter().filter(|u| u.faction == Faction::Allies && !u.is_ai_controlled && !u.is_vehicle) {
            let cell = sp9.world_to_nav(u.x, u.y).expect("SP9 P1 soldier must be inside nav bounds");
            assert!(
                sp9.is_nav_cell_walkable(cell.0, cell.1),
                "SP9 P1 soldier '{}' must start on a walkable cell after snap!",
                u.name
            );
        }

        // 5) Localization unescapes literal `\t` across all 6 languages & filters N-Gage keypad hints from quotes
        for &lang in &GameLanguage::ALL {
            db.set_language(&pak, lang);
            assert!(
                !db.tr("id_0180").contains("\\t"),
                "id_0180 in {:?} must not contain raw \\t escape sequence!",
                lang
            );
            assert!(
                db.loadscreen_quotes.len() <= 7,
                "N-Gage keypad hints id_0185..0192 must be filtered out of loadscreen_quotes (got {})",
                db.loadscreen_quotes.len()
            );
        }

        // 6) SPC wrapping_add decodes sniperrifle & pistol cleanly, and xBR shaders have TileRepeat vec2 + UvMaxY
        for spc_path in ["sound/fx/sniperrifle.spc", "sound/fx/pistol.spc"] {
            let raw = pak.read_path(spc_path).expect(spc_path);
            let wav = decode_spc_to_wav(&raw).expect("decode spc");
            assert!(wav.len() > 1000, "{} decoded WAV too small", spc_path);
        }
        assert!(!XBR_HD_VERTEX_SHADER.contains("UvMaxY"));
        assert!(XBR_HD_FRAGMENT_SHADER.contains("uniform vec2 TileRepeat;"));
        assert!(XBR_HD_FRAGMENT_SHADER.contains("uniform float UvMaxY;"));
    }
}

/// Regression tests for the December 2026 audit fixes (shooter reveal, AI detection, RNG seed,
/// vehicle AP pools, corpse fog-of-war, two-stage stance animation).
#[cfg(test)]
mod audit_fix_tests {
    use super::assets::gamedata::GameDatabase;
    use super::assets::pak::PakArchive;
    use super::assets::tee::TeeLevel;
    use super::game::campaign::CampaignSave;
    use super::game::unit::{scale_ap, AnimState, Faction, Stance};
    use super::game::world::{BattleWorld, GameMode};
    use super::render::RenderAssets;

    fn load(mi: usize, pak: &PakArchive, db: &GameDatabase, assets: &mut RenderAssets) -> BattleWorld {
        let save = CampaignSave::load_or_create(db);
        let m = &db.sp_missions[mi];
        let raw = pak.read_path(&format!("levels/{}", m.level_file)).unwrap();
        let lvl = TeeLevel::parse(&m.level_file, &raw).unwrap();
        BattleWorld::load(lvl, GameMode::Campaign(mi), Faction::Allies, &save.roster, m.soldier_count, pak, db, assets)
    }

    #[test]
    fn scale_ap_never_creates_free_ap() {
        assert_eq!(scale_ap(21, 21, 24), 24);
        assert_eq!(scale_ap(10, 21, 24), 11);
        assert_eq!(scale_ap(0, 21, 24), 0);
        assert_eq!(scale_ap(-3, 21, 24), 0);
        // Round trip soldier -> vehicle -> soldier never gains AP
        for ap in 0..=21 {
            assert!(scale_ap(scale_ap(ap, 21, 24), 24, 21) <= ap);
        }
    }

    #[test]
    fn battle_rng_differs_between_loads() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let a = load(0, &pak, &db, &mut assets).rng_state;
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = load(0, &pak, &db, &mut assets).rng_state;
        assert_ne!(a, b, "Each battle must get its own random seed");
    }

    #[test]
    fn firing_reveals_shooter_until_its_next_turn() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(1, &pak, &db, &mut assets);
        let ei = bw
            .units
            .iter()
            .position(|u| u.alive && u.faction == Faction::Axis && !u.is_vehicle && !u.spotted)
            .expect("hidden axis unit");
        bw.units[ei].revealed_by_fire = true;
        bw.recompute_visibility();
        assert!(bw.units[ei].spotted, "A unit that fired must stay visible after visibility recompute");
        let (x, y) = (bw.units[ei].x, bw.units[ei].y);
        assert!(bw.is_unit_spotted_by_faction(ei, x, y, Faction::Allies));
        // Allied turn -> Axis turn: the Axis unit's own turn starts, its muzzle flash is gone.
        bw.end_turn(&db);
        while bw.active_faction != Faction::Axis {
            bw.end_turn(&db);
        }
        assert!(!bw.units[ei].revealed_by_fire, "Reveal must clear when the shooter's faction starts its turn");
    }

    #[test]
    fn dead_selected_soldier_auto_selects_next_after_delay() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(1, &pak, &db, &mut assets);
        let si = bw.selected_unit.expect("selected soldier");
        bw.units[si].alive = false;
        bw.update(0.5, &db);
        assert_eq!(bw.selected_unit, Some(si), "Selection waits for the death animation (DEAD_ANIM_DELAY)");
        bw.update(0.6, &db);
        let ni = bw.selected_unit.expect("next soldier selected");
        assert_ne!(ni, si);
        assert!(bw.units[ni].is_operational() && bw.units[ni].faction == bw.units[si].faction);
    }

    /// Long soak (minutes): the AI plays every SP/MP map to the end and per-tick invariants are checked
    /// (AP/HP bounds, vehicle/passenger consistency, units on walkable cells, no stalls or panics).
    /// `SOAK_SEEDS=n` battles per map, `SOAK_ONLY=<file part>`, `SOAK_CHAOS=1` = random player actions.
    #[test]
    #[ignore]
    fn soak_ai_vs_ai_all_maps() {
        use super::game::ai::TacticalAi;
        use super::game::campaign::CampaignSave;
        use super::game::world::{BattleOutcome, GameMode};
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();
        let mut maps: Vec<(String, GameMode, usize)> = Vec::new();
        for (mi, m) in db.sp_missions.iter().enumerate() { maps.push((m.level_file.clone(), GameMode::Campaign(mi), m.soldier_count)); }
        let soak_mode = std::env::var("SOAK_MODE").unwrap_or_default();
        if soak_mode == "hotseat" || soak_mode == "axis" { maps.clear(); }
        for m in &db.mp_maps {
            let gm = if soak_mode == "hotseat" { GameMode::Hotseat2P } else { GameMode::SkirmishAi };
            maps.push((m.level_file.clone(), gm, 6));
        }
        let player_fac = if soak_mode == "axis" { Faction::Axis } else { Faction::Allies };
        let only = std::env::var("SOAK_ONLY").ok();
        let seeds: u32 = std::env::var("SOAK_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        for (file, mode, n) in maps {
            if let Some(o) = &only { if !file.contains(o.as_str()) { continue; } }
            for seed in 0..seeds {
            let raw = pak.read_path(&format!("levels/{}", file)).unwrap();
            let lvl = TeeLevel::parse(&file, &raw).unwrap();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut bw = BattleWorld::load(lvl, mode, player_fac, &save.roster, n, &pak, &db, &mut assets);
                let chaos = std::env::var_os("SOAK_CHAOS").is_some();
                bw.sim_autoplay = !chaos;
                let mut rng: u32 = 0x9E37_79B9 ^ (seed.wrapping_mul(2_654_435_761)) ^ file.len() as u32;
                let mut rnd = move || { rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5; rng };
                let mut actions_this_turn = 0u32;
                let mut ai = TacticalAi::new();
                let mut issues: std::collections::BTreeMap<String, usize> = Default::default();
                let mut add = |k: String| { *issues.entry(k).or_insert(0) += 1; };
                let (mut last_turn, mut stall) = (bw.turn_number, 0u32);
                let mut ticks = 0u64;
                let t0 = std::time::Instant::now();
                while bw.outcome == BattleOutcome::Ongoing && bw.turn_number < 30 {
                    bw.update(0.1, &db);
                    if chaos && bw.active_faction == player_fac && !bw.allied_ai_phase {
                        if !bw.any_unit_moving() {
                            if actions_this_turn >= 30 {
                                actions_this_turn = 0;
                                bw.end_turn(&db);
                            } else {
                                actions_this_turn += 1;
                                let n = bw.units.len();
                                // Mostly own soldiers, sometimes any unit (dead, enemy, vehicle) to probe the guards.
                                let ui = if rnd() % 5 == 0 { rnd() as usize % n } else {
                                    let own: Vec<usize> = (0..n).filter(|&i| bw.units[i].faction == player_fac && bw.units[i].alive).collect();
                                    if own.is_empty() { rnd() as usize % n } else { own[rnd() as usize % own.len()] }
                                };
                                bw.selected_unit = Some(ui);
                                let (ux, uy) = (bw.units[ui].x, bw.units[ui].y);
                                let rx = ux + (rnd() % 400) as f32 - 200.0;
                                let ry = uy + (rnd() % 400) as f32 - 200.0;
                                match rnd() % 9 {
                                    0 | 1 => { let _ = bw.order_move(ui, rx, ry); }
                                    2 | 3 => {
                                        let wl = bw.units[ui].weapons.len();
                                        if wl > 0 { bw.units[ui].active_weapon = rnd() as usize % wl; }
                                        bw.units[ui].aim_extra_ap = [0, 2, 4, 6][rnd() as usize % 4];
                                        let enemies: Vec<usize> = (0..n).filter(|&i| bw.units[i].faction == player_fac.enemy() && bw.units[i].alive).collect();
                                        if !enemies.is_empty() && rnd() % 3 != 0 {
                                            let t = enemies[rnd() as usize % enemies.len()];
                                            let (tx, ty) = (bw.units[t].x, bw.units[t].y);
                                            let _ = bw.calc_hit_chance_with_extra_ap(ui, tx, ty, Some(t), bw.units[ui].aim_extra_ap, &db);
                                            let _ = bw.execute_attack(ui, tx, ty, Some(t), &db, false);
                                        } else {
                                            let _ = bw.execute_attack(ui, rx, ry, None, &db, false);
                                        }
                                    }
                                    4 => { let st = [Stance::Stand, Stance::Crouch, Stance::Prone][rnd() as usize % 3]; let _ = bw.change_stance(ui, st); }
                                    5 => { let _ = bw.reload_weapon(ui); }
                                    6 => { if let Some(ni) = bw.mount_or_dismount(ui) { bw.selected_unit = Some(ni); } }
                                    7 => {
                                        let vehs: Vec<usize> = (0..n).filter(|&i| bw.units[i].is_vehicle).collect();
                                        if !vehs.is_empty() { if let Some(ni) = bw.mount_specific_or_approach(ui, vehs[rnd() as usize % vehs.len()]) { bw.selected_unit = Some(ni); } }
                                    }
                                    _ => { let _ = bw.order_look_at(ui, rx, ry); }
                                }
                            }
                        }
                    } else {
                        actions_this_turn = 0;
                        ai.update(&mut bw, &db, 0.1);
                    }
                    ticks += 1;
                    if bw.turn_number != last_turn { last_turn = bw.turn_number; stall = 0; } else { stall += 1; }
                    if stall > 6000 { add(format!("STALL turn {} fac {:?}", bw.turn_number, bw.active_faction)); break; }
                    let moving = bw.any_unit_moving();
                    for (i, u) in bw.units.iter().enumerate() {
                        if !u.x.is_finite() || !u.y.is_finite() { add(format!("NaN pos {}", u.name)); }
                        if u.ap < 0 { add(format!("neg AP {}", u.name)); }
                        if u.ap > u.max_ap.max(28) + 4 { add(format!("AP>max {} {}/{}", u.name, u.ap, u.max_ap)); }
                        if u.hp > u.max_hp { add(format!("HP>max {}", u.name)); }
                        if u.alive && u.hp <= 0 { add(format!("alive hp<=0 {}", u.name)); }
                        if !u.alive && u.hp > 0 && !u.is_vehicle { add(format!("dead hp>0 {}", u.name)); }
                        if let Some(v) = u.mounted_in {
                            if v >= bw.units.len() || !bw.units[v].passengers.contains(&i) { add(format!("mount desync {}", u.name)); }
                            if !u.alive { add(format!("dead passenger {}", u.name)); }
                        }
                        for &p in &u.passengers { if bw.units.get(p).map(|q| q.mounted_in != Some(i)).unwrap_or(true) { add(format!("passenger desync {}", u.name)); } }
                        if !moving && u.alive && u.mounted_in.is_none() && !u.is_stationary {
                            if let Some((gx, gy)) = bw.world_to_nav(u.x, u.y) {
                                if !bw.is_nav_cell_walkable_for(gx, gy, u.is_vehicle) && bw.turn_number > 1 {
                                    add(format!("on blocked cell {}{}", if u.is_vehicle { "veh " } else { "" }, u.name.split('#').next().unwrap_or("").trim()));
                                }
                            }
                        }
                    }
                    if let Some(si) = bw.selected_unit { if si >= bw.units.len() { add("sel OOB".into()); } }
                }
                let alive = |f: Faction| bw.units.iter().filter(|u| u.alive && u.faction == f && !u.is_vehicle).count();
                (format!("{:?} turn {} A{} X{} ticks {} {:.1}s", bw.outcome, bw.turn_number, alive(Faction::Allies), alive(Faction::Axis), ticks, t0.elapsed().as_secs_f32()), issues)
            }));
            match res {
                Ok((summary, issues)) => {
                    println!("SOAK {:28} s{} {}", file, seed, summary);
                    for (k, c) in issues.iter().take(12) { println!("     ! {} x{}", k, c); }
                }
                Err(e) => {
                    let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    println!("SOAK {:28} s{} PANIC {}", file, seed, msg);
                }
            }
            }
        }
    }

    /// Every asset path, sound effect and text id the code asks for exists in `data.pak`.
    #[test]
    fn code_references_resolve_in_data_pak() {
        use super::assets::gamedata::GameLanguage;
        let pak = PakArchive::locate_and_open().unwrap();
        let mut db = GameDatabase::load(&pak);
        // 1) Every literal asset path in the source exists in data.pak.
        let mut srcs = Vec::new();
        fn walk(d: &std::path::Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out); } else if p.extension().map(|x| x == "rs").unwrap_or(false) {
                    out.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        walk(std::path::Path::new("src"), &mut srcs);
        let mut missing_paths = std::collections::BTreeSet::new();
        let mut ids = std::collections::BTreeSet::new();
        for (f, t) in &srcs {
            for chunk in t.split('"').skip(1).step_by(2) {
                let c = chunk;
                if c.contains('{') || c.contains(' ') || c.contains('<') || c.contains('*') { continue; }
                if (c.ends_with(".tc") || c.ends_with(".eob") || c.ends_with(".spc") || c.ends_with(".tee") || (c.ends_with(".txt") && c.contains('/')))
                    && (c.starts_with("images/") || c.starts_with("sprites/") || c.starts_with("sound/") || c.starts_with("data/") || c.starts_with("levels/") || c.starts_with("menus/"))
                    && !pak.has_path(c) {
                    missing_paths.insert(format!("{} ({})", c, f.rsplit(std::path::is_separator).next().unwrap_or("")));
                }
                if c.len() == 7 && c.starts_with("id_") && c[3..].chars().all(|ch| ch.is_ascii_digit()) { ids.insert(c.to_string()); }
            }
        }
        println!("AUDIT3 missing literal paths: {}", missing_paths.len());
        for m in &missing_paths { println!("   path {}", m); }
        // 2) Sound effects named in code.
        let mut fx: Vec<&str> = vec!["aa_raid","artillery","bullet_flesh","bullet_ground","bullet_metal","bullet_miss","change_stance","change_weapon","exp_metal","invalid_action","medkit","menu_move","message_arrived","mission_failed","mission_start","mission_successful","radio_off1","radio_on","turn_start","menu_select","soldier_select",
            "rifle","sniperrifle","submachinegun_auto","assaultrifle_auto","lightmachinegun","heavymachinegun","pistol","rocketlauncher_heavy","flame_thrower","grenade_throw","portablemortar","tank_gun","anti_tank","radio_on1","radio_on2",
            "exp_charges","exp_grenade","exp_ground","jeep","move_crouch","move_ground","move_stand","tank","truck"];
        fx.sort();
        let miss_fx: Vec<&&str> = fx.iter().filter(|n| !pak.has_path(&format!("sound/fx/{}.spc", n))).collect();
        println!("AUDIT3 missing fx: {:?}", miss_fx);
        for dir in ["AnnAmer", "AnnGer"] {
            for k in ["Mission_won","Mission_lost","Campaign_won","Campaign_lost","Rally_point_taken","Rally_point_lost","Reinforcements"] {
                let ok = pak.has_path(&format!("sound/{}/{}.spc", dir, k)) || pak.has_path(&format!("sound/{}/{}1.spc", dir, k));
                if !ok { println!("AUDIT3 missing announcer {}/{}", dir, k); }
            }
        }
        // 3) Text ids used in code exist in every language.
        for lang in [GameLanguage::English, GameLanguage::Portuguese, GameLanguage::Spanish, GameLanguage::French, GameLanguage::German, GameLanguage::Italian] {
            db.set_language(&pak, lang);
            let miss: Vec<&String> = ids.iter().filter(|k| !db.strings.contains_key(k.as_str())).collect();
            println!("AUDIT3 {:?}: {} strings, {} code ids missing {:?}", lang, db.strings.len(), miss.len(), miss.iter().take(10).collect::<Vec<_>>());
            assert!(miss.is_empty(), "{:?} is missing text ids {:?}", lang, miss);
        }
        println!("AUDIT3 code ids: {}", ids.len());
        // The Italian face path is an alias redirected to an existing German face in the renderer.
        missing_paths.retain(|m| !m.starts_with("images/menu/soldier_faces/Ger-ita-23-001-001.tc"));
        assert!(missing_paths.is_empty(), "missing asset paths: {:?}", missing_paths);
        assert!(miss_fx.is_empty(), "missing sound effects: {:?}", miss_fx);
    }

    /// Long (~40 s): plays the whole 14-mission campaign (with lost attempts and retries) and checks
    /// unlocks, roster size, KIA replacements, ranks, medals and attributes after every mission.
    #[test]
    #[ignore]
    fn campaign_progression_soak() {
        use super::game::ai::TacticalAi;
        use super::game::campaign::CampaignSave;
        use super::game::world::{BattleOutcome, GameMode};
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut save = CampaignSave::load_or_create(&db);
        save.roster.clear();
        save.unlocked_mission = 0;
        save.completed_missions.clear();
        save.total_kills = 0;
        save.total_missions_won = 0;
        save.ensure_full_roster(&db);
        let roster_n = save.roster.len();
        let mut assets = RenderAssets::new_headless();
        let mut problems = Vec::new();
        let mut plan: Vec<(usize, bool)> = Vec::new();
        for mi in 0..db.sp_missions.len() {
            if mi == 3 || mi == 9 { plan.push((mi, false)); } // a lost attempt, then the retry
            plan.push((mi, true));
        }
        for (mi, win) in plan {
            if mi > save.unlocked_mission { problems.push(format!("SP{} not unlocked (unlocked {})", mi + 1, save.unlocked_mission)); }
            let m = &db.sp_missions[mi];
            let raw = pak.read_path(&format!("levels/{}", m.level_file)).unwrap();
            let lvl = TeeLevel::parse(&m.level_file, &raw).unwrap();
            let mut bw = BattleWorld::load(lvl, GameMode::Campaign(mi), Faction::Allies, &save.roster, m.soldier_count, &pak, &db, &mut assets);
            let deployed: Vec<usize> = bw.units.iter().filter_map(|u| u.roster_idx).collect();
            if deployed.len() != m.soldier_count.min(roster_n) { problems.push(format!("SP{} deployed {} of {}", mi + 1, deployed.len(), m.soldier_count)); }
            if deployed.iter().any(|&r| !save.roster[r].alive) { problems.push(format!("SP{} deployed a KIA soldier", mi + 1)); }
            bw.sim_autoplay = true;
            let mut ai = TacticalAi::new();
            let mut ticks = 0;
            while bw.outcome == BattleOutcome::Ongoing && bw.turn_number < 4 && ticks < 20_000 { bw.update(0.1, &db); ai.update(&mut bw, &db, 0.1); ticks += 1; }
            // Make sure at least one survivor exists for a win.
            if win && !bw.units.iter().any(|u| u.roster_idx.is_some() && u.alive) {
                if let Some(u) = bw.units.iter_mut().find(|u| u.roster_idx.is_some()) { u.alive = true; u.hp = 30; }
            }
            let kills_before = save.total_kills;
            let dbf = save.record_mission_result(mi, win, &bw.units, &db);
            let kia = bw.units.iter().filter(|u| u.roster_idx.is_some() && !u.alive).count();
            println!("CAMP SP{:2} {} kia {} kills+{} unlocked {} won {} roster {} ranks {:?}", mi + 1, if win {"WIN "} else {"LOSS"}, kia, save.total_kills - kills_before, save.unlocked_mission, save.total_missions_won, save.roster.len(),
                save.roster.iter().map(|r| r.rank).collect::<Vec<_>>());
            let _ = dbf;
            // Invariants
            if save.roster.len() != roster_n { problems.push(format!("roster size {} != {}", save.roster.len(), roster_n)); }
            if save.roster.iter().filter(|r| r.alive).count() < roster_n { problems.push(format!("after SP{} only {} alive in roster", mi + 1, save.roster.iter().filter(|r| r.alive).count())); }
            let mut names: Vec<&String> = save.roster.iter().map(|r| &r.name).collect();
            names.sort(); let n0 = names.len(); names.dedup();
            if names.len() != n0 { problems.push(format!("duplicate roster names after SP{}", mi + 1)); }
            for r in &save.roster {
                if r.rank > 8 { problems.push(format!("{} rank {}", r.name, r.rank)); }
                let mut md = r.medals.clone(); md.sort(); let l = md.len(); md.dedup();
                if md.len() != l { problems.push(format!("{} duplicate medals", r.name)); }
                if r.base_ap <= 0 || r.base_hp <= 0 { problems.push(format!("{} unrolled attributes", r.name)); }
            }
            if win && !save.completed_missions.contains(&mi) { problems.push(format!("SP{} not in completed", mi + 1)); }
        }
        println!("CAMP completed {:?} unlocked {} total_won {}", save.completed_missions, save.unlocked_mission, save.total_missions_won);
        for p in &problems { println!("   PROBLEM {}", p); }
        assert!(problems.is_empty(), "{} campaign problems", problems.len());
        assert_eq!(save.completed_missions.len(), db.sp_missions.len());
    }

    /// Each campaign mission's scripted win condition can actually be met on its own.
    #[test]
    fn every_campaign_win_trigger_is_achievable() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        for m in &db.sp_missions {
            let raw = pak.read_path(&format!("levels/{}", m.level_file)).unwrap();
            let lvl = TeeLevel::parse(&m.level_file, &raw).unwrap();
            let wins: Vec<String> = lvl.triggers.iter().filter(|t| t.action.to_ascii_lowercase().contains("wingame allies"))
                .map(|t| format!("[t{} a{} {:?}] {}", t.trigger_type, t.target_tag, t.region, t.condition.lines().collect::<Vec<_>>().join(" ").trim())).collect();
            println!("WIN {:28} {}", m.level_file, if wins.is_empty() { "(only: eliminate all)".to_string() } else { wins.join(" || ") });
        }
        // Empirically satisfy each win trigger alone on a fresh world.
        use super::game::campaign::CampaignSave;
        use super::game::world::{BattleOutcome, GameMode};
        let save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();
        for (mi, m) in db.sp_missions.iter().enumerate() {
            let raw = pak.read_path(&format!("levels/{}", m.level_file)).unwrap();
            let triggers = TeeLevel::parse(&m.level_file, &raw).unwrap().triggers;
            for t in triggers.iter().filter(|t| t.action.to_ascii_lowercase().contains("wingame allies")) {
                let lvl = TeeLevel::parse(&m.level_file, &raw).unwrap();
                let mut bw = BattleWorld::load(lvl, GameMode::Campaign(mi), Faction::Allies, &save.roster, m.soldier_count, &pak, &db, &mut assets);
                let cond = t.condition.to_ascii_lowercase();
                let mut how = String::new();
                if cond.contains("groupmembers") {
                    let groups: Vec<u32> = cond.split("groupmembers(").skip(1).filter_map(|x| x.split(')').next()?.parse().ok()).collect();
                    let mut killed = 0;
                    for u in bw.units.iter_mut() {
                        if groups.contains(&u.spawn_tag) && u.faction == Faction::Axis && u.alive { u.alive = false; u.hp = 0; killed += 1; }
                    }
                    how = format!("killed groups {:?} ({} units)", groups, killed);
                } else if cond.contains("maxhp") || cond.contains("hp(") {
                    let tags: Vec<u32> = if cond.contains("hp(") {
                        cond.split("hp(").skip(1).filter_map(|x| x.split(')').next()?.parse().ok()).collect()
                    } else { vec![t.target_tag as u32] };
                    let mut hit = 0;
                    for p in bw.props.iter_mut() { if tags.contains(&p.tag) || (t.target_tag == 0 && p.is_objective) { p.hp = 0; hit += 1; } }
                    for u in bw.units.iter_mut() { if tags.contains(&(u.map_instance_id as u32)) { u.hp = 1; hit += 1; } }
                    how = format!("damaged tags {:?} ({} objects)", tags, hit);
                } else if cond.contains("axis=0") || cond.contains("axis<1") && t.region.is_none() {
                    for u in bw.units.iter_mut() { if u.faction == Faction::Axis { u.alive = false; u.hp = 0; } }
                    how = "eliminated all axis".into();
                }
                if let Some((x0, y0, x1, y1)) = t.region {
                    let (minx, maxx, miny, maxy) = (x0.min(x1) as f32, x0.max(x1) as f32, y0.min(y1) as f32, y0.max(y1) as f32);
                    // kill axis inside the box if the condition needs it
                    if cond.contains("axis") { for u in bw.units.iter_mut() { if u.faction == Faction::Axis && u.x >= minx && u.x <= maxx && u.y >= miny && u.y <= maxy { u.alive = false; u.hp = 0; } } }
                    let ai = bw.units.iter().position(|u| u.faction == Faction::Allies && u.alive && !u.is_vehicle && !u.is_ai_controlled && u.mounted_in.is_none()).unwrap();
                    bw.units[ai].ap = 999;
                    let mut spot = None;
                    let mut y = miny + 4.0;
                    'f: while y < maxy { let mut x = minx + 4.0; while x < maxx {
                        if bw.compute_path(ai, x, y).is_some() { spot = Some((x, y)); break 'f; }
                        x += 8.0; } y += 8.0; }
                    match spot {
                        Some((x, y)) => { bw.units[ai].x = x; bw.units[ai].y = y; how = format!("{} + walked into zone at ({:.0},{:.0})", how, x, y); }
                        None => { how = format!("{} + NO reachable walkable cell in zone", how); }
                    }
                }
                bw.evaluate_triggers(&db);
                let ok = bw.outcome == BattleOutcome::Victory(Faction::Allies);
                println!("WINTEST SP{:2} {} :: {} -> {}", mi + 1, if ok { "OK  " } else { "FAIL" }, how, t.condition.lines().collect::<Vec<_>>().join(" "));
                assert!(ok, "SP{} win trigger not achievable: {} ({})", mi + 1, t.condition, how);
            }
        }
    }

    /// Dev audit: with `PTG_PAK_LOG=<file>`, requests every original file the engine knows how to use
    /// (all languages, 26 maps, every sprite animation frame, terrain textures, voices, effects,
    /// announcer, music, slideshows, briefing maps) and appends the accessed entries to the log.
    #[test]
    #[ignore]
    fn pak_census_request_everything() {
        use super::audio::resolve_voice_variants;
        use super::assets::eob::EobObject;
        use super::assets::gamedata::GameLanguage;
        use super::game::campaign::CampaignSave;
        use super::game::world::GameMode;
        use super::render::slideshow::SlideshowPlayer;
        let pak = PakArchive::locate_and_open().unwrap();
        let mut db = GameDatabase::load(&pak);
        for lang in [GameLanguage::English, GameLanguage::Portuguese, GameLanguage::Spanish, GameLanguage::French, GameLanguage::German, GameLanguage::Italian] {
            db.set_language(&pak, lang);
        }
        db.set_language(&pak, GameLanguage::English);
        let save = CampaignSave::load_or_create(&db);
        let mut assets = RenderAssets::new_headless();
        let mut eobs: std::collections::BTreeSet<String> = Default::default();
        let mut maps: Vec<(String, GameMode, usize)> = Vec::new();
        for (mi, m) in db.sp_missions.iter().enumerate() { maps.push((m.level_file.clone(), GameMode::Campaign(mi), m.soldier_count)); }
        for m in &db.mp_maps { maps.push((m.level_file.clone(), GameMode::SkirmishAi, 6)); }
        for (file, mode, n) in &maps {
            let raw = pak.read_path(&format!("levels/{}", file)).unwrap();
            let lvl = TeeLevel::parse(file, &raw).unwrap();
            for t in &lvl.textures { let _ = pak.read_path(t); }
            let bw = BattleWorld::load(lvl, *mode, Faction::Allies, &save.roster, *n, &pak, &db, &mut assets);
            for u in &bw.units { eobs.insert(u.eob_path.clone()); if let Some(t) = &u.turret_eob_path { eobs.insert(t.clone()); } }
            for p in &bw.props { eobs.insert(p.eob_path.clone()); }
        }
        let mut frames = 0;
        for e in &eobs {
            if let Some(raw) = pak.read_path(e) {
                if let Some(obj) = EobObject::parse(&raw, e) {
                    for a in &obj.anims {
                        if let Some((tcp, _, _)) = obj.resolve_anim(&a.name) { if pak.read_path(&tcp).is_some() { frames += 1; } }
                    }
                }
            }
        }
        // Audio
        let mut voice_dirs: std::collections::BTreeSet<String> = ["American", "American1", "American2", "American3", "German", "Italian"].iter().map(|s| s.to_string()).collect();
        for nat in &db.nations { voice_dirs.insert(nat.voice_dir.clone()); }
        for vd in &voice_dirs { for k in ["move", "wmove", "wounded", "death"] { for v in resolve_voice_variants(&pak, vd, k) { let _ = pak.read_path(&v); } } }
        for fx in ["aa_raid","artillery","bullet_flesh","bullet_ground","bullet_metal","bullet_miss","change_stance","change_weapon","exp_metal","invalid_action","medkit","menu_move","message_arrived","mission_failed","mission_start","mission_successful","radio_off1","radio_on","turn_start","menu_select","soldier_select","rifle","sniperrifle","submachinegun_auto","assaultrifle_auto","lightmachinegun","heavymachinegun","pistol","rocketlauncher_heavy","flame_thrower","grenade_throw","portablemortar","tank_gun","anti_tank","radio_on1","radio_on2","exp_charges","exp_grenade","exp_ground","jeep","move_crouch","move_ground","move_stand","tank","truck"] {
            let _ = pak.read_path(&format!("sound/fx/{}.spc", fx));
        }
        for dir in ["AnnAmer", "AnnGer"] { for k in ["Mission_won","Mission_lost","Campaign_won","Campaign_lost","Rally_point_taken","Rally_point_lost","Reinforcements"] {
            for suf in ["", "1", "2"] { let _ = pak.read_path(&format!("sound/{}/{}{}.spc", dir, k, suf)); }
        } }
        for m in ["Main_theme", "Main_theme_end", "Menace_low", "Multiplayer_Act_1"] { let _ = pak.read_path(&format!("sound/music/{}.spc", m)); }
        // Slideshows and briefing maps
        let mut shows = vec!["data/slideshow/ptg_intro.txt".to_string(), "data/slideshow/credits.txt".into(), "data/slideshow/sp_victory.txt".into()];
        for i in 1..=14 { shows.push(format!("data/slideshow/sp_level{}.txt", i)); }
        for sh in &shows {
            if let Some(p) = SlideshowPlayer::load(&pak, sh) {
                for sl in &p.slides { let _ = pak.read_path(&sl.image_path); }
                for sm in &p.samples { let _ = pak.read_path(&sm.path); }
            }
        }
        for m in &db.sp_missions { let _ = pak.read_path(&m.briefing_map_tc); }
        for (tc, _) in db.ingame_levelmaps.values() { let _ = pak.read_path(tc); }
        println!("CENSUS eobs {} frames {}", eobs.len(), frames);
        super::assets::pak::dump_access_log();
    }

    #[test]
    fn unseen_enemy_corpse_stays_hidden() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(1, &pak, &db, &mut assets);
        let ei = bw
            .units
            .iter()
            .position(|u| {
                u.alive && u.faction == Faction::Axis && !u.is_vehicle && !bw.is_world_visible(u.x, u.y)
            })
            .expect("axis unit in fog");
        bw.units[ei].hp = 1;
        bw.units[ei].spotted = false;
        // Kill it out of sight (e.g. an air strike landing in the fog)
        bw.apply_explosion(bw.units[ei].x, bw.units[ei].y, 40.0, 500.0, 1.0, usize::MAX);
        assert!(!bw.units[ei].alive);
        bw.recompute_visibility();
        assert!(!bw.units[ei].corpse_seen[Faction::Allies.idx()], "Corpse in fog must not be revealed");
        // Once an Allied soldier walks up to it, it becomes known.
        let si = bw.selected_unit.unwrap();
        bw.units[si].x = bw.units[ei].x + 30.0;
        bw.units[si].y = bw.units[ei].y;
        bw.recompute_visibility();
        assert!(bw.units[ei].corpse_seen[Faction::Allies.idx()], "Corpse in sight must become visible");
    }

    #[test]
    fn mounting_empty_vehicle_caps_its_ap_and_dismount_caps_passenger() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(2, &pak, &db, &mut assets); // SP3 has empty Allied vehicles
        let vi = bw
            .units
            .iter()
            .position(|u| u.is_vehicle && u.alive && u.passengers.is_empty() && u.vehicle_capacity > 0 && !u.is_stationary)
            .expect("empty vehicle");
        let si = bw.selected_unit.unwrap();
        bw.units[si].x = bw.units[vi].x + 20.0;
        bw.units[si].y = bw.units[vi].y;
        bw.units[si].ap = 6;
        bw.units[vi].ap = bw.units[vi].max_ap;
        bw.active_faction = bw.units[si].faction;
        let got = bw.mount_specific_or_approach(si, vi);
        assert_eq!(got, Some(vi));
        let expect = scale_ap(3, bw.units[si].max_ap, bw.units[vi].max_ap);
        assert_eq!(bw.units[vi].ap, expect, "Vehicle AP must be capped to the crewman's remaining AP");
        // Dismount: passenger can't leave with more AP than the vehicle had left
        bw.units[si].ap = bw.units[si].max_ap;
        bw.units[vi].ap = 4;
        if bw.mount_or_dismount(vi).is_some() {
            let cap = scale_ap(2, bw.units[vi].max_ap, bw.units[si].max_ap);
            assert!(bw.units[si].ap <= cap, "Passenger AP {} must be <= {}", bw.units[si].ap, cap);
        }
    }

    #[test]
    fn mounted_crew_is_shielded_and_cannot_remount() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(2, &pak, &db, &mut assets);
        let vi = bw
            .units
            .iter()
            .position(|u| u.is_vehicle && u.alive && u.passengers.is_empty() && u.vehicle_capacity > 1 && !u.is_stationary)
            .expect("empty multi-seat vehicle");
        let si = bw.selected_unit.unwrap();
        bw.units[si].x = bw.units[vi].x + 20.0;
        bw.units[si].y = bw.units[vi].y;
        bw.units[si].ap = 20;
        bw.active_faction = bw.units[si].faction;
        assert_eq!(bw.mount_specific_or_approach(si, vi), Some(vi));
        // A rider can't "mount" again (would leave a ghost entry in the first vehicle).
        assert_eq!(bw.mount_or_dismount(si), None);
        assert_eq!(bw.units[vi].passengers, vec![si]);
        // A blast on the vehicle damages the hull, never the soldier riding inside.
        let hp0 = bw.units[si].hp;
        bw.units[vi].hp = 10_000;
        bw.apply_explosion(bw.units[vi].x, bw.units[vi].y, 45.0, 300.0, 1.0, usize::MAX);
        assert!(bw.units[si].alive && bw.units[si].hp == hp0, "crew inside must be shielded");
        assert_eq!(bw.units[si].mounted_in, Some(vi));
    }

    #[test]
    fn stand_to_prone_plays_both_animation_halves() {
        let pak = PakArchive::locate_and_open().unwrap();
        let db = GameDatabase::load(&pak);
        let mut assets = RenderAssets::new_headless();
        let mut bw = load(0, &pak, &db, &mut assets);
        let si = bw.selected_unit.unwrap();
        bw.units[si].stance = Stance::Stand;
        bw.units[si].ap = 20;
        assert!(bw.change_stance(si, Stance::Prone));
        let u = &mut bw.units[si];
        assert!(matches!(u.anim_state, AnimState::StanceChange { .. }));
        u.anim_elapsed = u.anim_duration * 0.2;
        assert!(u.current_anim_spec(&db).0.starts_with("standtocrouch"));
        let first_half_end = u.resolve_frame_index(6, false);
        u.anim_elapsed = u.anim_duration * 0.7;
        assert!(u.current_anim_spec(&db).0.starts_with("crouchtolie"));
        let second_half = u.resolve_frame_index(6, false);
        assert!(first_half_end < 6 && second_half < 6);
        // Prone -> Stand reverses both clips
        u.anim_state = AnimState::StanceChange { from: Stance::Prone, to: Stance::Stand };
        u.anim_elapsed = u.anim_duration * 0.2;
        let (a, rev) = u.current_anim_spec(&db);
        assert!(a.starts_with("crouchtolie") && rev);
        u.anim_elapsed = u.anim_duration * 0.7;
        let (b, rev) = u.current_anim_spec(&db);
        assert!(b.starts_with("standtocrouch") && rev);
    }
}
