use crate::assets::gamedata::GameDatabase;
use crate::assets::pak::PakArchive;
use crate::assets::tee::{LevelTrigger, NavTriangle, TeeLevel};
use crate::game::unit::{
    build_weapons_for_branch, calc_gear_ap_penalty, scale_ap, AiState, AnimState, Faction,
    RosterSoldier, SkillKind, Stance, Unit, WeaponSkills, WeaponSlot,
};
use crate::render::RenderAssets;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// Exact Pathway to Glory 45-degree isometric camera vertical foreshortening factor: cos(45°) = 1/√2.
/// Confirmed pixel-for-pixel against `.tee` navmesh footprints, doorways, fences, and `.eob` pivots.
pub const ISO_Y: f32 = std::f32::consts::FRAC_1_SQRT_2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CoverLevel {
    None,
    Light, // Bushes / foliage (22% protection + stealth)
    Half,  // Sandbags / craters / trenches / low walls / fences (38% protection)
    Full,  // Stone walls / buildings / bunkers / wrecks (62% protection)
}

impl CoverLevel {
    pub fn hit_penalty(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Light => 0.22,
            Self::Half => 0.38,
            Self::Full => 0.62,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "OPEN",
            Self::Light => "CONCEALED",
            Self::Half => "HALF COVER",
            Self::Full => "FULL COVER",
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct NavCell {
    pub walkable: bool,
    pub is_trench: bool,
    pub surface_type: u8, // Low nibble of `.tee` `terrain_type` (sand/grass/road/wood/snow/mud)
    pub obj_id: u16,
}

#[derive(Clone, Debug)]
pub struct MapProp {
    pub instance_id: u16,
    pub tag: u32,
    pub catalog_name: String,
    pub eob_path: String,
    pub x: f32,
    pub y: f32,
    pub z: f32, // Authentic `.tee` vertical elevation (e.g. Remagen bridge arch z=35, camo nets z=3..8)
    pub hp: i32,
    pub max_hp: i32,
    pub radius: f32,
    pub cover_height: i16,
    pub blocks_move: bool,
    pub blocks_los: bool,
    pub is_bush: bool,
    pub is_overhead: bool, // Genuine walk-under overhead structures (Remagen bridge arch, camo nets)
    pub has_interior: bool, // True for all 82 enterable buildings/bunkers with roof-off `*in.tc` sprite!
    pub cover_poly: Vec<(f32, f32)>, // Primary world-space 2D CoverPoly vertices from `.eob`
    pub cover_polys: Vec<(Vec<(f32, f32)>, i16, i16)>, // All world-space CoverPolys + (z_base, height) (incl. circles)
    pub is_objective: bool,
    pub is_protect_objective: bool,
    pub destroyed: bool,
}

#[derive(Clone, Debug)]
pub struct Crater {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub tex_idx: usize,
}

/// Persistent blood splatter on the ground (hits) or a slowly spreading pool (deaths).
#[derive(Clone, Debug)]
pub struct BloodDecal {
    pub x: f32,
    pub y: f32,
    /// Final radius in world pixels.
    pub size: f32,
    /// Shape seed so every splat looks different.
    pub seed: u32,
    /// Seconds since it appeared (pools grow over the first ~2.5 s).
    pub age: f32,
    pub is_pool: bool,
}

/// Cap so long battles don't accumulate unbounded decals.
pub const MAX_BLOOD_DECALS: usize = 160;

#[derive(Clone, Debug)]
pub struct SmokeCloud {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub turns_left: i32,
}

#[derive(Clone, Debug)]
pub struct TracerEffect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub delay: f32,
    pub timer: f32,
    pub max_time: f32,
    pub is_explosive: bool,
    pub is_arc: bool,
}

#[derive(Clone, Debug)]
pub struct MuzzleFlash {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub timer: f32,
    pub max_time: f32,
    pub size: f32,
    pub is_flame: bool,
}

#[derive(Clone, Debug)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub gravity: f32,
    pub size: f32,
    pub color: [f32; 4],
    pub timer: f32,
    pub max_time: f32,
    pub use_smoke_sprite: bool,
}

#[derive(Clone, Debug)]
pub struct PendingProjectile {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub timer: f32,
    pub max_time: f32,
    pub is_arc: bool,
    pub blast_radius: f32,
    pub damage: f32,
    pub vehicle_factor: f32,
    pub shooter_idx: usize,
    pub trail_accum: f32,
}

#[derive(Clone, Debug)]
pub struct ExplosionEffect {
    pub x: f32,
    pub y: f32,
    pub max_radius: f32,
    pub timer: f32,
    pub max_time: f32,
}

#[derive(Clone, Debug)]
pub struct FloatingText {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub color: [f32; 4],
    pub timer: f32,
}

#[derive(Clone, Debug)]
pub struct PendingArtillery {
    pub x: f32,
    pub y: f32,
    pub faction: Faction,
    pub caller_id: usize,
    pub shells_left: i32,
    pub turns_until_impact: u8, // Exact `id_0149`: arrives at the start of the next turn!
    pub timer: f32,
}

#[derive(Clone, Debug)]
pub struct Hotspot {
    pub tag: u32,
    pub x: f32,
    pub y: f32,
    pub owner: Option<Faction>,
    pub is_sp_marker: bool, // Visual mission objective pin in SP (not a capturable MP Rally Point)
}

#[derive(Clone, Debug)]
pub enum SoundEvent {
    Fx(String),
    Weapon(String),
    Voice { dir: String, kind: String },
    Announcer { faction: Faction, kind: String },
    Music(String),
    Path(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BattleOutcome {
    Ongoing,
    Victory(Faction),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameMode {
    Campaign(usize),
    SkirmishAi,
    Hotseat2P,
}

pub struct BattleWorld {
    pub level: TeeLevel,
    pub mode: GameMode,
    pub props: Vec<MapProp>,
    pub hotspots: Vec<Hotspot>,
    pub extraction_zone: Option<(f32, f32, f32, f32)>,
    pub reserve_waves_allies: u32,
    pub reserve_waves_axis: u32,
    pub initial_allies_count: usize,
    pub initial_axis_count: usize,
    pub allied_spawn_anchor: (f32, f32),
    pub axis_spawn_anchor: (f32, f32),
    pub destroyed_obj_ids: HashSet<u16>,
    pub units: Vec<Unit>,
    pub craters: Vec<Crater>,
    pub smokes: Vec<SmokeCloud>,
    pub tracers: Vec<TracerEffect>,
    pub muzzle_flashes: Vec<MuzzleFlash>,
    pub particles: Vec<Particle>,
    pub projectiles: Vec<PendingProjectile>,
    pub explosions: Vec<ExplosionEffect>,
    pub floating_texts: Vec<FloatingText>,
    pub pending_artillery: Vec<PendingArtillery>,
    pub camera_shake: f32,
    pub blood_decals: Vec<BloodDecal>,
    pub sound_queue: Vec<SoundEvent>,
    pub combat_log: Vec<String>,
    pub active_faction: Faction,
    pub player_faction: Faction,
    pub allied_ai_phase: bool, // True while yellow friendly Allied NPCs (SP10/SP12) take their automatic turn
    pub turn_number: u32,
    pub selected_unit: Option<usize>,
    /// Seconds since the selected unit died (`DEAD_ANIM_DELAY`: next soldier is auto-selected after it).
    pub dead_select_timer: f32,
    /// Dev/test: the tactical AI also plays the human side (AI-vs-AI soak runs). Always false in play.
    pub sim_autoplay: bool,
    pub outcome: BattleOutcome,
    pub triggered_ids: HashSet<u16>,
    pub triggered_turn: HashMap<u16, u32>, // Per-turn dedup for repeating triggers (e.g. `turn%3=0`)
    pub revealed_fog_areas: Vec<(f32, f32, f32)>, // Revealed by `ShowFogArea <inst_id>` (e.g. SP7)
    pub bootcamp_tip: Option<(String, String, f32)>, // Active tutorial tip `(header, body, timer)`
    pub objective_text: String,
    pub banner_text: String,
    pub banner_timer: f32,
    // Rasterized `.tee` NavMesh walkability grid (cell_size = 16 world units)
    pub nav_cell: f32,
    pub nav_w: usize,
    pub nav_h: usize,
    pub nav_grid: Vec<NavCell>,
    pub veh_nav_grid: Vec<NavCell>,
    pub nav_version: u64,
    // Fog of War grid (cell_size = 36 world units)
    pub fow_cell: f32,
    pub fow_w: usize,
    pub fow_h: usize,
    pub fow_visible: Vec<bool>,
    pub fow_explored: Vec<bool>,
    pub fow_explored_allies: Vec<bool>,
    pub fow_explored_axis: Vec<bool>,
    pub fow_version: u64,
    pub rng_state: u64,
    /// (`SKILLADD_SOLDIER_KILL`, `SKILLADD_DEVICE_DESTROY`) from `database.txt`.
    pub skill_add: (u32, u32),
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct AStarNode {
    f: i32,
    g: i32,
    idx: usize,
}
impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.cmp(&self.f).then_with(|| other.g.cmp(&self.g))
    }
}
impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn rasterize_navmesh_tris(
    level: &TeeLevel,
    verts: &[(i16, i16)],
    tris: &[NavTriangle],
    cell_size: f32,
) -> (usize, usize, Vec<NavCell>) {
    let min_x = level.min_x as f32;
    let min_y = level.min_y as f32;
    let map_w = (level.max_x as f32 - min_x).max(64.0);
    let map_h = (level.max_y as f32 - min_y).max(64.0);
    let gw = ((map_w / cell_size).ceil() as usize).clamp(16, 512);
    let gh = ((map_h / cell_size).ceil() as usize).clamp(16, 512);
    let mut grid = vec![NavCell::default(); gw * gh];
    let mut claimed_walkable = vec![false; gw * gh];

    // Note: `.tee` nav vertices Y is ALREADY in foreshortened visual space (`world_y * ISO_Y`)!
    // Convert nav vertices back to world_y (`v.1 / ISO_Y`) when rasterizing into world grid.
    for tri in tris {
        let (i0, i1, i2) = (tri.v[0] as usize, tri.v[1] as usize, tri.v[2] as usize);
        if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() {
            continue;
        }
        let p0 = (verts[i0].0 as f32, verts[i0].1 as f32 / ISO_Y);
        let p1 = (verts[i1].0 as f32, verts[i1].1 as f32 / ISO_Y);
        let p2 = (verts[i2].0 as f32, verts[i2].1 as f32 / ISO_Y);

        let walkable = (tri.terrain_type & 0x0100) != 0 || (tri.terrain_type & 0x0200) != 0;
        let is_trench = (tri.terrain_type & 0x0200) != 0;
        let surface_type = (tri.terrain_type & 0x000f) as u8;
        let obj_id = tri.obj_id;

        let bx0 = (((p0.0.min(p1.0).min(p2.0) - min_x) / cell_size).floor() as isize)
            .clamp(0, gw as isize - 1) as usize;
        let bx1 = (((p0.0.max(p1.0).max(p2.0) - min_x) / cell_size).ceil() as isize)
            .clamp(0, gw as isize - 1) as usize;
        let by0 = (((p0.1.min(p1.1).min(p2.1) - min_y) / cell_size).floor() as isize)
            .clamp(0, gh as isize - 1) as usize;
        let by1 = (((p0.1.max(p1.1).max(p2.1) - min_y) / cell_size).ceil() as isize)
            .clamp(0, gh as isize - 1) as usize;

        let den = (p1.1 - p2.1) * (p0.0 - p2.0) + (p2.0 - p1.0) * (p0.1 - p2.1);
        if den.abs() < 0.001 {
            continue;
        }
        let eps = if walkable { -0.005 } else { 0.0 };
        let half_s = cell_size * 0.375; // 5-point conservative sampling (±3px on 8px cell) opens narrow doorways!
        let sample_offsets: [(f32, f32); 5] = [
            (0.0, 0.0),
            (-half_s, -half_s),
            (half_s, -half_s),
            (-half_s, half_s),
            (half_s, half_s),
        ];
        for gy in by0..=by1 {
            let cy = min_y + (gy as f32 + 0.5) * cell_size;
            for gx in bx0..=bx1 {
                let cx = min_x + (gx as f32 + 0.5) * cell_size;
                let n_samples = if walkable { 5 } else { 1 };
                let mut inside = false;
                for &(ox, oy) in &sample_offsets[..n_samples] {
                    let wx = cx + ox;
                    let wy = cy + oy;
                    let w0 = ((p1.1 - p2.1) * (wx - p2.0) + (p2.0 - p1.0) * (wy - p2.1)) / den;
                    let w1 = ((p2.1 - p0.1) * (wx - p2.0) + (p0.0 - p2.0) * (wy - p2.1)) / den;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= eps && w1 >= eps && w2 >= eps {
                        inside = true;
                        break;
                    }
                }
                if inside {
                    let cidx = gy * gw + gx;
                    let cell = &mut grid[cidx];
                    if walkable {
                        cell.walkable = true;
                        claimed_walkable[cidx] = true;
                    } else if !claimed_walkable[cidx] {
                        cell.walkable = false;
                    }
                    cell.is_trench = cell.is_trench || is_trench;
                    if surface_type != 0 || cell.surface_type == 0 {
                        cell.surface_type = surface_type;
                    }
                    if obj_id != 0 {
                        cell.obj_id = obj_id;
                    }
                }
            }
        }
    }

    (gw, gh, grid)
}

fn facing_from_tee_flag(flag: u8, is_vehicle: bool) -> u8 {
    // Convert 0..255 `.tee` instance orientation byte to 0..7 (infantry) or 0..23 (vehicle)
    if is_vehicle {
        ((flag as f32 / 256.0) * 24.0).round() as u8 % 24
    } else {
        ((flag as f32 / 256.0) * 8.0).round() as u8 % 8
    }
}

/// Exact authentic `images/menu/devices/*.tc` portrait path for each of the 18 vehicle/emplacement tags!
fn vehicle_portrait_for_tag(tag: u32) -> &'static str {
    match tag {
        0 => "images/menu/devices/Ger-truck.tc",
        1 => "images/menu/devices/Ger-mortar.tc",
        2 => "images/menu/devices/Ger-88mmgun.tc",
        3 => "images/menu/devices/Us-mediumtank.tc",
        4 => "images/menu/devices/Us-heavymg.tc",
        5 => "images/menu/devices/Us-mortar.tc",
        6 => "images/menu/devices/ger-heavytank.tc",
        7 => "images/menu/devices/ger-mediumtank.tc",
        8 => "images/menu/devices/ger-assaulttank.tc",
        9 => "images/menu/devices/ger-halftrack.tc",
        10 => "images/menu/devices/Ger-heavymg.tc",
        11 => "images/menu/devices/us-armouredcar.tc",
        12 => "images/menu/devices/us-halftrack.tc",
        13 => "images/menu/devices/us-jeep.tc",
        14 => "images/menu/devices/us-antitankgun.tc",
        15 => "images/menu/devices/us-heavytank.tc",
        16 => "images/menu/devices/ger-jeep.tc",
        17 => "images/menu/devices/ger-armouredcar.tc",
        _ => "images/menu/devices/Us-mediumtank.tc",
    }
}

/// Exact 18 vehicle/emplacement specs (`tag 0..=17`) in the EXACT official order of
/// `data/database.txt` (`DEVICE_AP_*` / `CAPASITY_*`):
/// returns `(name, hull_eob, turret_eob, faction, main_weapon, hp, max_ap, capacity, is_stationary)`.
fn vehicle_spec_for_tag(
    tag: u32,
) -> Option<(
    &'static str,
    &'static str,
    Option<&'static str>,
    Faction,
    &'static str,
    i32,
    i32,
    usize,
    bool,
)> {
    match tag {
        0 => Some((
            "Opel Blitz Truck",
            "sprites/export/moving_objects/ger/ger_truck.eob",
            None,
            Faction::Axis,
            "heavymachinegun",
            170,
            25,
            6,
            false,
        )),
        1 => Some((
            "81mm German Mortar",
            "sprites/export/moving_objects/ger/ger_mortar.eob",
            None,
            Faction::Axis,
            "mortar",
            150,
            20,
            1,
            true,
        )),
        2 => Some((
            "88mm Flak Cannon",
            "sprites/export/moving_objects/ger/ger_88mmgun.eob",
            None,
            Faction::Axis,
            "88mmgun",
            260,
            16,
            1,
            true,
        )),
        3 => Some((
            "M4 Sherman Tank",
            "sprites/export/moving_objects/usa/us_mediumtank/us_mediumtank_mb.eob",
            Some("sprites/export/moving_objects/usa/us_mediumtank/us_mediumtank_tu.eob"),
            Faction::Allies,
            "mediumtank",
            420,
            24,
            1,
            false,
        )),
        4 => Some((
            "Browning .50 HMG",
            "sprites/export/moving_objects/usa/us_heavymg.eob",
            None,
            Faction::Allies,
            "heavymachinegun",
            150,
            20,
            1,
            true,
        )),
        5 => Some((
            "81mm US Mortar",
            "sprites/export/moving_objects/usa/us_mortar.eob",
            None,
            Faction::Allies,
            "mortar",
            150,
            20,
            1,
            true,
        )),
        6 => Some((
            "Tiger Heavy Tank",
            "sprites/export/moving_objects/ger/ger_heavytank/ger_heavytank_mb.eob",
            Some("sprites/export/moving_objects/ger/ger_heavytank/ger_heavytank_tu.eob"),
            Faction::Axis,
            "heavytank",
            520,
            24,
            1,
            false,
        )),
        7 => Some((
            "Pz.Kpfw. IV Tank",
            "sprites/export/moving_objects/ger/ger_mediumtank/ger_mediumtank_mb.eob",
            Some("sprites/export/moving_objects/ger/ger_mediumtank/ger_mediumtank_tu.eob"),
            Faction::Axis,
            "mediumtank",
            440,
            24,
            1,
            false,
        )),
        8 => Some((
            "Sturmpanzer Assault Tank",
            "sprites/export/moving_objects/ger/ger_assaulttank/ger_assaulttank_mb.eob",
            None, // Casemate StuG III has no rotating turret (`_tu.eob` is a 9x9 empty dummy) -> hull rotates to aim!
            Faction::Axis,
            "assaulttank",
            560,
            24,
            1,
            false,
        )),
        9 => Some((
            "Sd.Kfz. 251 Halftrack",
            "sprites/export/moving_objects/ger/ger_halftrack.eob",
            None,
            Faction::Axis,
            "heavymachinegun",
            260,
            25,
            6,
            false,
        )),
        10 => Some((
            "MG 42 Emplacement",
            "sprites/export/moving_objects/ger/ger_heavymg.eob",
            None,
            Faction::Axis,
            "heavymachinegun",
            160,
            20,
            1,
            true,
        )),
        11 => Some((
            "M8 Greyhound Armoured Car",
            "sprites/export/moving_objects/usa/us_armouredcar/us_armouredcar_mb.eob",
            Some("sprites/export/moving_objects/usa/us_armouredcar/us_armouredcar_tu.eob"),
            Faction::Allies,
            "heavymachinegun",
            280,
            24,
            1,
            false,
        )),
        12 => Some((
            "M3 US Halftrack",
            "sprites/export/moving_objects/usa/us_halftrack.eob",
            None,
            Faction::Allies,
            "heavymachinegun",
            260,
            25,
            6,
            false,
        )),
        13 => Some((
            "Willys Jeep",
            "sprites/export/moving_objects/usa/us_jeep.eob",
            None,
            Faction::Allies,
            "heavymachinegun",
            180,
            28,
            2,
            false,
        )),
        14 => Some((
            "US 57mm Anti-Tank Gun",
            "sprites/export/moving_objects/usa/us_antitankgun.eob",
            None,
            Faction::Allies,
            "88mmgun",
            240,
            16,
            1,
            true,
        )),
        15 => Some((
            "M26 Pershing Heavy Tank",
            "sprites/export/moving_objects/usa/us_heavytank/us_heavytank_mb.eob",
            Some("sprites/export/moving_objects/usa/us_heavytank/us_heavytank_tu.eob"),
            Faction::Allies,
            "heavytank",
            500,
            24,
            1,
            false,
        )),
        16 => Some((
            "Kubelwagen Jeep",
            "sprites/export/moving_objects/ger/ger_jeep.eob",
            None,
            Faction::Axis,
            "heavymachinegun",
            180,
            28,
            2,
            false,
        )),
        17 => Some((
            "Sd.Kfz. 234 Armoured Car",
            "sprites/export/moving_objects/ger/ger_armouredcar/ger_armouredcar_mb.eob",
            Some("sprites/export/moving_objects/ger/ger_armouredcar/ger_armouredcar_tu.eob"),
            Faction::Axis,
            "heavymachinegun",
            280,
            24,
            1,
            false,
        )),
        _ => None,
    }
}

impl BattleWorld {
    pub fn rand_f32(&mut self) -> f32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let v = (self.rng_state >> 33) as u32;
        (v as f32) / (u32::MAX as f32 / 2.0)
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.combat_log.push(s);
        if self.combat_log.len() > 8 {
            self.combat_log.remove(0);
        }
    }

    pub fn show_banner(&mut self, msg: impl Into<String>, dur: f32) {
        self.banner_text = msg.into();
        self.banner_timer = dur;
    }

    pub fn load(
        level: TeeLevel,
        mode: GameMode,
        player_faction: Faction,
        squad: &[RosterSoldier],
        soldier_count: usize,
        pak: &PakArchive,
        db: &GameDatabase,
        assets: &mut RenderAssets,
    ) -> Self {
        assets.register_catalog(pak, &level.object_catalog);
        for eob in [
            "sprites/export/soldiers/us_soldier/us_soldier_2.eob",
            "sprites/export/soldiers/ger_soldier/ger_soldier_2.eob",
            "sprites/export/soldiers/ger_soldier/ger_officer.eob",
            "sprites/export/soldiers/ger_soldier/ger_scientist.eob",
            "sprites/export/soldiers/ita_soldier/ita_soldier.eob",
            "sprites/export/moving_objects/usa/us_mediumtank/us_mediumtank_mb.eob",
            "sprites/export/moving_objects/usa/us_mediumtank/us_mediumtank_tu.eob",
            "sprites/export/moving_objects/usa/us_heavytank/us_heavytank_mb.eob",
            "sprites/export/moving_objects/usa/us_heavytank/us_heavytank_tu.eob",
            "sprites/export/moving_objects/usa/us_armouredcar/us_armouredcar_mb.eob",
            "sprites/export/moving_objects/usa/us_armouredcar/us_armouredcar_tu.eob",
            "sprites/export/moving_objects/usa/us_halftrack.eob",
            "sprites/export/moving_objects/usa/us_jeep.eob",
            "sprites/export/moving_objects/usa/us_heavymg.eob",
            "sprites/export/moving_objects/usa/us_mortar.eob",
            "sprites/export/moving_objects/usa/us_antitankgun.eob",
            "sprites/export/moving_objects/ger/ger_mediumtank/ger_mediumtank_mb.eob",
            "sprites/export/moving_objects/ger/ger_mediumtank/ger_mediumtank_tu.eob",
            "sprites/export/moving_objects/ger/ger_heavytank/ger_heavytank_mb.eob",
            "sprites/export/moving_objects/ger/ger_heavytank/ger_heavytank_tu.eob",
            "sprites/export/moving_objects/ger/ger_assaulttank/ger_assaulttank_mb.eob",
            "sprites/export/moving_objects/ger/ger_assaulttank/ger_assaulttank_tu.eob",
            "sprites/export/moving_objects/ger/ger_armouredcar/ger_armouredcar_mb.eob",
            "sprites/export/moving_objects/ger/ger_armouredcar/ger_armouredcar_tu.eob",
            "sprites/export/moving_objects/ger/ger_halftrack.eob",
            "sprites/export/moving_objects/ger/ger_jeep.eob",
            "sprites/export/moving_objects/ger/ger_truck.eob",
            "sprites/export/moving_objects/ger/ger_heavymg.eob",
            "sprites/export/moving_objects/ger/ger_mortar.eob",
            "sprites/export/moving_objects/ger/ger_88mmgun.eob",
            "sprites/export/very_common/vc_decorations_man/us_flag.eob",
            "sprites/export/very_common/vc_decorations_man/ger_flag.eob",
        ] {
            let _ = assets.get_eob(pak, eob);
        }

        let nav_cell = 8.0f32;
        let (nav_w, nav_h, nav_grid) =
            rasterize_navmesh_tris(&level, &level.nav_verts, &level.nav_tris, nav_cell);
        let veh_nav_grid = if !level.veh_nav_tris.is_empty() {
            rasterize_navmesh_tris(&level, &level.veh_nav_verts, &level.veh_nav_tris, nav_cell).2
        } else {
            nav_grid.clone()
        };

        let mut props = Vec::new();
        let mut hotspots: Vec<Hotspot> = Vec::new();
        // Separate authentic spawn categories strictly!
        // `misc/soldier_spawn`: Player squad spawn slots (tag 1..7 = Allies, tag 11..17 = Axis in MP; tag 1 = Player 1 in SP)
        // `misc/npc_spawn`: AI enemy/NPC spawns in SP, matched by `inst.tag == unit_config.instance_id`!
        // `misc/player_start`: Fallback squad anchor (tag 1..7 = Allies, tag 11..17 = Axis)
        // `misc/vehicle_spawn`: Authentic vehicle spawn markers!
        let mut soldier_spawns: Vec<(u32, f32, f32, u8)> = Vec::new();
        let mut player_starts: Vec<(u32, f32, f32, u8)> = Vec::new();
        let mut npc_spawns: Vec<(u32, f32, f32, u8)> = Vec::new();
        let mut vehicle_spawns: Vec<(u16, u32, f32, f32, u8)> = Vec::new();

        let is_sp = matches!(mode, GameMode::Campaign(_)) || level.filename.starts_with("sp");

        // Pre-scan authentic `.tee` mission triggers to identify exact objective props, protect props,
        // and extraction zones (`sp1` watercontainer tag=14, `sp2` mortars 28/29/30, `sp4` hangar tag=14,
        // `sp7` extraction zone, `sp8` coastal artillery 20/21, `sp9` extraction + safe house tag=30, `sp14` bomb tag=18)!
        let mut destroy_obj_tags: HashSet<u32> = HashSet::new();
        let mut protect_obj_tags: HashSet<u32> = HashSet::new();
        let mut extraction_zone: Option<(f32, f32, f32, f32)> = None;
        for trig in &level.triggers {
            let cl = trig.condition.to_ascii_lowercase();
            let al = trig.action.to_ascii_lowercase();
            if (cl.contains("hp<=maxhp") || cl.contains("hp<maxhp"))
                && trig.target_tag != 0 {
                    if al.contains("wingame axis") {
                        protect_obj_tags.insert(trig.target_tag as u32);
                    } else if al.contains("wingame allies") {
                        destroy_obj_tags.insert(trig.target_tag as u32);
                    }
                }
            // Extract `hp(28)<=46&hp(29)<=46&hp(30)<=46` tags
            if al.contains("wingame allies") {
                let mut rest = cl.as_str();
                while let Some(pos) = rest.find("hp(") {
                    let after = &rest[pos + 3..];
                    if let Some(end) = after.find(')') {
                        if let Ok(t) = after[..end].trim().parse::<u32>() {
                            destroy_obj_tags.insert(t);
                        }
                        rest = &after[end + 1..];
                    } else {
                        break;
                    }
                }
                if let Some((x1, y1, x2, y2)) = trig.region {
                    if cl.contains("allies>0") || cl.contains("humanallies>0") {
                        extraction_zone = Some((
                            x1.min(x2) as f32,
                            y1.min(y2) as f32,
                            x1.max(x2) as f32,
                            y1.max(y2) as f32,
                        ));
                    }
                }
            }
        }
        let mut objective_prop_name: Option<String> = None;

        for inst in &level.instances {
            let Some(eob_path) = assets.eob_path_by_id(inst.eob_id).map(|s| s.to_string()) else {
                continue;
            };
            let cat_name = eob_path
                .strip_prefix("sprites/export/")
                .unwrap_or(&eob_path)
                .strip_suffix(".eob")
                .unwrap_or(&eob_path)
                .to_string();
            let low = cat_name.to_ascii_lowercase();

            if low == "misc/soldier_spawn" {
                soldier_spawns.push((inst.tag, inst.x as f32, inst.y as f32, inst.flags));
                continue;
            }
            if low == "misc/player_start" {
                player_starts.push((inst.tag, inst.x as f32, inst.y as f32, inst.flags));
                continue;
            }
            if low == "misc/npc_spawn" {
                npc_spawns.push((inst.tag, inst.x as f32, inst.y as f32, inst.flags));
                continue;
            }
            if low == "misc/vehicle_spawn" {
                vehicle_spawns.push((inst.instance_id, inst.tag, inst.x as f32, inst.y as f32, inst.flags));
                continue;
            }
            if low == "misc/mission_hotspot_object" {
                hotspots.push(Hotspot {
                    tag: inst.tag,
                    x: inst.x as f32,
                    y: inst.y as f32,
                    owner: if is_sp { Some(Faction::Axis) } else { None },
                    is_sp_marker: is_sp,
                });
                continue;
            }
            if low.starts_with("misc/") {
                continue;
            }

            let eob = assets.get_eob(pak, &eob_path);
            let radius = eob.map(|e| e.approx_radius()).unwrap_or(12.0);
            let cover_h = eob.map(|e| e.cover_height()).unwrap_or(10);
            let has_interior = eob.map(|e| e.has_interior_anim()).unwrap_or(false);
            let cover_polys: Vec<(Vec<(f32, f32)>, i16, i16)> = eob
                .map(|e| {
                    e.primary_polys
                        .iter()
                        .map(|poly| {
                            let pts = poly
                                .verts
                                .iter()
                                .map(|&(vx, vy)| (inst.x as f32 + vx as f32, inst.y as f32 + vy as f32))
                                .collect();
                            (pts, poly.z_base, poly.height)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let cover_poly: Vec<(f32, f32)> = eob
                .and_then(|e| e.primary_poly.as_ref())
                .map(|poly| {
                    poly.verts
                        .iter()
                        .map(|&(vx, vy)| (inst.x as f32 + vx as f32, inst.y as f32 + vy as f32))
                        .collect()
                })
                .unwrap_or_default();
            let is_bush = low.contains("bush") || low.contains("hedge") || low.contains("vine");
            let is_tree = low.contains("tree");
            let is_wire = low.contains("barbedwire");
            let is_overhead = low.contains("bridge/arch") || low.contains("camouflage");
            let is_elevated_overhead = inst.z >= 8 || is_overhead;
            let is_objective = inst.tag != 0 && destroy_obj_tags.contains(&inst.tag);
            let is_protect_objective = inst.tag != 0 && protect_obj_tags.contains(&inst.tag);
            if is_objective && objective_prop_name.is_none() {
                objective_prop_name = Some(
                    cat_name
                        .rsplit('/')
                        .next()
                        .unwrap_or(&cat_name)
                        .replace('_', " "),
                );
            }
            let max_hp = if inst.hp > 0 {
                inst.hp as i32
            } else {
                eob.map(|e| e.default_hp as i32).unwrap_or(200).max(50)
            };

            props.push(MapProp {
                instance_id: inst.instance_id,
                tag: inst.tag,
                catalog_name: cat_name,
                eob_path,
                x: inst.x as f32,
                y: inst.y as f32,
                z: inst.z as f32,
                hp: max_hp,
                max_hp,
                radius: if is_bush { 14.0 } else { radius.clamp(8.0, 220.0) },
                cover_height: if is_bush {
                    12
                } else if is_tree {
                    24
                } else if is_wire {
                    8
                } else {
                    cover_h.max(8)
                },
                blocks_move: !is_bush && !is_elevated_overhead,
                blocks_los: !is_bush && !is_wire && !is_elevated_overhead && cover_h >= 16,
                is_bush,
                is_overhead,
                has_interior,
                cover_poly,
                cover_polys,
                is_objective,
                is_protect_objective,
                destroyed: false,
            });
        }

        // Choose exact Allied squad spawn slots (tag == 1 first, then lowest tag in 1..=7)
        let mut allied_slots: Vec<(f32, f32, u8)> = soldier_spawns
            .iter()
            .filter(|s| s.0 == 1)
            .map(|s| (s.1, s.2, s.3))
            .collect();
        if allied_slots.is_empty() {
            allied_slots = soldier_spawns
                .iter()
                .filter(|s| (1..=7).contains(&s.0))
                .map(|s| (s.1, s.2, s.3))
                .collect();
        }
        if allied_slots.is_empty() {
            allied_slots = player_starts
                .iter()
                .filter(|s| (1..=7).contains(&s.0))
                .map(|s| (s.1, s.2, s.3))
                .collect();
        }
        let cx = (level.min_x as f32 + level.max_x as f32) * 0.5;
        let cy = (level.min_y as f32 + level.max_y as f32) * 0.5;
        if allied_slots.is_empty() {
            allied_slots.push((cx - 100.0, cy + 200.0, 0));
        }

        let mut units = Vec::new();
        let mut next_uid = 0usize;

        // 1) Spawn Allied Squad at exact `misc/soldier_spawn` (tag=1) positions!
        // Respect authentic `sp_campaign.txt` `preferred_branches` in SP and `mp_default_branches_allies.txt` in MP!
        let n_allies = soldier_count.clamp(4, 8).min(squad.len().max(4));
        let mut chosen_roster_indices: Vec<Option<usize>> = Vec::with_capacity(n_allies);
        let pref_list: Option<Vec<String>> = if let GameMode::Campaign(mi) = mode {
            db.sp_missions.get(mi).map(|m| m.preferred_branches.clone())
        } else {
            db.mp_branches_allies
                .get(&level.filename.to_ascii_lowercase())
                .cloned()
        };
        if let Some(ref prefs) = pref_list {
            let mut used = vec![false; squad.len()];
            for pref in prefs {
                if chosen_roster_indices.len() >= n_allies {
                    break;
                }
                if let Some(ri) = squad
                    .iter()
                    .enumerate()
                    .position(|(idx, s)| !used[idx] && s.alive && s.branch == *pref)
                {
                    used[ri] = true;
                    chosen_roster_indices.push(Some(ri));
                }
            }
            for (ri, s) in squad.iter().enumerate() {
                if chosen_roster_indices.len() >= n_allies {
                    break;
                }
                if !used[ri] && s.alive && s.branch == "ranger" {
                    used[ri] = true;
                    chosen_roster_indices.push(Some(ri));
                }
            }
            for (ri, s) in squad.iter().enumerate() {
                if chosen_roster_indices.len() >= n_allies {
                    break;
                }
                if !used[ri] && s.alive {
                    used[ri] = true;
                    chosen_roster_indices.push(Some(ri));
                }
            }
        }
        while chosen_roster_indices.len() < n_allies {
            let next_i = chosen_roster_indices.len();
            chosen_roster_indices.push(if next_i < squad.len() {
                Some(next_i)
            } else {
                None
            });
        }

        let base_a = allied_slots[0];
        for i in 0..n_allies {
            let (sx, sy, sfl) = if i < allied_slots.len() {
                allied_slots[i]
            } else {
                let ang = (i as f32) * 1.15;
                let r = 28.0 + (i as f32) * 8.0;
                (base_a.0 + ang.cos() * r, base_a.1 + ang.sin() * r, base_a.2)
            };
            let roster_opt = if is_sp { chosen_roster_indices[i] } else { None };
            let rs = roster_opt.and_then(|ri| squad.get(ri));
            let branch = rs
                .map(|r| r.branch.clone())
                .unwrap_or_else(|| match i {
                    0 => "ranger".into(),
                    1 => "sniper".into(),
                    2 => "medic".into(),
                    3 => "heavy_armament_specialist".into(),
                    4 => "radio_operator".into(),
                    _ => "rifleman".into(),
                });
            let mut weapons = build_weapons_for_branch(db, &branch, Faction::Allies);
            // Apply exact mission air strike allowance from `data/level/reserves.txt`!
            let mission_air_allies = db
                .reserves
                .get(&level.filename.to_ascii_lowercase())
                .map(|r| if r.airstrikes_allies < 0 { 3 } else { r.airstrikes_allies as u32 })
                .unwrap_or(if is_sp { 1 } else { 3 });
            for slot in &mut weapons {
                if slot.category == "radio" {
                    slot.ammo = mission_air_allies;
                    slot.mag = mission_air_allies.min(1);
                }
            }
            // In Skirmish/Hotseat, both Allies and Axis start at balanced Rank 1 (95 HP) instead of inheriting Campaign veterans!
            let rank = if is_sp { rs.map(|r| r.rank).unwrap_or(0) } else { 1 };
            // Individual AP/HP rolled at recruitment from `soldierpool/soldier_data.txt`
            // (`actionpoints 20 25`, `hitpoints 85 100`), AP minus gear+ammo weight * `AP_MULTIPLIER`.
            let weight_pen = calc_gear_ap_penalty(&weapons, Faction::Allies, db);
            let roster_ap = rs.filter(|_| is_sp).map(|r| r.base_ap).filter(|&v| v > 0);
            let roster_hp = rs.filter(|_| is_sp).map(|r| r.base_hp).filter(|&v| v > 0);
            let max_ap = (roster_ap.unwrap_or(21) - weight_pen).clamp(12, 25);
            let max_hp = roster_hp.unwrap_or(95);
            let unit_skills = rs
                .filter(|r| is_sp && !r.skills.is_unset())
                .map(|r| r.skills)
                .unwrap_or_else(|| WeaponSkills::uniform(50));
            let facing = if sfl != 0 {
                facing_from_tee_flag(sfl, false)
            } else {
                2 // NE toward island interior
            };

            units.push(Unit {
                id: next_uid,
                map_instance_id: 0,
                spawn_tag: 1,
                roster_idx: roster_opt,
                is_ai_controlled: mode == GameMode::SkirmishAi && player_faction != Faction::Allies,
                name: rs
                    .map(|r| format!("{} {}", r.rank_name(), r.name))
                    .unwrap_or_else(|| format!("Pvt. Allied {}", i + 1)),
                branch,
                nation: rs.map(|r| r.nation.clone()).unwrap_or_else(|| "U.S.A.".into()),
                flag_tc: rs
                    .map(|r| r.flag_tc.clone())
                    .unwrap_or_else(|| "images/flags/Flag-us.tc".into()),
                face_tc: rs
                    .map(|r| r.face_tc.clone())
                    .unwrap_or_else(|| "images/menu/soldier_faces/Us-eng-23-026-006.tc".into()),
                voice_dir: rs
                    .map(|r| r.voice_dir.clone())
                    .unwrap_or_else(|| "American".into()),
                faction: Faction::Allies,
                is_vehicle: false,
                is_stationary: false,
                eob_path: "sprites/export/soldiers/us_soldier/us_soldier_2.eob".into(),
                turret_eob_path: None,
                x: sx,
                y: sy,
                facing,
                target_facing: facing,
                turret_facing: 0,
                target_turret_facing: 0,
                turn_accum: 0.0,
                stance: Stance::Stand,
                hp: max_hp,
                max_hp,
                ap: max_ap,
                max_ap,
                aim_extra_ap: 0,
                rank,
                kills: rs.map(|r| r.kills).unwrap_or(0),
                devices_destroyed: rs.map(|r| r.devices_destroyed).unwrap_or(0),
                xp_earned: 0,
                bleeding: false,
                wounded_in_battle: false,
                suppressed: false,
                alive: true,
                spotted: true,
                weapons,
                active_weapon: 0,
                anim_state: AnimState::Idle,
                anim_timer: 0.0,
                anim_duration: 0.0,
                anim_elapsed: 0.0,
                anim_frame: 0,
                move_queue: Vec::new(),
                move_step_ap_accum: 0.0,
                overwatch_shots_left: 2,
                ai_state: AiState::Attack,
                guard_x: sx,
                guard_y: sy,
                mounted_in: None,
                passengers: Vec::new(),
                vehicle_capacity: 0,
                revealed_by_fire: false,
                corpse_seen: [false; 2],
                skills: unit_skills,
                rounds_fired: Vec::new(),
            });
            next_uid += 1;
        }

        // 2) Spawn Authentic Enemies / NPCs!
        // Track `(npc_unit_idx, vehicle_instance_id)` from `ai ... veh <id>` so crewmen auto-mount their vehicles!
        let mut pending_vehicle_crews: Vec<(usize, u16)> = Vec::new();
        if is_sp && !npc_spawns.is_empty() {
            // Map `cfg.instance_id` -> `UnitSpawnConfig` (exact match with `misc/npc_spawn.tag`!)
            let mut cfg_by_tag = HashMap::new();
            for c in &level.unit_configs {
                cfg_by_tag.insert(c.instance_id, c);
            }
            // Track per-tag spawn index so multi-line `unit_configs` (e.g. 1 rifleman + 2 SMG + 2 bazooka
            // via exact `amo min max` counts) distribute every authentic sub-type across the group's spawns!
            let mut tag_spawn_counter: HashMap<u32, usize> = HashMap::new();

            for (idx, &(tag, ex, ey, efl)) in npc_spawns.iter().enumerate() {
                let cfg = cfg_by_tag.get(&tag).copied();
                let slot_in_tag = *tag_spawn_counter.entry(tag).or_insert(0);
                *tag_spawn_counter.get_mut(&tag).unwrap() += 1;

                // Pick exact sub-entry in multi-line `unit_config` using `amo_max` soldier counts!
                let entry_opt = cfg.and_then(|c| {
                    if c.entries.is_empty() {
                        return None;
                    }
                    let mut acc = 0usize;
                    for e in &c.entries {
                        let cnt = e.amo_max.max(1) as usize;
                        if slot_in_tag < acc + cnt {
                            return Some(e);
                        }
                        acc += cnt;
                    }
                    // Overflow slots fall back to the first (base infantry) entry rather than duplicating specialists!
                    c.entries.first()
                });

                let utype = entry_opt
                    .map(|e| e.unit_type.to_ascii_lowercase())
                    .or_else(|| cfg.map(|c| c.unit_type.to_ascii_lowercase()))
                    .unwrap_or_else(|| {
                        if level.filename.starts_with("sp1_") {
                            "italian_rifleman".into()
                        } else {
                            "german_rifleman".into()
                        }
                    });

                let is_friendly_us = utype.starts_with("us_");
                let is_italian = utype.starts_with("italian");
                let is_scientist = utype.contains("scientist");
                let is_officer = utype.contains("officer") || utype == "german_pistoleer";

                let faction = if is_friendly_us {
                    Faction::Allies
                } else {
                    Faction::Axis
                };

                let branch = if is_scientist {
                    "scientist"
                } else if utype.contains("flam") {
                    "flamer"
                } else if utype.contains("sniper") {
                    "sniper"
                } else if utype.contains("bazooka") || utype.contains("heavy") {
                    "bazooka"
                } else if utype.contains("submachine") || utype.contains("smg") {
                    "submachinegunner"
                } else if utype.contains("pistol") {
                    "pistoleer"
                } else {
                    "rifleman"
                };

                let us_voice = match idx % 3 {
                    0 => "American",
                    1 => "American2",
                    _ => "American3",
                };
                let ger_voice = if idx % 2 == 0 { "German" } else { "German2" };
                let (eob_path, voice, flag, face, label) = if is_friendly_us {
                    (
                        "sprites/export/soldiers/us_soldier/us_soldier_2.eob",
                        us_voice,
                        "images/flags/Flag-us.tc",
                        "images/menu/soldier_faces/Us-eng-18-062-002.tc",
                        "US Allied NPC",
                    )
                } else if is_italian {
                    (
                        "sprites/export/soldiers/ita_soldier/ita_soldier.eob",
                        "Italian",
                        "images/flags/Flag-ita.tc",
                        "images/menu/soldier_faces/Ger-ger-18-002-002.tc",
                        match branch {
                            "submachinegunner" => "Italian SMG",
                            _ => "Italian Rifleman",
                        },
                    )
                } else if is_scientist {
                    (
                        "sprites/export/soldiers/ger_soldier/ger_scientist.eob",
                        ger_voice,
                        "images/flags/Flag-ger.tc",
                        "images/menu/soldier_faces/Ger-ger-18-003-006.tc",
                        "Axis Scientist",
                    )
                } else if is_officer {
                    (
                        "sprites/export/soldiers/ger_soldier/ger_officer.eob",
                        ger_voice,
                        "images/flags/Flag-ger.tc",
                        "images/menu/soldier_faces/Ger-ger-18-006-012.tc",
                        "Wehrmacht Officer",
                    )
                } else {
                    (
                        "sprites/export/soldiers/ger_soldier/ger_soldier_2.eob",
                        ger_voice,
                        "images/flags/Flag-ger.tc",
                        "images/menu/soldier_faces/Ger-ger-18-002-002.tc",
                        match branch {
                            "flamer" => "Flammenwerfer",
                            "sniper" => "Axis Sniper",
                            "bazooka" => "Panzerschreck",
                            "submachinegunner" => "Wehrmacht SMG",
                            "pistoleer" => "Wehrmacht Officer",
                            _ => "Wehrmacht",
                        },
                    )
                };

                let max_hp = entry_opt
                    .map(|e| e.hp_max.clamp(50, 150))
                    .unwrap_or(85);
                let max_ap = entry_opt
                    .map(|e| e.ap_max.clamp(10, 22))
                    .unwrap_or(14);
                let mut weapons = build_weapons_for_branch(db, branch, faction);
                // Enforce exact `.tee` `unit_config` grenade count (`gre min max`, e.g. SP1 Italians have `gre 0 0`!)
                // Note: `amo min max` is soldier count in the group, NOT bullet count!
                if let Some(e) = entry_opt {
                    let gre_cnt = e.gre_max.max(0) as u32;
                    for slot in &mut weapons {
                        if slot.category == "grenade" || slot.category == "heavygrenade" {
                            slot.ammo = gre_cnt;
                            slot.mag = gre_cnt.min(1);
                        }
                    }
                    weapons.retain(|s| {
                        s.ammo > 0 || (s.category != "grenade" && s.category != "heavygrenade")
                    });
                }
                let facing = if efl != 0 {
                    facing_from_tee_flag(efl, false)
                } else {
                    6 // SW facing toward landing beach
                };

                let nearest_ally_d = units
                    .iter()
                    .filter(|u| u.faction == Faction::Allies && !u.is_ai_controlled)
                    .map(|u| ((u.x - ex).powi(2) + (u.y - ey).powi(2)).sqrt())
                    .fold(f32::MAX, f32::min);
                let off_map = ex < level.min_x as f32
                    || ex > level.max_x as f32
                    || ey < level.min_y as f32
                    || ey > level.max_y as f32;
                let init_ai_state = if off_map {
                    AiState::Inactive
                } else if is_friendly_us {
                    AiState::Attack
                } else if nearest_ally_d > 480.0 {
                    AiState::Inactive
                } else {
                    AiState::Guard
                };

                let new_idx = units.len();
                if let Some(c) = cfg {
                    if c.vehicle_instance_id >= 0 && slot_in_tag == 0 {
                        pending_vehicle_crews.push((new_idx, c.vehicle_instance_id as u16));
                    }
                }

                units.push(Unit {
                    id: next_uid,
                    map_instance_id: 0,
                    spawn_tag: tag,
                    roster_idx: None,
                    is_ai_controlled: true, // Authentic: SP Axis AND friendly yellow Allied NPCs are AI-controlled!
                    name: format!("{} #{}", label, idx + 1),
                    branch: branch.into(),
                    nation: if is_friendly_us {
                        "U.S.A.".into()
                    } else if is_italian {
                        "Italy".into()
                    } else {
                        "Germany".into()
                    },
                    flag_tc: flag.into(),
                    face_tc: face.into(),
                    voice_dir: voice.into(),
                    faction,
                    is_vehicle: false,
                    is_stationary: false,
                    eob_path: eob_path.into(),
                    turret_eob_path: None,
                    x: ex,
                    y: ey,
                    facing,
                    target_facing: facing,
                    turret_facing: 0,
                    target_turret_facing: 0,
                    turn_accum: 0.0,
                    stance: Stance::Stand,
                    hp: max_hp,
                    max_hp,
                    ap: max_ap,
                    max_ap,
                    aim_extra_ap: 0,
                    rank: entry_opt.map(|e| (e.exp / 100).clamp(0, 4) as u8).unwrap_or(0),
                    kills: 0,
                    devices_destroyed: 0,
                    xp_earned: 0,
                    bleeding: false,
                wounded_in_battle: false,
                    suppressed: false,
                    alive: true,
                    spotted: faction == player_faction,
                    weapons,
                    active_weapon: 0,
                    anim_state: AnimState::Idle,
                    anim_timer: 0.0,
                    anim_duration: 0.0,
                    anim_elapsed: 0.0,
                    anim_frame: 0,
                    move_queue: Vec::new(),
                    move_step_ap_accum: 0.0,
                    overwatch_shots_left: 2,
                    ai_state: init_ai_state,
                    guard_x: ex,
                    guard_y: ey,
                    mounted_in: None,
                    passengers: Vec::new(),
                    vehicle_capacity: 0,
                revealed_by_fire: false,
                corpse_seen: [false; 2],
                skills: WeaponSkills::uniform(entry_opt.map(|e| e.exp.clamp(0, 100) as u32).unwrap_or(0)),
                rounds_fired: Vec::new(),
                });
                next_uid += 1;
            }
        } else {
            // MP / Skirmish: Spawn Axis squad at EXACT `misc/soldier_spawn` (tag == 11, or lowest tag in 11..=17)!
            let mut axis_slots: Vec<(f32, f32, u8)> = soldier_spawns
                .iter()
                .filter(|s| s.0 == 11)
                .map(|s| (s.1, s.2, s.3))
                .collect();
            if axis_slots.is_empty() {
                axis_slots = soldier_spawns
                    .iter()
                    .filter(|s| (11..=17).contains(&s.0))
                    .map(|s| (s.1, s.2, s.3))
                    .collect();
            }
            if axis_slots.is_empty() {
                axis_slots = player_starts
                    .iter()
                    .filter(|s| (11..=17).contains(&s.0))
                    .map(|s| (s.1, s.2, s.3))
                    .collect();
            }
            if axis_slots.is_empty() {
                axis_slots.push((cx + 100.0, cy - 220.0, 128));
            }

            let mut axis_branches: Vec<String> = db
                .mp_branches_axis
                .get(&level.filename.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| {
                    vec![
                        "sniper".into(),
                        "heavy_armament_specialist".into(),
                        "radio_operator".into(),
                        "medic".into(),
                    ]
                });
            while axis_branches.len() < 6 {
                axis_branches.push("ranger".into());
            }
            let base_x = axis_slots[0];
            let mission_air_axis = db
                .reserves
                .get(&level.filename.to_ascii_lowercase())
                .map(|r| if r.airstrikes_axis < 0 { 3 } else { r.airstrikes_axis as u32 })
                .unwrap_or(3);
            for (idx, br) in axis_branches.iter().take(6).enumerate() {
                let (ex, ey, efl) = if idx < axis_slots.len() {
                    axis_slots[idx]
                } else {
                    let ang = (idx as f32) * 1.1;
                    let r = 30.0 + (idx as f32) * 10.0;
                    (base_x.0 + ang.cos() * r, base_x.1 + ang.sin() * r, base_x.2)
                };
                let mut weapons = build_weapons_for_branch(db, br, Faction::Axis);
                for slot in &mut weapons {
                    if slot.category == "radio" {
                        slot.ammo = mission_air_axis;
                        slot.mag = mission_air_axis.min(1);
                    }
                }
                let ax_facing = facing_from_tee_flag(efl, false);
                units.push(Unit {
                    id: next_uid,
                    map_instance_id: 0,
                    spawn_tag: 11,
                    roster_idx: None,
                    is_ai_controlled: mode == GameMode::SkirmishAi && player_faction != Faction::Axis,
                    name: format!("Wehrmacht #{}", idx + 1),
                    branch: br.clone(),
                    nation: "Germany".into(),
                    flag_tc: "images/flags/Flag-ger.tc".into(),
                    face_tc: "images/menu/soldier_faces/Ger-ger-18-002-002.tc".into(),
                    voice_dir: "German".into(),
                    faction: Faction::Axis,
                    is_vehicle: false,
                    is_stationary: false,
                    eob_path: "sprites/export/soldiers/ger_soldier/ger_soldier_2.eob".into(),
                    turret_eob_path: None,
                    x: ex,
                    y: ey,
                    facing: ax_facing,
                    target_facing: ax_facing,
                    turret_facing: 0,
                    target_turret_facing: 0,
                    turn_accum: 0.0,
                    stance: Stance::Stand,
                    hp: 95,
                    max_hp: 95,
                    ap: (21 - calc_gear_ap_penalty(&weapons, Faction::Axis, db)).clamp(15, 24),
                    max_ap: (21 - calc_gear_ap_penalty(&weapons, Faction::Axis, db)).clamp(15, 24),
                    aim_extra_ap: 0,
                    rank: 1,
                    kills: 0,
                    devices_destroyed: 0,
                    xp_earned: 0,
                    bleeding: false,
                wounded_in_battle: false,
                    suppressed: false,
                    alive: true,
                    spotted: false,
                    weapons,
                    active_weapon: 0,
                    anim_state: AnimState::Idle,
                    anim_timer: 0.0,
                    anim_duration: 0.0,
                    anim_elapsed: 0.0,
                    anim_frame: 0,
                    move_queue: Vec::new(),
                    move_step_ap_accum: 0.0,
                    overwatch_shots_left: 2,
                    ai_state: AiState::Attack,
                    guard_x: ex,
                    guard_y: ey,
                    mounted_in: None,
                    passengers: Vec::new(),
                    vehicle_capacity: 0,
                revealed_by_fire: false,
                corpse_seen: [false; 2],
                skills: WeaponSkills::uniform(50),
                rounds_fired: Vec::new(),
                });
                next_uid += 1;
            }
        }

        // 3) Spawn ALL Authentic Map Vehicles & Stationary Emplacements at EXACT `misc/vehicle_spawn` markers!
        // (Zero artificial vehicle cap so mission tanks, 88mm guns, MG42s, and Allied transports all exist!)
        for &(inst_id, tag, vx, vy, vfl) in &vehicle_spawns {
            let Some((vname, hull, turret, vfac, wcat, vhp, vap, vcap, is_stationary)) =
                vehicle_spec_for_tag(tag)
            else {
                continue;
            };
            let dir = facing_from_tee_flag(vfl, true);
            let (veh_ammo, veh_mag) = match wcat {
                "heavymachinegun" => (240u32, 120u32),
                "mortar" | "portablemortar" => (3, 1),
                "mediumtank" | "heavytank" | "assaulttank" => (10, 1),
                "88mmgun" | "antitankgun" => (20, 1),
                _ => (14, 1),
            };
            // Armament exactly as `data/weapons/weapons_devices.list`: one weapon per device (tanks
            // only their main gun, armoured cars the HMG); trucks, halftracks and jeeps are unarmed.
            let unarmed_transport = matches!(tag, 0 | 9 | 12 | 13 | 16);
            let weapons = if unarmed_transport {
                Vec::new()
            } else {
                vec![WeaponSlot {
                    category: wcat.into(),
                    ammo: veh_ammo,
                    mag: veh_mag,
                    mag_size: veh_mag,
                }]
            };
            units.push(Unit {
                id: next_uid,
                map_instance_id: inst_id,
                spawn_tag: 0, // Assigned only when a tagged crew mounts so type IDs never collide with NPC tags!
                roster_idx: None,
                // Hot-seat: both sides are human, so no vehicle starts AI-controlled.
                is_ai_controlled: vfac != player_faction && mode != GameMode::Hotseat2P,
                name: vname.into(),
                branch: wcat.into(),
                nation: if vfac == Faction::Allies {
                    "U.S.A.".into()
                } else {
                    "Germany".into()
                },
                flag_tc: if vfac == Faction::Allies {
                    "images/flags/Flag-us.tc".into()
                } else {
                    "images/flags/Flag-ger.tc".into()
                },
                face_tc: vehicle_portrait_for_tag(tag).into(),
                voice_dir: if vfac == Faction::Allies {
                    "American".into()
                } else {
                    "German".into()
                },
                faction: vfac,
                is_vehicle: true,
                is_stationary,
                eob_path: hull.into(),
                turret_eob_path: turret.map(|s| s.to_string()),
                x: vx,
                y: vy,
                facing: dir,
                target_facing: dir,
                turret_facing: dir,
                target_turret_facing: dir,
                turn_accum: 0.0,
                stance: Stance::Stand,
                hp: vhp,
                max_hp: vhp,
                ap: vap,
                max_ap: vap,
                aim_extra_ap: 0,
                rank: 1,
                kills: 0,
                devices_destroyed: 0,
                xp_earned: 0,
                bleeding: false,
                wounded_in_battle: false,
                suppressed: false,
                alive: true,
                spotted: false,
                weapons,
                active_weapon: 0,
                anim_state: AnimState::Idle,
                anim_timer: 0.0,
                anim_duration: 0.0,
                anim_elapsed: 0.0,
                anim_frame: 0,
                move_queue: Vec::new(),
                move_step_ap_accum: 0.0,
                overwatch_shots_left: 1,
                ai_state: if is_sp && vfac != player_faction {
                    AiState::Guard
                } else {
                    AiState::Attack
                },
                guard_x: vx,
                guard_y: vy,
                mounted_in: None,
                passengers: Vec::new(),
                vehicle_capacity: vcap,
                revealed_by_fire: false,
                corpse_seen: [false; 2],
                skills: WeaponSkills::uniform(db.rule("DEVICE_SHOOTING_SKILL", 20.0) as u32),
                rounds_fired: Vec::new(),
            });
            next_uid += 1;
        }

        // 4) Auto-mount authentic `.tee` `ai ... veh <instance_id>` vehicle/gun crews!
        // Fixes SP3 German tank & armoured car (groups 6 & 7), SP8/SP10 MG42 gunners, SP12 Tigers + Allied Sherman, SP14 88mm crews!
        for (crew_idx, veh_inst_id) in pending_vehicle_crews {
            if let Some(vi) = units
                .iter()
                .position(|u| u.is_vehicle && u.map_instance_id == veh_inst_id)
            {
                let (vx, vy) = (units[vi].x, units[vi].y);
                let (crew_tag, crew_fac, crew_ai, crew_state) = (
                    units[crew_idx].spawn_tag,
                    units[crew_idx].faction,
                    units[crew_idx].is_ai_controlled,
                    units[crew_idx].ai_state,
                );
                units[crew_idx].mounted_in = Some(vi);
                units[crew_idx].x = vx;
                units[crew_idx].y = vy;
                units[vi].passengers.push(crew_idx);
                units[vi].spawn_tag = crew_tag;
                units[vi].faction = crew_fac;
                units[vi].is_ai_controlled = crew_ai;
                units[vi].ai_state = crew_state;
            }
        }

        let fow_cell = 36.0f32;
        let map_w = (level.max_x as f32 - level.min_x as f32).max(200.0);
        let map_h = (level.max_y as f32 - level.min_y as f32).max(200.0);
        let fow_w = ((map_w / fow_cell).ceil() as usize).clamp(8, 128);
        let fow_h = ((map_h / fow_cell).ceil() as usize).clamp(8, 128);

        let capturable_hotspots = hotspots.iter().filter(|h| !h.is_sp_marker).count();
        let objective_text = if let Some(ref oname) = objective_prop_name {
            format!("Destroy primary objective ({}) or clear sector", oname)
        } else if extraction_zone.is_some() {
            if !protect_obj_tags.is_empty() {
                "Reach the Safe House extraction zone intact!".into()
            } else {
                "Reach the marked Extraction Zone!".into()
            }
        } else if capturable_hotspots > 0 {
            format!(
                "Hold all {} Rally Points for reinforcements & eliminate hostile forces",
                capturable_hotspots
            )
        } else {
            "Eliminate all hostile forces in the sector".into()
        };

        let initial_allies_count = units.iter().filter(|u| u.faction == Faction::Allies && !u.is_vehicle).count();
        let initial_axis_count = units.iter().filter(|u| u.faction == Faction::Axis && !u.is_vehicle).count();
        let allied_spawn_anchor = (base_a.0, base_a.1);
        let axis_spawn_anchor = units
            .iter()
            .find(|u| u.faction == Faction::Axis)
            .map(|u| (u.x, u.y))
            .unwrap_or((cx + 100.0, cy - 220.0));

        let first_sel = units
            .iter()
            .position(|u| u.faction == player_faction && !u.is_ai_controlled && u.is_operational());

        let mut world = Self {
            level,
            mode,
            props,
            hotspots,
            extraction_zone,
            reserve_waves_allies: 0,
            reserve_waves_axis: 0,
            initial_allies_count,
            initial_axis_count,
            allied_spawn_anchor,
            axis_spawn_anchor,
            destroyed_obj_ids: HashSet::new(),
            units,
            craters: Vec::new(),
            smokes: Vec::new(),
            tracers: Vec::new(),
            muzzle_flashes: Vec::new(),
            particles: Vec::new(),
            projectiles: Vec::new(),
            explosions: Vec::new(),
            floating_texts: Vec::new(),
            pending_artillery: Vec::new(),
            camera_shake: 0.0,
            blood_decals: Vec::new(),
            sound_queue: vec![SoundEvent::Fx("mission_start".into())],
            combat_log: vec!["Mission commenced. Move squad into cover and advance.".into()],
            active_faction: Faction::Allies,
            player_faction,
            allied_ai_phase: false,
            turn_number: 1,
            selected_unit: first_sel,
            dead_select_timer: 0.0,
            sim_autoplay: false,
            outcome: BattleOutcome::Ongoing,
            triggered_ids: HashSet::new(),
            triggered_turn: HashMap::new(),
            revealed_fog_areas: Vec::new(),
            bootcamp_tip: None,
            objective_text,
            banner_text: "ALLIED TURN 1".into(),
            banner_timer: 2.2,
            nav_cell,
            nav_w,
            nav_h,
            nav_grid,
            veh_nav_grid,
            nav_version: 1,
            fow_cell,
            fow_w,
            fow_h,
            fow_visible: vec![false; fow_w * fow_h],
            fow_explored: vec![false; fow_w * fow_h],
            fow_explored_allies: vec![false; fow_w * fow_h],
            fow_explored_axis: vec![false; fow_w * fow_h],
            fow_version: 0,
            rng_state: fresh_rng_seed(),
            skill_add: (
                db.rule("SKILLADD_SOLDIER_KILL", 2.0) as u32,
                db.rule("SKILLADD_DEVICE_DESTROY", 6.0) as u32,
            ),
        };
        world.snap_spawned_units_to_walkable();
        world.recompute_visibility();
        world.evaluate_triggers(db);
        world
    }

    pub fn view_faction(&self) -> Faction {
        match self.mode {
            GameMode::Hotseat2P => self.active_faction,
            _ => self.player_faction,
        }
    }

    pub fn world_to_nav(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let gx = ((x - self.level.min_x as f32) / self.nav_cell).floor() as isize;
        let gy = ((y - self.level.min_y as f32) / self.nav_cell).floor() as isize;
        if gx < 0 || gy < 0 || gx >= self.nav_w as isize || gy >= self.nav_h as isize {
            None
        } else {
            Some((gx as usize, gy as usize))
        }
    }

    pub fn nav_to_world(&self, gx: usize, gy: usize) -> (f32, f32) {
        (
            self.level.min_x as f32 + (gx as f32 + 0.5) * self.nav_cell,
            self.level.min_y as f32 + (gy as f32 + 0.5) * self.nav_cell,
        )
    }

    pub fn is_nav_cell_walkable(&self, gx: usize, gy: usize) -> bool {
        let cell = self.nav_grid[gy * self.nav_w + gx];
        if cell.walkable {
            return true;
        }
        // Destroyed buildings become walkable rubble!
        cell.obj_id != 0 && self.destroyed_obj_ids.contains(&cell.obj_id)
    }

    /// Uses authentic `.tee` Navmesh 2 for vehicles (`veh_nav_grid`) so tanks never drive into houses!
    pub fn is_nav_cell_walkable_for(&self, gx: usize, gy: usize, is_vehicle: bool) -> bool {
        let grid = if is_vehicle { &self.veh_nav_grid } else { &self.nav_grid };
        let cell = grid[gy * self.nav_w + gx];
        if cell.walkable {
            return true;
        }
        cell.obj_id != 0 && self.destroyed_obj_ids.contains(&cell.obj_id)
    }

    pub fn is_in_trench(&self, x: f32, y: f32) -> bool {
        if let Some((gx, gy)) = self.world_to_nav(x, y) {
            if self.nav_grid[gy * self.nav_w + gx].is_trench {
                return true;
            }
        }
        self.level
            .heightmap
            .as_ref()
            .map(|hm| hm.trench_depth_world(x, y) >= 3.2)
            .unwrap_or(false)
    }

    /// Returns the authentic `.tee` navmesh `obj_id` (matching `MapProp.instance_id`) at `(x, y)`,
    /// identifying when a soldier or cursor is inside an enterable building or bunker!
    pub fn nav_obj_id_at(&self, x: f32, y: f32) -> u16 {
        if let Some((gx, gy)) = self.world_to_nav(x, y) {
            self.nav_grid[gy * self.nav_w + gx].obj_id
        } else {
            0
        }
    }

    /// Returns the `.tee` navmesh surface type nibble (`0..15`) at `(x, y)` for surface-aware footsteps & dust!
    pub fn surface_type_at(&self, x: f32, y: f32) -> u8 {
        if let Some((gx, gy)) = self.world_to_nav(x, y) {
            self.nav_grid[gy * self.nav_w + gx].surface_type
        } else {
            0
        }
    }

    pub fn is_point_blocked(&self, x: f32, y: f32, ignore_unit: Option<usize>) -> bool {
        let Some((gx, gy)) = self.world_to_nav(x, y) else {
            return true;
        };
        let is_veh = ignore_unit
            .and_then(|ui| self.units.get(ui))
            .map(|u| u.is_vehicle)
            .unwrap_or(false);
        if !self.is_nav_cell_walkable_for(gx, gy, is_veh) {
            return true;
        }
        let mover_r = if is_veh { 16.0 } else { 6.0 };
        for (i, u) in self.units.iter().enumerate() {
            if !u.alive || u.mounted_in.is_some() || Some(i) == ignore_unit {
                continue;
            }
            let r = mover_r + if u.is_vehicle { 16.0 } else { 6.0 };
            let dx = x - u.x;
            let dy = y - u.y;
            if dx * dx + dy * dy < r * r {
                return true;
            }
        }
        false
    }

    /// Computes a real walkable A* path on the `.tee` navmesh from `unit_idx` to `(tx, ty)`,
    /// returning `(waypoints, total_world_distance, ap_cost)`.
    pub fn compute_path(&self, unit_idx: usize, tx: f32, ty: f32) -> Option<(Vec<(f32, f32)>, f32, i32)> {
        let u = &self.units[unit_idx];
        if !u.is_operational() || u.is_stationary || self.is_point_blocked(tx, ty, Some(unit_idx)) {
            return None;
        }
        let is_veh = u.is_vehicle;
        let (sx, sy) = (u.x, u.y);
        let direct_dist = ((tx - sx).powi(2) + (ty - sy).powi(2)).sqrt();
        let upa = if u.is_vehicle {
            34.0
        } else {
            u.stance.units_per_ap()
        };

        // Fast check: if straight line is 100% clear on navmesh, go straight!
        if self.is_segment_walkable(sx, sy, tx, ty, Some(unit_idx)) {
            let ap = (direct_dist / upa).ceil().max(1.0) as i32;
            return Some((vec![(tx, ty)], direct_dist, ap));
        }

        // Otherwise run A* on the 16px NavGrid!
        let start = self.world_to_nav(sx, sy)?;
        let goal = self.world_to_nav(tx, ty)?;
        let total = self.nav_w * self.nav_h;
        let mut g_score = vec![i32::MAX; total];
        let mut came_from = vec![usize::MAX; total];
        let mut open = BinaryHeap::new();

        let s_idx = start.1 * self.nav_w + start.0;
        let g_idx = goal.1 * self.nav_w + goal.0;
        g_score[s_idx] = 0;
        let heur = |ax: usize, ay: usize, bx: usize, by: usize| -> i32 {
            let dx = (ax as i32 - bx as i32).abs();
            let dy = (ay as i32 - by as i32).abs();
            (dx + dy) * 10 - dx.min(dy) * 6
        };
        open.push(AStarNode {
            f: heur(start.0, start.1, goal.0, goal.1),
            g: 0,
            idx: s_idx,
        });

        let dirs: [(isize, isize, i32); 8] = [
            (1, 0, 10),
            (-1, 0, 10),
            (0, 1, 10),
            (0, -1, 10),
            (1, 1, 14),
            (1, -1, 14),
            (-1, 1, 14),
            (-1, -1, 14),
        ];

        // Precompute dynamic living-unit blockers so A* routes AROUND soldiers & tanks!
        let mover_r = if is_veh { 16.0 } else { 6.0 };
        let occ_units: Vec<(f32, f32, f32)> = self
            .units
            .iter()
            .enumerate()
            .filter_map(|(i, other)| {
                if !other.alive || other.mounted_in.is_some() || i == unit_idx {
                    return None;
                }
                let r = mover_r + if other.is_vehicle { 16.0 } else { 6.0 };
                // Don't trap a unit if it started already overlapping a neighbor at spawn
                let d0_sq = (sx - other.x).powi(2) + (sy - other.y).powi(2);
                if d0_sq < r * r {
                    return None;
                }
                Some((other.x, other.y, r * r))
            })
            .collect();
        // Rasterise the living-unit blockers once into an occupancy mask so each A* step is O(1).
        let mut occupied = vec![false; total];
        for &(bx, by, r2) in &occ_units {
            let r = r2.sqrt();
            let cell = |v: f32, min: i32, n: usize| {
                (((v - min as f32) / self.nav_cell).floor() as isize).clamp(0, n as isize - 1) as usize
            };
            let (x0, x1) = (cell(bx - r, self.level.min_x as i32, self.nav_w), cell(bx + r, self.level.min_x as i32, self.nav_w));
            let (y0, y1) = (cell(by - r, self.level.min_y as i32, self.nav_h), cell(by + r, self.level.min_y as i32, self.nav_h));
            for cy in y0..=y1 {
                for cx in x0..=x1 {
                    let (wx, wy) = self.nav_to_world(cx, cy);
                    if (wx - bx).powi(2) + (wy - by).powi(2) < r2 {
                        occupied[cy * self.nav_w + cx] = true;
                    }
                }
            }
        }
        let is_cell_free = |ux: usize, uy: usize| -> bool {
            if !self.is_nav_cell_walkable_for(ux, uy, is_veh) {
                return false;
            }
            (ux, uy) == goal || !occupied[uy * self.nav_w + ux]
        };

        let mut expanded = 0usize;
        let mut found = false;
        while let Some(cur) = open.pop() {
            if cur.idx == g_idx {
                found = true;
                break;
            }
            if cur.g > g_score[cur.idx] {
                continue;
            }
            expanded += 1;
            // Each cell is expanded at most once, so this only guards against pathological input;
            // it is big enough for corner-to-corner routes on the largest (512x512) maps.
            if expanded > total {
                break;
            }
            let cx = cur.idx % self.nav_w;
            let cy = cur.idx / self.nav_w;
            for &(dx, dy, cost) in &dirs {
                let nx = cx as isize + dx;
                let ny = cy as isize + dy;
                if nx < 0 || ny < 0 || nx >= self.nav_w as isize || ny >= self.nav_h as isize {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                if !is_cell_free(ux, uy) {
                    continue;
                }
                // Avoid diagonal corner-cutting across blocked cells
                if dx != 0 && dy != 0
                    && (!is_cell_free(ux, cy) || !is_cell_free(cx, uy)) {
                        continue;
                    }
                let nidx = uy * self.nav_w + ux;
                let ng = cur.g + cost;
                if ng < g_score[nidx] {
                    g_score[nidx] = ng;
                    came_from[nidx] = cur.idx;
                    open.push(AStarNode {
                        f: ng + heur(ux, uy, goal.0, goal.1),
                        g: ng,
                        idx: nidx,
                    });
                }
            }
        }

        if !found {
            return None;
        }

        // Reconstruct raw grid path
        let mut raw_pts = Vec::new();
        let mut cur = g_idx;
        while cur != s_idx && cur != usize::MAX {
            let cx = cur % self.nav_w;
            let cy = cur / self.nav_w;
            raw_pts.push(self.nav_to_world(cx, cy));
            cur = came_from[cur];
        }
        raw_pts.reverse();
        if let Some(last) = raw_pts.last_mut() {
            *last = (tx, ty);
        }

        // String-pull smooth waypoints for natural WWII movement
        let mut smooth = Vec::new();
        let mut anchor = (sx, sy);
        let mut i = 0;
        while i < raw_pts.len() {
            let mut furthest = i;
            for j in (i + 1..raw_pts.len()).rev() {
                if self.is_segment_walkable(anchor.0, anchor.1, raw_pts[j].0, raw_pts[j].1, Some(unit_idx)) {
                    furthest = j;
                    break;
                }
            }
            smooth.push(raw_pts[furthest]);
            anchor = raw_pts[furthest];
            i = furthest + 1;
        }

        let mut total_dist = 0.0f32;
        let mut prev = (sx, sy);
        for &pt in &smooth {
            total_dist += ((pt.0 - prev.0).powi(2) + (pt.1 - prev.1).powi(2)).sqrt();
            prev = pt;
        }
        let ap = (total_dist / upa).ceil().max(1.0) as i32;
        Some((smooth, total_dist, ap))
    }

    /// Checks that no unwalkable river/chasm/wall separates `(x0, y0)` from `(x1, y1)` when mounting a vehicle
    /// (skips the final 20px around the vehicle center so sandbag emplacements' own footprints never block boarding!).
    fn is_nav_line_clear(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
        let dist = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        if dist <= 26.0 {
            return true;
        }
        // Only enforce nav-line continuity if the soldier itself is standing on walkable terrain
        let start_walkable = self
            .world_to_nav(x0, y0)
            .map(|(gx, gy)| self.is_nav_cell_walkable(gx, gy))
            .unwrap_or(false);
        if !start_walkable {
            return true;
        }
        let check_dist = (dist - 20.0).max(0.0);
        let steps = (check_dist / 6.0).ceil().max(1.0) as usize;
        for s in 1..=steps {
            let t = (s as f32 / steps as f32) * (check_dist / dist);
            let px = x0 + (x1 - x0) * t;
            let py = y0 + (y1 - y0) * t;
            let Some((gx, gy)) = self.world_to_nav(px, py) else {
                return false;
            };
            if !self.is_nav_cell_walkable(gx, gy) {
                return false;
            }
        }
        true
    }

    pub fn is_straight_walkable(&self, x0: f32, y0: f32, x1: f32, y1: f32, ignore_unit: Option<usize>) -> bool {
        self.is_segment_walkable(x0, y0, x1, y1, ignore_unit)
    }

    fn is_segment_walkable(&self, x0: f32, y0: f32, x1: f32, y1: f32, ignore_unit: Option<usize>) -> bool {
        let dist = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let steps = (dist / 4.0).ceil().max(1.0) as usize;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let px = x0 + (x1 - x0) * t;
            let py = y0 + (y1 - y0) * t;
            if self.is_point_blocked(px, py, ignore_unit) {
                return false;
            }
        }
        true
    }

    /// Authentic 3D Raycast Line of Sight between two world points:
    /// 1) Smoke clouds
    /// 2) Real `.tee` 3D quadtree heightfield ridges/cliffs (prevents shooting through solid cliffs & hills!)
    /// 3) Exact `.eob` 2D `CoverPoly` building/wall geometry (allows soldiers inside enterable buildings to fire out!)
    pub fn has_los(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 24.0 {
            return true;
        }
        for sm in &self.smokes {
            if point_to_segment_dist(sm.x, sm.y, x0, y0, x1, y1) < sm.radius * 0.85 {
                return false;
            }
        }
        // 3D Terrain Heightfield cliff/ridge occlusion check!
        if dist > 48.0 {
            if let Some(ref hm) = self.level.heightmap {
                let h0 = hm.sample_world(x0, y0) + 14.0;
                let h1 = hm.sample_world(x1, y1) + 14.0;
                let steps = ((dist / 16.0).ceil() as usize).clamp(3, 28);
                for s in 1..steps {
                    let t = s as f32 / steps as f32;
                    if !(0.10..=0.90).contains(&t) {
                        continue;
                    }
                    let px = x0 + dx * t;
                    let py = y0 + dy * t;
                    let z_ray = h0 * (1.0 - t) + h1 * t;
                    if hm.sample_world(px, py) > z_ray + 6.5 {
                        return false;
                    }
                }
            }
        }
        let start_obj = self.nav_obj_id_at(x0, y0);
        let end_obj = self.nav_obj_id_at(x1, y1);
        for p in &self.props {
            if p.destroyed || !p.blocks_los {
                continue;
            }
            // Soldiers inside an enterable building/bunker can see & shoot out through its windows/doorways!
            if p.has_interior && (start_obj == p.instance_id || end_obj == p.instance_id) {
                continue;
            }
            // Fast bounding-circle rejection before exact multi-polygon CoverPoly test
            let seg_d = point_to_segment_dist(p.x, p.y, x0, y0, x1, y1);
            if seg_d > p.radius + 8.0 {
                continue;
            }
            if !p.cover_polys.is_empty() {
                for (poly, z_base, h) in &p.cover_polys {
                    // Skip elevated overhead colliders (tree canopies z=30..66, arches, awnings, tunnel roofs)
                    if (*z_base as f32) + p.z >= 20.0 {
                        continue;
                    }
                    // If shooter starts inside a non-interior prop's outer polygon margin, don't blind 360°
                    if !p.has_interior && poly.len() >= 3 && point_in_poly(x0, y0, poly) {
                        continue;
                    }
                    if *h >= 16 && poly.len() >= 2 && segment_intersects_poly(x0, y0, x1, y1, poly) {
                        return false;
                    }
                }
            } else if p.cover_poly.len() >= 2 {
                if !(!p.has_interior && p.cover_poly.len() >= 3 && point_in_poly(x0, y0, &p.cover_poly))
                    && segment_intersects_poly(x0, y0, x1, y1, &p.cover_poly)
                {
                    return false;
                }
            } else if seg_d < (p.radius * 0.55).clamp(8.0, 28.0) {
                return false;
            }
        }
        true
    }

    /// Evaluates directional cover protecting `(tx, ty)` against incoming fire from `(sx, sy)`
    /// using real trenches/dugout pits (`heightmap`), blast craters, and exact `.eob` `CoverPoly` geometry!
    pub fn cover_at(&self, tx: f32, ty: f32, sx: f32, sy: f32) -> CoverLevel {
        let mut best = CoverLevel::None;
        let dx = sx - tx;
        let dy = sy - ty;
        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
        let dir_x = dx / dist;
        let dir_y = dy / dist;

        if self.is_in_trench(tx, ty) {
            best = CoverLevel::Half;
        }

        // Standing inside an enterable building or bunker grants Full cover against fire from OUTSIDE that building!
        let inside_oid = self.nav_obj_id_at(tx, ty);
        if inside_oid != 0
            && self.nav_obj_id_at(sx, sy) != inside_oid
            && self
                .props
                .iter()
                .any(|p| !p.destroyed && p.has_interior && p.instance_id == inside_oid)
        {
            return CoverLevel::Full;
        }

        for c in &self.craters {
            let d = ((tx - c.x).powi(2) + (ty - c.y).powi(2)).sqrt();
            if d <= c.radius + 8.0 {
                best = CoverLevel::Half;
            }
        }

        for p in &self.props {
            if p.destroyed || p.is_overhead || p.z >= 8.0 {
                continue;
            }
            let px = p.x - tx;
            let py = p.y - ty;
            let pd = (px * px + py * py).sqrt();
            if pd > p.radius + 32.0 {
                continue;
            }
            if p.is_bush {
                if pd <= p.radius + 12.0 && best == CoverLevel::None {
                    best = CoverLevel::Light;
                }
                continue;
            }
            if !p.cover_polys.is_empty() {
                let ray_len = dist.min(p.radius + 36.0);
                for (poly, z_base, h) in &p.cover_polys {
                    // Elevated tree canopies / awnings / arches grant zero ground-level bullet cover!
                    if (*z_base as f32) + p.z >= 20.0 || *h < 4 || poly.len() < 2 {
                        continue;
                    }
                    if point_to_poly_dist(tx, ty, poly) <= 24.0
                        && segment_intersects_poly(
                            tx,
                            ty,
                            tx + dir_x * ray_len,
                            ty + dir_y * ray_len,
                            poly,
                        )
                    {
                        let lvl = if *h >= 18 {
                            CoverLevel::Full
                        } else {
                            CoverLevel::Half
                        };
                        if lvl.hit_penalty() > best.hit_penalty() {
                            best = lvl;
                        }
                    }
                }
            } else {
                let dot = if pd > 0.1 {
                    (px / pd) * dir_x + (py / pd) * dir_y
                } else {
                    1.0
                };
                if pd <= p.radius + 24.0 && dot > 0.25 {
                    let lvl = if p.cover_height >= 18 {
                        CoverLevel::Full
                    } else {
                        CoverLevel::Half
                    };
                    if lvl.hit_penalty() > best.hit_penalty() {
                        best = lvl;
                    }
                }
            }
        }
        best
    }

    pub fn recompute_visibility(&mut self) {
        let viewer = self.view_faction();
        self.fow_visible.fill(false);
        // Exact `visibilityrange_normal 450` from `data/database.txt`!
        // Only living, operational units (infantry or CREWED vehicles) provide Fog-of-War vision!
        let sight_range = 450.0f32;
        let viewers: Vec<(f32, f32)> = self
            .units
            .iter()
            .filter(|u| u.is_operational() && u.faction == viewer)
            .map(|u| (u.x, u.y))
            .collect();

        for gy in 0..self.fow_h {
            let wy = self.level.min_y as f32 + (gy as f32 + 0.5) * self.fow_cell;
            for gx in 0..self.fow_w {
                let wx = self.level.min_x as f32 + (gx as f32 + 0.5) * self.fow_cell;
                let mut vis = false;
                for &(ux, uy) in &viewers {
                    let d2 = (wx - ux).powi(2) + (wy - uy).powi(2);
                    if d2 <= sight_range * sight_range && self.has_los(ux, uy, wx, wy) {
                        vis = true;
                        break;
                    }
                }
                if !vis {
                    for &(rx, ry, rr) in &self.revealed_fog_areas {
                        if (wx - rx).powi(2) + (wy - ry).powi(2) <= rr * rr {
                            vis = true;
                            break;
                        }
                    }
                }
                let idx = gy * self.fow_w + gx;
                self.fow_visible[idx] = vis;
                let exp_buf = match viewer {
                    Faction::Allies => &mut self.fow_explored_allies,
                    Faction::Axis => &mut self.fow_explored_axis,
                };
                if vis {
                    exp_buf[idx] = true;
                }
                self.fow_explored[idx] = exp_buf[idx];
            }
        }

        for i in 0..self.units.len() {
            if self.units[i].faction == viewer && (!self.units[i].is_vehicle || !self.units[i].passengers.is_empty()) {
                self.units[i].spotted = true;
                continue;
            }
            if !self.units[i].alive {
                // A corpse becomes known to the viewer once its fog cell is actually in sight.
                if !self.units[i].corpse_seen[viewer.idx()] && self.is_world_visible(self.units[i].x, self.units[i].y) {
                    self.units[i].corpse_seen[viewer.idx()] = true;
                }
                continue;
            }
            let (tx, ty, stance) = (self.units[i].x, self.units[i].y, self.units[i].stance);
            // Units that fired this turn stay revealed by their muzzle flash.
            let mut spotted = self.units[i].revealed_by_fire && self.units[i].mounted_in.is_none();
            for &(ux, uy) in &viewers {
                let d = ((tx - ux).powi(2) + (ty - uy).powi(2)).sqrt();
                let eff_range = sight_range * stance.visibility_factor();
                if d <= eff_range && self.has_los(ux, uy, tx, ty) {
                    spotted = true;
                    break;
                }
            }
            if !spotted {
                for &(rx, ry, rr) in &self.revealed_fog_areas {
                    if (tx - rx).powi(2) + (ty - ry).powi(2) <= rr * rr {
                        spotted = true;
                        break;
                    }
                }
            }
            // Empty parked vehicles stay visible once their tile has been explored (like map props!)
            if !spotted && self.units[i].is_vehicle && self.units[i].passengers.is_empty() {
                let gx = ((tx - self.level.min_x as f32) / self.fow_cell) as isize;
                let gy = ((ty - self.level.min_y as f32) / self.fow_cell) as isize;
                if gx >= 0 && gy >= 0 && (gx as usize) < self.fow_w && (gy as usize) < self.fow_h {
                    spotted = self.fow_explored[gy as usize * self.fow_w + gx as usize];
                }
            }
            self.units[i].spotted = spotted;
        }
        self.fow_version = self.fow_version.wrapping_add(1).max(1);
    }

    /// Checks whether target unit `target_idx` at `(tx, ty)` is spotted by ANY living operational unit of `viewer_fac`
    /// respecting `450px` sight range, `Stance::Prone` stealth (`279px`), and 3D LOS.
    pub fn is_unit_spotted_by_faction(&self, target_idx: usize, tx: f32, ty: f32, viewer_fac: Faction) -> bool {
        let t = &self.units[target_idx];
        if t.revealed_by_fire && t.faction != viewer_fac && t.mounted_in.is_none() {
            return true;
        }
        let eff_range = 450.0 * self.units[target_idx].stance.visibility_factor();
        let r2 = eff_range * eff_range;
        for u in &self.units {
            if !u.is_operational() || u.faction != viewer_fac || u.ai_state == AiState::Inactive {
                continue;
            }
            let d2 = (u.x - tx).powi(2) + (u.y - ty).powi(2);
            if d2 <= r2 && self.has_los(u.x, u.y, tx, ty) {
                return true;
            }
        }
        false
    }

    /// Wakes `Inactive` / `Guard` AI units within `radius` of a combat event (gunfire, explosion, spotted ally).
    /// Skips off-map staged reinforcements (e.g. SP12 Sherman) so gunfire never wakes them prematurely!
    pub fn alert_nearby_ai(
        &mut self,
        x: f32,
        y: f32,
        radius: f32,
        faction: Faction,
        escalate_to_attack: bool,
    ) {
        let r2 = radius * radius;
        let (min_x, max_x, min_y, max_y) = (
            self.level.min_x as f32,
            self.level.max_x as f32,
            self.level.min_y as f32,
            self.level.max_y as f32,
        );
        for u in &mut self.units {
            if !u.alive || u.faction != faction {
                continue;
            }
            if u.x < min_x || u.x > max_x || u.y < min_y || u.y > max_y {
                continue; // Never wake off-map staged reinforcements via gunfire radius!
            }
            let d2 = (u.x - x).powi(2) + (u.y - y).powi(2);
            if d2 <= r2 {
                if u.ai_state == AiState::Inactive {
                    u.ai_state = if escalate_to_attack {
                        AiState::Attack
                    } else {
                        AiState::Defend
                    };
                } else if escalate_to_attack && u.ai_state == AiState::Guard {
                    u.ai_state = AiState::Defend;
                }
            }
        }
    }

    /// Resolves a hidden (out-of-Fog-of-War) AI movement instantaneously step-by-step.
    /// If the unit steps into player visibility or triggers Overwatch mid-path, it immediately
    /// hands off the remaining path to real-time animated movement!
    /// Returns `(moved, became_visible_and_animating)`.
    pub fn order_move_hidden_fast(
        &mut self,
        unit_idx: usize,
        tx: f32,
        ty: f32,
        db: &GameDatabase,
    ) -> (bool, bool) {
        if !self.units[unit_idx].alive || !self.units[unit_idx].move_queue.is_empty() {
            return (false, false);
        }
        let Some((pts, _dist, ap_needed)) = self.compute_path(unit_idx, tx, ty) else {
            return (false, false);
        };
        if ap_needed > self.units[unit_idx].ap {
            return (false, false);
        }
        let upa = if self.units[unit_idx].is_vehicle {
            34.0
        } else {
            self.units[unit_idx].stance.units_per_ap()
        };

        let mut remaining = pts;
        let mut moved = false;
        let mut ap_accum = 0.0f32;

        while let Some(&(wx, wy)) = remaining.first() {
            if !self.units[unit_idx].alive || self.units[unit_idx].ap <= 0 {
                break;
            }
            let dx = wx - self.units[unit_idx].x;
            let dy = wy - self.units[unit_idx].y;
            let d = (dx * dx + dy * dy).sqrt();
            let step = 16.0f32;
            if d <= step {
                self.units[unit_idx].x = wx;
                self.units[unit_idx].y = wy;
                remaining.remove(0);
                ap_accum += d;
            } else {
                self.units[unit_idx].x += dx / d * step;
                self.units[unit_idx].y += dy / d * step;
                ap_accum += step;
            }
            if !self.units[unit_idx].passengers.is_empty() {
                let (vx, vy) = (self.units[unit_idx].x, self.units[unit_idx].y);
                let plist = self.units[unit_idx].passengers.clone();
                for pi in plist {
                    if pi < self.units.len() {
                        self.units[pi].x = vx;
                        self.units[pi].y = vy;
                    }
                }
            }
            self.units[unit_idx].set_hull_facing_toward(wx, wy);
            moved = true;

            while ap_accum >= upa && self.units[unit_idx].ap > 0 {
                ap_accum -= upa;
                self.units[unit_idx].ap = (self.units[unit_idx].ap - 1).max(0);
                self.recompute_visibility();
                let halted = self.check_overwatch(unit_idx, db);
                if halted || !self.units[unit_idx].alive || self.units[unit_idx].suppressed {
                    self.nav_version = self.nav_version.wrapping_add(1);
                    self.recompute_visibility();
                    self.update_hotspots();
                    self.evaluate_triggers(db);
                    return (true, self.units[unit_idx].spotted);
                }
                if self.units[unit_idx].spotted && !remaining.is_empty() {
                    // Unit just emerged from Fog of War — animate the rest live!
                    let u = &mut self.units[unit_idx];
                    u.move_queue = remaining;
                    u.move_step_ap_accum = ap_accum;
                    u.anim_state = AnimState::Move;
                    self.nav_version = self.nav_version.wrapping_add(1);
                    return (true, true);
                }
            }
        }
        if moved {
            if ap_accum > 1.0 && self.units[unit_idx].ap > 0 {
                let rem_ap = (ap_accum / upa).ceil().max(1.0) as i32;
                self.units[unit_idx].ap = (self.units[unit_idx].ap - rem_ap).max(0);
                self.recompute_visibility();
                let _ = self.check_overwatch(unit_idx, db);
            }
            self.nav_version = self.nav_version.wrapping_add(1);
            self.recompute_visibility();
            self.update_hotspots();
            self.evaluate_triggers(db);
        }
        (moved, false)
    }

    pub fn is_world_visible(&self, x: f32, y: f32) -> bool {
        let gx = ((x - self.level.min_x as f32) / self.fow_cell) as isize;
        let gy = ((y - self.level.min_y as f32) / self.fow_cell) as isize;
        if gx < 0 || gy < 0 || gx >= self.fow_w as isize || gy >= self.fow_h as isize {
            return false;
        }
        self.fow_visible[gy as usize * self.fow_w + gx as usize]
    }

    pub fn calc_hit_chance(
        &self,
        shooter_idx: usize,
        target_x: f32,
        target_y: f32,
        target_unit: Option<usize>,
        db: &GameDatabase,
    ) -> (f32, CoverLevel, i32) {
        let extra = self.units[shooter_idx].aim_extra_ap;
        self.calc_hit_chance_with_extra_ap(shooter_idx, target_x, target_y, target_unit, extra, db)
    }

    /// Computes `(hit_chance, cover, total_ap_cost)` for a specific `extra_ap` spent aiming
    /// (authentic PtG `id_0130` target-lock AP slider!).
    pub fn calc_hit_chance_with_extra_ap(
        &self,
        shooter_idx: usize,
        target_x: f32,
        target_y: f32,
        target_unit: Option<usize>,
        extra_ap: i32,
        db: &GameDatabase,
    ) -> (f32, CoverLevel, i32) {
        let shooter = &self.units[shooter_idx];
        let Some(wdef) = shooter.active_weapon_def(db) else {
            return (0.0, CoverLevel::None, 99);
        };
        let dist = ((target_x - shooter.x).powi(2) + (target_y - shooter.y).powi(2)).sqrt();
        let max_world_range = wdef.max_world_range();
        let fixed_ap_weapon = matches!(
            wdef.category.as_str(),
            "medikit" | "radio" | "flamethrower"
        );
        let eff_extra = if fixed_ap_weapon { 0 } else { extra_ap.max(0) };
        let ap_cost = wdef.min_ap + eff_extra;

        if wdef.category == "medikit" {
            let heal_idx = target_unit.unwrap_or(shooter_idx);
            let valid_patient = self.units.get(heal_idx).map(|p| {
                p.alive
                    && !p.is_vehicle
                    && p.faction == shooter.faction
                    && (p.hp < p.max_hp || p.bleeding)
            }).unwrap_or(false);
            return (
                if dist <= max_world_range && valid_patient { 1.0 } else { 0.0 },
                CoverLevel::None,
                ap_cost,
            );
        }
        if wdef.category == "radio" {
            return (1.0, CoverLevel::None, ap_cost);
        }
        if dist > max_world_range {
            return (0.0, CoverLevel::None, ap_cost);
        }
        let is_indirect = wdef.is_ballistic();
        if !is_indirect && !self.has_los(shooter.x, shooter.y, target_x, target_y) {
            return (0.0, CoverLevel::None, ap_cost);
        }
        if wdef.category == "flamethrower" {
            return (1.0, CoverLevel::None, ap_cost);
        }

        let cover = self.cover_at(target_x, target_y, shooter.x, shooter.y);
        let range_ratio = (dist / max_world_range).clamp(0.0, 1.0);

        // Snap-shot base accuracy (so spending extra AP with Up/Down arrows visibly boosts accuracy from red -> yellow -> green!)
        let base = match wdef.category.as_str() {
            "sniperrifle" => 0.78 - range_ratio * 0.24,
            "rifle" => 0.68 - range_ratio * 0.34,
            "submachinegun" => 0.64 - range_ratio * 0.42,
            "assaultrifle" | "lightmachinegun" | "heavymachinegun" => 0.62 - range_ratio * 0.36,
            "pistol" => 0.60 - range_ratio * 0.40,
            "rocketlauncherheavy" | "mediumtank" | "heavytank" | "assaulttank" | "88mmgun" => {
                0.72 - range_ratio * 0.26
            }
            "grenade" | "heavygrenade" | "portablemortar" | "mortar" => 0.70 - range_ratio * 0.22,
            "flamethrower" => 0.88 - range_ratio * 0.16,
            _ => 0.64 - range_ratio * 0.34,
        };

        let stance_bonus = shooter.stance.shooter_acc_bonus();
        // Each +1 AP spent aiming adds +5.5% hit chance & tightens grenade/rocket scatter!
        let aim_bonus = (eff_extra as f32) * 0.055;
        // Weapon skill of the shooter for this weapon class (soldiers: Light/Heavy/Sniper/Grenade,
        // vehicles & guns: `DEVICE_SHOOTING_SKILL 20`). 0..100 -> +0..+20%.
        let rank_bonus = shooter.active_skill(db).min(100) as f32 * 0.002;
        let target_pen = if let Some(ti) = target_unit {
            let tu = &self.units[ti];
            if tu.is_vehicle {
                -0.14
            } else {
                tu.stance.target_evasion_penalty()
            }
        } else {
            0.0
        };
        let cover_pen = if is_indirect {
            cover.hit_penalty() * 0.25
        } else {
            cover.hit_penalty()
        };
        let suppress_pen = if shooter.suppressed { 0.20 } else { 0.0 };
        // Authentic 3D elevation advantage from `.tee` heightmap quadtree!
        let elev_bonus = self
            .level
            .heightmap
            .as_ref()
            .map(|hm| {
                let dh = hm.sample_world(shooter.x, shooter.y) - hm.sample_world(target_x, target_y);
                if dh >= 8.0 {
                    ((dh - 6.0) * 0.003).clamp(0.0, 0.08)
                } else if dh <= -12.0 {
                    -0.04
                } else {
                    0.0
                }
            })
            .unwrap_or(0.0);

        let chance = (base + stance_bonus + aim_bonus + rank_bonus + elev_bonus
            - target_pen
            - cover_pen
            - suppress_pen)
            .clamp(0.06, 0.97);
        (chance, cover, ap_cost)
    }

    pub fn move_ap_cost(&self, unit_idx: usize, tx: f32, ty: f32) -> i32 {
        self.compute_path(unit_idx, tx, ty)
            .map(|(_, _, ap)| ap)
            .unwrap_or(999)
    }

    pub fn order_move(&mut self, unit_idx: usize, tx: f32, ty: f32) -> bool {
        if !self.units[unit_idx].is_operational() || !self.units[unit_idx].move_queue.is_empty() {
            if self.units[unit_idx].is_vehicle && self.units[unit_idx].passengers.is_empty() {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("Vehicle has no crew! Move a soldier next to it and press [E] to Mount.");
            }
            return false;
        }
        let Some((pts, _dist, ap_needed)) = self.compute_path(unit_idx, tx, ty) else {
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            return false;
        };
        if ap_needed > self.units[unit_idx].ap {
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            self.log(format!(
                "Need {} AP to move there (have {}).",
                ap_needed, self.units[unit_idx].ap
            ));
            return false;
        }

        let first_pt = pts[0];
        let u = &mut self.units[unit_idx];
        u.move_queue = pts;
        u.move_step_ap_accum = 0.0;
        u.anim_state = AnimState::Move;
        u.set_hull_facing_toward(first_pt.0, first_pt.1);
        let vdir = u.voice_dir.clone();
        let is_veh = u.is_vehicle;
        let is_wounded = !is_veh && u.hp < 50; // Authentic WoundedLimit 50 from sound/samples.dat!
        let fac = u.faction;
        if fac == self.view_faction() && !is_veh {
            // Vehicle engine loops (`tank`/`jeep`/`truck`) are managed continuously via `active_movement_loop_fx`!
            self.sound_queue.push(SoundEvent::Voice {
                dir: vdir,
                kind: if is_wounded { "wmove".into() } else { "move".into() },
            });
        }
        true
    }

    pub fn change_stance(&mut self, unit_idx: usize, new_stance: Stance) -> bool {
        let active_fac = self.active_faction;
        let u = &mut self.units[unit_idx];
        if !u.alive
            || u.is_vehicle
            || u.faction != active_fac
            || !u.move_queue.is_empty()
            || u.stance == new_stance
        {
            return false;
        }
        let cost = Stance::change_cost(u.stance, new_stance);
        if u.ap < cost {
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            return false;
        }
        let old_stance = u.stance;
        u.ap -= cost;
        u.stance = new_stance;
        let anim_dur = if Stance::is_two_stage_change(old_stance, new_stance) { 0.40 } else { 0.24 };
        u.start_oneshot_anim(
            AnimState::StanceChange {
                from: old_stance,
                to: new_stance,
            },
            anim_dur,
        );
        self.sound_queue.push(SoundEvent::Fx("change_stance".into()));
        self.recompute_visibility();
        true
    }

    pub fn reload_weapon(&mut self, unit_idx: usize) -> bool {
        let active_fac = self.active_faction;
        let u = &mut self.units[unit_idx];
        if !u.alive || u.faction != active_fac || !u.move_queue.is_empty() || u.ap < 3 {
            return false;
        }
        if let Some(slot) = u.weapons.get_mut(u.active_weapon) {
            if slot.ammo > 0 && slot.mag < slot.mag_size {
                slot.mag = slot.mag_size.min(slot.ammo);
                u.ap -= 3;
                self.sound_queue.push(SoundEvent::Fx("change_weapon".into()));
                return true;
            }
        }
        false
    }

    pub fn execute_attack(
        &mut self,
        shooter_idx: usize,
        target_x: f32,
        target_y: f32,
        target_unit: Option<usize>,
        db: &GameDatabase,
        is_overwatch: bool,
    ) -> bool {
        if !self.units[shooter_idx].is_operational() {
            if self.units[shooter_idx].is_vehicle && self.units[shooter_idx].passengers.is_empty() && !is_overwatch {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("Emplacement/vehicle is unmanned! Press [E] with a nearby soldier to crew it.");
            }
            return false;
        }
        let Some(wdef) = self.units[shooter_idx].active_weapon_def(db).cloned() else {
            return false;
        };
        let (chance, cover, ap_cost) = if is_overwatch {
            self.calc_hit_chance_with_extra_ap(shooter_idx, target_x, target_y, target_unit, 0, db)
        } else {
            self.calc_hit_chance(shooter_idx, target_x, target_y, target_unit, db)
        };
        let real_ap = if is_overwatch { wdef.min_ap } else { ap_cost };

        if self.units[shooter_idx].ap < real_ap {
            if !is_overwatch {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            }
            return false;
        }
        if chance <= 0.0 && wdef.category != "radio" {
            if !is_overwatch {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                if wdef.category == "medikit" {
                    self.log("Select a wounded friendly soldier within range to heal!");
                } else {
                    self.log("Target out of range or Line of Sight blocked!");
                }
            }
            return false;
        }
        if wdef.category == "medikit" {
            let heal_idx = target_unit.unwrap_or(shooter_idx);
            let shooter_fac = self.units[shooter_idx].faction;
            let valid = self.units.get(heal_idx).map(|p| {
                p.alive
                    && !p.is_vehicle
                    && p.faction == shooter_fac
                    && (p.hp < p.max_hp || p.bleeding)
            }).unwrap_or(false);
            if !valid {
                if !is_overwatch {
                    self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                    self.log("Target does not need medical treatment!");
                }
                return false;
            }
        }
        let active_w = self.units[shooter_idx].active_weapon;
        if let Some(slot) = self.units[shooter_idx].weapons.get(active_w) {
            if wdef.category != "medikit" && slot.ammo == 0 {
                if !is_overwatch {
                    self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                    self.log("Out of ammo! Switch weapon.");
                }
                return false;
            }
            // Authentic magazine check for magazine-fed weapons (`mag_size > 1`): must press [R] Reload (3 AP)!
            if wdef.category != "medikit" && slot.mag_size > 1 && slot.mag == 0 {
                if !is_overwatch {
                    self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                    self.log("Magazine empty! Press [R] to Reload (3 AP).");
                }
                return false;
            }
        }

        // Column 3 of weaponinfo: maximum rounds this weapon may fire in one turn
        // (sniper rifle / bazooka / grenades / tank guns: 1, rifle 4, SMG 32...).
        let rounds_left = self.units[shooter_idx].rounds_left_this_turn(db);
        if rounds_left == 0 {
            if !is_overwatch {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("This weapon has reached its fire rate limit for this turn.");
            }
            return false;
        }
        self.units[shooter_idx].ap -= real_ap;
        self.units[shooter_idx].aim_extra_ap = 0;
        self.units[shooter_idx].set_facing_toward(target_x, target_y);
        let mut rounds = wdef.burst_rounds.max(1).min(rounds_left);
        if wdef.category != "medikit" && wdef.category != "radio" {
            self.units[shooter_idx].note_rounds_fired(rounds);
        }
        // Authentic PtG: Medkit is reusable (costs 5 AP per heal, never consumes the kit itself!)
        if wdef.category != "medikit" {
            if let Some(slot) = self.units[shooter_idx].weapons.get_mut(active_w) {
                if slot.mag_size > 1 {
                    rounds = rounds.min(slot.mag).max(1);
                }
                let spent = rounds.min(slot.ammo);
                slot.ammo -= spent;
                if slot.mag_size > 1 {
                    slot.mag = slot.mag.saturating_sub(spent);
                } else {
                    slot.mag = slot.ammo.min(1);
                }
            }
        }

        let (sx, sy) = (self.units[shooter_idx].x, self.units[shooter_idx].y);
        let shooter_name = self.units[shooter_idx].name.clone();
        let shooter_fac = self.units[shooter_idx].faction;

        if wdef.category == "medikit" {
            let heal_idx = target_unit.unwrap_or(shooter_idx);
            if self.units[heal_idx].alive
                && !self.units[heal_idx].is_vehicle
                && self.units[heal_idx].faction == shooter_fac
            {
                let healed = (self.units[heal_idx].max_hp - self.units[heal_idx].hp).min(65);
                self.units[heal_idx].hp += healed;
                self.units[heal_idx].bleeding = false;
                self.sound_queue.push(SoundEvent::Fx("medkit".into()));
                let (hx, hy) = (self.units[heal_idx].x, self.units[heal_idx].y);
                self.floating_texts.push(FloatingText {
                    x: hx,
                    y: hy - 18.0,
                    text: format!("+{} HP HEALED", healed),
                    color: [0.3, 1.0, 0.45, 1.0],
                    timer: 1.5,
                });
                self.log(format!(
                    "{} patched up {} (+{} HP).",
                    shooter_name, self.units[heal_idx].name, healed
                ));
                return true;
            }
            return false;
        }

        if wdef.category == "radio" {
            let clamped_x = target_x.clamp(self.level.min_x as f32 + 16.0, self.level.max_x as f32 - 16.0);
            let clamped_y = target_y.clamp(self.level.min_y as f32 + 16.0, self.level.max_y as f32 - 16.0);
            self.sound_queue.push(SoundEvent::Fx("radio_on".into()));
            self.sound_queue.push(SoundEvent::Fx("radio_off1".into()));
            self.sound_queue.push(SoundEvent::Announcer {
                faction: shooter_fac,
                kind: "support".into(),
            });
            // Exact `id_0149` & `data/database.txt`: Air Strike arrives at the BEGINNING OF THE NEXT TURN
            // (STRIKE_AMOUNT 3, STRIKE_DELAY 30 ticks = 1.0s, STRIKE_LOCATION_RAND 45)!
            self.pending_artillery.push(PendingArtillery {
                x: clamped_x,
                y: clamped_y,
                faction: shooter_fac,
                caller_id: shooter_idx,
                shells_left: 3,
                turns_until_impact: 1,
                timer: 0.45,
            });
            self.show_banner("AIR STRIKE ORDERED — ARRIVES NEXT TURN!", 2.0);
            self.log(format!(
                "{} called an air strike (arrives next turn)!",
                shooter_name
            ));
            return true;
        }

        // Alert nearby enemy garrisons to gunfire/explosions (authentic PtG sector activation!)
        let enemy_fac = shooter_fac.enemy();
        let sound_r = if wdef.blast_radius > 0.0 { 420.0 } else { 320.0 };
        self.alert_nearby_ai(sx, sy, sound_r, enemy_fac, false);
        self.alert_nearby_ai(target_x, target_y, sound_r, enemy_fac, true);

        let is_throw = wdef.category == "grenade" || wdef.category == "heavygrenade";
        let is_flame = wdef.category == "flamethrower";
        if is_throw {
            self.units[shooter_idx].start_oneshot_anim(AnimState::Throw, 0.56);
        } else {
            let shoot_dur = if rounds >= 4 || is_flame { 0.52 } else { 0.38 };
            self.units[shooter_idx].start_oneshot_anim(AnimState::Shoot, shoot_dur);
        }
        self.sound_queue.push(SoundEvent::Weapon(wdef.category.clone()));

        if is_overwatch {
            self.show_banner(format!("OVERWATCH! {} OPENS FIRE!", shooter_name), 1.4);
        }

        // Direction vector from shooter to target for muzzle flash & particles
        let dir_dx = target_x - sx;
        let dir_dy = target_y - sy;
        let dir_len = (dir_dx * dir_dx + dir_dy * dir_dy).sqrt().max(1.0);
        let ndx = dir_dx / dir_len;
        let ndy = dir_dy / dir_len;
        let muzzle_dist = if self.units[shooter_idx].is_vehicle { 22.0 } else { 11.0 };
        let mx = sx + ndx * muzzle_dist;
        let my = sy + ndy * muzzle_dist;

        if !is_throw {
            let flash_sz = if self.units[shooter_idx].is_vehicle || wdef.category == "rocketlauncherheavy" {
                14.0
            } else if is_flame {
                11.0
            } else {
                6.5
            };
            self.muzzle_flashes.push(MuzzleFlash {
                x: mx,
                y: my,
                dx: ndx,
                dy: ndy,
                timer: if is_flame { 0.36 } else if rounds >= 4 { 0.24 } else { 0.14 },
                max_time: if is_flame { 0.36 } else if rounds >= 4 { 0.24 } else { 0.14 },
                size: flash_sz,
                is_flame,
            });
            // Gunsmoke puff from muzzle
            for _ in 0..2 {
                let jitter_x = (self.rand_f32() - 0.5) * 14.0;
                let jitter_y = (self.rand_f32() - 0.5) * 14.0;
                let vz = 12.0 + self.rand_f32() * 10.0;
                let sz = 7.0 + self.rand_f32() * 5.0;
                self.particles.push(Particle {
                    x: mx,
                    y: my,
                    z: 10.0,
                    vx: ndx * 26.0 + jitter_x,
                    vy: ndy * 26.0 + jitter_y,
                    vz,
                    gravity: -4.0,
                    size: sz,
                    color: [0.88, 0.86, 0.80, 0.55],
                    timer: 0.45,
                    max_time: 0.45,
                    use_smoke_sprite: true,
                });
            }
            // Ejected brass casings (infantry small arms only), flicked out to the shooter's right.
            let ejects_brass = !is_flame
                && !self.units[shooter_idx].is_vehicle
                && !wdef.category.contains("rocket");
            if ejects_brass {
                let (sx, sy) = (self.units[shooter_idx].x, self.units[shooter_idx].y);
                for k in 0..rounds.clamp(1, 3) {
                    let side = 22.0 + self.rand_f32() * 18.0;
                    let back = 6.0 + self.rand_f32() * 8.0;
                    let life = 0.42 + self.rand_f32() * 0.16 + k as f32 * 0.04;
                    let vz = 34.0 + self.rand_f32() * 14.0;
                    self.particles.push(Particle {
                        x: sx + ndx * 3.0,
                        y: sy + ndy * 3.0,
                        z: 13.0,
                        vx: -ndy * side - ndx * back,
                        vy: ndx * side - ndy * back,
                        vz,
                        gravity: 150.0,
                        size: 1.4,
                        color: [0.95, 0.76, 0.32, 1.0],
                        timer: life,
                        max_time: life,
                        use_smoke_sprite: false,
                    });
                }
            }
        }

        // Flamethrower animated fiery jet + authentic cone AoE (`FLAMETHROWER_ANGLE_RADIUS 20` from `database.txt`)!
        if is_flame {
            for i in 0..18 {
                let frac = (i as f32 + 0.5) / 18.0;
                let spd = (dir_len * 2.2).clamp(110.0, 260.0) * (0.65 + frac * 0.55);
                let spread = (self.rand_f32() - 0.5) * 0.28;
                let cos_s = spread.cos();
                let sin_s = spread.sin();
                let fx = ndx * cos_s - ndy * sin_s;
                let fy = ndx * sin_s + ndy * cos_s;
                let life = 0.30 + frac * 0.28;
                let vz = 10.0 + self.rand_f32() * 14.0;
                self.particles.push(Particle {
                    x: mx,
                    y: my,
                    z: 9.0,
                    vx: fx * spd,
                    vy: fy * spd,
                    vz,
                    gravity: 8.0,
                    size: 5.0 + frac * 8.0,
                    color: [1.0, 0.52 + (1.0 - frac) * 0.42, 0.12, 0.92],
                    timer: life,
                    max_time: life,
                    use_smoke_sprite: false,
                });
            }
            let max_r = wdef.max_world_range();
            let half_cone = 22.0f32.to_radians();
            let aim_ang = ndy.atan2(ndx);
            let mut hit_any = false;
            for ti in 0..self.units.len() {
                if ti == shooter_idx || !self.units[ti].alive || self.units[ti].mounted_in.is_some() {
                    continue;
                }
                let (tx, ty) = (self.units[ti].x, self.units[ti].y);
                let d = ((tx - sx).powi(2) + (ty - sy).powi(2)).sqrt();
                if d > max_r {
                    continue;
                }
                let a = (ty - sy).atan2(tx - sx);
                let mut diff = (a - aim_ang).rem_euclid(std::f32::consts::TAU);
                if diff > std::f32::consts::PI {
                    diff = std::f32::consts::TAU - diff;
                }
                if diff <= half_cone && self.has_los(sx, sy, tx, ty) {
                    let falloff = (1.0 - (d / max_r) * 0.45).clamp(0.4, 1.0);
                    let mult = if self.units[ti].is_vehicle {
                        wdef.vehicle_factor
                    } else {
                        0.45
                    };
                    let dmg = (wdef.damage * falloff * mult).max(22.0) as i32;
                    self.damage_unit(ti, dmg, shooter_idx, true);
                    hit_any = true;
                }
            }
            self.damage_props_near(
                target_x,
                target_y,
                42.0,
                (wdef.damage * wdef.vehicle_factor * 1.1) as i32,
            );
            if hit_any {
                self.log(format!("{} torched targets with the Flamethrower!", shooter_name));
            }
            self.reveal_shooter(shooter_idx);
            self.recompute_visibility();
            self.evaluate_triggers(db);
            return true;
        }

        if wdef.blast_radius > 0.0 {
            let is_arc = is_throw || wdef.category.contains("mortar");
            let scatter = (1.0 - chance) * 42.0;
            let ox = (self.rand_f32() - 0.5) * scatter;
            let oy = (self.rand_f32() - 0.5) * scatter;
            let mut ix = target_x + ox;
            let mut iy = target_y + oy;
            // Direct-fire explosives (bazooka/tank/88mm) cannot clip through solid walls via random scatter!
            if !is_arc && !self.has_los(sx, sy, ix, iy) {
                ix = target_x;
                iy = target_y;
            }
            let flight_dist = ((ix - sx).powi(2) + (iy - sy).powi(2)).sqrt();
            let flight_time = if is_arc {
                (0.42 + flight_dist / 360.0).clamp(0.45, 0.88)
            } else {
                (0.18 + flight_dist / 620.0).clamp(0.20, 0.46)
            };

            if !is_throw {
                self.camera_shake = (self.camera_shake + 0.22).min(1.3);
            }

            // Spawn synchronized physical projectile — explosion & damage trigger ON IMPACT!
            self.projectiles.push(PendingProjectile {
                x0: mx,
                y0: my,
                x1: ix,
                y1: iy,
                timer: flight_time,
                max_time: flight_time,
                is_arc,
                blast_radius: wdef.blast_world_radius(),
                damage: wdef.damage,
                vehicle_factor: wdef.vehicle_factor,
                shooter_idx,
                trail_accum: 0.0,
            });
            self.reveal_shooter(shooter_idx);
            self.recompute_visibility();
            return true;
        }

        let mut total_dmg = 0i32;
        let mut hits = 0u32;
        let per_shot_chance = if rounds > 1 {
            (chance * 0.72).clamp(0.08, 0.85)
        } else {
            chance
        };

        for r in 0..rounds {
            let spread = if rounds > 1 { 18.0 } else { 8.0 };
            let ox = (self.rand_f32() - 0.5) * spread;
            let oy = (self.rand_f32() - 0.5) * spread;
            let tx_r = target_x + ox;
            let ty_r = target_y + oy;
            if !is_flame {
                let flight = (dir_len / 900.0).clamp(0.10, 0.24);
                self.tracers.push(TracerEffect {
                    x0: mx,
                    y0: my,
                    x1: tx_r,
                    y1: ty_r,
                    delay: (r as f32) * 0.055,
                    timer: flight,
                    max_time: flight,
                    is_explosive: false,
                    is_arc: false,
                });
            }
            if self.rand_f32() <= per_shot_chance {
                hits += 1;
                let base_d = if rounds > 1 {
                    wdef.damage * 0.28
                } else {
                    wdef.damage * 0.62
                };
                let jitter = 0.82 + self.rand_f32() * 0.36;
                total_dmg += (base_d * jitter) as i32;
            }
        }
        // Subtle dirt/spark puffs at impact zone
        for _ in 0..(rounds.min(4) + 1) {
            let ang = self.rand_f32() * std::f32::consts::TAU;
            let spd = 18.0 + self.rand_f32() * 34.0;
            let px = target_x + (self.rand_f32() - 0.5) * 10.0;
            let py = target_y + (self.rand_f32() - 0.5) * 10.0;
            let vz = 26.0 + self.rand_f32() * 24.0;
            self.particles.push(Particle {
                x: px,
                y: py,
                z: 4.0,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                vz,
                gravity: 110.0,
                size: 2.2,
                color: [0.85, 0.76, 0.54, 0.90],
                timer: 0.38,
                max_time: 0.38,
                use_smoke_sprite: false,
            });
        }

        if let Some(ti) = target_unit {
            if total_dmg > 0 {
                let is_veh = self.units[ti].is_vehicle;
                if is_veh {
                    total_dmg = ((total_dmg as f32) * wdef.vehicle_factor.max(0.04)) as i32;
                    if total_dmg < 4 {
                        self.floating_texts.push(FloatingText {
                            x: target_x,
                            y: target_y - 20.0,
                            text: "ARMOR RICOCHET!".into(),
                            color: [0.85, 0.85, 0.9, 1.0],
                            timer: 1.3,
                        });
                        self.sound_queue.push(SoundEvent::Fx("bullet_metal".into()));
                        self.log(format!(
                            "{} rounds bounced off {}'s armor!",
                            shooter_name, self.units[ti].name
                        ));
                        self.reveal_shooter(shooter_idx);
                        self.recompute_visibility();
                        self.evaluate_triggers(db);
                        return true;
                    }
                } else {
                    // Authentic `weaponinfo_*.txt` col 7 (`soldier_factor`): scales bullet damage against infantry!
                    total_dmg = ((total_dmg as f32) * wdef.soldier_factor.clamp(0.25, 1.8)).max(1.0) as i32;
                }
                self.damage_unit(ti, total_dmg, shooter_idx, rounds >= 4);
                self.log(format!(
                    "{} hit {} ({}x) for {} dmg! [{}]",
                    shooter_name,
                    self.units[ti].name,
                    hits,
                    total_dmg,
                    cover.label()
                ));
            } else {
                if rounds >= 4 && !self.units[ti].is_vehicle {
                    self.units[ti].suppressed = true;
                    self.floating_texts.push(FloatingText {
                        x: target_x,
                        y: target_y - 18.0,
                        text: "PINNED!".into(),
                        color: [1.0, 0.82, 0.25, 1.0],
                        timer: 1.3,
                    });
                } else {
                    self.floating_texts.push(FloatingText {
                        x: target_x,
                        y: target_y - 18.0,
                        text: "MISS".into(),
                        color: [0.85, 0.85, 0.85, 0.95],
                        timer: 1.1,
                    });
                }
                self.sound_queue.push(SoundEvent::Fx("bullet_miss".into()));
            }
        } else {
            if hits > 0 {
                self.damage_props_near(
                    target_x,
                    target_y,
                    26.0,
                    (wdef.damage * wdef.vehicle_factor * (hits as f32).min(3.0) * 0.75) as i32,
                );
            }
            self.sound_queue.push(SoundEvent::Fx("bullet_ground".into()));
        }

        self.reveal_shooter(shooter_idx);
        self.recompute_visibility();
        self.evaluate_triggers(db);
        true
    }

    /// Gunfire / explosions reveal the shooter (muzzle flash) until its own faction's next turn starts.
    /// A crewed vehicle's crew rides inside, so revealing the vehicle itself is enough.
    fn reveal_shooter(&mut self, shooter_idx: usize) {
        if let Some(u) = self.units.get_mut(shooter_idx) {
            u.revealed_by_fire = true;
            u.spotted = true;
        }
    }

    /// Leaves blood on the ground at a wounded/killed soldier's position.
    fn add_blood(&mut self, x: f32, y: f32, size: f32, is_pool: bool) {
        let seed = (self.rand_f32() * 1.0e6) as u32;
        let jx = (self.rand_f32() - 0.5) * 6.0;
        let jy = (self.rand_f32() - 0.5) * 6.0;
        if self.blood_decals.len() >= MAX_BLOOD_DECALS {
            // Drop the oldest small splat first; pools under corpses are kept as long as possible.
            let idx = self.blood_decals.iter().position(|d| !d.is_pool).unwrap_or(0);
            self.blood_decals.remove(idx);
        }
        self.blood_decals.push(BloodDecal {
            x: x + jx,
            y: y + jy,
            size,
            seed,
            age: 0.0,
            is_pool,
        });
    }

    /// Marks a just-killed unit's corpse as seen by the factions that witnessed the death.
    fn mark_corpse_seen_at_death(&mut self, idx: usize) {
        let viewer = self.view_faction();
        let u = &mut self.units[idx];
        u.corpse_seen[u.faction.idx()] = true;
        if u.spotted || u.faction == viewer {
            u.corpse_seen[viewer.idx()] = true;
        }
    }

    pub fn apply_explosion(
        &mut self,
        x: f32,
        y: f32,
        radius: f32,
        max_damage: f32,
        vehicle_factor: f32,
        attacker_idx: usize,
    ) {
        self.explosions.push(ExplosionEffect {
            x,
            y,
            max_radius: radius.clamp(24.0, 95.0),
            timer: 0.75,
            max_time: 0.75,
        });
        self.camera_shake = (self.camera_shake + (radius / 55.0).clamp(0.35, 1.0)).min(1.4);

        // Incandescent sparks & flying dirt/debris with gravity
        for _ in 0..18 {
            let ang = self.rand_f32() * std::f32::consts::TAU;
            let spd = 28.0 + self.rand_f32() * (radius * 1.45).clamp(45.0, 125.0);
            let is_spark = self.rand_f32() < 0.58;
            let life = 0.40 + self.rand_f32() * 0.45;
            let px = x + (self.rand_f32() - 0.5) * 10.0;
            let py = y + (self.rand_f32() - 0.5) * 10.0;
            let pz = 5.0 + self.rand_f32() * 8.0;
            let vz = 48.0 + self.rand_f32() * 75.0;
            let sz = if is_spark { 2.6 + self.rand_f32() * 2.2 } else { 3.0 + self.rand_f32() * 2.5 };
            let col = if is_spark {
                [1.0, 0.72 + self.rand_f32() * 0.25, 0.18, 1.0]
            } else {
                [0.32, 0.28, 0.22, 0.95]
            };
            self.particles.push(Particle {
                x: px,
                y: py,
                z: pz,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                vz,
                gravity: 165.0,
                size: sz,
                color: col,
                timer: life,
                max_time: life,
                use_smoke_sprite: false,
            });
        }
        // Rising authentic Smoke.tc plumes
        for _ in 0..7 {
            let ang = self.rand_f32() * std::f32::consts::TAU;
            let spd = 8.0 + self.rand_f32() * 26.0;
            let life = 0.85 + self.rand_f32() * 0.65;
            let px = x + (self.rand_f32() - 0.5) * radius * 0.35;
            let py = y + (self.rand_f32() - 0.5) * radius * 0.35;
            let pz = 4.0 + self.rand_f32() * 8.0;
            let vz = 20.0 + self.rand_f32() * 24.0;
            self.particles.push(Particle {
                x: px,
                y: py,
                z: pz,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                vz,
                gravity: -6.0,
                size: (radius * 0.58).clamp(18.0, 40.0),
                color: [0.85, 0.80, 0.74, 0.88],
                timer: life,
                max_time: life,
                use_smoke_sprite: true,
            });
        }
        // Exact existing crater textures in data.pak: dist-crater-1, 3, 4, 5, 6 (2 does not exist!)
        const CRATER_IDS: [usize; 5] = [1, 3, 4, 5, 6];
        let tex_idx = CRATER_IDS[self.craters.len() % CRATER_IDS.len()];
        self.craters.push(Crater {
            x,
            y,
            radius: (radius * 0.45).clamp(14.0, 36.0),
            tex_idx,
        });
        // Only massive blasts (artillery / big explosions >= 55px) leave a brief 1-turn LOS-obscuring smoke cloud;
        // regular hand grenades & bazookas emit rising Smoke.tc particles without creating fake 2-turn LOS walls!
        if radius >= 55.0 {
            self.smokes.push(SmokeCloud {
                x,
                y,
                radius: (radius * 0.45).clamp(18.0, 36.0),
                turns_left: 2, // 2 half-turns = 1 full round regardless of which faction fired
            });
        }
        // Authentic `samples.dat` blast differentiation: demolition/tank (`exp_charges`), heavy ground (`exp_ground`), grenade (`exp_grenade`)!
        let exp_fx = if radius >= 55.0 {
            "exp_charges"
        } else if radius >= 42.0 {
            "exp_ground"
        } else {
            "exp_grenade"
        };
        self.sound_queue.push(SoundEvent::Fx(exp_fx.into()));

        for i in 0..self.units.len() {
            // Armored vehicles protect mounted crew until the vehicle itself is destroyed (never bypass hull armor!)
            if !self.units[i].alive || self.units[i].mounted_in.is_some() {
                continue;
            }
            let d = ((self.units[i].x - x).powi(2) + (self.units[i].y - y).powi(2)).sqrt();
            if d <= radius {
                let falloff = 1.0 - (d / radius) * 0.72;
                let mult = if self.units[i].is_vehicle {
                    vehicle_factor.max(0.15)
                } else {
                    0.55
                };
                let dmg = (max_damage * falloff * mult).max(18.0) as i32;
                self.damage_unit(i, dmg, attacker_idx, true);
            }
        }
        // Authentic `weaponinfo_*.txt` column 8 (`damage for buildings and vehicles factor`):
        // AT grenades & Bazookas (`1.0`) / Tank guns (`1.2`) demolish structures; hand grenades (`0.45`) do lighter building damage!
        self.damage_props_near(
            x,
            y,
            radius * 1.15,
            (max_damage * vehicle_factor.max(0.25) * 1.45) as i32,
        );
    }

    fn damage_props_near(&mut self, x: f32, y: f32, radius: f32, dmg: i32) {
        if dmg <= 0 {
            return;
        }
        let mut destroyed_any = false;
        for p in &mut self.props {
            if p.destroyed {
                continue;
            }
            let d = ((p.x - x).powi(2) + (p.y - y).powi(2)).sqrt();
            if d > radius + p.radius + 16.0 {
                continue;
            }
            let hit = if !p.cover_polys.is_empty() {
                p.cover_polys
                    .iter()
                    .any(|(poly, _, _)| poly.len() >= 2 && point_to_poly_dist(x, y, poly) <= radius)
            } else {
                d <= radius + p.radius * 0.5
            };
            if hit {
                p.hp -= dmg;
                if p.hp <= 0 {
                    p.hp = 0;
                    p.destroyed = true;
                    p.blocks_move = false;
                    p.blocks_los = false;
                    self.destroyed_obj_ids.insert(p.instance_id);
                    destroyed_any = true;
                }
            }
        }
        if destroyed_any {
            self.nav_version = self.nav_version.wrapping_add(1);
        }
    }

    fn damage_unit(&mut self, target_idx: usize, dmg: i32, attacker_idx: usize, suppress: bool) {
        // Crew riding inside a vehicle share its position but are protected by it: blasts and bullets
        // hit the vehicle (which takes its crew with it when destroyed), never the soldiers inside.
        if self.units[target_idx].mounted_in.is_some() || !self.units[target_idx].alive {
            return;
        }
        let u = &mut self.units[target_idx];
        if dmg > 0 {
            u.wounded_in_battle = true;
        }
        u.hp = (u.hp - dmg).max(0);
        let (ux, uy, vdir, is_veh) = (u.x, u.y, u.voice_dir.clone(), u.is_vehicle);
        if suppress && !is_veh {
            u.suppressed = true;
        }
        if !is_veh && dmg >= 35 && u.hp > 0 {
            u.bleeding = true;
        }
        if u.hp <= 0 {
            u.alive = false;
            u.move_queue.clear();
            u.start_oneshot_anim(AnimState::Dead, 0.72);
            let was_spotted = u.spotted;
            let dead_passengers = if is_veh {
                std::mem::take(&mut u.passengers)
            } else {
                Vec::new()
            };
            if is_veh {
                self.sound_queue.push(SoundEvent::Fx("exp_metal".into()));
            } else {
                self.sound_queue.push(SoundEvent::Voice {
                    dir: vdir,
                    kind: "death".into(),
                });
                let pool = 6.5 + self.rand_f32() * 2.5;
                self.add_blood(ux, uy + 2.0, pool, true);
            }
            // Authentic PtG: when a vehicle/gun is destroyed, its crew inside is eliminated too!
            // (Also satisfies SP3 `groupmembers(6)=0 & groupmembers(7)=0` when destroying the German tank & armoured car!)
            self.mark_corpse_seen_at_death(target_idx);
            for pi in dead_passengers {
                if pi < self.units.len() {
                    self.units[pi].alive = false;
                    self.units[pi].hp = 0;
                    self.units[pi].mounted_in = None;
                    self.units[pi].move_queue.clear();
                    self.units[pi].start_oneshot_anim(AnimState::Dead, 0.72);
                    // Crew bodies appear exactly where the destroyed vehicle was (seen if the wreck was seen).
                    self.units[pi].spotted = was_spotted;
                    self.mark_corpse_seen_at_death(pi);
                }
            }
            self.nav_version = self.nav_version.wrapping_add(1);
            self.floating_texts.push(FloatingText {
                x: ux,
                y: uy - 22.0,
                text: format!("-{} KIA!", dmg),
                color: [1.0, 0.22, 0.2, 1.0],
                timer: 1.8,
            });
            if attacker_idx < self.units.len()
                && self.units[attacker_idx].faction != self.units[target_idx].faction
            {
                let crew_idx = if self.units[attacker_idx].is_vehicle {
                    self.units[attacker_idx].passengers.first().copied()
                } else {
                    None
                };
                // `SKILLADD_SOLDIER_KILL 2` / `SKILLADD_DEVICE_DESTROY 6`: the skill of the weapon
                // class that scored the kill improves (vehicle crews train their Heavy skill).
                let skill_add = if is_veh { self.skill_add.1 } else { self.skill_add.0 };
                let kill_skill = self.units[attacker_idx]
                    .active_weapon_slot()
                    .and_then(|w| SkillKind::for_category(&w.category));
                if !self.units[attacker_idx].is_vehicle {
                    if let Some(k) = kill_skill {
                        self.units[attacker_idx].skills.add(k, skill_add);
                    }
                }
                if let Some(ci) = crew_idx {
                    if ci < self.units.len() {
                        self.units[ci].skills.add(SkillKind::Heavy, skill_add);
                    }
                }
                if is_veh {
                    self.units[attacker_idx].devices_destroyed += 1;
                    self.units[attacker_idx].xp_earned += 180;
                    if let Some(ci) = crew_idx {
                        if ci < self.units.len() {
                            self.units[ci].devices_destroyed += 1;
                            self.units[ci].xp_earned += 180;
                        }
                    }
                } else {
                    self.units[attacker_idx].kills += 1;
                    self.units[attacker_idx].xp_earned += 75;
                    if let Some(ci) = crew_idx {
                        if ci < self.units.len() {
                            self.units[ci].kills += 1;
                            self.units[ci].xp_earned += 75;
                        }
                    }
                }
            }
        } else {
            u.start_oneshot_anim(AnimState::Hit, 0.34);
            if is_veh {
                self.sound_queue.push(SoundEvent::Fx("bullet_metal".into()));
            } else {
                self.sound_queue.push(SoundEvent::Fx("bullet_flesh".into()));
                self.sound_queue.push(SoundEvent::Voice {
                    dir: vdir,
                    kind: "wounded".into(),
                });
                if dmg > 0 {
                    let sz = (2.5 + dmg as f32 * 0.04).min(4.5);
                    self.add_blood(ux, uy, sz, false);
                }
            }
            self.floating_texts.push(FloatingText {
                x: ux,
                y: uy - 20.0,
                text: format!("-{}", dmg),
                color: [1.0, 0.45, 0.25, 1.0],
                timer: 1.4,
            });
            if attacker_idx < self.units.len()
                && self.units[attacker_idx].faction != self.units[target_idx].faction
            {
                self.units[attacker_idx].xp_earned += 20;
                if self.units[attacker_idx].is_vehicle {
                    if let Some(ci) = self.units[attacker_idx].passengers.first().copied() {
                        if ci < self.units.len() {
                            self.units[ci].xp_earned += 20;
                        }
                    }
                }
            }
        }
        // Impact particles (sparks on armor / crimson mist on infantry)
        for _ in 0..6 {
            let ang = self.rand_f32() * std::f32::consts::TAU;
            let spd = 16.0 + self.rand_f32() * 32.0;
            let vz = 18.0 + self.rand_f32() * 22.0;
            self.particles.push(Particle {
                x: ux,
                y: uy,
                z: 10.0,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                vz,
                gravity: 115.0,
                size: if is_veh { 2.6 } else { 2.1 },
                color: if is_veh {
                    [1.0, 0.85, 0.30, 0.95]
                } else {
                    [0.72, 0.12, 0.10, 0.88]
                },
                timer: 0.34,
                max_time: 0.34,
                use_smoke_sprite: false,
            });
        }
        // Being damaged immediately alerts this unit and nearby comrades into active combat!
        let dmg_fac = self.units[target_idx].faction;
        if self.units[target_idx].alive {
            self.units[target_idx].ai_state = AiState::Attack;
        }
        self.alert_nearby_ai(ux, uy, 240.0, dmg_fac, true);
    }

    /// Authentic `Look_at-9` / `Turn_to-9` command: turns soldier or vehicle turret to watch a direction (1 AP).
    pub fn order_look_at(&mut self, unit_idx: usize, tx: f32, ty: f32) -> bool {
        let active_fac = self.active_faction;
        let u = &mut self.units[unit_idx];
        if !u.is_operational() || u.faction != active_fac || !u.move_queue.is_empty() || u.ap < 1 {
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            return false;
        }
        u.ap -= 1;
        u.set_facing_toward(tx, ty);
        self.sound_queue.push(SoundEvent::Fx("menu_move".into()));
        self.recompute_visibility();
        true
    }

    /// Mounts a specific clicked vehicle/emplacement `target_veh` if within 72px, or walks up next to it!
    pub fn mount_specific_or_approach(&mut self, unit_idx: usize, target_veh: usize) -> Option<usize> {
        if unit_idx >= self.units.len() || target_veh >= self.units.len() {
            return None;
        }
        let u = &self.units[unit_idx];
        let v = &self.units[target_veh];
        if !u.is_operational()
            || u.is_vehicle
            || u.faction != self.active_faction
            || !u.move_queue.is_empty()
            || !v.alive
            || !v.is_vehicle
        {
            return None;
        }
        if (!v.passengers.is_empty() && v.faction != u.faction)
            || v.passengers.len() >= v.vehicle_capacity
        {
            return None;
        }
        let dist = ((v.x - u.x).powi(2) + (v.y - u.y).powi(2)).sqrt();
        if dist <= 72.0 && self.has_los(u.x, u.y, v.x, v.y) && self.is_nav_line_clear(u.x, u.y, v.x, v.y) {
            if u.ap < 3 {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("Need 3 AP to mount vehicle/emplacement.");
                return None;
            }
            let fac = u.faction;
            let is_ai = u.is_ai_controlled;
            let sname = u.name.clone();
            let vname = v.name.clone();
            let (vx, vy) = (v.x, v.y);
            self.units[unit_idx].ap -= 3;
            self.cap_vehicle_ap_on_mount(unit_idx, target_veh);
            self.units[unit_idx].move_queue.clear();
            self.units[unit_idx].mounted_in = Some(target_veh);
            self.units[unit_idx].x = vx;
            self.units[unit_idx].y = vy;
            self.units[target_veh].faction = fac;
            self.units[target_veh].is_ai_controlled = is_ai;
            self.units[target_veh].passengers.push(unit_idx);
            self.nav_version = self.nav_version.wrapping_add(1);
            self.sound_queue.push(SoundEvent::Fx("change_stance".into()));
            self.log(format!("{} mounted {}.", sname, vname));
            self.recompute_visibility();
            return Some(target_veh);
        }
        // Too far to mount immediately -> walk to the closest adjacent walkable spot beside `target_veh`!
        let (vx, vy) = (v.x, v.y);
        let (ux, uy) = (u.x, u.y);
        let mut best_spot: Option<(f32, f32, f32)> = None;
        for deg in (0..360).step_by(30) {
            let rad = (deg as f32).to_radians();
            let cx = vx + rad.cos() * 38.0;
            let cy = vy + rad.sin() * 38.0;
            if self.is_point_blocked(cx, cy, Some(unit_idx)) {
                continue;
            }
            let d = ((cx - ux).powi(2) + (cy - uy).powi(2)).sqrt();
            if best_spot.map(|b| d < b.2).unwrap_or(true) {
                best_spot = Some((cx, cy, d));
            }
        }
        if let Some((tx, ty, _)) = best_spot {
            self.order_move(unit_idx, tx, ty);
        }
        None
    }

    /// Crewing an EMPTY vehicle can't create free AP: the vehicle's pool is capped to the crewman's
    /// remaining AP (scaled to the vehicle's AP size). Boarding an already-crewed vehicle doesn't change it.
    fn cap_vehicle_ap_on_mount(&mut self, soldier_idx: usize, veh_idx: usize) {
        if !self.units[veh_idx].passengers.is_empty() {
            return;
        }
        let (s_ap, s_max) = (self.units[soldier_idx].ap, self.units[soldier_idx].max_ap);
        let v = &mut self.units[veh_idx];
        v.ap = v.ap.min(scale_ap(s_ap, s_max, v.max_ap));
    }

    /// Authentic `Mount` / `Exit` vehicle command (`CAPASITY_*` from `data/database.txt`, 3 AP).
    /// Returns `Some(new_selected_unit_idx)` if mount or dismount succeeded.
    pub fn mount_or_dismount(&mut self, unit_idx: usize) -> Option<usize> {
        let is_veh = self.units.get(unit_idx).map(|u| u.is_vehicle).unwrap_or(false);
        let req_ap = if is_veh { 2 } else { 3 };
        if unit_idx >= self.units.len()
            || !self.units[unit_idx].alive
            // A soldier already riding can't mount again (only the vehicle dismounts its crew).
            || (!is_veh && self.units[unit_idx].mounted_in.is_some())
            || self.units[unit_idx].faction != self.active_faction
            || !self.units[unit_idx].move_queue.is_empty()
            || self.units[unit_idx].ap < req_ap
        {
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            return None;
        }
        let fac = self.units[unit_idx].faction;
        let (ux, uy) = (self.units[unit_idx].x, self.units[unit_idx].y);

        if is_veh {
            // Dismount last passenger onto a guaranteed walkable tile without crossing walls/rivers or stacking on the vehicle!
            let Some(&pass_idx) = self.units[unit_idx].passengers.last() else {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("No crew aboard to dismount.");
                return None;
            };
            let mut exit_pos: Option<(f32, f32)> = None;
            'ring_search: for radius in [26.0f32, 34.0, 42.0, 52.0] {
                for deg in (0..360).step_by(20) {
                    let rad = (deg as f32).to_radians();
                    let cx = ux + rad.cos() * radius;
                    let cy = uy + rad.sin() * radius;
                    if !self.is_point_blocked(cx, cy, Some(pass_idx))
                        && self.has_los(ux, uy, cx, cy)
                    {
                        // Verify midpoint isn't across a river/cliff/solid wall
                        let mid_ok = self
                            .world_to_nav((ux + cx) * 0.5, (uy + cy) * 0.5)
                            .map(|(gx, gy)| self.is_nav_cell_walkable(gx, gy))
                            .unwrap_or(false);
                        if mid_ok {
                            exit_pos = Some((cx, cy));
                            break 'ring_search;
                        }
                    }
                }
            }
            let Some(exit_pos) = exit_pos else {
                self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
                self.log("No clear exit around vehicle — move before dismounting!");
                return None;
            };
            self.units[unit_idx].passengers.pop();
            self.units[unit_idx].ap -= 2;
            let (veh_ap, veh_max) = (self.units[unit_idx].ap, self.units[unit_idx].max_ap);
            let vf = self.view_faction();
            let p = &mut self.units[pass_idx];
            // The ride used up time: the passenger can't step out with more AP than the vehicle had left.
            p.ap = p.ap.min(scale_ap(veh_ap, veh_max, p.max_ap));
            p.mounted_in = None;
            p.x = exit_pos.0;
            p.y = exit_pos.1;
            p.spotted = p.faction == vf;
            let pname = p.name.clone();
            self.sound_queue.push(SoundEvent::Fx("change_stance".into()));
            self.log(format!("{} dismounted from vehicle.", pname));
            self.nav_version = self.nav_version.wrapping_add(1);
            self.recompute_visibility();
            Some(pass_idx)
        } else {
            // Find nearest friendly OR EMPTY vehicle/emplacement within 72px with free capacity!
            // (Authentic PtG `id_0151`: allows capturing empty enemy MG42s, mortars, 88mm guns, jeeps & tanks!)
            let mut best_v = None;
            let mut best_d = 72.0f32;
            for (vi, v) in self.units.iter().enumerate() {
                if !v.alive
                    || !v.is_vehicle
                    || (!v.passengers.is_empty() && v.faction != fac)
                    || v.passengers.len() >= v.vehicle_capacity
                {
                    continue;
                }
                let d = ((v.x - ux).powi(2) + (v.y - uy).powi(2)).sqrt();
                if d < best_d && self.has_los(ux, uy, v.x, v.y) && self.is_nav_line_clear(ux, uy, v.x, v.y) {
                    best_d = d;
                    best_v = Some(vi);
                }
            }
            if let Some(vi) = best_v {
                let is_ai = self.units[unit_idx].is_ai_controlled;
                self.units[unit_idx].ap -= 3;
                self.cap_vehicle_ap_on_mount(unit_idx, vi);
                self.units[unit_idx].move_queue.clear();
                self.units[unit_idx].mounted_in = Some(vi);
                self.units[unit_idx].x = self.units[vi].x;
                self.units[unit_idx].y = self.units[vi].y;
                self.units[vi].faction = fac;
                self.units[vi].is_ai_controlled = is_ai;
                self.units[vi].passengers.push(unit_idx);
                let sname = self.units[unit_idx].name.clone();
                let vname = self.units[vi].name.clone();
                self.nav_version = self.nav_version.wrapping_add(1);
                self.sound_queue.push(SoundEvent::Fx("change_stance".into()));
                self.log(format!("{} mounted {}.", sname, vname));
                self.recompute_visibility();
                return Some(vi);
            }
            self.sound_queue.push(SoundEvent::Fx("invalid_action".into()));
            self.log("Move closer to an empty or allied vehicle/gun to mount.");
            None
        }
    }

    fn check_overwatch(&mut self, mover_idx: usize, db: &GameDatabase) -> bool {
        let mover_fac = self.units[mover_idx].faction;
        let (mx, my) = (self.units[mover_idx].x, self.units[mover_idx].y);
        let candidates: Vec<usize> = (0..self.units.len())
            .filter(|&i| {
                let u = &self.units[i];
                u.is_operational()
                    && u.faction != mover_fac
                    && u.overwatch_shots_left > 0
                    && u.can_overwatch(db)
                    // Authentic directional Interrupt cone & stance range from `data/database.txt`!
                    && u.is_in_overwatch_cone(mx, my)
            })
            .collect();

        let mut halted = false;
        for wi in candidates {
            if !self.units[mover_idx].alive {
                halted = true;
                break;
            }
            // Re-validate watcher state in case an earlier Overwatch explosion killed/spent them!
            if !self.units[wi].is_operational()
                || self.units[wi].overwatch_shots_left == 0
                || !self.units[wi].can_overwatch(db)
            {
                continue;
            }
            let (wx, wy, wfac) = (self.units[wi].x, self.units[wi].y, self.units[wi].faction);
            // Overwatch always requires direct Line of Sight!
            if !self.has_los(wx, wy, mx, my) {
                continue;
            }
            // Prevent explosive & flamethrower Overwatch friendly fire!
            let (blast_r, wcat, max_r) = self.units[wi]
                .active_weapon_def(db)
                .map(|w| (w.blast_world_radius(), w.category.clone(), w.max_world_range()))
                .unwrap_or((0.0, String::new(), 360.0));
            if blast_r > 0.0 {
                let safe_r = blast_r + 24.0;
                let hits_ally = self.units.iter().any(|ally| {
                    ally.alive
                        && ally.mounted_in.is_none()
                        && ally.faction == wfac
                        && ((ally.x - mx).powi(2) + (ally.y - my).powi(2)).sqrt() < safe_r
                });
                if hits_ally {
                    continue;
                }
            }
            if wcat == "flamethrower" {
                let aim_ang = (my - wy).atan2(mx - wx);
                let half_cone = 24.0f32.to_radians();
                let torches_ally = self.units.iter().enumerate().any(|(ai, ally)| {
                    if ai == wi || !ally.alive || ally.mounted_in.is_some() || ally.faction != wfac {
                        return false;
                    }
                    let ad = ((ally.x - wx).powi(2) + (ally.y - wy).powi(2)).sqrt();
                    if ad > max_r + 8.0 {
                        return false;
                    }
                    let aa = (ally.y - wy).atan2(ally.x - wx);
                    let mut diff = (aa - aim_ang).rem_euclid(std::f32::consts::TAU);
                    if diff > std::f32::consts::PI {
                        diff = std::f32::consts::TAU - diff;
                    }
                    diff <= half_cone && self.has_los(wx, wy, ally.x, ally.y)
                });
                if torches_ally {
                    continue;
                }
            }
            let (chance, _, _) =
                self.calc_hit_chance_with_extra_ap(wi, mx, my, Some(mover_idx), 0, db);
            if chance >= 0.24 {
                self.units[wi].overwatch_shots_left -= 1;
                let fired = self.execute_attack(wi, mx, my, Some(mover_idx), db, true);
                if !self.units[mover_idx].alive
                    || self.units[mover_idx].suppressed
                    || (fired && blast_r > 0.0)
                {
                    self.units[mover_idx].move_queue.clear();
                    if self.units[mover_idx].alive {
                        self.units[mover_idx].anim_state = AnimState::Idle;
                    }
                    halted = true;
                    break;
                }
            }
        }
        halted
    }

    pub fn update(&mut self, dt: f32, db: &GameDatabase) {
        self.auto_select_after_death(dt, db);
        if self.banner_timer > 0.0 {
            self.banner_timer = (self.banner_timer - dt).max(0.0);
        }
        if let Some((_, _, ref mut t)) = self.bootcamp_tip {
            *t -= dt;
            if *t <= 0.0 {
                self.bootcamp_tip = None;
            }
        }
        if self.camera_shake > 0.0 {
            self.camera_shake = (self.camera_shake - dt * 2.4).max(0.0);
        }
        for d in &mut self.blood_decals {
            if d.age < 10.0 {
                d.age += dt;
            }
        }

        // Staggered bullet tracers
        for tr in &mut self.tracers {
            if tr.delay > 0.0 {
                tr.delay = (tr.delay - dt).max(0.0);
            } else {
                tr.timer -= dt;
            }
        }
        self.tracers.retain(|t| t.timer > 0.0);

        for mf in &mut self.muzzle_flashes {
            mf.timer -= dt;
        }
        self.muzzle_flashes.retain(|m| m.timer > 0.0);

        // Synchronized physical projectiles (grenades, rockets, mortar & tank shells)
        let mut detonations = Vec::new();
        let mut trail_puffs = Vec::new();
        for proj in &mut self.projectiles {
            proj.timer -= dt;
            proj.trail_accum += dt;
            if !proj.is_arc && proj.trail_accum >= 0.025 {
                proj.trail_accum = 0.0;
                let p = 1.0 - (proj.timer / proj.max_time).clamp(0.0, 1.0);
                let px = proj.x0 + (proj.x1 - proj.x0) * p;
                let py = proj.y0 + (proj.y1 - proj.y0) * p;
                trail_puffs.push((px, py));
            }
            if proj.timer <= 0.0 {
                detonations.push((
                    proj.x1,
                    proj.y1,
                    proj.blast_radius,
                    proj.damage,
                    proj.vehicle_factor,
                    proj.shooter_idx,
                ));
            }
        }
        self.projectiles.retain(|p| p.timer > 0.0);
        for (px, py) in trail_puffs {
            let vx = (self.rand_f32() - 0.5) * 10.0;
            let vy = (self.rand_f32() - 0.5) * 10.0;
            self.particles.push(Particle {
                x: px,
                y: py,
                z: 8.0,
                vx,
                vy,
                vz: 8.0,
                gravity: -4.0,
                size: 10.0,
                color: [0.85, 0.84, 0.80, 0.72],
                timer: 0.42,
                max_time: 0.42,
                use_smoke_sprite: true,
            });
        }
        for (ix, iy, br, dmg, vf, shooter) in detonations {
            self.apply_explosion(ix, iy, br, dmg, vf, shooter);
            self.recompute_visibility();
            self.evaluate_triggers(db);
        }

        // Particles physics
        for pt in &mut self.particles {
            pt.timer -= dt;
            pt.x += pt.vx * dt;
            pt.y += pt.vy * dt;
            pt.vz -= pt.gravity * dt;
            pt.z = (pt.z + pt.vz * dt).max(0.0);
            if pt.z <= 0.01 && pt.gravity > 0.0 {
                pt.vx *= 0.55;
                pt.vy *= 0.55;
                pt.vz = 0.0;
            }
        }
        self.particles.retain(|p| p.timer > 0.0);

        for ex in &mut self.explosions {
            ex.timer -= dt;
        }
        self.explosions.retain(|e| e.timer > 0.0);

        for ft in &mut self.floating_texts {
            ft.y -= 18.0 * dt;
            ft.timer -= dt;
        }
        self.floating_texts.retain(|f| f.timer > 0.0);

        let mut blasts = Vec::new();
        for art in &mut self.pending_artillery {
            if art.turns_until_impact > 0 {
                continue;
            }
            art.timer -= dt;
            if art.timer <= 0.0 && art.shells_left > 0 {
                art.shells_left -= 1;
                // Exact STRIKE_DELAY 30 ticks = 1.0 second
                art.timer = 1.0;
                blasts.push((art.x, art.y, art.caller_id));
            }
        }
        self.pending_artillery.retain(|a| a.shells_left > 0);
        for (bx, by, caller) in blasts {
            // STRIKE_LOCATION_RAND 45 (±45), STRIKE_OVERALL_DAMAGE 300, STRIKE_DAMAGE_RANGE 45: database.txt
            // distances are world units used as-is (like the 150/220/280 interrupt and 450 sight ranges).
            let ox = (self.rand_f32() - 0.5) * 90.0;
            let oy = (self.rand_f32() - 0.5) * 90.0;
            self.apply_explosion(bx + ox, by + oy, 45.0, 300.0, 1.0, caller);
            self.recompute_visibility();
            self.evaluate_triggers(db);
        }

        let mut moved_any = false;
        let mut overwatch_check_idxs: Vec<usize> = Vec::new();
        let mut dust_spawns = Vec::new();
        for i in 0..self.units.len() {
            // Advance continuous forward clock EVEN for dying units so all 9 frames of `die1..8` play cleanly!
            self.units[i].anim_elapsed += dt;
            if !self.units[i].alive {
                continue;
            }
            self.units[i].step_smooth_rotation(dt);

            if self.units[i].anim_timer > 0.0 {
                self.units[i].anim_timer -= dt;
                if self.units[i].anim_timer <= 0.0 && self.units[i].move_queue.is_empty() {
                    self.units[i].anim_state = AnimState::Idle;
                    self.units[i].anim_elapsed = 0.0;
                }
            }
            if !self.units[i].move_queue.is_empty() {
                self.units[i].anim_state = AnimState::Move;
                let speed = if self.units[i].is_vehicle {
                    95.0
                } else {
                    match self.units[i].stance {
                        Stance::Stand => 88.0,
                        Stance::Crouch => 58.0,
                        Stance::Prone => 36.0,
                    }
                };
                let (tx, ty) = self.units[i].move_queue[0];
                let dx = tx - self.units[i].x;
                let dy = ty - self.units[i].y;
                let d = (dx * dx + dy * dy).sqrt();
                let step = speed * dt;
                let prev_x = self.units[i].x;
                let prev_y = self.units[i].y;

                if d <= step {
                    self.units[i].x = tx;
                    self.units[i].y = ty;
                    self.units[i].move_queue.remove(0);
                } else {
                    self.units[i].x += dx / d * step;
                    self.units[i].y += dy / d * step;
                }
                if !self.units[i].passengers.is_empty() {
                    let (vx, vy) = (self.units[i].x, self.units[i].y);
                    let plist = self.units[i].passengers.clone();
                    for pi in plist {
                        if pi < self.units.len() {
                            self.units[pi].x = vx;
                            self.units[pi].y = vy;
                        }
                    }
                }
                self.units[i].set_hull_facing_toward(tx, ty);

                let walked = ((self.units[i].x - prev_x).powi(2)
                    + (self.units[i].y - prev_y).powi(2))
                .sqrt();
                let prev_bucket = (self.units[i].anim_elapsed * 6.0) as i32;
                let next_bucket = ((self.units[i].anim_elapsed + dt) * 6.0) as i32;
                if next_bucket != prev_bucket {
                    dust_spawns.push((self.units[i].x, self.units[i].y, self.units[i].is_vehicle));
                }
                self.units[i].move_step_ap_accum += walked;
                let upa = if self.units[i].is_vehicle {
                    34.0
                } else {
                    self.units[i].stance.units_per_ap()
                };
                if self.units[i].move_step_ap_accum >= upa {
                    self.units[i].move_step_ap_accum -= upa;
                    self.units[i].ap = (self.units[i].ap - 1).max(0);
                    if !overwatch_check_idxs.contains(&i) {
                        overwatch_check_idxs.push(i);
                    }
                }
                if self.units[i].move_queue.is_empty() || self.units[i].ap <= 0 {
                    // Fix 0-AP short-move exploit: always deduct the final partial step (>=1px walked)!
                    if self.units[i].move_step_ap_accum > 1.0 && self.units[i].ap > 0 {
                        self.units[i].ap = (self.units[i].ap - 1).max(0);
                        if !overwatch_check_idxs.contains(&i) {
                            overwatch_check_idxs.push(i);
                        }
                    }
                    self.units[i].move_step_ap_accum = 0.0;
                    self.units[i].move_queue.clear();
                    self.units[i].anim_state = AnimState::Idle;
                    self.units[i].anim_elapsed = 0.0;
                    self.nav_version = self.nav_version.wrapping_add(1);
                }
                moved_any = true;
            }
        }
        let lvl_low = self.level.filename.to_ascii_lowercase();
        let is_winter_map = lvl_low.starts_with("sp5_")
            || lvl_low.starts_with("sp11_")
            || lvl_low.starts_with("sp12_")
            || lvl_low.starts_with("mp5_")
            || lvl_low.starts_with("mp10_")
            || lvl_low.starts_with("mp11_")
            || lvl_low.starts_with("mp12_");
        for (dx, dy, is_veh) in dust_spawns {
            let px = dx + (self.rand_f32() - 0.5) * (if is_veh { 16.0 } else { 5.0 });
            let py = dy + (self.rand_f32() - 0.5) * (if is_veh { 10.0 } else { 4.0 });
            let vx = (self.rand_f32() - 0.5) * 8.0;
            let vy = (self.rand_f32() - 0.5) * 6.0;
            let vz = 8.0 + self.rand_f32() * 6.0;
            let surf = self.surface_type_at(dx, dy);
            let in_tr = self.is_in_trench(dx, dy);
            let dust_col = if is_winter_map && !in_tr {
                [0.92, 0.95, 0.98, 0.48] // Crisp winter snow puff
            } else if in_tr {
                [0.44, 0.38, 0.30, 0.44] // Dark trench earth
            } else {
                match surf {
                    1 | 4 => [0.84, 0.78, 0.62, 0.44], // Beach sand / dusty road
                    2 | 3 => [0.64, 0.62, 0.48, 0.40], // Grass / meadow dirt
                    5 | 6 => [0.52, 0.54, 0.56, 0.42], // Stone / wet mud
                    _ => [0.76, 0.72, 0.62, 0.42],
                }
            };
            self.particles.push(Particle {
                x: px,
                y: py,
                z: 1.0,
                vx,
                vy,
                vz,
                gravity: -2.0,
                size: if is_veh { 12.0 } else { 6.5 },
                color: dust_col,
                timer: 0.36,
                max_time: 0.36,
                use_smoke_sprite: true,
            });
        }

        if moved_any {
            self.recompute_visibility();
            self.update_hotspots();
            self.evaluate_triggers(db);
        }
        for mi in overwatch_check_idxs {
            if self.units[mi].alive {
                self.check_overwatch(mi, db);
            }
        }
    }

    /// Checks whether any squad controls a `misc/mission_hotspot_object` Rally Point!
    /// `DEAD_ANIM_DELAY 30` (ticks at 30/s) from `data/database.txt`: when the selected soldier dies,
    /// wait for the death animation, then select the next operational soldier of the side to move.
    fn auto_select_after_death(&mut self, dt: f32, db: &GameDatabase) {
        let Some(si) = self.selected_unit else {
            self.dead_select_timer = 0.0;
            return;
        };
        if self.units.get(si).is_some_and(|u| u.alive) {
            self.dead_select_timer = 0.0;
            return;
        }
        self.dead_select_timer += dt;
        if self.dead_select_timer < db.rule("DEAD_ANIM_DELAY", 30.0) / 30.0 {
            return;
        }
        self.dead_select_timer = 0.0;
        let n = self.units.len();
        let fac = self.units.get(si).map(|u| u.faction).unwrap_or(self.active_faction);
        self.selected_unit = (1..=n).map(|k| (si + k) % n).find(|&i| {
            let u = &self.units[i];
            u.is_operational() && u.faction == fac && !u.is_ai_controlled
        });
    }

    pub fn update_hotspots(&mut self) {
        if self.hotspots.is_empty() {
            return;
        }
        let mut captured_msgs: Vec<(Faction, Option<Faction>)> = Vec::new();
        for hs in &mut self.hotspots {
            if hs.is_sp_marker {
                continue;
            }
            let mut has_allies = false;
            let mut has_axis = false;
            for u in &self.units {
                if !u.is_operational() {
                    continue;
                }
                let d2 = (u.x - hs.x).powi(2) + (u.y - hs.y).powi(2);
                if d2 <= 56.0 * 56.0 {
                    match u.faction {
                        Faction::Allies => has_allies = true,
                        Faction::Axis => has_axis = true,
                    }
                }
            }
            if has_allies && !has_axis && hs.owner != Some(Faction::Allies) {
                let prev = hs.owner;
                hs.owner = Some(Faction::Allies);
                captured_msgs.push((Faction::Allies, prev));
            } else if has_axis && !has_allies && hs.owner != Some(Faction::Axis) {
                let prev = hs.owner;
                hs.owner = Some(Faction::Axis);
                captured_msgs.push((Faction::Axis, prev));
            }
        }
        for (fac, prev_owner) in captured_msgs {
            self.sound_queue.push(SoundEvent::Fx("mission_start".into()));
            if fac == self.player_faction {
                self.sound_queue.push(SoundEvent::Announcer {
                    faction: fac,
                    kind: "Rally_point_taken".into(),
                });
            } else if prev_owner == Some(self.player_faction) {
                self.sound_queue.push(SoundEvent::Announcer {
                    faction: self.player_faction,
                    kind: "Rally_point_lost".into(),
                });
            }
            self.show_banner(format!("{} CAPTURED SECTOR HOTSPOT!", fac.label()), 1.8);
            self.log(format!("{} captured a tactical rally point!", fac.label()));
        }
    }

    pub fn any_unit_moving(&self) -> bool {
        self.units.iter().any(|u| u.alive && !u.move_queue.is_empty())
            || self.pending_artillery.iter().any(|a| a.turns_until_impact == 0)
            || !self.projectiles.is_empty()
    }

    /// Returns the single continuous movement loop SFX (`move_stand`/`move_crouch`/`move_ground`/
    /// `tank`/`jeep`/`truck`) while a visible/allied unit is actively walking or driving, or `None` when stationary.
    pub fn active_movement_loop_fx(&self) -> Option<&'static str> {
        let vf = self.view_faction();
        for u in &self.units {
            if !u.alive || u.move_queue.is_empty() {
                continue;
            }
            if u.faction != vf && !u.spotted {
                continue;
            }
            if u.is_vehicle {
                let low = u.eob_path.to_ascii_lowercase();
                return Some(if low.contains("jeep") {
                    "jeep"
                } else if low.contains("truck") || low.contains("halftrack") {
                    "truck"
                } else {
                    "tank"
                });
            } else {
                return Some(match u.stance {
                    Stance::Stand => "move_stand",
                    Stance::Crouch => "move_crouch",
                    Stance::Prone => "move_ground",
                });
            }
        }
        None
    }

    /// Ensures no on-map unit (e.g. SP9 P1 soldiers, 6 mobile vehicles, or NPCs) starts immobilized
    /// on a blocked cell or an isolated 0-neighbor cell after 8px navgrid rasterization.
    /// Off-map staged reinforcements (outside level bounds, e.g. SP12 Sherman) are intentionally left off-map.
    fn snap_spawned_units_to_walkable(&mut self) {
        let count = self.units.len();
        for ui in 0..count {
            let (ux, uy, is_veh, mounted, is_stationary) = {
                let u = &self.units[ui];
                if !u.alive || u.mounted_in.is_some() {
                    continue;
                }
                let low = u.eob_path.to_ascii_lowercase();
                let stationary = u.is_vehicle
                    && (low.contains("mortar")
                        || low.contains("88mm")
                        || low.contains("antitank")
                        || low.contains("heavymg"));
                (u.x, u.y, u.is_vehicle, u.mounted_in.is_some(), stationary)
            };
            if mounted || is_stationary {
                continue;
            }
            let Some((gx0, gy0)) = self.world_to_nav(ux, uy) else {
                continue; // Off-map staged reinforcement
            };
            let has_card_nbr = |gx: usize, gy: usize| -> bool {
                let dirs: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
                dirs.iter().any(|&(dx, dy)| {
                    let nx = gx as isize + dx;
                    let ny = gy as isize + dy;
                    nx >= 0
                        && ny >= 0
                        && (nx as usize) < self.nav_w
                        && (ny as usize) < self.nav_h
                        && self.is_nav_cell_walkable_for(nx as usize, ny as usize, is_veh)
                })
            };
            if self.is_nav_cell_walkable_for(gx0, gy0, is_veh) && has_card_nbr(gx0, gy0) {
                continue;
            }
            let max_r_cells = (48.0 / self.nav_cell).ceil() as isize;
            let mut best: Option<(f32, f32, f32)> = None;
            for dy in -max_r_cells..=max_r_cells {
                let ny = gy0 as isize + dy;
                if ny < 0 || ny >= self.nav_h as isize {
                    continue;
                }
                for dx in -max_r_cells..=max_r_cells {
                    let nx = gx0 as isize + dx;
                    if nx < 0 || nx >= self.nav_w as isize {
                        continue;
                    }
                    let (nux, nuy) = (nx as usize, ny as usize);
                    if !self.is_nav_cell_walkable_for(nux, nuy, is_veh) || !has_card_nbr(nux, nuy) {
                        continue;
                    }
                    let (wx, wy) = self.nav_to_world(nux, nuy);
                    let d2 = (wx - ux).powi(2) + (wy - uy).powi(2);
                    if d2 > 48.0 * 48.0 {
                        continue;
                    }
                    if best.map(|b| d2 < b.2).unwrap_or(true) && !self.is_point_blocked(wx, wy, Some(ui)) {
                        best = Some((wx, wy, d2));
                    }
                }
            }
            if let Some((nx, ny, _)) = best {
                let passengers = self.units[ui].passengers.clone();
                self.units[ui].x = nx;
                self.units[ui].y = ny;
                self.units[ui].guard_x = nx;
                self.units[ui].guard_y = ny;
                for pi in passengers {
                    if pi < self.units.len() {
                        self.units[pi].x = nx;
                        self.units[pi].y = ny;
                    }
                }
            }
        }
    }

    /// Deploys an off-map staged reinforcement (e.g. SP12 Allied Sherman `veh 280` at `y=1541 > max_y=1432`)
    /// onto the nearest walkable road/nav cell inside the playable battlefield bounds.
    fn deploy_offmap_unit_onto_map(&mut self, ui: usize) {
        let (ux, uy, is_veh, mounted) = {
            let u = &self.units[ui];
            (u.x, u.y, u.is_vehicle, u.mounted_in.is_some())
        };
        if mounted || self.world_to_nav(ux, uy).is_some() {
            return;
        }
        let target_x = ux.clamp(self.level.min_x as f32 + 20.0, self.level.max_x as f32 - 20.0);
        let target_y = uy.clamp(self.level.min_y as f32 + 20.0, self.level.max_y as f32 - 20.0);
        let mut best: Option<(f32, f32, f32)> = None;
        for gy in 0..self.nav_h {
            for gx in 0..self.nav_w {
                if !self.is_nav_cell_walkable_for(gx, gy, is_veh) {
                    continue;
                }
                let (wx, wy) = self.nav_to_world(gx, gy);
                let d2 = (wx - target_x).powi(2) + (wy - target_y).powi(2);
                if d2 > 420.0 * 420.0 {
                    continue;
                }
                if best.map(|b| d2 < b.2).unwrap_or(true) && !self.is_point_blocked(wx, wy, Some(ui)) {
                    best = Some((wx, wy, d2));
                }
            }
        }
        if let Some((nx, ny, _)) = best {
            let passengers = self.units[ui].passengers.clone();
            self.units[ui].x = nx;
            self.units[ui].y = ny;
            self.units[ui].guard_x = nx;
            self.units[ui].guard_y = ny;
            for pi in passengers {
                if pi < self.units.len() {
                    self.units[pi].x = nx;
                    self.units[pi].y = ny;
                }
            }
            self.nav_version = self.nav_version.wrapping_add(1);
        }
    }

    pub fn end_turn(&mut self, db: &GameDatabase) {
        if self.outcome != BattleOutcome::Ongoing {
            return;
        }
        // If human player controls Allies (Campaign or Skirmish-Allies) and friendly AI Allied NPCs exist
        // (e.g. SP10 US squad, SP12 Sherman), let them take their automatic Allied AI phase before switching to Axis!
        // Never trigger when playing Axis vs Allied AI (which would grant Allied AI two consecutive turns!).
        if self.active_faction == Faction::Allies
            && self.player_faction == Faction::Allies
            && self.mode != GameMode::Hotseat2P
            && !self.allied_ai_phase
        {
            let has_allied_npcs = self.units.iter().any(|u| {
                u.is_operational()
                    && u.faction == Faction::Allies
                    && u.is_ai_controlled
                    && u.ai_state != AiState::Inactive
                    && !u.weapons.is_empty()
                    && u.ap >= 2
            });
            if has_allied_npcs {
                self.allied_ai_phase = true;
                self.show_banner("FRIENDLY ALLIED FORCES ACTING...", 1.5);
                return;
            }
        }
        self.allied_ai_phase = false;
        self.active_faction = self.active_faction.enemy();
        for sm in &mut self.smokes {
            sm.turns_left -= 1;
        }
        self.smokes.retain(|s| s.turns_left > 0);
        if self.active_faction == Faction::Allies {
            self.turn_number += 1;
        }
        let mut bled_out: Vec<(usize, String, String, Option<usize>)> = Vec::new();
        for (idx, u) in self.units.iter_mut().enumerate() {
            u.move_queue.clear();
            if u.faction == self.active_faction {
                let was_alive = u.alive;
                u.reset_turn_ap();
                if was_alive && !u.alive {
                    bled_out.push((idx, u.name.clone(), u.voice_dir.clone(), u.mounted_in));
                    u.mounted_in = None;
                }
            } else {
                u.aim_extra_ap = 0; // Prevent free Overwatch accuracy exploit from unspent Aim AP!
                u.overwatch_shots_left = if u.is_vehicle { 1 } else { 2 };
            }
        }
        self.nav_version = self.nav_version.wrapping_add(1);
        for (dead_i, dname, vdir, veh_opt) in bled_out {
            if let Some(vi) = veh_opt {
                if let Some(v) = self.units.get_mut(vi) {
                    v.passengers.retain(|&p| p != dead_i);
                }
            }
            self.sound_queue.push(SoundEvent::Voice {
                dir: vdir,
                kind: "death".into(),
            });
            self.log(format!("{} bled out from untreated wounds!", dname));
        }
        // Authentic MP/Skirmish reinforcements from `reserves.txt` & `database.txt`
        // (`MIN_AMOUNT_OF_RESERVE_1/2/3_RALLYPOINT`, `RESERVE_MAX_COUNT 4`, every 4 turns)!
        if !matches!(self.mode, GameMode::Campaign(_)) && self.turn_number > 1 {
            self.maybe_spawn_mp_reinforcements(self.active_faction, db);
        }
        self.selected_unit = self.units.iter().position(|u| {
            u.is_operational() && u.faction == self.active_faction && !u.is_ai_controlled
        });
        // In Hotseat 2P, `turn_start` is played once when the player dismisses the privacy handoff screen
        if self.mode != GameMode::Hotseat2P {
            self.sound_queue.push(SoundEvent::Fx("turn_start".into()));
        }
        // Activate Air Strikes scheduled to arrive at the beginning of this faction's turn (`id_0149`)!
        let mut strike_arriving = false;
        for art in &mut self.pending_artillery {
            if art.faction == self.active_faction && art.turns_until_impact > 0 {
                art.turns_until_impact -= 1;
                if art.turns_until_impact == 0 {
                    strike_arriving = true;
                }
            }
        }
        if strike_arriving {
            self.sound_queue.push(SoundEvent::Fx("artillery".into()));
            self.sound_queue.push(SoundEvent::Fx("aa_raid".into()));
            self.sound_queue.push(SoundEvent::Announcer {
                faction: self.active_faction,
                kind: "supportconfirm".into(),
            });
            self.show_banner("INCOMING AIR STRIKE!", 2.0);
        } else {
            self.show_banner(
                format!("{} TURN {}", self.active_faction.label(), self.turn_number),
                2.0,
            );
        }
        self.recompute_visibility();
        self.update_hotspots();
        self.evaluate_triggers(db);
    }

    fn maybe_spawn_mp_reinforcements(&mut self, fac: Faction, db: &GameDatabase) {
        let interval = db
            .reserves
            .get(&self.level.filename.to_ascii_lowercase())
            .map(|r| match fac {
                Faction::Allies => r.reserve_turns_allies.max(1),
                Faction::Axis => r.reserve_turns_axis.max(1),
            })
            .unwrap_or(4);
        if !self.turn_number.is_multiple_of(interval) {
            return;
        }
        let waves_used = match fac {
            Faction::Allies => &mut self.reserve_waves_allies,
            Faction::Axis => &mut self.reserve_waves_axis,
        };
        if *waves_used >= db.rule("RESERVE_MAX_COUNT", 4.0) as u32 {
            return; // RESERVE_MAX_COUNT 4
        }
        let waves_before = *waves_used as i32;
        let cur_alive = self
            .units
            .iter()
            .filter(|u| u.alive && !u.is_vehicle && u.faction == fac)
            .count();
        let cap = match fac {
            Faction::Allies => self.initial_allies_count,
            Faction::Axis => self.initial_axis_count,
        };
        if cur_alive >= cap {
            return;
        }
        let owned_hs = self.hotspots.iter().filter(|h| h.owner == Some(fac)).count();
        if owned_hs == 0 && !self.hotspots.is_empty() {
            return; // Rally Points exist but none is held: no reserves.
        }
        // `database.txt`: the reserve starts at (soldiers at start - START_RESERVE) and changes by
        // RESERVE_REDUCE on every arrival, never below MIN_AMOUNT_OF_RESERVE[_n_RALLYPOINT] and never
        // above the number of soldiers at the beginning.
        let min_amount = match owned_hs {
            0 => db.rule("MIN_AMOUNT_OF_RESERVE", 2.0),
            1 => db.rule("MIN_AMOUNT_OF_RESERVE_1_RALLYPOINT", 1.0),
            2 => db.rule("MIN_AMOUNT_OF_RESERVE_2_RALLYPOINT", 2.0),
            _ => db.rule("MIN_AMOUNT_OF_RESERVE_3_RALLYPOINT", 3.0),
        } as i32;
        let amount = cap as i32 - db.rule("START_RESERVE", -7.0) as i32
            + waves_before * db.rule("RESERVE_REDUCE", -7.0) as i32;
        let to_spawn = (amount.max(min_amount).max(0) as usize).min(cap - cur_alive);
        if to_spawn == 0 {
            return;
        }
        *waves_used += 1;

        let anchor = self
            .hotspots
            .iter()
            .find(|h| h.owner == Some(fac))
            .map(|h| (h.x, h.y))
            .unwrap_or(match fac {
                Faction::Allies => self.allied_spawn_anchor,
                Faction::Axis => self.axis_spawn_anchor,
            });
        let next_base_id = self.units.len() + 1;
        let mut spawned = 0usize;
        for k in 0..to_spawn {
            // Search progressively wider rings; never drop a reinforcement inside a wall or another unit.
            let mut spot: Option<(f32, f32)> = None;
            // `RESERVE_SPAWN_RADIUS 80` around the rally point, wider only if that area is blocked.
            let r_max = db.rule("RESERVE_SPAWN_RADIUS", 80.0);
            'rings: for radius in [28.0 + (k % 4) as f32 * 14.0, r_max * 0.7, r_max, r_max * 1.4, r_max * 1.9] {
                for deg in (0..360).step_by(30) {
                    let rad = (deg as f32).to_radians();
                    let cx = anchor.0 + rad.cos() * radius;
                    let cy = anchor.1 + rad.sin() * radius;
                    if !self.is_point_blocked(cx, cy, None) {
                        spot = Some((cx, cy));
                        break 'rings;
                    }
                }
            }
            let Some((sx, sy)) = spot else {
                continue;
            };
            spawned += 1;
            let weapons = build_weapons_for_branch(db, "ranger", fac);
            let max_ap = (21 - calc_gear_ap_penalty(&weapons, fac, db)).clamp(15, 24);
            let is_allies = fac == Faction::Allies;
            self.units.push(Unit {
                id: next_base_id + k,
                map_instance_id: 0,
                spawn_tag: if is_allies { 1 } else { 11 },
                roster_idx: None,
                is_ai_controlled: self.mode == GameMode::SkirmishAi && fac != self.player_faction,
                name: if is_allies {
                    format!("Reinforcement #{}", k + 1)
                } else {
                    format!("Axis Reserve #{}", k + 1)
                },
                branch: "ranger".into(),
                nation: if is_allies { "U.S.A.".into() } else { "Germany".into() },
                flag_tc: if is_allies { "images/flags/Flag-us.tc".into() } else { "images/flags/Flag-ger.tc".into() },
                face_tc: if is_allies {
                    "images/menu/soldier_faces/Us-eng-23-026-006.tc".into()
                } else {
                    "images/menu/soldier_faces/Ger-ger-18-002-002.tc".into()
                },
                voice_dir: if is_allies { "American".into() } else { "German".into() },
                faction: fac,
                is_vehicle: false,
                is_stationary: false,
                eob_path: if is_allies {
                    "sprites/export/soldiers/us_soldier/us_soldier_2.eob".into()
                } else {
                    "sprites/export/soldiers/ger_soldier/ger_soldier_2.eob".into()
                },
                turret_eob_path: None,
                x: sx,
                y: sy,
                facing: if is_allies { 2 } else { 6 },
                target_facing: if is_allies { 2 } else { 6 },
                turret_facing: 0,
                target_turret_facing: 0,
                turn_accum: 0.0,
                stance: Stance::Stand,
                hp: 92,
                max_hp: 92,
                ap: max_ap,
                max_ap,
                aim_extra_ap: 0,
                rank: 0,
                kills: 0,
                devices_destroyed: 0,
                xp_earned: 0,
                bleeding: false,
                wounded_in_battle: false,
                suppressed: false,
                alive: true,
                spotted: fac == self.view_faction(),
                weapons,
                active_weapon: 0,
                anim_state: AnimState::Idle,
                anim_timer: 0.0,
                anim_duration: 0.0,
                anim_elapsed: 0.0,
                anim_frame: 0,
                move_queue: Vec::new(),
                move_step_ap_accum: 0.0,
                overwatch_shots_left: 2,
                ai_state: AiState::Attack,
                guard_x: sx,
                guard_y: sy,
                mounted_in: None,
                passengers: Vec::new(),
                vehicle_capacity: 0,
                revealed_by_fire: false,
                corpse_seen: [false; 2],
                skills: WeaponSkills::uniform(if is_allies || !matches!(self.mode, GameMode::Campaign(_)) { 50 } else { 0 }),
                rounds_fired: Vec::new(),
            });
        }
        if spawned == 0 {
            // No free ground near the rally point: don't burn one of the 4 reserve waves.
            match fac {
                Faction::Allies => self.reserve_waves_allies = self.reserve_waves_allies.saturating_sub(1),
                Faction::Axis => self.reserve_waves_axis = self.reserve_waves_axis.saturating_sub(1),
            }
            return;
        }
        self.sound_queue.push(SoundEvent::Announcer {
            faction: fac,
            kind: "Reinforcements".into(),
        });
        self.log(format!("{} received {} reinforcement soldier(s)!", fac.label(), spawned));
    }

    /// Compares `lhs <op> rhs` supporting all `.tee` trigger operators (`<=`, `>=`, `<`, `>`, `=`).
    fn eval_cmp_i32(lhs: i32, op_and_rhs: &str) -> Option<bool> {
        let s = op_and_rhs.trim();
        if let Some(r) = s.strip_prefix("<=") {
            Some(lhs <= r.trim().parse::<i32>().ok()?)
        } else if let Some(r) = s.strip_prefix(">=") {
            Some(lhs >= r.trim().parse::<i32>().ok()?)
        } else if let Some(r) = s.strip_prefix('<') {
            Some(lhs < r.trim().parse::<i32>().ok()?)
        } else if let Some(r) = s.strip_prefix('>') {
            Some(lhs > r.trim().parse::<i32>().ok()?)
        } else if let Some(r) = s.strip_prefix('=') {
            Some(lhs == r.trim().parse::<i32>().ok()?)
        } else {
            None
        }
    }

    /// Evaluates a single atomic trigger clause from original `.tee` scripts with zero silent fallbacks!
    pub fn eval_trigger_clause(&self, clause: &str, trig: &LevelTrigger) -> bool {
        let c: String = clause
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        if c.is_empty() {
            return true;
        }
        // `hp<=maxhp/3*2` or `hp<maxhp/3*2` on `trig.target_tag`
        if c == "hp<=maxhp/3*2" || c == "hp<maxhp/3*2" || c.starts_with("hp<=maxhp") || c.starts_with("hp<maxhp") {
            let tag = trig.target_tag as u32;
            let strict = c.starts_with("hp<maxhp");
            return self.props.iter().any(|p| {
                let tag_ok = (tag == 0 && p.is_objective) || (tag != 0 && p.tag == tag);
                if !tag_ok {
                    return false;
                }
                if strict {
                    p.hp * 3 < p.max_hp * 2
                } else {
                    p.hp * 3 <= p.max_hp * 2
                }
            });
        }
        // `hp<5`, `hp<=10` on `trig.target_tag` (e.g. SP13 cow easter egg!)
        if let Some(rest) = c.strip_prefix("hp") {
            if !rest.starts_with('(') {
                if let Some(tag) = (trig.target_tag != 0).then_some(trig.target_tag as u32) {
                    return self.props.iter().any(|p| {
                        p.tag == tag && Self::eval_cmp_i32(p.hp, rest).unwrap_or(false)
                    });
                }
            }
        }
        // `hp(28)<=46` (SP2 German mortars!)
        if let Some(rest) = c.strip_prefix("hp(") {
            if let Some((tag_s, op_rhs)) = rest.split_once(')') {
                if let Ok(tag) = tag_s.parse::<u32>() {
                    let props_match: Vec<&MapProp> =
                        self.props.iter().filter(|p| p.tag == tag).collect();
                    let units_match: Vec<&Unit> =
                        self.units.iter().filter(|u| u.spawn_tag == tag).collect();
                    if props_match.is_empty() && units_match.is_empty() {
                        return false;
                    }
                    let prop_ok = props_match
                        .iter()
                        .all(|p| Self::eval_cmp_i32(p.hp, op_rhs).unwrap_or(false));
                    let unit_ok = units_match
                        .iter()
                        .all(|u| Self::eval_cmp_i32(u.hp, op_rhs).unwrap_or(false));
                    return prop_ok && unit_ok;
                }
            }
        }
        // `groupmembers(G)=0`, `groupmembers(G)<3`, `groupmembers(G)<7` (SP3, SP5, SP6, SP10, SP11, SP12, SP13!)
        if let Some(rest) = c.strip_prefix("groupmembers(") {
            if let Some((g_s, op_rhs)) = rest.split_once(')') {
                if let Ok(g) = g_s.parse::<u32>() {
                    // Count living soldiers/NPCs belonging to group `g` (including mounted crewmen whose vehicle is still alive!)
                    let existed = self
                        .units
                        .iter()
                        .any(|u| !u.is_vehicle && u.spawn_tag == g);
                    if !existed {
                        return false;
                    }
                    let alive_in_group = self
                        .units
                        .iter()
                        .filter(|u| !u.is_vehicle && u.alive && u.spawn_tag == g)
                        .count() as i32;
                    return Self::eval_cmp_i32(alive_in_group, op_rhs).unwrap_or(false);
                }
            }
        }
        // `enemyspotted(G)>0` / `enemyspotted(G)` / typo `enemeyspotted(12)>0` in original SP9 `.tee`!
        if let Some(rest) = c
            .strip_prefix("enemyspotted(")
            .or_else(|| c.strip_prefix("enemeyspotted("))
        {
            if let Some((g_s, op_rhs)) = rest.split_once(')') {
                if let Ok(g) = g_s.parse::<u32>() {
                    let spotted_cnt = self
                        .units
                        .iter()
                        .filter(|u| u.is_operational() && u.faction == Faction::Axis && u.spotted && u.spawn_tag == g)
                        .count() as i32;
                    if op_rhs.is_empty() {
                        return spotted_cnt > 0;
                    }
                    return Self::eval_cmp_i32(spotted_cnt, op_rhs).unwrap_or(false);
                }
            }
        }
        // Region box checks (`allies>0`, `humanallies>0`, `axis<1`, `axis>0`, `axis=0`)
        if let Some((x0, y0, x1, y1)) = trig.region {
            let (minx, maxx) = (x0.min(x1) as f32, x0.max(x1) as f32);
            let (miny, maxy) = (y0.min(y1) as f32, y0.max(y1) as f32);
            let in_box = |u: &Unit| u.x >= minx && u.x <= maxx && u.y >= miny && u.y <= maxy;
            let human_allies_in = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && !u.is_ai_controlled && u.alive && u.faction == Faction::Allies && in_box(u))
                .count() as i32;
            let allies_in = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Allies && in_box(u))
                .count() as i32;
            let axis_in = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Axis && in_box(u))
                .count() as i32;
            if let Some(rest) = c.strip_prefix("humanallies") {
                return Self::eval_cmp_i32(human_allies_in, rest).unwrap_or(false);
            }
            if let Some(rest) = c.strip_prefix("allies") {
                return Self::eval_cmp_i32(allies_in, rest).unwrap_or(false);
            }
            if let Some(rest) = c.strip_prefix("axis") {
                return Self::eval_cmp_i32(axis_in, rest).unwrap_or(false);
            }
        }
        // Global unit counts (exclude empty unmanned vehicles!)
        if let Some(rest) = c.strip_prefix("humanallies") {
            let cnt = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && !u.is_ai_controlled && u.alive && u.faction == Faction::Allies)
                .count() as i32;
            return Self::eval_cmp_i32(cnt, rest).unwrap_or(false);
        }
        if let Some(rest) = c.strip_prefix("allies") {
            let cnt = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Allies)
                .count() as i32;
            return Self::eval_cmp_i32(cnt, rest).unwrap_or(false);
        }
        if let Some(rest) = c.strip_prefix("axis") {
            let cnt = self
                .units
                .iter()
                .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Axis)
                .count() as i32;
            return Self::eval_cmp_i32(cnt, rest).unwrap_or(false);
        }
        // Modulo turn conditions: `turn%2=1`, `turn%3=0`, `turn%5=0` (original turns start at 0!)
        if let Some(rest) = c.strip_prefix("turn%") {
            if let Some((mod_s, op_rhs)) = rest.split_once('=') {
                if let (Ok(m), Ok(rem)) = (mod_s.parse::<i32>(), op_rhs.parse::<i32>()) {
                    if m > 0 {
                        let t0 = (self.turn_number.saturating_sub(1)) as i32;
                        return t0 % m == rem;
                    }
                }
            }
            return false;
        }
        // Exact turn conditions: `turn=0`, `turn=2`, `turn=12` (typo `turn=` in SP6 returns false)
        if let Some(rest) = c.strip_prefix("turn") {
            if rest == "=" {
                return false;
            }
            let t0 = (self.turn_number.saturating_sub(1)) as i32;
            return Self::eval_cmp_i32(t0, rest).unwrap_or(false);
        }
        // Solo player count check (`players=1` is true; `players=2/3/4` are FALSE so SP3 doesn't fire 4x!)
        if let Some(rest) = c.strip_prefix("players") {
            let n_players = if self.mode == GameMode::Hotseat2P { 2 } else { 1 };
            return Self::eval_cmp_i32(n_players, rest).unwrap_or(false);
        }
        // Sub-turn tick offset (`time=0`, `time=20`, `time=60`, typo `time0` in SP2) -> satisfied during that turn
        c.starts_with("time=") || c == "time0"
    }

    pub fn evaluate_triggers(&mut self, db: &GameDatabase) {
        if self.outcome != BattleOutcome::Ongoing {
            return;
        }
        // Count living troops (excluding empty unmanned vehicles!)
        let human_allies_alive = self
            .units
            .iter()
            .filter(|u| !u.is_vehicle && !u.is_ai_controlled && u.alive && u.faction == Faction::Allies)
            .count();
        let all_allies_alive = self
            .units
            .iter()
            .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Allies)
            .count();
        let axis_alive = self
            .units
            .iter()
            .filter(|u| !u.is_vehicle && u.alive && u.faction == Faction::Axis)
            .count();

        let is_sp = matches!(self.mode, GameMode::Campaign(_)) || self.level.filename.starts_with("sp");
        if (is_sp && human_allies_alive == 0) || all_allies_alive == 0 {
            self.outcome = BattleOutcome::Victory(Faction::Axis);
            self.sound_queue.push(SoundEvent::Fx("mission_failed".into()));
            self.sound_queue.push(SoundEvent::Announcer {
                faction: self.player_faction,
                kind: if self.player_faction == Faction::Axis {
                    "Mission_won".into()
                } else {
                    "Mission_lost".into()
                },
            });
            return;
        }
        if axis_alive == 0 {
            self.outcome = BattleOutcome::Victory(Faction::Allies);
            self.sound_queue.push(SoundEvent::Fx("mission_successful".into()));
            let is_final = matches!(self.mode, GameMode::Campaign(13));
            self.sound_queue.push(SoundEvent::Announcer {
                faction: self.player_faction,
                kind: if self.player_faction == Faction::Allies {
                    if is_final { "Campaign_won".into() } else { "Mission_won".into() }
                } else {
                    "Mission_lost".into()
                },
            });
            return;
        }

        let triggers: Vec<LevelTrigger> = self.level.triggers.clone();
        for (tidx, trig) in triggers.iter().enumerate() {
            let key = tidx as u16;
            if self.triggered_ids.contains(&key) {
                continue;
            }
            let cond = trig.condition.trim();
            if cond.is_empty() {
                continue;
            }
            // Authentic `.tee` binary 100-slot AI Order Table indexed by 0-based `tidx`!
            let has_ai_orders = self
                .level
                .ai_orders
                .get(tidx)
                .map(|v| !v.is_empty())
                .unwrap_or(false);
            if trig.action.trim().is_empty() {
                if !has_ai_orders {
                    continue;
                }
                let fired = cond.split('|').any(|or_part| {
                    let clauses: Vec<&str> = or_part
                        .split('&')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .collect();
                    !clauses.is_empty() && clauses.iter().all(|cl| self.eval_trigger_clause(cl, trig))
                });
                if fired {
                    self.triggered_ids.insert(key);
                    self.apply_ai_orders_for_trigger(tidx);
                }
                continue;
            }
            let act_low = trig.action.to_ascii_lowercase();
            let is_oneshot = act_low.contains("triggeronce")
                || act_low.contains("wingame")
                || act_low.contains("bootcamp")
                || act_low.contains("showfogarea")
                || (!act_low.contains("changehotspot") && !trig.condition.contains('%'));
            // Repeating triggers (e.g. `turn%3=0` explosions) fire at most once per turn!
            if !is_oneshot
                && !act_low.contains("changehotspot")
                && self.triggered_turn.get(&key) == Some(&self.turn_number)
            {
                continue;
            }

            // Support authentic `|` (OR) and `&` (AND) compound trigger conditions!
            let fired = cond.split('|').any(|or_part| {
                let clauses: Vec<&str> = or_part
                    .split('&')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                !clauses.is_empty() && clauses.iter().all(|cl| self.eval_trigger_clause(cl, trig))
            });

            if fired {
                if is_oneshot {
                    self.triggered_ids.insert(key);
                } else {
                    self.triggered_turn.insert(key, self.turn_number);
                }
                if has_ai_orders {
                    self.apply_ai_orders_for_trigger(tidx);
                }
                for line in trig.action.lines() {
                    let l = line.trim();
                    let ll = l.to_ascii_lowercase();
                    if ll.is_empty() || ll == "triggeronce" {
                        continue;
                    } else if ll.contains("wingame allies") {
                        self.outcome = BattleOutcome::Victory(Faction::Allies);
                        self.sound_queue.push(SoundEvent::Fx("mission_successful".into()));
                        let is_final = matches!(self.mode, GameMode::Campaign(13));
                        self.sound_queue.push(SoundEvent::Announcer {
                            faction: self.player_faction,
                            kind: if self.player_faction == Faction::Allies {
                                if is_final { "Campaign_won".into() } else { "Mission_won".into() }
                            } else {
                                "Mission_lost".into()
                            },
                        });
                        self.log("Primary mission objective achieved!");
                    } else if ll.contains("wingame axis") {
                        self.outcome = BattleOutcome::Victory(Faction::Axis);
                        self.sound_queue.push(SoundEvent::Fx("mission_failed".into()));
                        self.sound_queue.push(SoundEvent::Announcer {
                            faction: self.player_faction,
                            kind: if self.player_faction == Faction::Axis {
                                "Mission_won".into()
                            } else {
                                "Mission_lost".into()
                            },
                        });
                        self.log("Critical objective lost — mission failed!");
                    } else if ll.starts_with("changehotspot") {
                        let toks: Vec<&str> = l.split_whitespace().collect();
                        if toks.len() >= 3 {
                            if let Ok(htag) = toks[1].parse::<u32>() {
                                let new_owner = if toks[2].eq_ignore_ascii_case("allies") {
                                    Some(Faction::Allies)
                                } else if toks[2].eq_ignore_ascii_case("axis") {
                                    Some(Faction::Axis)
                                } else {
                                    None
                                };
                                if let Some(hs) = self.hotspots.iter_mut().find(|h| h.tag == htag) {
                                    if hs.owner != new_owner {
                                        hs.owner = new_owner;
                                        if let Some(fac) = new_owner {
                                            self.sound_queue.push(SoundEvent::Fx("mission_start".into()));
                                            self.show_banner(
                                                format!("{} CAPTURED RALLY POINT!", fac.label()),
                                                1.8,
                                            );
                                            self.log(format!("{} secured Rally Point #{}.", fac.label(), htag));
                                        }
                                    }
                                }
                            }
                        }
                    } else if ll.starts_with("playsound") {
                        if let Some(raw_snd) = l.split_whitespace().nth(1) {
                            let norm = raw_snd.replace('\\', "/");
                            let snd = norm.trim_start_matches('/');
                            let sl = snd.to_ascii_lowercase();
                            if sl.starts_with("music/") {
                                self.sound_queue.push(SoundEvent::Music(format!("sound/{}", snd)));
                            } else if sl.ends_with(".spc") {
                                // Resolved via `audio::resolve_sound_path` (handles both `sound/*.spc` alarms and `sound/fx/*.spc`!)
                                self.sound_queue.push(SoundEvent::Path(snd.to_string()));
                            }
                        }
                    } else if ll.starts_with("bigexplosion") {
                        if let Some(id_num) = l.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok()) {
                            if let Some(pos) = self
                                .level
                                .instances
                                .iter()
                                .find(|inst| inst.instance_id == id_num)
                                .map(|inst| (inst.x as f32, inst.y as f32))
                            {
                                // Tight demolition blast: cleanly destroys co-op vehicles at 7..32px without hitting player 1 squad at 62.6px (SP3)
                                self.apply_explosion(pos.0, pos.1, 44.0, 420.0, 1.0, usize::MAX);
                            }
                        }
                    } else if ll.starts_with("artillerystrike") {
                        if let Some(id_num) = l.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok()) {
                            if let Some(pos) = self
                                .level
                                .instances
                                .iter()
                                .find(|inst| inst.instance_id == id_num)
                                .map(|inst| (inst.x as f32, inst.y as f32))
                            {
                                self.pending_artillery.push(PendingArtillery {
                                    x: pos.0,
                                    y: pos.1,
                                    faction: Faction::Axis,
                                    caller_id: usize::MAX,
                                    shells_left: 3,
                                    turns_until_impact: 0,
                                    timer: 0.6,
                                });
                                self.show_banner("INCOMING ENEMY ARTILLERY!", 1.8);
                            }
                        }
                    } else if ll.starts_with("bootcamp") {
                        if let Some(idx) = l.split_whitespace().nth(1).and_then(|s| s.parse::<usize>().ok()) {
                            if let Some((hdr, body)) = db.bootcamp_tips.get(idx) {
                                if !body.is_empty() {
                                    self.bootcamp_tip = Some((hdr.clone(), body.clone(), 7.5));
                                    self.sound_queue.push(SoundEvent::Fx("message_arrived".into()));
                                    self.log(format!("HQ TIP [{}]: {}", hdr, body));
                                }
                            }
                        }
                    } else if ll.starts_with("showfogarea") {
                        if let Some(id_num) = l.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok()) {
                            if let Some(pos) = self
                                .level
                                .instances
                                .iter()
                                .find(|inst| inst.instance_id == id_num)
                                .map(|inst| (inst.x as f32, inst.y as f32))
                            {
                                self.revealed_fog_areas.push((pos.0, pos.1, 260.0));
                                self.recompute_visibility();
                                self.log("Recon intel revealed a hidden sector!");
                            }
                        }
                    }
                }
            }
        }
    }

    /// Executes authentic `.tee` binary AI orders for 0-based trigger index `tidx`
    /// (`cmd_type 0..=7`: Attack/Move, Patrol, Defend/Guard, Hold, Escort, Standby).
    fn apply_ai_orders_for_trigger(&mut self, tidx: usize) {
        let Some(cmds) = self.level.ai_orders.get(tidx).cloned() else {
            return;
        };
        let mut deployed_sherman = false;
        for cmd in cmds {
            if cmd.group_id == 0 {
                continue;
            }
            // Resolve escort target position if cmd_type == 6
            let escort_pos = if cmd.cmd_type == 6 && cmd.target_group != 0 {
                let mut sx = 0.0f32;
                let mut sy = 0.0f32;
                let mut n = 0;
                for u in &self.units {
                    if u.alive && u.spawn_tag == cmd.target_group {
                        sx += u.x;
                        sy += u.y;
                        n += 1;
                    }
                }
                if n > 0 { Some((sx / n as f32, sy / n as f32)) } else { None }
            } else {
                None
            };
            let target_pos = escort_pos.or_else(|| {
                if cmd.target_x.abs() > 0.5 || cmd.target_y.abs() > 0.5 {
                    Some((
                        cmd.target_x.clamp(self.level.min_x as f32 + 12.0, self.level.max_x as f32 - 12.0),
                        cmd.target_y.clamp(self.level.min_y as f32 + 12.0, self.level.max_y as f32 - 12.0),
                    ))
                } else {
                    None
                }
            });
            let wake_indices: Vec<usize> = self
                .units
                .iter()
                .enumerate()
                .filter(|(_, u)| u.alive && u.is_ai_controlled && u.spawn_tag == cmd.group_id)
                .map(|(i, _)| i)
                .collect();
            for wi in wake_indices {
                let was_offmap = self.world_to_nav(self.units[wi].x, self.units[wi].y).is_none();
                if let Some(vi) = self.units[wi].mounted_in {
                    self.deploy_offmap_unit_onto_map(vi);
                } else {
                    self.deploy_offmap_unit_onto_map(wi);
                }
                if was_offmap && self.units[wi].faction == Faction::Allies && self.units[wi].is_vehicle {
                    deployed_sherman = true;
                }
                let next_state = match cmd.cmd_type {
                    4 | 5 | 7 => {
                        if self.units[wi].ai_state == AiState::Attack {
                            AiState::Attack
                        } else {
                            AiState::Guard
                        }
                    }
                    _ => AiState::Attack,
                };
                self.units[wi].ai_state = next_state;
                if let Some((gx, gy)) = target_pos {
                    self.units[wi].guard_x = gx;
                    self.units[wi].guard_y = gy;
                }
            }
        }
        if deployed_sherman {
            self.show_banner("ALLIED ARMOR REINFORCEMENTS ARRIVED!", 2.4);
            self.sound_queue.push(SoundEvent::Fx("mission_start".into()));
            self.log("Friendly Allied Sherman tank has arrived to support the bridge!");
        }
    }
}

/// Per-battle random seed (time-based, SplitMix64-mixed) so replaying a mission doesn't repeat every roll.
fn fresh_rng_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x517cc1b727220a95);
    let mut z = nanos.wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

fn point_to_segment_dist(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let vx = x1 - x0;
    let vy = y1 - y0;
    let len2 = vx * vx + vy * vy;
    if len2 < 0.0001 {
        return ((px - x0).powi(2) + (py - y0).powi(2)).sqrt();
    }
    let t = (((px - x0) * vx + (py - y0) * vy) / len2).clamp(0.0, 1.0);
    let cx = x0 + t * vx;
    let cy = y0 + t * vy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn segments_intersect(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32, dx: f32, dy: f32) -> bool {
    let orient = |px: f32, py: f32, qx: f32, qy: f32, rx: f32, ry: f32| -> f32 {
        (qx - px) * (ry - py) - (qy - py) * (rx - px)
    };
    let o1 = orient(ax, ay, bx, by, cx, cy);
    let o2 = orient(ax, ay, bx, by, dx, dy);
    let o3 = orient(cx, cy, dx, dy, ax, ay);
    let o4 = orient(cx, cy, dx, dy, bx, by);
    (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
}

fn point_in_poly(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-6) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn segment_intersects_poly(x0: f32, y0: f32, x1: f32, y1: f32, poly: &[(f32, f32)]) -> bool {
    let n = poly.len();
    if n < 2 {
        return false;
    }
    if n == 2 {
        return segments_intersect(x0, y0, x1, y1, poly[0].0, poly[0].1, poly[1].0, poly[1].1);
    }
    let mut j = n - 1;
    for i in 0..n {
        let (ax, ay) = poly[j];
        let (bx, by) = poly[i];
        if segments_intersect(x0, y0, x1, y1, ax, ay, bx, by) {
            return true;
        }
        j = i;
    }
    point_in_poly((x0 + x1) * 0.5, (y0 + y1) * 0.5, poly)
}

fn point_to_poly_dist(px: f32, py: f32, poly: &[(f32, f32)]) -> f32 {
    let n = poly.len();
    if n < 2 {
        return f32::MAX;
    }
    if n == 2 {
        return point_to_segment_dist(px, py, poly[0].0, poly[0].1, poly[1].0, poly[1].1);
    }
    if point_in_poly(px, py, poly) {
        return 0.0;
    }
    let mut best = f32::MAX;
    let mut j = n - 1;
    for i in 0..n {
        let (ax, ay) = poly[j];
        let (bx, by) = poly[i];
        let d = point_to_segment_dist(px, py, ax, ay, bx, by);
        if d < best {
            best = d;
        }
        j = i;
    }
    best
}
