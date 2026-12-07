use crate::assets::pak::PakArchive;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// All 6 official Pathway to Glory v1.03 localization tables embedded in `data.pak`!
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[derive(Default)]
pub enum GameLanguage {
    Portuguese,
    #[default]
    English,
    Spanish,
    French,
    German,
    Italian,
}


impl GameLanguage {
    pub const ALL: [GameLanguage; 6] = [
        GameLanguage::Portuguese,
        GameLanguage::English,
        GameLanguage::Spanish,
        GameLanguage::French,
        GameLanguage::German,
        GameLanguage::Italian,
    ];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::Portuguese => "Português",
            Self::English => "English",
            Self::Spanish => "Español",
            Self::French => "Français",
            Self::German => "Deutsch",
            Self::Italian => "Italiano",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Portuguese => "PT",
            Self::English => "EN",
            Self::Spanish => "ES",
            Self::French => "FR",
            Self::German => "DE",
            Self::Italian => "IT",
        }
    }

    /// Exact verified entry hash & index in `system/apps/6r72/data.pak` (v1.03).
    pub fn pak_entry_hint(self) -> (u32, usize) {
        match self {
            Self::English => (0x26dcb0b0, 252),
            Self::French => (0x70ea6e74, 253),
            Self::German => (0x6a1fa662, 254),
            Self::Italian => (0x2245b122, 1476),
            Self::Portuguese => (0x1be10c2d, 1603),
            Self::Spanish => (0x423b9042, 2402),
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeaponDef {
    pub category: String,
    pub display_name: String,
    pub range: f32,            // raw column 2 from weaponinfo_*.txt
    pub max_fire_rate: u32,
    pub burst_rounds: u32,
    pub mag_size: u32,
    pub damage: f32,
    pub soldier_factor: f32,
    pub vehicle_factor: f32,
    pub blast_radius: f32,
    pub weight: f32,
    /// Weight of one round/grenade/rocket (`bullet_weight` table by caliber, column 11).
    pub ammo_weight: f32,
    pub default_ammo: u32,
    pub min_ap: i32,
    pub icon_path: String,
    pub action_text: String,
}

impl WeaponDef {
    /// Authentic effective battlefield range in world pixels calibrated to column 16 (meters)
    /// of `data/weapons/weaponinfo_allies.txt` & `weaponinfo_axis.txt`!
    /// (Fixes grenades throwing 368px when real hand grenade range is 20m = ~155px and AT grenade is 15m = ~118px.)
    pub fn max_world_range(&self) -> f32 {
        match self.category.as_str() {
            "medikit" => 65.0,
            "heavygrenade" => 118.0,       // 15m AT grenade
            "flamethrower" => 145.0,       // 30m jet
            "grenade" => 155.0,            // 20m hand grenade
            "pistol" => 165.0,             // 25m sidearm
            "submachinegun" => 275.0,      // 100m SMG
            "rocketlauncherheavy" => 340.0,// 150m Bazooka / Panzerschreck
            "assaultrifle" | "lightmachinegun" | "heavymachinegun" => 360.0,
            "rifle" => 395.0,              // 150m M1 Garand / G43
            "portablemortar" | "mortar" => 430.0,
            "mediumtank" | "heavytank" | "assaulttank" | "88mmgun" => 440.0,
            "sniperrifle" => 540.0,        // 300m Sniper
            "radio" => 9999.0,             // Map-wide artillery call
            _ => (self.range * 8.5).clamp(115.0, 450.0),
        }
    }

    /// Exact explosion radius in world pixels (consistent across combat, AI & visual preview).
    pub fn blast_world_radius(&self) -> f32 {
        if self.blast_radius > 0.0 {
            (self.blast_radius * 2.4).clamp(26.0, 96.0)
        } else {
            0.0
        }
    }

    pub fn is_ballistic(&self) -> bool {
        matches!(
            self.category.as_str(),
            "grenade" | "heavygrenade" | "portablemortar" | "mortar"
        )
    }
}

#[derive(Clone, Debug)]
pub struct CampaignMissionDef {
    pub index: usize,
    pub level_file: String,
    pub title: String,
    pub briefing: String,
    pub briefing_map_tc: String,
    pub soldier_count: usize,
    pub preferred_branches: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SkirmishMapDef {
    pub level_file: String,
    /// Original localized map name (header of `mp_level<N>_textscreen_allies.txt`).
    pub name: String,
    pub icon_tc: String,
    /// Original localized briefing: reserve interval, situation and historical background.
    pub briefing: String,
    pub briefing_map_tc: String,
}

#[derive(Clone, Debug)]
pub struct NationPool {
    pub name: String,
    pub flag_tc: String,
    pub voice_dir: String,
    pub first_names: Vec<String>,
    pub family_names: Vec<String>,
    pub birth_places: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LevelReserveConfig {
    pub reserve_turns_allies: u32,
    pub reserve_turns_axis: u32,
    pub airstrikes_allies: i32, // -1 = default (3), 0 = none, >0 = exact mission strikes
    pub airstrikes_axis: i32,
}

#[derive(Clone, Debug)]
pub struct GameDatabase {
    pub language: GameLanguage,
    pub weapons_allies: HashMap<String, WeaponDef>,
    pub weapons_axis: HashMap<String, WeaponDef>,
    pub branches: HashMap<String, Vec<(String, u32)>>,
    pub sp_missions: Vec<CampaignMissionDef>,
    pub mp_maps: Vec<SkirmishMapDef>,
    pub mp_branches_allies: HashMap<String, Vec<String>>,
    pub mp_branches_axis: HashMap<String, Vec<String>>,
    pub reserves: HashMap<String, LevelReserveConfig>,
    pub bootcamp_tips: Vec<(String, String)>, // (header, body) for BootCamp 0..17
    pub ingame_levelmaps: HashMap<String, (String, u16)>, // lowercased .tee -> (images/level_maps/ingame/*.tc, valid_height)
    pub level_times: HashMap<String, String>, // lowercased .tee -> e.g. "Pantelleria — Summer 1943"
    pub loadscreen_quotes: Vec<String>,       // WWII historical quotes (id_0181..id_0195) in active language
    pub strings: HashMap<String, String>,
    pub nations: Vec<NationPool>,
    /// Numeric rules from `data/database.txt` (`KEY value` / `KEY fvalue`).
    pub rules: HashMap<String, f32>,
    /// `soldierpool/soldier_data.txt`: recruit attribute ranges.
    pub soldier_ranges: SoldierRanges,
    /// `soldierpool/soldier_data.txt`: recruit branch distribution (percent).
    pub recruit_branches: Vec<(String, u32)>,
}

#[derive(Clone, Debug)]
pub struct SoldierRanges {
    pub action_points: (i32, i32),
    pub hit_points: (i32, i32),
    pub experience: (i32, i32),
}

impl Default for SoldierRanges {
    fn default() -> Self {
        Self { action_points: (20, 25), hit_points: (85, 100), experience: (35, 70) }
    }
}

impl GameDatabase {
    /// A numeric `database.txt` rule, or `default` if absent.
    pub fn rule(&self, key: &str, default: f32) -> f32 {
        self.rules.get(key).copied().unwrap_or(default)
    }
}

fn parse_database_rules(text: &str) -> HashMap<String, f32> {
    let mut out = HashMap::new();
    let mut in_block = false;
    for line in text.lines() {
        let l = line.split("//").next().unwrap_or("").trim();
        if in_block {
            if l.contains('}') {
                in_block = false;
            }
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() < 2 {
            continue;
        }
        if t[1].starts_with("s{") {
            in_block = !l.contains('}');
            continue;
        }
        let v = t[1].strip_prefix('f').unwrap_or(t[1]);
        if let Ok(x) = v.parse::<f32>() {
            out.insert(t[0].to_string(), x);
        }
    }
    out
}

fn parse_soldier_data(text: &str) -> (SoldierRanges, Vec<(String, u32)>) {
    let mut r = SoldierRanges::default();
    let mut branches = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with("//") {
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        match t.as_slice() {
            [k, a, b] => {
                let (Ok(a), Ok(b)) = (a.parse::<i32>(), b.parse::<i32>()) else { continue };
                match *k {
                    "actionpoints" => r.action_points = (a, b),
                    "hitpoints" => r.hit_points = (a, b),
                    "experience" => r.experience = (a, b),
                    _ => {}
                }
            }
            [k, pct] => {
                if let Ok(p) = pct.parse::<u32>() {
                    // `heavy_armament` in soldier_data.txt is the `heavy_armament_specialist` branch.
                    let name = if *k == "heavy_armament" { "heavy_armament_specialist" } else { k };
                    branches.push((name.to_string(), p));
                }
            }
            _ => {}
        }
    }
    (r, branches)
}

fn pretty_weapon_name(cat: &str, allied: bool) -> String {
    match (cat, allied) {
        ("rifle", true) => "M1 Garand Rifle".into(),
        ("rifle", false) => "Gewehr 43 Rifle".into(),
        ("submachinegun", true) => "M1A1 Thompson SMG".into(),
        ("submachinegun", false) => "MP40 SMG".into(),
        ("sniperrifle", true) => "M1903A4 Sniper".into(),
        ("sniperrifle", false) => "Kar98k Sniper".into(),
        ("assaultrifle", true) => "M1918 BAR".into(),
        ("assaultrifle", false) => "StG 44 Assault".into(),
        ("lightmachinegun", true) => "Browning .30 LMG".into(),
        ("lightmachinegun", false) => "MG 42 LMG".into(),
        ("heavymachinegun", true) => "Browning M2 HMG".into(),
        ("heavymachinegun", false) => "MG 42 Tripod".into(),
        ("pistol", true) => "Colt M1911A1".into(),
        ("pistol", false) => "Walther P38".into(),
        ("rocketlauncherheavy", true) => "M1A1 Bazooka".into(),
        ("rocketlauncherheavy", false) => "Panzerschreck".into(),
        ("grenade", true) => "Mk 2 Frag Grenade".into(),
        ("grenade", false) => "Stielhandgranate".into(),
        ("heavygrenade", true) => "Satchel / AT Grenade".into(),
        ("heavygrenade", false) => "Geballte Ladung".into(),
        ("flamethrower", true) => "M2 Flamethrower".into(),
        ("flamethrower", false) => "Flammenwerfer 41".into(),
        ("portablemortar", _) | ("mortar", _) => "60mm Mortar".into(),
        ("mediumtank", true) => "75mm Sherman Gun".into(),
        ("mediumtank", false) => "75mm KwK 42".into(),
        ("heavytank", true) => "76mm Heavy Cannon".into(),
        ("heavytank", false) => "88mm KwK 36".into(),
        ("assaulttank", _) => "75mm StuK 40".into(),
        ("88mmgun", _) => "88mm Flak 36".into(),
        ("antitankgun", _) => "57mm Anti-Tank Gun".into(),
        ("armouredcar", true) => "37mm M6 Gun".into(),
        ("armouredcar", false) => "20mm KwK 30".into(),
        ("radio", true) => "SCR-536 Radio (Artillery)".into(),
        ("radio", false) => "FeldFu Radio (Artillery)".into(),
        ("medikit", _) => "Field Medkit".into(),
        _ => cat.to_string(),
    }
}

fn parse_weapon_file(text: &str, allied: bool) -> HashMap<String, WeaponDef> {
    let mut map = HashMap::new();
    // `bullet_weight` table: `<caliber> <kg per round>` lines after the `bullet_weight` header.
    let mut bullet_weight: HashMap<String, f32> = HashMap::new();
    let mut in_bw = false;
    for line in text.lines() {
        let l = line.trim();
        if l.eq_ignore_ascii_case("bullet_weight") {
            in_bw = true;
            continue;
        }
        if in_bw {
            let t: Vec<&str> = l.split_whitespace().collect();
            match (t.len(), t.first().map(|c| c.parse::<u32>().is_ok())) {
                (2, Some(true)) => {
                    if let Ok(w) = t[1].parse::<f32>() {
                        bullet_weight.insert(t[0].to_string(), w);
                    }
                }
                _ if l.is_empty() && bullet_weight.is_empty() => {}
                _ => in_bw = false,
            }
        }
    }
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty()
            || l.starts_with("This ")
            || l.starts_with("1.")
            || l.starts_with("4.")
            || l.starts_with("7.")
            || l.starts_with("9.")
            || l.starts_with("13.")
            || l.starts_with("15.")
            || l.starts_with("Name ")
            || l.starts_with("max ")
            || l.starts_with("damage ")
            || l.starts_with("explosion ")
            || l.starts_with("minium ")
            || l.starts_with("menu ")
            || l.eq_ignore_ascii_case("allied")
            || l.eq_ignore_ascii_case("axis")
        {
            continue;
        }
        let parts: Vec<&str> = l.split_whitespace().collect();
        if parts.len() < 15 {
            continue;
        }
        let Ok(range) = parts[1].parse::<f32>() else {
            continue;
        };
        let cat = parts[0].to_ascii_lowercase();
        let def = WeaponDef {
            display_name: pretty_weapon_name(&cat, allied),
            category: cat.clone(),
            range,
            max_fire_rate: parts[2].parse().unwrap_or(1),
            burst_rounds: parts[3].parse().unwrap_or(1),
            mag_size: parts[4].parse().unwrap_or(8),
            damage: parts[5].parse().unwrap_or(100.0),
            soldier_factor: parts[6].parse().unwrap_or(1.0),
            vehicle_factor: parts[7].parse().unwrap_or(0.05),
            blast_radius: parts[8].parse().unwrap_or(0.0),
            weight: parts[9].parse().unwrap_or(4.0),
            ammo_weight: bullet_weight.get(parts[10]).copied().unwrap_or(0.0),
            default_ammo: parts[11].parse().unwrap_or(40),
            min_ap: parts[12].parse().unwrap_or(3),
            icon_path: format!("images/gear_pics/{}", parts[13]),
            action_text: parts[14].to_string(),
        };
        map.insert(cat, def);
    }

    // Add Radio & Medkit gear definitions from gears_allies/axis
    map.insert(
        "radio".into(),
        WeaponDef {
            category: "radio".into(),
            display_name: pretty_weapon_name("radio", allied),
            range: 48.0,
            max_fire_rate: 1,
            burst_rounds: 1,
            mag_size: 1,
            damage: 340.0,
            soldier_factor: 1.0,
            vehicle_factor: 1.0,
            blast_radius: 36.0,
            weight: 10.2,
            ammo_weight: 0.0,
            default_ammo: 2,
            min_ap: 8,
            icon_path: if allied {
                "images/gear_pics/icon_sol_us_radio.tc".into()
            } else {
                "images/gear_pics/icon_sol_ger_radio.tc".into()
            },
            action_text: "Strike".into(),
        },
    );
    map.insert(
        "medikit".into(),
        WeaponDef {
            category: "medikit".into(),
            display_name: "Field Medkit".into(),
            range: 6.0,
            max_fire_rate: 1,
            burst_rounds: 1,
            mag_size: 1,
            damage: -65.0, // heals!
            soldier_factor: 1.0,
            vehicle_factor: 0.0,
            blast_radius: 0.0,
            weight: 3.1,
            ammo_weight: 0.0,
            default_ammo: 3,
            min_ap: 5,
            icon_path: "images/gear_pics/icon_sol_medikit.tc".into(),
            action_text: "Heal".into(),
        },
    );

    map
}

fn parse_localization(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for entry in text.split('|') {
        if let Some((k, v)) = entry.split_once(":=") {
            let key = k.trim().to_string();
            let val = v
                .trim()
                .replace("\\t", "   ")
                .replace("\\n", "\n");
            if !key.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

fn pretty_mission_title(file: &str, idx: usize) -> String {
    let titles = [
        "1. Pantelleria — Operation Corkscrew (Jun 1943)",
        "2. Operation Husky — Sicily Landing (Jul 1943)",
        "3. Road to Messina (Aug 1943)",
        "4. Hs 293 — Salerno Glide Bombs (Sep 1943)",
        "5. Monte Cassino Monastery (May 1944)",
        "6. Il Duce's Gold (Jun 1944)",
        "7. The Great Escape (Jun 1944)",
        "8. Secure the Landing — D-Day (Jun 1944)",
        "9. Sneak Through Bocage (Jul 1944)",
        "10. Knock Out — Normandy Push (Jul 1944)",
        "11. Bridge Hunt — Operation Market (Sep 1944)",
        "12. Defend the Bridge (Sep 1944)",
        "13. Sturmpanzer — Ardennes (Dec 1944)",
        "14. Secret Research Centre (Mar 1945)",
    ];
    titles
        .get(idx)
        .map(|s| s.to_string())
        .unwrap_or_else(|| file.replace(".tee", "").replace('_', " "))
}

/// Decodes Windows-1252 (CP1252) bytes used by all 6 official `data.pak` localization tables
/// so typographic ellipsis/quotes/dashes/trademark (`0x85`, `0x91`..`0x99`) never become invalid C1 control chars!
pub fn decode_cp1252(raw: &[u8]) -> String {
    raw.iter()
        .map(|&b| match b {
            0x80 => '€',
            0x82 => '‚',
            0x83 => 'ƒ',
            0x84 => '„',
            0x85 => '…',
            0x86 => '†',
            0x87 => '‡',
            0x88 => 'ˆ',
            0x89 => '‰',
            0x8A => 'Š',
            0x8B => '‹',
            0x8C => 'Œ',
            0x8E => 'Ž',
            0x91 => '‘',
            0x92 => '’',
            0x93 => '“',
            0x94 => '”',
            0x95 => '•',
            0x96 => '–',
            0x97 => '—',
            0x98 => '˜',
            0x99 => '™',
            0x9A => 'š',
            0x9B => '›',
            0x9C => 'œ',
            0x9E => 'ž',
            0x9F => 'Ÿ',
            other => other as char,
        })
        .collect()
}

fn load_strings_for_language(pak: &PakArchive, lang: GameLanguage) -> HashMap<String, String> {
    let (target_hash, hint_idx) = lang.pak_entry_hint();
    if let Some(entry) = pak.entries.get(hint_idx) {
        if entry.hash == target_hash {
            if let Some(raw) = pak.read_index(hint_idx) {
                let txt = decode_cp1252(&raw);
                return parse_localization(&txt);
            }
        }
    }
    // Fallback: locate by exact hash across the full archive
    for (idx, e) in pak.entries.iter().enumerate() {
        if e.hash == target_hash {
            if let Some(raw) = pak.read_index(idx) {
                let txt = decode_cp1252(&raw);
                return parse_localization(&txt);
            }
        }
    }
    // Last fallback: English table
    if lang != GameLanguage::English {
        return load_strings_for_language(pak, GameLanguage::English);
    }
    HashMap::new()
}

fn load_sp_missions(pak: &PakArchive, strings: &HashMap<String, String>) -> Vec<CampaignMissionDef> {
    let mut sp_missions = Vec::new();
    if let Some(camp_txt) = pak.read_text("data/level/sp_campaign/sp_campaign.txt") {
        for line in camp_txt.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with("//") {
                continue;
            }
            let toks: Vec<&str> = l.split_whitespace().collect();
            if toks.len() >= 2 && toks[0].ends_with(".tee") {
                let idx = sp_missions.len();
                let level_file = toks[0].to_string();
                let soldier_count = toks[1].parse::<usize>().unwrap_or(5).clamp(4, 8);
                let preferred_branches: Vec<String> = toks[2..]
                    .iter()
                    .take_while(|&&t| t != "end")
                    .map(|s| s.to_string())
                    .collect();

                let brief_path = format!(
                    "data/textfile/briefing/sp_level{}_textscreen.txt",
                    idx + 1
                );
                let mut title = pretty_mission_title(&level_file, idx);
                let mut briefing = format!(
                    "Advance through enemy territory in {} and neutralize Axis resistance.",
                    title
                );
                if let Some(bfile) = pak.read_text(&brief_path) {
                    for tok in bfile.split(|c: char| c.is_whitespace() || c == '<' || c == '>') {
                        if tok.starts_with("id_") {
                            if let Some(val) = strings.get(tok) {
                                if val.len() > 60 {
                                    briefing = val.replace("\\n", "\n");
                                } else if !val.is_empty()
                                    && title.starts_with(&format!("{}.", idx + 1))
                                {
                                    title = format!("{}. {}", idx + 1, val);
                                }
                            }
                        }
                    }
                }

                sp_missions.push(CampaignMissionDef {
                    index: idx,
                    level_file,
                    title,
                    briefing,
                    briefing_map_tc: format!("images/level_maps/sp{}_briefing.tc", idx + 1),
                    soldier_count,
                    preferred_branches,
                });
            }
        }
    }
    sp_missions
}

/// Fills each skirmish map's name and briefing from the original briefing screen
/// (`<header id>`, `<text id>` situation, the two campaign-branch `<tag>` texts, `<text id>` history).
/// The branch texts belong to the original multiplayer campaign and are left out.
fn apply_mp_texts(pak: &PakArchive, strings: &HashMap<String, String>, maps: &mut [SkirmishMapDef]) {
    for (i, m) in maps.iter_mut().enumerate() {
        let Some(t) = pak.read_text(&format!("data/textfile/briefing/mp_level{}_textscreen_allies.txt", i + 1)) else {
            continue;
        };
        let ids: Vec<&str> = t
            .split(|c: char| c.is_whitespace() || c == '<' || c == '>')
            .filter(|tok| tok.starts_with("id_"))
            .collect();
        let get = |k: Option<&&str>| k.and_then(|k| strings.get(*k)).map(|v| v.replace("\\n", "\n").replace('\r', ""));
        if let Some(name) = get(ids.first()).filter(|n| !n.trim().is_empty()) {
            m.name = name.trim().to_string();
        }
        let parts: Vec<String> = [get(ids.get(1)), if ids.len() > 2 { get(ids.last()) } else { None }]
            .into_iter()
            .flatten()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        m.briefing = parts.join("\n\n");
    }
}

fn load_bootcamp_tips(pak: &PakArchive, strings: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut bootcamp_tips = Vec::new();
    for idx in 0..18 {
        let bpath = format!("data/textfile/bootcamp/message_{}.txt", idx);
        let mut header = format!("TACTICAL TIP #{}", idx + 1);
        let mut body_parts = Vec::new();
        if let Some(txt) = pak.read_text(&bpath) {
            let mut prev_tag = "";
            for tok in txt.split(|c: char| c.is_whitespace() || c == '<' || c == '>') {
                if tok.is_empty() {
                    continue;
                }
                if tok == "header" || tok == "text" {
                    prev_tag = tok;
                } else if tok.starts_with("id_") {
                    if let Some(val) = strings.get(tok) {
                        if prev_tag == "header" {
                            header = val.clone();
                        } else {
                            body_parts.push(val.replace(['\r', '\n'], " "));
                        }
                    }
                }
            }
        }
        bootcamp_tips.push((header, body_parts.join(" ")));
    }
    bootcamp_tips
}

fn load_quotes(pak: &PakArchive, strings: &HashMap<String, String>) -> Vec<String> {
    let mut quotes = Vec::new();
    let txt = pak
        .read_text("data/textfile/loadscreen/quotes.txt")
        .or_else(|| pak.read_text("./data/textfile/loadscreen/quotes.txt"));
    if let Some(txt) = txt {
        for line in txt.lines() {
            let key = line.trim();
            if key.starts_with("id_") {
                // Exclude N-Gage physical keypad hints (`id_0185..=id_0192`, e.g. "Press *", "Press 5")
                // that contradict PC controls — keep only authentic WWII historical quotes!
                if let Some(num) = key.strip_prefix("id_").and_then(|s| s.parse::<u32>().ok()) {
                    if (185..=192).contains(&num) {
                        continue;
                    }
                }
                if let Some(q) = strings.get(key) {
                    let clean = q.replace(['\r', '\n'], " ").trim().to_string();
                    if !clean.is_empty() {
                        quotes.push(clean);
                    }
                }
            }
        }
    }
    quotes
}

impl GameDatabase {
    pub fn load(pak: &PakArchive) -> Self {
        Self::load_with_language(pak, GameLanguage::English)
    }

    pub fn set_language(&mut self, pak: &PakArchive, lang: GameLanguage) {
        self.language = lang;
        self.strings = load_strings_for_language(pak, lang);
        self.sp_missions = load_sp_missions(pak, &self.strings);
        self.bootcamp_tips = load_bootcamp_tips(pak, &self.strings);
        self.loadscreen_quotes = load_quotes(pak, &self.strings);
        apply_mp_texts(pak, &self.strings, &mut self.mp_maps);
    }

    /// Looks up an official translated UI string from `data.pak` (with clean fallback to `key`).
    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings
            .get(key)
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(key)
    }

    /// Clean localized display name for soldier branches & vehicle classes (eliminates raw `snake_case` in HUD!).
    pub fn branch_display_name(&self, branch: &str) -> String {
        let low = branch.to_ascii_lowercase();
        let (pt, es, fr, de, it, en) = match low.as_str() {
            "ranger" => ("Ranger", "Ranger", "Ranger", "Ranger", "Ranger", "Ranger"),
            "sniper" => ("Atirador", "Francotirador", "Tireur d'élite", "Scharfschütze", "Cecchino", "Sniper"),
            "medic" => ("Médico", "Médico", "Médecin", "Sanitäter", "Medico", "Medic"),
            "heavy_armament_specialist" | "bazooka" => (
                "Armas Pesadas",
                "Armas Pesadas",
                "Armes Lourdes",
                "Schwere Waffen",
                "Armi Pesanti",
                "Heavy Weapons",
            ),
            "radio_operator" => (
                "Operador Rádio",
                "Operador Radio",
                "Opérateur Radio",
                "Funker",
                "Operatore Radio",
                "Radio Operator",
            ),
            "submachinegunner" => ("Submetralhadora", "Subfusilero", "Mitraillette", "MP-Schütze", "Mitragliere", "Assault SMG"),
            "rifleman" => ("Fuzileiro", "Fusilero", "Fusilier", "Schütze", "Fuciliere", "Rifleman"),
            "pistoleer" => ("Oficial", "Oficial", "Officier", "Offizier", "Ufficiale", "Officer"),
            "flamer" => ("Lança-Chamas", "Lanzallamas", "Lance-Flammes", "Flammenwerfer", "Lanciafiamme", "Flamethrower"),
            "scientist" => ("Cientista", "Científico", "Scientifique", "Wissenschaftler", "Scienziato", "Scientist"),
            "mediumtank" => ("Tanque Médio", "Tanque Medio", "Char Moyen", "Mittl. Panzer", "Carro Medio", "Medium Tank"),
            "heavytank" => ("Tanque Pesado", "Tanque Pesado", "Char Lourd", "Schw. Panzer", "Carro Pesante", "Heavy Tank"),
            "assaulttank" => ("Canhão de Assalto", "Cañón de Asalto", "Canon d'Assaut", "Sturmgeschütz", "Cannone d'Assalto", "Assault Gun"),
            "88mmgun" => ("Canhão 88mm", "Cañón 88mm", "Canon 88mm", "88mm Flak", "Cannone 88mm", "88mm Flak Gun"),
            "antitankgun" => ("Canhão Antitanque", "Cañón Antitanque", "Canon Antichar", "Panzerabwehr", "Cannone Anticarro", "Anti-Tank Gun"),
            "heavymachinegun" => ("Metralhadora Pes.", "Ametralladora Pes.", "Mitrailleuse Lourde", "Schweres MG", "Mitragliatrice Pes.", "Heavy MG"),
            "mortar" | "portablemortar" => ("Morteiro", "Mortero", "Mortier", "Mörser", "Mortaio", "Mortar"),
            _ => {
                return branch.replace('_', " ");
            }
        };
        match self.language {
            GameLanguage::Portuguese => pt,
            GameLanguage::Spanish => es,
            GameLanguage::French => fr,
            GameLanguage::German => de,
            GameLanguage::Italian => it,
            GameLanguage::English => en,
        }
        .to_string()
    }

    pub fn load_with_language(pak: &PakArchive, language: GameLanguage) -> Self {
        let allies_txt = pak
            .read_text("data/weapons/weaponinfo_allies.txt")
            .unwrap_or_default();
        let axis_txt = pak
            .read_text("data/weapons/weaponinfo_axis.txt")
            .unwrap_or_default();
        let weapons_allies = parse_weapon_file(&allies_txt, true);
        let weapons_axis = parse_weapon_file(&axis_txt, false);

        // Branches of service
        let mut branches = HashMap::new();
        if let Some(btxt) = pak.read_text("data/weapons/branchesofservices.txt") {
            for line in btxt.lines() {
                let toks: Vec<&str> = line.split_whitespace().collect();
                if toks.len() >= 2 && toks.last() == Some(&"end") {
                    let bname = toks[0].to_string();
                    let mut loadout = Vec::new();
                    let mut i = 1;
                    while i + 1 < toks.len() - 1 {
                        let wcat = toks[i].to_ascii_lowercase();
                        let ammo = toks[i + 1].parse::<u32>().unwrap_or(10);
                        loadout.push((wcat, ammo));
                        i += 2;
                    }
                    branches.insert(bname, loadout);
                }
            }
        }

        // Load official localization strings for chosen language (`English`, `Português`, `Español`, `Français`, `Deutsch`, `Italiano`)!
        let strings = load_strings_for_language(pak, language);

        // SP Campaign missions (titles & briefings translated directly from `data.pak`!)
        let sp_missions = load_sp_missions(pak, &strings);

        // Parse `data/level/reserves.txt` for exact air strike counts & MP reinforcement intervals!
        let mut reserves = HashMap::new();
        if let Some(rtxt) = pak.read_text("data/level/reserves.txt") {
            let lines: Vec<&str> = rtxt.lines().map(|l| l.trim()).collect();
            let mut li = 0usize;
            while li < lines.len() {
                let l = lines[li];
                if l.is_empty() || l.starts_with("//") {
                    li += 1;
                    continue;
                }
                let toks: Vec<&str> = l.split_whitespace().collect();
                if toks.len() >= 5 && toks[0].ends_with(".tee") {
                    reserves.insert(
                        toks[0].to_ascii_lowercase(),
                        LevelReserveConfig {
                            reserve_turns_allies: toks[1].parse().unwrap_or(4),
                            reserve_turns_axis: toks[2].parse().unwrap_or(4),
                            airstrikes_allies: toks[3].parse().unwrap_or(-1),
                            airstrikes_axis: toks[4].parse().unwrap_or(-1),
                        },
                    );
                    li += 1;
                } else if toks.len() >= 3 && toks[0].ends_with(".tee") {
                    let mut air_a = 0i32;
                    let mut air_x = 1i32;
                    if let Some(next_l) = lines.get(li + 1) {
                        let nt: Vec<&str> = next_l.split_whitespace().collect();
                        if nt.len() >= 2 {
                            air_a = nt[0].parse().unwrap_or(0);
                            air_x = nt[1].parse().unwrap_or(1);
                        }
                    }
                    reserves.insert(
                        toks[0].to_ascii_lowercase(),
                        LevelReserveConfig {
                            reserve_turns_allies: toks[1].parse().unwrap_or(1),
                            reserve_turns_axis: toks[2].parse().unwrap_or(1),
                            airstrikes_allies: air_a,
                            airstrikes_axis: air_x,
                        },
                    );
                    li += 5;
                } else {
                    li += 1;
                }
            }
        }

        // MP / Skirmish maps (12 classic maps!)
        let mp_defs = [
            ("mp1_primasole.tee", "Primasole Bridge (Sicily)", "images/level_icons/mp-1-1.tc"),
            ("mp2_gerbini.tee", "Gerbini Airfield (Sicily)", "images/level_icons/mp-1-2.tc"),
            ("mp3_adrano.tee", "Adrano Mountain Town", "images/level_icons/mp-1-3.tc"),
            ("mp4_salerno.tee", "Salerno Beachhead", "images/level_icons/mp-2-1.tc"),
            ("mp5_monte_cassino.tee", "Monte Cassino Ruins", "images/level_icons/mp-2-2.tc"),
            ("mp6_velletri.tee", "Velletri Crossroads", "images/level_icons/mp-2-3.tc"),
            ("mp7_utah.tee", "Utah Beach (Normandy)", "images/level_icons/mp-3-1.tc"),
            ("mp8_chefdupont.tee", "Chef-du-Pont Causeway", "images/level_icons/mp-3-2.tc"),
            ("mp9_Fortduroule.tee", "Fort du Roule", "images/level_icons/mp-3-3.tc"),
            ("mp10_bastogne.tee", "Bastogne Forest (Bulge)", "images/level_icons/mp-4-1.tc"),
            ("mp11_schmidt_dam.tee", "Schmidt Dam (Hürtgen)", "images/level_icons/mp-4-2.tc"),
            ("mp12_remagen.tee", "Ludendorff Bridge (Remagen)", "images/level_icons/mp-4-3.tc"),
        ];
        let mp_maps = mp_defs
            .into_iter()
            .enumerate()
            .map(|(i, (f, n, ic))| SkirmishMapDef {
                level_file: f.into(),
                name: n.into(),
                icon_tc: ic.into(),
                briefing: String::new(),
                briefing_map_tc: format!("images/level_maps/mp{}_briefing.tc", i + 1),
            })
            .collect::<Vec<_>>();
        let mut mp_maps = mp_maps;
        apply_mp_texts(pak, &strings, &mut mp_maps);

        // Load authentic soldier name pools from soldierpool/
        let nation_specs = [
            ("U.S.A.", "usa", "images/flags/Flag-us.tc", "American"),
            ("England", "england", "images/flags/Flag-eng.tc", "British"),
            ("Canada", "canada", "images/flags/Flag-can.tc", "Canadian"),
            ("Scotland", "scotland", "images/flags/Flag-sco.tc", "Scottish"),
            ("Australia", "australia", "images/flags/Flag-aus.tc", "Australian"),
            ("France", "france", "images/flags/Flag-fra.tc", "French"),
            ("Poland", "poland", "images/flags/Flag-pol.tc", "Polish"),
            ("Wales", "wales", "images/flags/Flag-wal.tc", "Welsh"),
            ("New Zealand", "new_zealand", "images/flags/Flag-newz.tc", "NewZealand"),
            ("Germany", "germany", "images/flags/Flag-ger.tc", "German"),
            ("Italy", "italy", "images/flags/Flag-ita.tc", "Italian"),
        ];
        let mut nations = Vec::new();
        for (name, prefix, flag, voice) in nation_specs {
            let load_list = |suffix: &str| -> Vec<String> {
                pak.read_text(&format!("soldierpool/{}_{}.txt", prefix, suffix))
                    .map(|t| {
                        t.lines()
                            .map(|l| l.trim().to_string())
                            .filter(|l| !l.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut first = load_list("first_names");
            let mut family = load_list("family_names");
            let mut birth = load_list("birth_places");
            if first.is_empty() {
                first = vec!["John".into(), "James".into(), "Robert".into(), "William".into(), "Thomas".into(), "Frank".into()];
            }
            if family.is_empty() {
                family = vec!["Miller".into(), "Smith".into(), "Davis".into(), "Wilson".into(), "Moore".into(), "Taylor".into()];
            }
            if birth.is_empty() {
                birth = vec!["Chicago".into(), "Boston".into(), "London".into()];
            }
            nations.push(NationPool {
                name: name.into(),
                flag_tc: flag.into(),
                voice_dir: voice.into(),
                first_names: first,
                family_names: family,
                birth_places: birth,
            });
        }

        // Load exact MP default branches from `data/level/mp_default_branches_*.txt`
        let parse_mp_branches = |path: &str| -> HashMap<String, Vec<String>> {
            let mut m = HashMap::new();
            if let Some(txt) = pak.read_text(path) {
                for line in txt.lines() {
                    let toks: Vec<&str> = line.split_whitespace().collect();
                    if toks.len() >= 2 && toks[0].to_ascii_lowercase().ends_with(".tee") {
                        let fname = toks[0]
                            .rsplit('/')
                            .next()
                            .unwrap_or(toks[0])
                            .to_ascii_lowercase();
                        let brs: Vec<String> = toks[1..]
                            .iter()
                            .take_while(|&&t| t != "end")
                            .map(|s| s.to_string())
                            .collect();
                        m.insert(fname, brs);
                    }
                }
            }
            m
        };
        let mp_branches_allies = parse_mp_branches("data/level/mp_default_branches_allies.txt");
        let mp_branches_axis = parse_mp_branches("data/level/mp_default_branches_axis.txt");

        // Load exact 18 BootCamp tactical tips (`data/textfile/bootcamp/message_0..17.txt`)
        let bootcamp_tips = load_bootcamp_tips(pak, &strings);

        // Load all 26 official aerial tactical battle maps (`data/level/ingame_levelmaps.txt`: tee_file, tc_file, valid_height_px)
        let mut ingame_levelmaps = HashMap::new();
        if let Some(txt) = pak.read_text("data/level/ingame_levelmaps.txt") {
            for line in txt.lines() {
                let toks: Vec<&str> = line.split_whitespace().collect();
                if toks.len() >= 2 && toks[0].to_ascii_lowercase().ends_with(".tee") {
                    let key = toks[0].rsplit('/').next().unwrap_or(toks[0]).to_ascii_lowercase();
                    let valid_h = toks.get(2).and_then(|s| s.parse::<u16>().ok()).unwrap_or(256);
                    ingame_levelmaps.insert(key, (format!("images/level_maps/ingame/{}", toks[1]), valid_h));
                }
            }
        }

        // Load authentic operation dates & theaters (`data/level/level_time.txt`)
        let mut level_times = HashMap::new();
        if let Some(txt) = pak.read_text("data/level/level_time.txt") {
            for line in txt.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with("//") {
                    continue;
                }
                let toks: Vec<&str> = l.split_whitespace().collect();
                if toks.len() >= 2 && toks[0].to_ascii_lowercase().ends_with(".tee") {
                    let key = toks[0].rsplit('/').next().unwrap_or(toks[0]).to_ascii_lowercase();
                    level_times.insert(key, toks[1].replace('_', " "));
                }
            }
        }

        // Load authentic WWII historical quotes (`data/textfile/loadscreen/quotes.txt` -> `id_0181..0195`)
        let loadscreen_quotes = load_quotes(pak, &strings);
        let soldier_data = pak
            .read_text("soldierpool/soldier_data.txt")
            .map(|t| parse_soldier_data(&t))
            .unwrap_or_else(|| (SoldierRanges::default(), vec![("ranger".into(), 100)]));

        Self {
            language,
            weapons_allies,
            weapons_axis,
            branches,
            sp_missions,
            mp_maps,
            mp_branches_allies,
            mp_branches_axis,
            reserves,
            bootcamp_tips,
            ingame_levelmaps,
            level_times,
            loadscreen_quotes,
            strings,
            nations,
            rules: pak.read_text("data/database.txt").map(|t| parse_database_rules(&t)).unwrap_or_default(),
            soldier_ranges: soldier_data.0,
            recruit_branches: soldier_data.1,
        }
    }
}
