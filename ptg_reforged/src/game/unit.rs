use crate::assets::gamedata::{GameDatabase, WeaponDef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Faction {
    Allies,
    Axis,
}

impl Faction {
    pub fn enemy(self) -> Self {
        match self {
            Self::Allies => Self::Axis,
            Self::Axis => Self::Allies,
        }
    }
    /// Stable array index (`Allies = 0`, `Axis = 1`) for per-faction state.
    pub fn idx(self) -> usize {
        match self {
            Self::Allies => 0,
            Self::Axis => 1,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Allies => "ALLIES",
            Self::Axis => "AXIS",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Stance {
    Stand,
    Crouch,
    Prone,
}

impl Stance {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stand => "STANDING",
            Self::Crouch => "KNEELING",
            Self::Prone => "PRONE",
        }
    }

    /// World units moved per 1 AP (exact PtG ratio from `data/database.txt`:
    /// `SPEED_STAND 3.0`, `SPEED_CROUCH 2.5`, `SPEED_GROUND 1.5`).
    pub fn units_per_ap(self) -> f32 {
        match self {
            Self::Stand => 22.0,
            Self::Crouch => 18.3,
            Self::Prone => 11.0,
        }
    }

    /// Exact Pathway to Glory Overwatch / Interrupt range from `data/database.txt`:
    /// `INTERRUPT_RANGE_STAND 150`, `INTERRUPT_RANGE_CROUCH 220`, `INTERRUPT_RANGE_GROUND 280`.
    pub fn interrupt_range(self) -> f32 {
        match self {
            Self::Stand => 150.0,
            Self::Crouch => 220.0,
            Self::Prone => 280.0,
        }
    }

    /// Directional Overwatch half-angle in radians: exactly `VISIBILITY_ANGLE_STAND 22`,
    /// `CROUCH 16`, `GROUND 12` of a 256-step circle (`database.txt`; same reading as the
    /// vehicles' `*_VISIBILITY_ANGLE 16` = ±22.5°).
    pub fn interrupt_half_angle_rad(self) -> f32 {
        let steps = match self {
            Self::Stand => 22.0f32,
            Self::Crouch => 16.0,
            Self::Prone => 12.0,
        };
        steps / 256.0 * std::f32::consts::TAU
    }

    /// Accuracy multiplier for the shooter in this stance
    pub fn shooter_acc_bonus(self) -> f32 {
        match self {
            Self::Stand => 0.0,
            Self::Crouch => 0.10,
            Self::Prone => 0.18,
        }
    }

    /// Evasion / hit-chance penalty applied against shots targeting a soldier in this stance
    pub fn target_evasion_penalty(self) -> f32 {
        match self {
            Self::Stand => 0.0,
            Self::Crouch => 0.14,
            Self::Prone => 0.28,
        }
    }

    /// Sight range multiplier against this stance. The original has a single
    /// `visibilityrange_normal 450` for every stance (no stance stealth), so this is always 1.0.
    pub fn visibility_factor(self) -> f32 {
        1.0
    }

    /// Stand <-> Prone transitions pass through the crouch pose (two animation clips back to back).
    pub fn is_two_stage_change(from: Stance, to: Stance) -> bool {
        matches!(
            (from, to),
            (Stance::Stand, Stance::Prone) | (Stance::Prone, Stance::Stand)
        )
    }

    pub fn change_cost(from: Stance, to: Stance) -> i32 {
        if from == to {
            return 0;
        }
        match (from, to) {
            (Stance::Stand, Stance::Prone) | (Stance::Prone, Stance::Stand) => 3,
            _ => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimState {
    Idle,
    Move,
    Shoot,
    Throw,
    Hit,
    StanceChange { from: Stance, to: Stance },
    Dead,
}

/// Authentic Pathway to Glory enemy AI states (confirmed in `6r72.app`:
/// `InactiveState`, `IdleState`, `GuardState`, `DefendState`, `AttackState`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AiState {
    Inactive, // Distant garrison out of sector; sleeps (0ms turn) until alerted
    Guard,    // Holds defensive post/trench in Overwatch; fires if enemy enters sight
    Defend,   // Alerted: takes nearby cover, crouches & engages
    Attack,   // Active combat: advances cover-to-cover and assaults
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeaponSlot {
    pub category: String,
    pub ammo: u32,
    pub mag: u32,
    pub mag_size: u32,
}

/// The four per-soldier weapon skills of the original (`menus/soldier_info.menu`: Light / Heavy /
/// Sniper / Grenade). Raised by `SKILLADD_SOLDIER_KILL` / `SKILLADD_DEVICE_DESTROY` on kills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponSkills {
    pub light: u32,
    pub heavy: u32,
    pub sniper: u32,
    pub grenade: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillKind {
    Light,
    Heavy,
    Sniper,
    Grenade,
}

impl SkillKind {
    /// Which weapon skill a weapon category trains / uses (None for radio & medkit).
    pub fn for_category(cat: &str) -> Option<Self> {
        match cat {
            "rifle" | "submachinegun" | "assaultrifle" | "pistol" | "lightmachinegun" => Some(Self::Light),
            "sniperrifle" => Some(Self::Sniper),
            "grenade" | "heavygrenade" | "portablemortar" => Some(Self::Grenade),
            "radio" | "medikit" => None,
            _ => Some(Self::Heavy), // bazooka, flamethrower, HMG, mortar, tank & AT guns
        }
    }
}

impl WeaponSkills {
    pub fn uniform(v: u32) -> Self {
        Self { light: v, heavy: v, sniper: v, grenade: v }
    }
    pub fn get(&self, k: SkillKind) -> u32 {
        match k {
            SkillKind::Light => self.light,
            SkillKind::Heavy => self.heavy,
            SkillKind::Sniper => self.sniper,
            SkillKind::Grenade => self.grenade,
        }
    }
    pub fn add(&mut self, k: SkillKind, v: u32) {
        let s = match k {
            SkillKind::Light => &mut self.light,
            SkillKind::Heavy => &mut self.heavy,
            SkillKind::Sniper => &mut self.sniper,
            SkillKind::Grenade => &mut self.grenade,
        };
        *s = (*s + v).min(100);
    }
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }
}

/// Small deterministic generator for recruit rolls (xorshift64*).
pub struct Dice(pub u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform integer in `lo..=hi`.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next() % (hi - lo + 1) as u64) as i32
    }
}

/// Rolls a new soldier's individual attributes from `soldierpool/soldier_data.txt`
/// (`actionpoints 20 25`, `hitpoints 85 100`, `experience 35 70`). The four weapon skills start
/// around the rolled experience, with the soldier's specialty a little higher.
pub fn roll_soldier_attributes(db: &GameDatabase, branch: &str, dice: &mut Dice) -> (i32, i32, WeaponSkills) {
    let r = &db.soldier_ranges;
    let ap = dice.range(r.action_points.0, r.action_points.1);
    let hp = dice.range(r.hit_points.0, r.hit_points.1);
    let exp = dice.range(r.experience.0, r.experience.1);
    let mut roll = |bonus: i32| (exp + bonus + dice.range(-5, 5)).clamp(0, 100) as u32;
    let spec = |k: SkillKind| -> i32 {
        let s = match branch {
            "sniper" => SkillKind::Sniper,
            "heavy_armament_specialist" | "bazooka" => SkillKind::Heavy,
            "ranger" | "submachinegunner" | "rifleman" | "pistoleer" => SkillKind::Light,
            _ => return 0,
        };
        if s == k { 10 } else { 0 }
    };
    let skills = WeaponSkills {
        light: roll(spec(SkillKind::Light)),
        heavy: roll(spec(SkillKind::Heavy)),
        sniper: roll(spec(SkillKind::Sniper)),
        grenade: roll(0),
    };
    (ap, hp, skills)
}

/// Picks a recruit branch by the `soldier_data.txt` distribution (ranger 50%, sniper 20%, ...).
pub fn roll_recruit_branch(db: &GameDatabase, dice: &mut Dice) -> String {
    let total: u32 = db.recruit_branches.iter().map(|(_, p)| *p).sum();
    if total == 0 {
        return "ranger".into();
    }
    let mut pick = (dice.next() % total as u64) as u32;
    for (b, p) in &db.recruit_branches {
        if pick < *p {
            return b.clone();
        }
        pick -= p;
    }
    "ranger".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RosterSoldier {
    pub name: String,
    pub nation: String,
    pub flag_tc: String,
    pub face_tc: String,
    pub voice_dir: String,
    pub branch: String,
    pub rank: u8, // 0=Pvt .. 6=Capt
    pub xp: u32,
    pub kills: u32,
    #[serde(default)]
    pub devices_destroyed: u32,
    pub missions_survived: u32,
    pub medals: Vec<String>,
    pub alive: bool,
    /// Individual attributes rolled at recruitment (`soldier_data.txt`). 0 = not rolled yet
    /// (old saves) -> filled in by `CampaignSave::ensure_attributes`.
    #[serde(default)]
    pub base_ap: i32,
    #[serde(default)]
    pub base_hp: i32,
    #[serde(default)]
    pub skills: WeaponSkills,
}

impl RosterSoldier {
    /// Exact 9 soldier ranks from `data/database.txt` (`SOLDIER_MAX_RANK 8`: Private..Major).
    pub fn rank_name(&self) -> &'static str {
        match self.rank {
            0 => "Pvt.",
            1 => "Cpl.",
            2 => "Sgt.",
            3 => "S/Sgt.",
            4 => "1st Sgt.",
            5 => "2nd Lt.",
            6 => "1st Lt.",
            7 => "Capt.",
            _ => "Maj.",
        }
    }

    pub fn branch_label(&self) -> &'static str {
        match self.branch.as_str() {
            "sniper" => "Sniper",
            "medic" => "Medic",
            "heavy_armament_specialist" | "bazooka" => "Heavy Weapons",
            "radio_operator" => "Radio Operator",
            "ranger" => "Ranger",
            "submachinegunner" => "Assault SMG",
            "rifleman" => "Rifleman",
            _ => "Infantry",
        }
    }

    pub fn award_xp(&mut self, amount: u32, was_wounded: bool) {
        self.xp += amount;
        let new_rank = match self.xp {
            0..=99 => 0,
            100..=229 => 1,
            230..=399 => 2,
            400..=649 => 3,
            650..=999 => 4,
            1000..=1499 => 5,
            1500..=2199 => 6,
            2200..=3099 => 7,
            _ => 8,
        };
        if new_rank > self.rank {
            self.rank = new_rank;
        }
        // Authentic 6 medals from `data/database.txt`!
        let mut grant = |name: &str| {
            if !self.medals.iter().any(|m| m == name) {
                self.medals.push(name.to_string());
            }
        };
        if was_wounded {
            grant("Purple Heart");
        }
        // Authentic thresholds from `data/database.txt`:
        // SILVER_STAR: 10 kills / 2 devices / 2 missions
        if self.kills >= 10 || self.devices_destroyed >= 2 || self.missions_survived >= 2 {
            grant("Silver Star");
        }
        // BRONZE_STAR: 20 kills / -1 devices / 4 missions
        if self.kills >= 20 || self.missions_survived >= 4 {
            grant("Bronze Star");
        }
        // DISTINGUISHED_SERVICE_CROSS: 30 kills / 4 devices / 6 missions
        if self.kills >= 30 || self.devices_destroyed >= 4 || self.missions_survived >= 6 {
            grant("Distinguished Service Cross");
        }
        // LEGION_OF_MERIT: 50 kills / 6 devices / 8 missions
        if self.kills >= 50 || self.devices_destroyed >= 6 || self.missions_survived >= 8 {
            grant("Legion of Merit");
        }
        // SOLDIERS_MEDAL: 70 kills / 8 devices / 12 missions
        if self.kills >= 70 || self.devices_destroyed >= 8 || self.missions_survived >= 12 {
            grant("Soldier's Medal");
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: usize,
    pub map_instance_id: u16, // Exact `.tee` instance_id (for `ai ... veh <id>` crew mounting!)
    pub spawn_tag: u32,       // Exact `.tee` `tag` for `groupmembers(G)=0` & `hp(T)<=X` triggers!
    pub roster_idx: Option<usize>,
    pub is_ai_controlled: bool, // True for Axis AI AND friendly yellow Allied NPCs (SP10/SP12)!
    pub name: String,
    pub branch: String,
    pub nation: String,
    pub flag_tc: String,
    pub face_tc: String,
    pub voice_dir: String,
    pub faction: Faction,
    pub is_vehicle: bool,
    pub is_stationary: bool, // True for mounted HMG, mortars, 88mm & AT guns (rotate/fire only)
    pub eob_path: String,
    pub turret_eob_path: Option<String>,
    pub x: f32,
    pub y: f32,
    pub facing: u8,               // 0..7 for infantry, 0..23 for vehicles
    pub target_facing: u8,        // smooth hull rotation target
    pub turret_facing: u8,        // 0..23 for tanks
    pub target_turret_facing: u8, // smooth turret rotation target
    pub turn_accum: f32,
    pub stance: Stance,
    pub hp: i32,
    pub max_hp: i32,
    pub ap: i32,
    pub max_ap: i32,
    pub aim_extra_ap: i32, // 0, 2, 4, or 6 extra AP spent on careful aiming
    pub rank: u8,
    pub kills: u32,
    pub devices_destroyed: u32,
    pub xp_earned: u32,
    pub bleeding: bool,
    pub wounded_in_battle: bool, // Preserves Purple Heart eligibility even if a Medic heals the soldier to full HP!
    pub suppressed: bool,
    pub alive: bool,
    pub spotted: bool,
    pub weapons: Vec<WeaponSlot>,
    pub active_weapon: usize,
    pub anim_state: AnimState,
    pub anim_timer: f32,
    pub anim_duration: f32,
    pub anim_elapsed: f32,
    pub anim_frame: usize,
    pub move_queue: Vec<(f32, f32)>,
    pub move_step_ap_accum: f32,
    pub overwatch_shots_left: u8,
    pub ai_state: AiState,
    pub guard_x: f32,
    pub guard_y: f32,
    pub mounted_in: Option<usize>, // index of vehicle unit if this soldier is riding inside
    pub passengers: Vec<usize>,    // indices of mounted infantry inside this vehicle
    pub vehicle_capacity: usize,   // CAPASITY_* from data/database.txt
    /// Set when this unit fires: it stays revealed to the enemy until its own faction's next turn begins.
    pub revealed_by_fire: bool,
    /// Whether each faction (`[Allies, Axis]`) has actually seen this unit's corpse (prevents fog-of-war leaks).
    pub corpse_seen: [bool; 2],
    /// Weapon skills (soldiers) or `DEVICE_SHOOTING_SKILL` (vehicles & mounted guns).
    pub skills: WeaponSkills,
    /// Rounds fired this turn per weapon slot (column 3 of weaponinfo: max fire rate per turn).
    pub rounds_fired: Vec<u32>,
}

impl Unit {
    pub fn active_weapon_slot(&self) -> Option<&WeaponSlot> {
        self.weapons.get(self.active_weapon)
    }

    /// Rounds the active weapon may still fire this turn (`max fire rate in a turn`, weaponinfo
    /// column 3). Radio and medkit are gear, not weapons, and are not limited.
    pub fn rounds_left_this_turn(&self, db: &GameDatabase) -> u32 {
        let Some(w) = self.active_weapon_def(db) else { return 0 };
        if matches!(w.category.as_str(), "radio" | "medikit") {
            return u32::MAX;
        }
        let used = self.rounds_fired.get(self.active_weapon).copied().unwrap_or(0);
        w.max_fire_rate.max(1).saturating_sub(used)
    }

    pub fn note_rounds_fired(&mut self, n: u32) {
        let i = self.active_weapon;
        if self.rounds_fired.len() <= i {
            self.rounds_fired.resize(i + 1, 0);
        }
        self.rounds_fired[i] += n;
    }

    /// Skill value used with the active weapon.
    pub fn active_skill(&self, db: &GameDatabase) -> u32 {
        self.active_weapon_def(db)
            .and_then(|w| SkillKind::for_category(&w.category))
            .map(|k| self.skills.get(k))
            .unwrap_or(40)
    }

    pub fn active_weapon_def<'a>(&self, db: &'a GameDatabase) -> Option<&'a WeaponDef> {
        let slot = self.active_weapon_slot()?;
        let (primary, fallback) = match self.faction {
            Faction::Allies => (&db.weapons_allies, &db.weapons_axis),
            Faction::Axis => (&db.weapons_axis, &db.weapons_allies),
        };
        primary
            .get(&slot.category)
            .or_else(|| fallback.get(&slot.category))
    }

    pub fn set_facing_toward(&mut self, tx: f32, ty: f32) {
        let dx = tx - self.x;
        let dy = ty - self.y;
        if dx * dx + dy * dy < 0.01 {
            return;
        }
        // Verified visually from data.pak sprites: dir 1 = NW (-135 deg), clockwise!
        // 1=NW, 2=N, 3=NE, 4=E, 5=SE, 6=S, 7=SW, 8=W (and 1..24 for vehicles: 1=NW, 7=NE, 13=SE, 19=SW)
        let angle = dy.atan2(dx);
        let norm = (angle + 3.0 * std::f32::consts::FRAC_PI_4 + std::f32::consts::TAU)
            % std::f32::consts::TAU;
        if self.is_vehicle {
            let dir = ((norm / std::f32::consts::TAU) * 24.0).round() as u8 % 24;
            self.target_turret_facing = dir;
            if self.turret_eob_path.is_none() {
                self.target_facing = dir;
            }
        } else {
            let dir = ((norm / std::f32::consts::TAU) * 8.0).round() as u8 % 8;
            self.facing = dir;
            self.target_facing = dir;
        }
    }

    pub fn set_hull_facing_toward(&mut self, tx: f32, ty: f32) {
        let dx = tx - self.x;
        let dy = ty - self.y;
        if dx * dx + dy * dy < 0.01 {
            return;
        }
        let angle = dy.atan2(dx);
        let norm = (angle + 3.0 * std::f32::consts::FRAC_PI_4 + std::f32::consts::TAU)
            % std::f32::consts::TAU;
        if self.is_vehicle {
            self.target_facing = ((norm / std::f32::consts::TAU) * 24.0).round() as u8 % 24;
        } else {
            let dir = ((norm / std::f32::consts::TAU) * 8.0).round() as u8 % 8;
            self.facing = dir;
            self.target_facing = dir;
        }
    }

    /// Advances smooth step-by-step rotation along the shortest arc (especially crisp for 24-dir tank hulls & turrets).
    pub fn step_smooth_rotation(&mut self, dt: f32) {
        if !self.is_vehicle {
            self.facing = self.target_facing;
            return;
        }
        self.turn_accum += dt;
        // 24-dir smooth rotation: ~26 steps/sec feels weighty and mechanical without lagging combat
        const STEP_INTERVAL: f32 = 1.0 / 26.0;
        while self.turn_accum >= STEP_INTERVAL {
            self.turn_accum -= STEP_INTERVAL;
            if self.turret_facing != self.target_turret_facing {
                self.turret_facing = step_dir_24(self.turret_facing, self.target_turret_facing);
            }
            if self.facing != self.target_facing {
                self.facing = step_dir_24(self.facing, self.target_facing);
            }
            if self.turret_facing == self.target_turret_facing && self.facing == self.target_facing {
                self.turn_accum = 0.0;
                break;
            }
        }
    }

    /// True if this unit can act on the battlefield: alive, not inside a vehicle, and (if a vehicle) manned by crew!
    pub fn is_operational(&self) -> bool {
        self.alive && self.mounted_in.is_none() && (!self.is_vehicle || !self.passengers.is_empty())
    }

    pub fn can_overwatch(&self, db: &GameDatabase) -> bool {
        if !self.is_operational() || self.suppressed {
            return false;
        }
        if let Some(w) = self.active_weapon_def(db) {
            if w.category == "medikit"
                || w.category == "radio"
                || w.category == "grenade"
                || w.category == "heavygrenade"
                || w.category == "mortar"
                || w.category == "portablemortar"
            {
                return false;
            }
            if let Some(slot) = self.active_weapon_slot() {
                let has_round = if slot.mag_size > 1 {
                    slot.mag > 0
                } else {
                    slot.ammo > 0
                };
                return self.ap >= w.min_ap && has_round && self.rounds_left_this_turn(db) > 0;
            }
        }
        false
    }

    /// World-space forward aim angle in radians (dir 0 = NW = -135°, clockwise).
    /// Uses `target_turret_facing` / `target_facing` so Overwatch & hidden AI vision never desync during turns!
    pub fn watch_angle_rad(&self) -> f32 {
        let frac = if self.is_vehicle {
            let dir = if self.turret_eob_path.is_some() {
                self.target_turret_facing
            } else {
                self.target_facing
            };
            (dir % 24) as f32 / 24.0
        } else {
            (self.target_facing % 8) as f32 / 8.0
        };
        frac * std::f32::consts::TAU - 3.0 * std::f32::consts::FRAC_PI_4
    }

    /// Returns `(center_angle_rad, half_angle_rad, range)` for authentic directional Interrupt/Overwatch!
    /// Matches `data/database.txt`:
    /// - Tanks & 88mm/AT Guns: `TANK_INTERRUPT_RANGE / GUN_INTERRUPT_RANGE = 300`, angle `16` (±22.5°)
    /// - Mortars, HMGs, Halftracks, Jeeps, Trucks, Armoured Cars: `MORTAR/DEVICE_INTERRUPT_RANGE = 250`, angle `16`
    /// - Infantry: Stand `150`, Crouch `220`, Prone `280`
    pub fn overwatch_cone(&self) -> (f32, f32, f32) {
        let center = self.watch_angle_rad();
        if self.is_vehicle {
            // TANK/GUN_INTERRUPT_RANGE 300 is capped by `MAX_INTERRUPTING_RANGE 280`;
            // `*_VISIBILITY_ANGLE 16` of 256 = ±22.5°.
            let range: f32 = match self.branch.as_str() {
                "mediumtank" | "heavytank" | "assaulttank" | "88mmgun" | "antitankgun" => 300.0,
                _ => 250.0,
            };
            (center, 16.0 / 256.0 * std::f32::consts::TAU, range.min(280.0))
        } else {
            (
                center,
                self.stance.interrupt_half_angle_rad(),
                self.stance.interrupt_range(),
            )
        }
    }

    /// True if world point `(tx, ty)` lies inside this unit's directional Overwatch cone and range!
    pub fn is_in_overwatch_cone(&self, tx: f32, ty: f32) -> bool {
        let dx = tx - self.x;
        let dy = ty - self.y;
        let d2 = dx * dx + dy * dy;
        let (center, half_ang, range) = self.overwatch_cone();
        if d2 > range * range {
            return false;
        }
        if d2 < 24.0 * 24.0 {
            return true; // Point-blank awareness!
        }
        let ang = dy.atan2(dx);
        let mut diff = (ang - center).rem_euclid(std::f32::consts::TAU);
        if diff > std::f32::consts::PI {
            diff = std::f32::consts::TAU - diff;
        }
        diff <= half_ang
    }

    /// True if this unit's directional vision field can spot a target at `(tx, ty)` (excluding LOS).
    /// Frontal cone is ~144° out to `450 * stance.visibility_factor()`, while rear/flank hearing is short!
    pub fn is_in_vision_cone(&self, tx: f32, ty: f32, target_stance: Stance) -> bool {
        let dx = tx - self.x;
        let dy = ty - self.y;
        let d = (dx * dx + dy * dy).sqrt();
        let rear_sense = match target_stance {
            Stance::Stand => 85.0,
            Stance::Crouch => 56.0,
            Stance::Prone => 36.0,
        };
        if d <= rear_sense {
            return true;
        }
        let max_front = 450.0 * target_stance.visibility_factor();
        if d > max_front {
            return false;
        }
        let center = self.watch_angle_rad();
        let ang = dy.atan2(dx);
        let mut diff = (ang - center).rem_euclid(std::f32::consts::TAU);
        if diff > std::f32::consts::PI {
            diff = std::f32::consts::TAU - diff;
        }
        diff <= 72.0f32.to_radians()
    }

    /// Starts a one-shot animation cleanly from frame 0 forward.
    pub fn start_oneshot_anim(&mut self, state: AnimState, duration: f32) {
        self.anim_state = state;
        self.anim_duration = duration.max(0.05);
        self.anim_timer = self.anim_duration;
        self.anim_elapsed = 0.0;
        self.anim_frame = 0;
    }

    /// Returns `(anim_name, play_reverse)` for the exact Pathway to Glory `.eob` clip.
    pub fn current_anim_spec(&self, db: &GameDatabase) -> (String, bool) {
        if self.is_vehicle {
            let d = (self.facing % 24) + 1;
            return if !self.alive {
                (format!("dead{}", d), false)
            } else {
                (format!("idle{}", d), false)
            };
        }
        let d = (self.facing % 8) + 1;
        if !self.alive || self.anim_state == AnimState::Dead {
            return (format!("die{}", d), false);
        }
        let wcat = self
            .active_weapon_def(db)
            .map(|w| w.category.as_str())
            .unwrap_or("rifle");

        match self.anim_state {
            AnimState::Move => (
                match self.stance {
                    Stance::Stand => format!("run{}", d),
                    Stance::Crouch => format!("walkcarefully{}", d),
                    Stance::Prone => format!("crawl{}", d),
                },
                false,
            ),
            AnimState::Shoot => {
                let st = match self.stance {
                    Stance::Stand => "stand",
                    Stance::Crouch => "crouch",
                    Stance::Prone => "lie",
                };
                let kind = match wcat {
                    "pistol" => "shootpistol",
                    "rocketlauncherheavy" => "shootbazooka",
                    "flamethrower" => "shootflame",
                    "submachinegun" | "lightmachinegun" | "heavymachinegun" | "assaultrifle" => {
                        "shootmg"
                    }
                    _ => "shootrifle",
                };
                (format!("{}{}{}", kind, st, d), false)
            }
            AnimState::Throw => (
                match self.stance {
                    Stance::Stand => format!("throw{}", d),
                    Stance::Crouch => format!("throwcrouch{}", d),
                    Stance::Prone => format!("throwlie{}", d),
                },
                false,
            ),
            AnimState::Hit => (
                match self.stance {
                    Stance::Stand => format!("hitstand{}", d),
                    Stance::Crouch => format!("hitcrouch{}", d),
                    Stance::Prone => format!("hitlie{}", d),
                },
                false,
            ),
            AnimState::StanceChange { from, to } => {
                // Two-stage transitions play both halves so the sprite never snaps through the crouch pose.
                let second_half = self.stance_change_second_half();
                match (from, to) {
                    (Stance::Stand, Stance::Crouch) => (format!("standtocrouch{}", d), false),
                    (Stance::Crouch, Stance::Stand) => (format!("standtocrouch{}", d), true),
                    (Stance::Crouch, Stance::Prone) => (format!("crouchtolie{}", d), false),
                    (Stance::Prone, Stance::Crouch) => (format!("crouchtolie{}", d), true),
                    (Stance::Stand, Stance::Prone) => {
                        if second_half {
                            (format!("crouchtolie{}", d), false)
                        } else {
                            (format!("standtocrouch{}", d), false)
                        }
                    }
                    (Stance::Prone, Stance::Stand) => {
                        if second_half {
                            (format!("standtocrouch{}", d), true)
                        } else {
                            (format!("crouchtolie{}", d), true)
                        }
                    }
                    _ => (format!("stand{}", d), false),
                }
            }
            AnimState::Idle | AnimState::Dead => (
                match self.stance {
                    Stance::Stand => format!("stand{}", d),
                    Stance::Crouch => format!("crouch{}", d),
                    Stance::Prone => format!("lie{}", d),
                },
                false,
            ),
        }
    }

    /// True once a two-stage (Stand <-> Prone) stance change has reached its second clip.
    fn stance_change_second_half(&self) -> bool {
        match self.anim_state {
            AnimState::StanceChange { from, to } if Stance::is_two_stage_change(from, to) => {
                self.anim_elapsed >= self.anim_duration.max(0.15) * 0.5
            }
            _ => false,
        }
    }

    /// Computes the exact frame index (0..frame_count) with forward playback, idle breathing,
    /// non-stuttering movement cycles, and full 9-frame death playback!
    pub fn resolve_frame_index(&self, frame_count: usize, reverse: bool) -> usize {
        if frame_count <= 1 {
            return 0;
        }
        let idx = if !self.alive {
            // Play full death animation forward, then hold the final corpse frame (even if killed while mounted)!
            let dur = self.anim_duration.max(0.65);
            let progress = (self.anim_elapsed / dur).clamp(0.0, 1.0);
            ((progress * (frame_count - 1) as f32).round() as usize).min(frame_count - 1)
        } else {
            match self.anim_state {
                AnimState::Dead => {
                    let dur = self.anim_duration.max(0.65);
                    let progress = (self.anim_elapsed / dur).clamp(0.0, 1.0);
                    ((progress * (frame_count - 1) as f32).round() as usize).min(frame_count - 1)
                }
                AnimState::Shoot | AnimState::Throw | AnimState::Hit | AnimState::StanceChange { .. } => {
                    if self.is_vehicle && frame_count == 2 {
                        // 2-frame vehicles/guns (StuG III, 88mm, AT gun, Heavy MG): frame 0 = resting, frame 1 = muzzle flash!
                        match self.anim_state {
                            AnimState::Shoot => {
                                let dur = self.anim_duration.max(0.18);
                                if self.anim_elapsed < dur * 0.45 { 1 } else { 0 }
                            }
                            _ => 0,
                        }
                    } else {
                        let dur = self.anim_duration.max(0.15);
                        let mut progress = (self.anim_elapsed / dur).clamp(0.0, 0.9999);
                        if let AnimState::StanceChange { from, to } = self.anim_state {
                            if Stance::is_two_stage_change(from, to) {
                                // Each half of a two-stage change plays its own clip from start to end.
                                progress = ((progress * 2.0) % 1.0).clamp(0.0, 0.9999);
                                if self.anim_elapsed >= dur {
                                    progress = 0.9999;
                                }
                            }
                        }
                        ((progress * frame_count as f32) as usize).min(frame_count - 1)
                    }
                }
                AnimState::Move => {
                    if self.is_vehicle && frame_count <= 2 {
                        // Never strobe 2-frame muzzle-flash hulls while driving!
                        0
                    } else {
                        let fps = match self.stance {
                            Stance::Stand => 13.0,
                            Stance::Crouch => 10.0,
                            Stance::Prone => 9.0,
                        };
                        ((self.anim_elapsed * fps) as usize) % frame_count
                    }
                }
                AnimState::Idle => {
                    if self.is_vehicle {
                        0
                    } else {
                        // Subtle breathing / scanning idle cycle, phase-offset per soldier so squads look alive!
                        let phase = (self.id as f32) * 0.73;
                        let t = (self.anim_elapsed + phase) * 2.4;
                        // Ping-pong idle frames (0..N-1..0) so breathing never snaps harshly
                        let span = (frame_count * 2).saturating_sub(2).max(1);
                        let p = (t as usize) % span;
                        if p < frame_count {
                            p
                        } else {
                            span - p
                        }
                    }
                }
            }
        };
        if reverse {
            (frame_count - 1).saturating_sub(idx)
        } else {
            idx
        }
    }

    pub fn turret_anim_name(&self) -> String {
        let d = (self.turret_facing % 24) + 1;
        format!("idle{}", d)
    }

    pub fn reset_turn_ap(&mut self) {
        if !self.alive {
            return;
        }
        self.ap = self.max_ap;
        if self.suppressed {
            self.ap = (self.ap - 4).max(4);
            self.suppressed = false;
        }
        self.aim_extra_ap = 0;
        self.overwatch_shots_left = 2;
        self.revealed_by_fire = false;
        self.rounds_fired.clear();
        if self.bleeding {
            self.hp -= 6;
            if self.hp <= 0 {
                self.hp = 0;
                self.alive = false;
                self.start_oneshot_anim(AnimState::Dead, 0.72);
            }
        }
    }
}

/// Converts an AP amount between two AP pools of different size (e.g. soldier 21 AP <-> tank 24 AP),
/// so moving between a soldier and a vehicle never creates free action points.
pub fn scale_ap(ap: i32, from_max: i32, to_max: i32) -> i32 {
    if ap <= 0 {
        return 0;
    }
    (ap * to_max.max(1)) / from_max.max(1)
}

fn step_dir_24(cur: u8, target: u8) -> u8 {
    if cur == target {
        return cur;
    }
    let cw = (target + 24 - cur) % 24;
    let ccw = (cur + 24 - target) % 24;
    if cw <= ccw {
        (cur + 1) % 24
    } else {
        (cur + 23) % 24
    }
}

pub fn build_weapons_for_branch(
    db: &GameDatabase,
    branch: &str,
    faction: Faction,
) -> Vec<WeaponSlot> {
    let table = match faction {
        Faction::Allies => &db.weapons_allies,
        Faction::Axis => &db.weapons_axis,
    };
    let mut slots = Vec::new();
    // Authentic `branchesofservices.txt`: `scientist end` (unarmed nuclear scientists in SP14!)
    if branch == "scientist" {
        return slots;
    }
    if branch == "flamer" {
        if let Some(def) = table.get("flamethrower") {
            slots.push(WeaponSlot {
                category: "flamethrower".into(),
                ammo: 10,
                mag: def.mag_size,
                mag_size: def.mag_size,
            });
        }
        if let Some(def) = table.get("pistol") {
            slots.push(WeaponSlot {
                category: "pistol".into(),
                ammo: 20,
                mag: def.mag_size,
                mag_size: def.mag_size,
            });
        }
        if let Some(def) = table.get("grenade") {
            slots.push(WeaponSlot {
                category: "grenade".into(),
                ammo: 2,
                mag: def.mag_size,
                mag_size: def.mag_size,
            });
        }
        return slots;
    }
    if let Some(list) = db.branches.get(branch) {
        for (cat, ammo) in list {
            if let Some(def) = table.get(cat) {
                slots.push(WeaponSlot {
                    category: cat.clone(),
                    ammo: *ammo,
                    mag: def.mag_size.min(*ammo),
                    mag_size: def.mag_size,
                });
            }
        }
    }
    if slots.is_empty() {
        let def_rifle = table.get("rifle");
        let mag = def_rifle.map(|w| w.mag_size).unwrap_or(8);
        slots.push(WeaponSlot {
            category: "rifle".into(),
            ammo: 64,
            mag,
            mag_size: mag,
        });
        slots.push(WeaponSlot {
            category: "grenade".into(),
            ammo: 3,
            mag: 1,
            mag_size: 1,
        });
    }
    slots
}

/// Computes authentic AP weight penalty from `data/database.txt` (`AP_MULTIPLIER f0.2`).
pub fn calc_gear_ap_penalty(slots: &[WeaponSlot], faction: Faction, db: &GameDatabase) -> i32 {
    let table = match faction {
        Faction::Allies => &db.weapons_allies,
        Faction::Axis => &db.weapons_axis,
    };
    // Weapon weight plus the carried ammunition (`bullet_weight` per caliber x rounds).
    let total_kg: f32 = slots
        .iter()
        .filter_map(|s| {
            table.get(&s.category).map(|w| match w.category.as_str() {
                // Thrown items: the listed weight is one grenade/charge.
                "grenade" | "heavygrenade" => w.weight * s.ammo as f32,
                "medikit" | "radio" => w.weight,
                _ => w.weight + w.ammo_weight * s.ammo as f32,
            })
        })
        .sum();
    (total_kg * db.rule("AP_MULTIPLIER", 0.2)).floor() as i32
}
