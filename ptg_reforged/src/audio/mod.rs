use crate::assets::pak::PakArchive;
use crate::assets::spc::decode_spc_to_wav;
use macroquad::audio::{
    load_sound_from_bytes, play_sound, stop_sound, PlaySoundParams, Sound,
};
use std::collections::HashMap;

/// Dev-only: `PTG_SOUND_LOG=<file>` appends every sound request (with time) to that file.
fn sound_log(what: &str, path: &str) {
    if let Some(f) = std::env::var_os("PTG_SOUND_LOG") {
        use std::io::Write;
        if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(fh, "{:8.3} {:6} {}", macroquad::time::get_time(), what, path);
        }
    }
}

pub struct AudioManager {
    cache: HashMap<String, Option<Sound>>,
    voice_variants_cache: HashMap<(String, String), Vec<String>>,
    current_music: Option<String>,
    current_music_looped: bool,
    active_move_sound: Option<String>,
    pub muted: bool,
    /// When each resolved sound path last started (for de-duplicating simultaneous triggers).
    last_started: HashMap<String, f64>,
    pub sfx_volume: f32,
    pub music_volume: f32,
    rng_counter: u32,
}

/// Resolves a trigger or SFX path cleanly against `data.pak` (checks exact path, `sound/<p>`, and `sound/fx/<p>`).
/// Fixes SP1/SP6 trigger alarms (`sound/ita_alarm.spc`, `sound/ita_were_attacked.spc`, `sound/ger_alarm.spc`).
pub fn resolve_sound_path(pak: &PakArchive, raw_path: &str) -> Option<String> {
    let norm = raw_path.replace('\\', "/");
    let trimmed = norm.trim_start_matches('/');
    if pak.has_path(trimmed) {
        return Some(trimmed.to_string());
    }
    let under_sound = format!("sound/{}", trimmed);
    if pak.has_path(&under_sound) {
        return Some(under_sound);
    }
    let under_fx = format!("sound/fx/{}", trimmed);
    if pak.has_path(&under_fx) {
        return Some(under_fx);
    }
    None
}

/// Probes all existing `1..=15` voice variants for `(voice_dir, kind)` in `data.pak`,
/// falling back to the matching faction's canonical voice (`German` for Axis, `American` for Allies).
pub fn resolve_voice_variants(pak: &PakArchive, voice_dir: &str, kind: &str) -> Vec<String> {
    let prefix = match kind {
        "move" => "move",
        "wmove" => "wmove",
        "wounded" => "wounded",
        "death" => "death",
        _ => "move",
    };
    let collect_dir = |dir: &str| -> Vec<String> {
        let mut out = Vec::new();
        for n in 1..=15 {
            let p = format!("sound/{}/{}{}.spc", dir, prefix, n);
            if pak.has_path(&p) {
                out.push(p);
            }
        }
        out
    };
    let mut found = collect_dir(voice_dir);
    if found.is_empty() {
        let low = voice_dir.to_ascii_lowercase();
        let fallback_dir = if low.starts_with("ger") || low.starts_with("ita") || low.starts_with("fin") {
            "German"
        } else {
            "American"
        };
        found = collect_dir(fallback_dir);
    }
    found
}

/// Per-sample gain trims: long full-scale stingers sit a little lower so they never swamp the mix.
fn stinger_scale(path: &str) -> f32 {
    let low = path.to_ascii_lowercase();
    if low.ends_with("mission_start.spc")
        || low.ends_with("turn_start.spc")
        || low.ends_with("mission_successful.spc")
        || low.ends_with("mission_failed.spc")
    {
        0.75
    } else if low.ends_with("message_arrived.spc") {
        // HQ-tip notification: a pure 1.6-2 kHz tone mastered at full scale (N-Gage phone beep).
        // On PC speakers/headphones it is piercing, so keep it as a soft chime.
        0.32
    } else {
        1.0
    }
}

impl AudioManager {
    /// True if this exact sound already started within the last 0.35 s. Level scripts and the engine
    /// often request the same sound in the same frame (e.g. `PlaySound Mission_start.spc` from the
    /// `turn=0&time=0` trigger + the engine's own mission-start cue): two identical full-scale
    /// copies in phase double the amplitude and clip.
    fn is_duplicate(&mut self, path: &str) -> bool {
        let now = macroquad::time::get_time();
        let key = path.to_ascii_lowercase();
        if let Some(&t) = self.last_started.get(&key) {
            if now - t < 0.35 {
                return true;
            }
        }
        self.last_started.insert(key, now);
        false
    }

    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            voice_variants_cache: HashMap::new(),
            current_music: None,
            current_music_looped: true,
            active_move_sound: None,
            muted: false,
            last_started: HashMap::new(),
            // Headroom: quad-snd sums voices with NO limiter, and the original `.spc` samples are
            // mastered near full scale. At the old 0.72/0.35 a stinger + voice + footsteps + music
            // summed well past 1.0 and hard-clipped into a harsh, high-pitched crackle.
            sfx_volume: 0.50,
            music_volume: 0.28,
            rng_counter: 1,
        }
    }

    /// Preloads all common UI, combat & movement loop SFX once at startup so frames NEVER flicker!
    pub async fn preload_common(&mut self, pak: &PakArchive) {
        let common = [
            "sound/fx/menu_select.spc",
            "sound/fx/menu_move.spc",
            "sound/fx/soldier_select.spc",
            "sound/fx/change_stance.spc",
            "sound/fx/change_weapon.spc",
            "sound/fx/invalid_action.spc",
            "sound/fx/turn_start.spc",
            "sound/fx/mission_start.spc",
            "sound/fx/rifle.spc",
            "sound/fx/sniperrifle.spc",
            "sound/fx/submachinegun_auto.spc",
            "sound/fx/exp_grenade.spc",
            "sound/fx/bullet_flesh.spc",
            "sound/fx/bullet_miss.spc",
            "sound/fx/move_stand.spc",
            "sound/fx/move_crouch.spc",
            "sound/fx/move_ground.spc",
            "sound/fx/tank.spc",
            "sound/fx/jeep.spc",
            "sound/fx/truck.spc",
            "sound/music/Main_theme.spc",
        ];
        for path in common {
            let _ = self.get_or_load(pak, path).await;
        }
    }

    async fn get_or_load(&mut self, pak: &PakArchive, path: &str) -> Option<Sound> {
        if let Some(cached) = self.cache.get(path) {
            return cached.clone();
        }
        let sound = if let Some(raw) = pak.read_path(path) {
            if let Some(wav) = decode_spc_to_wav(&raw) {
                load_sound_from_bytes(&wav).await.ok()
            } else {
                None
            }
        } else {
            None
        };
        self.cache.insert(path.to_string(), sound.clone());
        sound
    }

    /// Manages a single continuous movement loop (`move_stand`/`move_crouch`/`move_ground`/`tank`/`jeep`/`truck`),
    /// preventing 10-16s `.spc` loops from stacking and stopping them instantly when units halt or die!
    pub async fn set_move_loop(&mut self, pak: &PakArchive, fx_name: Option<&str>) {
        if self.active_move_sound.as_deref() != fx_name.map(|n| format!("sound/fx/{}.spc", n)).as_deref() {
            sound_log("loop", fx_name.unwrap_or("<stop>"));
        }
        if self.muted {
            self.stop_move_loop();
            return;
        }
        let desired_path = fx_name.map(|n| format!("sound/fx/{}.spc", n));
        if self.active_move_sound == desired_path {
            return;
        }

        self.stop_move_loop();
        if let Some(path) = desired_path {
            if let Some(snd) = self.get_or_load(pak, &path).await {
                play_sound(
                    &snd,
                    PlaySoundParams {
                        looped: true,
                        volume: (self.sfx_volume * 0.78).clamp(0.0, 1.0),
                    },
                );
                self.active_move_sound = Some(path);
            }
        }
    }

    pub fn stop_move_loop(&mut self) {
        if let Some(prev) = self.active_move_sound.take() {
            if let Some(Some(s)) = self.cache.get(&prev) {
                stop_sound(s);
            }
        }
    }

    /// Instant synchronous playback for preloaded sounds (never awaits mid-frame).
    pub fn play_fx_now(&mut self, name: &str) {
        sound_log("fxnow", name);
        if self.muted {
            return;
        }
        let path = format!("sound/fx/{}.spc", name);
        if self.is_duplicate(&path) {
            return;
        }
        if let Some(Some(snd)) = self.cache.get(&path) {
            play_sound(
                snd,
                PlaySoundParams {
                    looped: false,
                    volume: (self.sfx_volume * stinger_scale(&path)).clamp(0.0, 1.0),
                },
            );
        }
    }

    pub async fn play_sfx(&mut self, pak: &PakArchive, path: &str, vol_scale: f32) {
        sound_log("sfx", path);
        if self.muted {
            return;
        }
        let resolved = resolve_sound_path(pak, path).unwrap_or_else(|| path.to_string());
        if self.is_duplicate(&resolved) {
            return;
        }
        if let Some(snd) = self.get_or_load(pak, &resolved).await {
            play_sound(
                &snd,
                PlaySoundParams {
                    looped: false,
                    volume: (self.sfx_volume * vol_scale * stinger_scale(&resolved)).clamp(0.0, 1.0),
                },
            );
        }
    }

    pub async fn play_fx(&mut self, pak: &PakArchive, name: &str) {
        let path = format!("sound/fx/{}.spc", name);
        self.play_sfx(pak, &path, 1.0).await;
    }

    pub async fn play_weapon(&mut self, pak: &PakArchive, weapon_cat: &str) {
        self.rng_counter = self.rng_counter.wrapping_mul(1664525).wrapping_add(1013904223);
        let fx = match weapon_cat {
            "rifle" => "rifle",
            "sniperrifle" => "sniperrifle",
            "submachinegun" => "submachinegun_auto",
            "assaultrifle" => "assaultrifle_auto",
            "lightmachinegun" => "lightmachinegun",
            "heavymachinegun" => "heavymachinegun",
            "pistol" => "pistol",
            "rocketlauncherheavy" | "rocketlauncher" => "rocketlauncher_heavy",
            "flamethrower" => "flame_thrower",
            "grenade" | "heavygrenade" => "grenade_throw",
            "portablemortar" | "mortar" => "portablemortar",
            "mediumtank" | "heavytank" | "assaulttank" | "armouredcar" | "armoredcar" => "tank_gun",
            "88mmgun" | "antitankgun" => "anti_tank",
            "radio" => {
                if ((self.rng_counter >> 16) & 1) == 0 {
                    "radio_on1"
                } else {
                    "radio_on2"
                }
            }
            "medikit" => "medkit",
            _ => "rifle",
        };
        self.play_fx(pak, fx).await;
    }

    pub async fn play_voice(&mut self, pak: &PakArchive, voice_dir: &str, kind: &str) {
        self.rng_counter = self.rng_counter.wrapping_mul(1664525).wrapping_add(1013904223);
        let key = (voice_dir.to_string(), kind.to_string());
        let variants = self
            .voice_variants_cache
            .entry(key)
            .or_insert_with(|| resolve_voice_variants(pak, voice_dir, kind))
            .clone();
        if variants.is_empty() {
            return;
        }
        let idx = ((self.rng_counter >> 16) as usize) % variants.len();
        self.play_sfx(pak, &variants[idx], 0.95).await;
    }

    /// Plays official Pathway to Glory radio announcer (`sound/AnnAmer/*` or `sound/AnnGer/*` from `sound/samples.dat`).
    pub async fn play_announcer(&mut self, pak: &PakArchive, is_allies: bool, kind: &str) {
        self.rng_counter = self.rng_counter.wrapping_mul(1664525).wrapping_add(1013904223);
        let dir = if is_allies { "AnnAmer" } else { "AnnGer" };
        let has_two = matches!(
            kind,
            "Mission_won"
                | "Mission_lost"
                | "Campaign_won"
                | "Campaign_lost"
                | "Rally_point_taken"
                | "Rally_point_lost"
        );
        let path = if has_two {
            let n = ((self.rng_counter >> 16) % 2) + 1;
            format!("sound/{}/{}{}.spc", dir, kind, n)
        } else {
            format!("sound/{}/{}.spc", dir, kind)
        };
        if pak.has_path(&path) {
            self.play_sfx(pak, &path, 1.0).await;
        } else {
            let single = format!("sound/{}/{}.spc", dir, kind);
            if pak.has_path(&single) {
                self.play_sfx(pak, &single, 1.0).await;
            }
        }
    }

    pub async fn play_music(&mut self, pak: &PakArchive, path: &str) {
        self.play_music_ex(pak, path, true).await;
    }

    pub async fn play_music_ex(&mut self, pak: &PakArchive, path: &str, looped: bool) {
        if self.current_music.as_deref() == Some(path) && self.current_music_looped == looped {
            return;
        }
        sound_log("music", path);
        if let Some(prev) = self.current_music.take() {
            if let Some(Some(s)) = self.cache.get(&prev) {
                stop_sound(s);
            }
        }
        // Always load into cache even while muted so unmuting later starts music immediately!
        let loaded = self.get_or_load(pak, path).await;
        self.current_music_looped = looped;
        if self.muted {
            self.current_music = Some(path.to_string());
            return;
        }
        if let Some(snd) = loaded {
            play_sound(
                &snd,
                PlaySoundParams {
                    looped,
                    volume: self.music_volume,
                },
            );
            self.current_music = Some(path.to_string());
        }
    }

    pub fn stop_music(&mut self) {
        if let Some(prev) = self.current_music.take() {
            if let Some(Some(s)) = self.cache.get(&prev) {
                stop_sound(s);
            }
        }
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if self.muted {
            self.stop_move_loop();
            if let Some(ref prev) = self.current_music {
                if let Some(Some(s)) = self.cache.get(prev) {
                    stop_sound(s);
                }
            }
        } else if let Some(ref cur) = self.current_music {
            if self.current_music_looped {
                if let Some(Some(s)) = self.cache.get(cur) {
                    play_sound(
                        s,
                        PlaySoundParams {
                            looped: true,
                            volume: self.music_volume,
                        },
                    );
                }
            }
        }
    }
}
