use crate::assets::gamedata::{GameDatabase, GameLanguage};
use crate::game::unit::{
    roll_recruit_branch, roll_soldier_attributes, Dice, Faction, SkillKind, RosterSoldier, Unit, WeaponSkills,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const SAVE_FILE: &str = "ptg_reforged_save.json";

/// Resolves save path alongside the packaged executable (falling back to CWD during `cargo test`),
/// preventing divergent save files when launched from different working directories.
fn resolve_save_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let dir_s = dir.to_string_lossy();
            if !dir_s.contains("target") {
                return dir.join(SAVE_FILE);
            }
        }
    }
    PathBuf::from(SAVE_FILE)
}

fn default_platoon_tag() -> u8 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CampaignSave {
    #[serde(default)]
    pub language: GameLanguage,
    #[serde(default)]
    pub squad_nation: String,
    #[serde(default = "default_platoon_tag")]
    pub platoon_tag: u8, // 1..=20 -> `images/menu/platoon_tags/platoontag-XX.tc`
    pub squad_name: String,
    pub unlocked_mission: usize,
    pub completed_missions: Vec<usize>,
    pub roster: Vec<RosterSoldier>,
    pub total_kills: u32,
    pub total_missions_won: u32,
    #[serde(default)]
    pub recruit_counter: u32, // Monotonic seed so KIA replacements never duplicate names/faces across failures!
}

const ALLIED_FACES: &[&str] = &[
    "images/menu/soldier_faces/Us-eng-23-026-006.tc",
    "images/menu/soldier_faces/Us-can-23-004-003.tc",
    "images/menu/soldier_faces/Us-eng-18-062-002.tc",
    "images/menu/soldier_faces/Us-aust-23-114-002.tc",
    "images/menu/soldier_faces/Us-fra-23-rl006-05.tc",
    "images/menu/soldier_faces/Us-eng-28-071-007.tc",
    "images/menu/soldier_faces/Us-can-18-014-001.tc",
    "images/menu/soldier_faces/Us-Can-28-rl029-01.tc",
];

impl CampaignSave {
    pub fn load_or_create(db: &GameDatabase) -> Self {
        let save_path = resolve_save_path();
        let read_path = if save_path.exists() {
            Some(save_path)
        } else if Path::new(SAVE_FILE).exists() {
            Some(PathBuf::from(SAVE_FILE))
        } else {
            None
        };
        if let Some(p) = read_path {
            if let Ok(txt) = fs::read_to_string(&p) {
                let parsed = serde_json::from_str::<CampaignSave>(&txt);
                if parsed.is_err() && !txt.trim().is_empty() {
                    // Never silently lose a campaign: keep the unreadable file aside before a fresh
                    // save is created (and later written over it).
                    let _ = fs::copy(&p, p.with_extension("unreadable.json"));
                }
                if let Ok(mut save) = parsed {
                    if !save.roster.is_empty() {
                        // Migrate older saves that mixed 7 nationalities (French/Polish voices on Allied squad!)
                        if save.squad_nation.is_empty() {
                            save.apply_squad_nation("U.S.A.", db);
                        }
                        let needs_roll = save.roster.iter().any(|s| s.base_ap <= 0 || s.skills.is_unset());
                        save.ensure_full_roster(db);
                        if needs_roll {
                            // Persist the attributes rolled for pre-existing soldiers so they never re-roll.
                            save.save_to_disk();
                        }
                        return save;
                    }
                }
            }
        }
        let mut save = Self {
            language: db.language,
            squad_nation: "U.S.A.".into(),
            platoon_tag: 1,
            squad_name: "1st Allied Task Force".into(),
            unlocked_mission: 0,
            completed_missions: Vec::new(),
            roster: Vec::new(),
            total_kills: 0,
            total_missions_won: 0,
            recruit_counter: 0,
        };
        save.ensure_full_roster(db);
        save
    }

    pub fn platoon_tag_tc(&self) -> String {
        let id = self.platoon_tag.clamp(1, 20);
        format!("images/menu/platoon_tags/platoontag-{:02}.tc", id)
    }

    pub fn cycle_platoon_tag(&mut self, delta: i8) {
        let cur = self.platoon_tag.clamp(1, 20) as i16 - 1;
        let next = (cur + delta as i16).rem_euclid(20) as u8 + 1;
        self.platoon_tag = next;
        self.save_to_disk();
    }

    /// Allows the commander to reassign a squad soldier's specialty branch in HQ before deployment!
    pub fn cycle_soldier_branch(&mut self, roster_idx: usize) {
        const BRANCHES: &[&str] = &[
            "ranger",
            "sniper",
            "medic",
            "heavy_armament_specialist",
            "radio_operator",
        ];
        if let Some(s) = self.roster.get_mut(roster_idx) {
            let cur = BRANCHES
                .iter()
                .position(|&b| b == s.branch.as_str())
                .unwrap_or(0);
            s.branch = BRANCHES[(cur + 1) % BRANCHES.len()].to_string();
            self.save_to_disk();
        }
    }

    pub fn apply_squad_nation(&mut self, nation_name: &str, db: &GameDatabase) {
        let nat = db
            .nations
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(nation_name))
            .unwrap_or(&db.nations[0]);
        self.squad_nation = nat.name.clone();
        for (idx, s) in self.roster.iter_mut().enumerate() {
            let changed_nation = !s.nation.eq_ignore_ascii_case(&nat.name);
            s.nation = nat.name.clone();
            s.flag_tc = nat.flag_tc.clone();
            s.voice_dir = if nat.voice_dir == "American" {
                match idx % 3 {
                    0 => "American",
                    1 => "American2",
                    _ => "American3",
                }
                .to_string()
            } else {
                nat.voice_dir.clone()
            };
            if changed_nation {
                let first = &nat.first_names[(idx * 7 + 3) % nat.first_names.len().max(1)];
                let fam = &nat.family_names[(idx * 13 + 5) % nat.family_names.len().max(1)];
                s.name = format!("{} {}", first, fam);
            }
        }
        self.save_to_disk();
    }

    pub fn save_to_disk(&self) {
        // Write to a temp file and rename over the save, so a crash or power loss mid-write can
        // never leave a truncated (unreadable) campaign behind.
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let path = resolve_save_path();
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json.as_bytes()).is_ok() && fs::rename(&tmp, &path).is_err() {
                let _ = fs::write(&path, json);
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    pub fn ensure_full_roster(&mut self, db: &GameDatabase) {
        let default_branches = [
            "ranger",
            "sniper",
            "medic",
            "heavy_armament_specialist",
            "radio_operator",
            "ranger",
            "heavy_armament_specialist",
            "sniper",
        ];
        if self.squad_nation.is_empty() {
            self.squad_nation = "U.S.A.".into();
        }
        let nat = db
            .nations
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(&self.squad_nation))
            .unwrap_or(&db.nations[0]);

        let make_recruit = |slot_idx: usize,
                            branch: String,
                            used_faces: &[String],
                            recruit_counter: &mut u32|
         -> RosterSoldier {
            let seed = (*recruit_counter as usize) + slot_idx + 7;
            *recruit_counter = recruit_counter.wrapping_add(1);
            let first = &nat.first_names[(seed * 7 + slot_idx * 3) % nat.first_names.len().max(1)];
            let fam = &nat.family_names[(seed * 13 + slot_idx * 5) % nat.family_names.len().max(1)];
            // Pick a portrait face not currently used by any living squad teammate!
            let face = ALLIED_FACES
                .iter()
                .cycle()
                .skip(seed % ALLIED_FACES.len())
                .take(ALLIED_FACES.len())
                .find(|&&f| !used_faces.iter().any(|u| u == f))
                .copied()
                .unwrap_or(ALLIED_FACES[slot_idx % ALLIED_FACES.len()])
                .to_string();
            let voice_dir = if nat.voice_dir == "American" {
                match slot_idx % 3 {
                    0 => "American",
                    1 => "American2",
                    _ => "American3",
                }
                .to_string()
            } else {
                nat.voice_dir.clone()
            };
            RosterSoldier {
                name: format!("{} {}", first, fam),
                nation: nat.name.clone(),
                flag_tc: nat.flag_tc.clone(),
                face_tc: face,
                voice_dir,
                branch,
                rank: if slot_idx == 0 { 2 } else { 0 },
                xp: if slot_idx == 0 { 260 } else { 0 },
                kills: 0,
                devices_destroyed: 0,
                missions_survived: 0,
                medals: Vec::new(),
                alive: true,
                base_ap: 0,
                base_hp: 0,
                skills: WeaponSkills::default(),
            }
        };

        // Replace KIA soldiers IN-PLACE at their original slot so lost Medics/Heavies keep their role
        // and never duplicate `ALLIED_FACES[7]`!
        let mut used_faces: Vec<String> = self
            .roster
            .iter()
            .filter(|s| s.alive)
            .map(|s| s.face_tc.clone())
            .collect();
        for idx in 0..self.roster.len() {
            if !self.roster[idx].alive {
                let keep_branch = self.roster[idx].branch.clone();
                let mut rec = make_recruit(idx, keep_branch, &used_faces, &mut self.recruit_counter);
                // Only the starting squad leader begins as a Sergeant; KIA replacements are fresh privates.
                rec.rank = 0;
                rec.xp = 0;
                used_faces.push(rec.face_tc.clone());
                self.roster[idx] = rec;
            }
        }
        let mut dice = Dice::new(time_seed() ^ (self.recruit_counter as u64) << 32);
        while self.roster.len() < 8 {
            let idx = self.roster.len();
            // Slots 0-4 guarantee one of each specialist; the rest follow the `soldier_data.txt`
            // recruit distribution (ranger 50%, sniper 20%, medic/heavy/radio 10%).
            let br = if idx < 5 {
                default_branches[idx].to_string()
            } else {
                roll_recruit_branch(db, &mut dice)
            };
            let rec = make_recruit(idx, br, &used_faces, &mut self.recruit_counter);
            used_faces.push(rec.face_tc.clone());
            self.roster.push(rec);
        }
        // Roll individual AP / HP / weapon skills (`soldier_data.txt`) for new recruits and for
        // soldiers from saves made before attributes existed.
        for s in &mut self.roster {
            if s.base_ap <= 0 || s.base_hp <= 0 || s.skills.is_unset() {
                let (ap, hp, mut sk) = roll_soldier_attributes(db, &s.branch, &mut dice);
                // Veterans keep credit for their record: +2 per kill, +6 per destroyed vehicle.
                let bonus = s.kills * 2 + s.devices_destroyed * 6;
                for k in [SkillKind::Light, SkillKind::Heavy, SkillKind::Sniper, SkillKind::Grenade] {
                    sk.add(k, bonus / 2);
                }
                if s.base_ap <= 0 {
                    s.base_ap = ap;
                }
                if s.base_hp <= 0 {
                    s.base_hp = hp;
                }
                if s.skills.is_unset() {
                    s.skills = sk;
                }
            }
        }
    }
}

fn time_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5EED)
}

#[derive(Clone, Debug)]
pub struct SoldierDebriefEntry {
    pub name: String,
    pub branch: String,
    pub alive: bool,
    pub mission_kills: u32,
    pub mission_devices: u32,
    pub xp_gained: u32,
    pub old_rank: u8,
    pub new_rank: u8,
    pub new_medals: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MissionDebriefSummary {
    pub won: bool,
    pub mission_score: u32,
    pub soldiers: Vec<SoldierDebriefEntry>,
}

impl CampaignSave {
    pub fn record_mission_result(
        &mut self,
        mission_idx: usize,
        won: bool,
        units: &[Unit],
        db: &GameDatabase,
    ) -> MissionDebriefSummary {
        let mut summary = MissionDebriefSummary {
            won,
            mission_score: 0,
            soldiers: Vec::new(),
        };
        let mut total_new_kills = 0u32;
        let mut total_new_devices = 0u32;
        let mut alive_soldiers = 0u32;

        for u in units {
            if u.faction != Faction::Allies || u.is_vehicle {
                continue;
            }
            if let Some(ri) = u.roster_idx {
                if let Some(rs) = self.roster.get_mut(ri) {
                    let old_rank = rs.rank;
                    let old_medals = rs.medals.clone();
                    let new_kills = u.kills.saturating_sub(rs.kills);
                    let new_devices = u.devices_destroyed.saturating_sub(rs.devices_destroyed);
                    total_new_kills += new_kills;
                    total_new_devices += new_devices;

                    rs.alive = u.alive;
                    if u.alive {
                        rs.skills = u.skills;
                    }
                    self.total_kills += new_kills;
                    rs.kills = u.kills;
                    rs.devices_destroyed = rs.devices_destroyed.max(u.devices_destroyed);

                    let xp_gained = if u.alive {
                        alive_soldiers += 1;
                        if won {
                            rs.missions_survived += 1;
                        }
                        let was_wounded = u.wounded_in_battle || u.hp < u.max_hp || u.bleeding;
                        let xp = u.xp_earned + if won { 100 } else { 0 };
                        rs.award_xp(xp, was_wounded);
                        xp
                    } else {
                        0
                    };
                    let new_medals: Vec<String> = rs
                        .medals
                        .iter()
                        .filter(|m| !old_medals.contains(m))
                        .cloned()
                        .collect();
                    summary.soldiers.push(SoldierDebriefEntry {
                        name: format!("{} {}", rs.rank_name(), rs.name),
                        branch: rs.branch.clone(),
                        alive: u.alive,
                        mission_kills: new_kills,
                        mission_devices: new_devices,
                        xp_gained,
                        old_rank,
                        new_rank: rs.rank,
                        new_medals,
                    });
                }
            }
        }
        // Mission score (own weights: the score keys in database.txt were only for online play and are
        // not read by the original executable).
        summary.mission_score = (if won { 500 } else { 0 })
            + total_new_kills * 100
            + total_new_devices * 250
            + alive_soldiers * 75;

        if won {
            self.total_missions_won += 1;
            if !self.completed_missions.contains(&mission_idx) {
                self.completed_missions.push(mission_idx);
            }
            if mission_idx + 1 > self.unlocked_mission {
                self.unlocked_mission = (mission_idx + 1).min(db.sp_missions.len().saturating_sub(1));
            }
        }
        self.ensure_full_roster(db);
        self.save_to_disk();
        summary
    }
}
