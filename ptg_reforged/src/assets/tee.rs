#[derive(Clone, Debug)]
pub struct TerrainVertex {
    pub x: i16,
    pub y: i16,
    pub u: i16,
    pub v: i16,
}

#[derive(Clone, Debug)]
pub struct GroundMesh {
    pub tex_id: usize,
    pub layer: u32,
    pub indices: Vec<u16>,
    pub vertices: Vec<TerrainVertex>,
}

#[derive(Clone, Debug)]
pub struct NavTriangle {
    pub n: [u16; 3],
    pub v: [u16; 3],
    pub obj_id: u16,
    pub terrain_type: u16,
}

#[derive(Clone, Debug)]
pub struct MapObjectInstance {
    pub instance_id: u16,
    pub eob_id: u32,
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub hp: u32,
    pub tag: u32,
    pub flags: u8,
}

#[derive(Clone, Debug)]
pub struct UnitSpawnEntry {
    pub unit_type: String,
    pub exp: i32,
    pub amo_min: i32, // Exact number of soldiers of this sub-type to spawn in the group!
    pub amo_max: i32,
    pub gre_min: i32,
    pub gre_max: i32,
    pub ap_min: i32,
    pub ap_max: i32,
    pub hp_min: i32,
    pub hp_max: i32,
}

#[derive(Clone, Debug)]
pub struct UnitSpawnConfig {
    pub instance_id: u32,
    pub entries: Vec<UnitSpawnEntry>,
    pub vehicle_instance_id: i32, // Parsed from `ai ... veh <id>`; -1 if on foot
    // First-entry summary fields kept for convenience
    pub unit_type: String,
    pub exp: i32,
    pub ammo_min: i32,
    pub ammo_max: i32,
    pub gre_min: i32,
    pub gre_max: i32,
    pub ap_min: i32,
    pub ap_max: i32,
    pub hp_min: i32,
    pub hp_max: i32,
    pub raw_text: String,
}

#[derive(Clone, Debug)]
pub struct AiOrderCmd {
    pub cmd_type: i32,
    pub group_id: u32,
    pub target_x: f32,
    pub target_y: f32,
    pub radius: f32,
    pub target_group: u32,
    pub waypoints: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct LevelTrigger {
    pub trigger_type: u8, // 1 = box region, 2 = global/object condition
    pub target_tag: u16,  // `a`: instance tag referenced by `hp<=maxhp/3*2` etc.
    pub id: u16,          // `b`: editor sequence ID
    pub region: Option<(i16, i16, i16, i16)>,
    pub condition: String,
    pub action: String,
}

/// Decoded Pathway to Glory `.tee` quadtree terrain heightfield (`2048x2048` covering visual space
/// `vx in [-2048..2048]`, `vy_vis in [-2048..2048]` at `2.0` visual pixels per cell).
/// Stores exact authored 3D elevation for every trench, circular dugout pit, crater, coastline & cliff!
#[derive(Clone, Debug)]
pub struct HeightQuadNode {
    pub sub_sz: u16,
    pub vals: [u8; 5], // [N, W, C, E, S]
    pub mask: u8,      // bit3=TL, bit2=TR, bit1=BL, bit0=BR
}

#[derive(Clone, Debug)]
pub struct TerrainHeightQuadtree {
    pub stride: u32,
    pub root_corners: [u8; 4], // [TL, TR, BL, BR]
    pub nodes: Vec<HeightQuadNode>,
}

impl TerrainHeightQuadtree {
    pub fn parse(stride: u32, data: &[u8]) -> Option<Self> {
        if stride < 16 || data.len() < 12 || !(data.len() - 4).is_multiple_of(8) {
            return None;
        }
        let n_nodes = (data.len() - 4) / 8;
        let root_corners = [data[3], data[2], data[1], data[0]];
        let mut nodes = Vec::with_capacity(n_nodes);
        for i in 0..n_nodes {
            let off = 4 + i * 8;
            let sub_sz = u16::from_be_bytes([data[off], data[off + 1]]);
            nodes.push(HeightQuadNode {
                sub_sz,
                vals: [
                    data[off + 2],
                    data[off + 3],
                    data[off + 4],
                    data[off + 5],
                    data[off + 6],
                ],
                mask: data[off + 7],
            });
        }
        if nodes.first().map(|n| n.sub_sz as usize) != Some(n_nodes) {
            return None;
        }
        Some(Self {
            stride,
            root_corners,
            nodes,
        })
    }

    /// Exact O(log N) bilinear height sample in visual coordinates `(vx = wx, vy_vis = wy * ISO_Y)`.
    pub fn sample_visual(&self, vx: f32, vy_vis: f32) -> f32 {
        let s = self.stride as f32;
        let qx = ((vx + s) * 0.5).clamp(0.0, s - 0.001);
        let qy = ((vy_vis + s) * 0.5).clamp(0.0, s - 0.001);
        let mut nidx = 0usize;
        let mut x0 = 0.0f32;
        let mut y0 = 0.0f32;
        let mut size = s;
        let mut htl = self.root_corners[0] as f32;
        let mut htr = self.root_corners[1] as f32;
        let mut hbl = self.root_corners[2] as f32;
        let mut hbr = self.root_corners[3] as f32;

        loop {
            let Some(node) = self.nodes.get(nidx) else {
                return (htl + htr + hbl + hbr) * 0.25;
            };
            let hn = node.vals[0] as f32;
            let hw = node.vals[1] as f32;
            let hc = node.vals[2] as f32;
            let he = node.vals[3] as f32;
            let hs = node.vals[4] as f32;
            let half = size * 0.5;
            let right = qx >= x0 + half;
            let bottom = qy >= y0 + half;
            let qi = if bottom { 2usize } else { 0usize } + if right { 1usize } else { 0usize };
            let target_bit = 3 - qi;
            let (qtl, qtr, qbl, qbr) = match qi {
                0 => (htl, hn, hw, hc),
                1 => {
                    x0 += half;
                    (hn, htr, hc, he)
                }
                2 => {
                    y0 += half;
                    (hw, hc, hbl, hs)
                }
                _ => {
                    x0 += half;
                    y0 += half;
                    (hc, he, hs, hbr)
                }
            };
            if (node.mask & (1 << target_bit)) != 0 {
                let mut cur = nidx + 1;
                for prev_qi in 0..qi {
                    let prev_bit = 3 - prev_qi;
                    if (node.mask & (1 << prev_bit)) != 0 {
                        if let Some(cn) = self.nodes.get(cur) {
                            cur += cn.sub_sz as usize;
                        } else {
                            break;
                        }
                    }
                }
                nidx = cur;
                size = half;
                htl = qtl;
                htr = qtr;
                hbl = qbl;
                hbr = qbr;
            } else {
                let fx = ((qx - x0) / half.max(1e-4)).clamp(0.0, 1.0);
                let fy = ((qy - y0) / half.max(1e-4)).clamp(0.0, 1.0);
                return (qtl * (1.0 - fx) + qtr * fx) * (1.0 - fy)
                    + (qbl * (1.0 - fx) + qbr * fx) * fy;
            }
        }
    }

    pub fn sample_world(&self, wx: f32, wy: f32) -> f32 {
        self.sample_visual(wx, wy * std::f32::consts::FRAC_1_SQRT_2)
    }

    /// Returns positive sunken depth (`> 0.0`) inside both narrow trenches (`r~18px`) AND wide
    /// circular dugout pits / shell craters (`r~42px`) by taking the higher of two concentric rim rings.
    pub fn trench_depth_world(&self, wx: f32, wy: f32) -> f32 {
        let iso = std::f32::consts::FRAC_1_SQRT_2;
        let vx = wx;
        let vy = wy * iso;
        let h0 = self.sample_visual(vx, vy);
        let ring_avg = |rx: f32, ry: f32| -> f32 {
            let dx = rx * iso;
            let dy = ry * iso;
            let pts = [
                (-rx, 0.0),
                (rx, 0.0),
                (0.0, -ry),
                (0.0, ry),
                (-dx, -dy),
                (dx, -dy),
                (-dx, dy),
                (dx, dy),
            ];
            let mut s = 0.0f32;
            for (ox, oy) in pts {
                s += self.sample_visual(vx + ox, vy + oy);
            }
            s * 0.125
        };
        let rim = ring_avg(18.0, 14.0).max(ring_avg(44.0, 32.0));
        (rim - h0).max(0.0)
    }
}

#[derive(Clone, Debug)]
pub struct TeeLevel {
    pub filename: String,
    pub min_x: i16,
    pub min_y: i16,
    pub max_x: i16,
    pub max_y: i16,
    pub textures: Vec<String>, // mapped to "textures/<stem>.tc"
    pub raw_tex_names: Vec<String>,
    pub ground_meshes: Vec<GroundMesh>,
    pub nav_verts: Vec<(i16, i16)>,
    pub nav_tris: Vec<NavTriangle>,
    pub veh_nav_verts: Vec<(i16, i16)>,
    pub veh_nav_tris: Vec<NavTriangle>,
    pub heightmap: Option<TerrainHeightQuadtree>,
    pub object_catalog: Vec<String>, // e.g. "pantelleria/lighthouse/lighthouse"
    pub instances: Vec<MapObjectInstance>,
    pub unit_configs: Vec<UnitSpawnConfig>,
    pub triggers: Vec<LevelTrigger>,
    /// Authentic 100-slot binary AI Order Table indexed by 0-based trigger index (`tidx`).
    pub ai_orders: Vec<Vec<AiOrderCmd>>,
}

fn r_i32(d: &[u8], p: &mut usize) -> Option<i32> {
    Some(r_u32(d, p)? as i32)
}

fn r_u16(d: &[u8], p: &mut usize) -> Option<u16> {
    if *p + 2 > d.len() {
        return None;
    }
    let v = u16::from_le_bytes([d[*p], d[*p + 1]]);
    *p += 2;
    Some(v)
}
fn r_i16(d: &[u8], p: &mut usize) -> Option<i16> {
    Some(r_u16(d, p)? as i16)
}
fn r_u32(d: &[u8], p: &mut usize) -> Option<u32> {
    if *p + 4 > d.len() {
        return None;
    }
    let v = u32::from_le_bytes([d[*p], d[*p + 1], d[*p + 2], d[*p + 3]]);
    *p += 4;
    Some(v)
}

fn parse_unit_config(instance_id: u32, text: &str) -> UnitSpawnConfig {
    let mut entries = Vec::new();
    let mut vehicle_instance_id = -1i32;

    for raw_line in text.lines() {
        let tokens: Vec<&str> = raw_line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        if tokens[0].eq_ignore_ascii_case("ai") {
            let mut i = 1;
            while i < tokens.len() {
                if tokens[i].eq_ignore_ascii_case("veh") && i + 1 < tokens.len() {
                    vehicle_instance_id = tokens[i + 1].parse().unwrap_or(-1);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        let mut entry = UnitSpawnEntry {
            unit_type: tokens[0].to_string(),
            exp: 0,
            amo_min: 1,
            amo_max: 1,
            gre_min: 0,
            gre_max: 0,
            ap_min: 12,
            ap_max: 15,
            hp_min: 80,
            hp_max: 100,
        };
        let mut i = 1;
        while i < tokens.len() {
            match tokens[i] {
                "exp" if i + 1 < tokens.len() => {
                    entry.exp = tokens[i + 1].parse().unwrap_or(0);
                    i += 2;
                }
                "amo" if i + 2 < tokens.len() => {
                    entry.amo_min = tokens[i + 1].parse().unwrap_or(1);
                    entry.amo_max = tokens[i + 2].parse().unwrap_or(1);
                    i += 3;
                }
                "gre" if i + 2 < tokens.len() => {
                    let g0 = tokens[i + 1].parse().unwrap_or(0);
                    let g1 = tokens[i + 2].parse().unwrap_or(0);
                    entry.gre_min = g0.min(g1);
                    entry.gre_max = g0.max(g1);
                    i += 3;
                }
                "ap" if i + 2 < tokens.len() => {
                    let a0 = tokens[i + 1].parse().unwrap_or(12);
                    let a1 = tokens[i + 2].parse().unwrap_or(15);
                    // In sp11_bridge_hunt.tee some entries use `ap 0 0` to mean default AP!
                    if a0 > 0 || a1 > 0 {
                        entry.ap_min = a0;
                        entry.ap_max = a1.max(a0);
                    }
                    i += 3;
                }
                "hp" if i + 2 < tokens.len() => {
                    let h0 = tokens[i + 1].parse().unwrap_or(80);
                    let h1 = tokens[i + 2].parse().unwrap_or(100);
                    // In sp11_bridge_hunt.tee some entries use `hp 0 0` to mean default HP!
                    if h0 > 0 || h1 > 0 {
                        entry.hp_min = h0;
                        entry.hp_max = h1.max(h0);
                    }
                    i += 3;
                }
                _ => i += 1,
            }
        }
        entries.push(entry);
    }

    let first = entries.first().cloned().unwrap_or(UnitSpawnEntry {
        unit_type: "german_rifleman".to_string(),
        exp: 0,
        amo_min: 1,
        amo_max: 1,
        gre_min: 0,
        gre_max: 0,
        ap_min: 12,
        ap_max: 15,
        hp_min: 80,
        hp_max: 100,
    });

    UnitSpawnConfig {
        instance_id,
        entries,
        vehicle_instance_id,
        unit_type: first.unit_type,
        exp: first.exp,
        ammo_min: first.amo_min,
        ammo_max: first.amo_max,
        gre_min: first.gre_min,
        gre_max: first.gre_max,
        ap_min: first.ap_min,
        ap_max: first.ap_max,
        hp_min: first.hp_min,
        hp_max: first.hp_max,
        raw_text: text.to_string(),
    }
}

impl TeeLevel {
    pub fn parse(filename: &str, d: &[u8]) -> Option<Self> {
        if d.len() < 32 || &d[0..14] != b"TEE_FILE_0000\0" {
            return None;
        }
        let mut p = 14usize;
        let min_x = r_i16(d, &mut p)?;
        let min_y = r_i16(d, &mut p)?;
        let max_x = r_i16(d, &mut p)?;
        let max_y = r_i16(d, &mut p)?;
        let _unk = r_i16(d, &mut p)?;
        let ntex = d[p] as usize;
        p += 1;

        let mut textures = Vec::with_capacity(ntex);
        let mut raw_tex_names = Vec::with_capacity(ntex);
        for _ in 0..ntex {
            if p + 32 > d.len() {
                return None;
            }
            let slice = &d[p..p + 32];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(32);
            let raw = String::from_utf8_lossy(&slice[..end]).to_string();
            let stem = raw
                .strip_suffix(".png")
                .or_else(|| raw.strip_suffix(".jpg"))
                .or_else(|| raw.strip_suffix(".tga"))
                .unwrap_or(&raw);
            textures.push(format!("textures/{}.tc", stem));
            raw_tex_names.push(raw);
            p += 32;
        }

        let n_ground = r_u32(d, &mut p)? as usize;
        let _n_detail = r_u32(d, &mut p)? as usize;

        let mut ground_meshes = Vec::with_capacity(n_ground);
        for _ in 0..n_ground {
            let tex_id = r_u32(d, &mut p)? as usize;
            let nv = r_u32(d, &mut p)? as usize;
            let ni = r_u32(d, &mut p)? as usize;
            let layer = r_u32(d, &mut p)?;
            let _u2 = r_u32(d, &mut p)?;

            let mut indices = Vec::with_capacity(ni);
            for _ in 0..ni {
                indices.push(r_u16(d, &mut p)?);
            }
            let mut vertices = Vec::with_capacity(nv);
            for _ in 0..nv {
                let x = r_i16(d, &mut p)?;
                let y = r_i16(d, &mut p)?;
                let u = r_i16(d, &mut p)?;
                let v = r_i16(d, &mut p)?;
                vertices.push(TerrainVertex { x, y, u, v });
            }
            ground_meshes.push(GroundMesh {
                tex_id,
                layer,
                indices,
                vertices,
            });
        }

        // Navmesh 1 (Infantry)
        let nv1 = r_u32(d, &mut p)? as usize;
        let mut nav_verts = Vec::with_capacity(nv1);
        for _ in 0..nv1 {
            nav_verts.push((r_i16(d, &mut p)?, r_i16(d, &mut p)?));
        }
        let nt1 = r_u32(d, &mut p)? as usize;
        let mut nav_tris = Vec::with_capacity(nt1);
        for _ in 0..nt1 {
            let n0 = r_u16(d, &mut p)?;
            let n1 = r_u16(d, &mut p)?;
            let n2 = r_u16(d, &mut p)?;
            let v0 = r_u16(d, &mut p)?;
            let v1 = r_u16(d, &mut p)?;
            let v2 = r_u16(d, &mut p)?;
            let obj_id = r_u16(d, &mut p)?;
            let terrain_type = r_u16(d, &mut p)?;
            nav_tris.push(NavTriangle {
                n: [n0, n1, n2],
                v: [v0, v1, v2],
                obj_id,
                terrain_type,
            });
        }

        // Navmesh 2 (Vehicles — keeps tanks & halftracks out of houses & narrow infantry alleys!)
        let nv2 = r_u32(d, &mut p)? as usize;
        let mut veh_nav_verts = Vec::with_capacity(nv2);
        for _ in 0..nv2 {
            veh_nav_verts.push((r_i16(d, &mut p)?, r_i16(d, &mut p)?));
        }
        let nt2 = r_u32(d, &mut p)? as usize;
        let mut veh_nav_tris = Vec::with_capacity(nt2);
        for _ in 0..nt2 {
            let n0 = r_u16(d, &mut p)?;
            let n1 = r_u16(d, &mut p)?;
            let n2 = r_u16(d, &mut p)?;
            let v0 = r_u16(d, &mut p)?;
            let v1 = r_u16(d, &mut p)?;
            let v2 = r_u16(d, &mut p)?;
            let obj_id = r_u16(d, &mut p)?;
            let terrain_type = r_u16(d, &mut p)?;
            veh_nav_tris.push(NavTriangle {
                n: [n0, n1, n2],
                v: [v0, v1, v2],
                obj_id,
                terrain_type,
            });
        }

        // Quadtree 3D Terrain Heightfield (stores authentic trench pits, cliffs, hills & crater depth!)
        let g_stride = r_u32(d, &mut p)?;
        let g_len = r_u32(d, &mut p)? as usize;
        let heightmap = d
            .get(p..p + g_len)
            .and_then(|slice| TerrainHeightQuadtree::parse(g_stride, slice));
        p += g_len;

        // Object catalog
        let n_types = r_u32(d, &mut p)? as usize;
        let mut object_catalog = Vec::with_capacity(n_types);
        for _ in 0..n_types {
            let l = *d.get(p)? as usize;
            p += 1;
            let s = String::from_utf8_lossy(d.get(p..p + l)?).to_string();
            p += l;
            object_catalog.push(s);
        }

        // Object instances (21 bytes each)
        let n_inst = r_u32(d, &mut p)? as usize;
        let mut instances = Vec::with_capacity(n_inst);
        for _ in 0..n_inst {
            let instance_id = r_u16(d, &mut p)?;
            let eob_id = r_u32(d, &mut p)?;
            let x = r_i16(d, &mut p)?;
            let y = r_i16(d, &mut p)?;
            let z = r_i16(d, &mut p)?;
            let hp = r_u32(d, &mut p)?;
            let tag = r_u32(d, &mut p)?;
            let flags = *d.get(p)?;
            p += 1;
            instances.push(MapObjectInstance {
                instance_id,
                eob_id,
                x,
                y,
                z,
                hp,
                tag,
                flags,
            });
        }

        // Unit spawn configs
        let n_cfg = r_u32(d, &mut p)? as usize;
        let mut unit_configs = Vec::with_capacity(n_cfg);
        for _ in 0..n_cfg {
            let cid = r_u32(d, &mut p)?;
            let slen = r_u32(d, &mut p)? as usize;
            let txt = String::from_utf8_lossy(d.get(p..p + slen)?).to_string();
            p += slen;
            unit_configs.push(parse_unit_config(cid, &txt));
        }

        // Mission triggers
        let n_trig = r_u32(d, &mut p)? as usize;
        let mut triggers = Vec::with_capacity(n_trig);
        for _ in 0..n_trig {
            let ttype = *d.get(p)?;
            p += 1;
            let (target_tag, id, region) = match ttype {
                2 => {
                    let a = r_u16(d, &mut p)?;
                    let b = r_u16(d, &mut p)?;
                    (a, b, None)
                }
                1 => {
                    let a = r_u16(d, &mut p)?;
                    let b = r_u16(d, &mut p)?;
                    let x1 = r_i16(d, &mut p)?;
                    let y1 = r_i16(d, &mut p)?;
                    let x2 = r_i16(d, &mut p)?;
                    let y2 = r_i16(d, &mut p)?;
                    (a, b, Some((x1, y1, x2, y2)))
                }
                _ => break,
            };
            let clen = *d.get(p)? as usize;
            p += 1;
            let condition = String::from_utf8_lossy(d.get(p..p + clen)?).to_string();
            p += clen;
            let alen = r_u16(d, &mut p)? as usize;
            let action = String::from_utf8_lossy(d.get(p..p + alen)?).to_string();
            p += alen;
            triggers.push(LevelTrigger {
                trigger_type: ttype,
                target_tag,
                id,
                region,
                condition,
                action,
            });
        }

        // Authentic binary 100-slot AI Order Table immediately following triggers (`blen: u32`, `nslots: u32 = 100`)
        let mut ai_orders: Vec<Vec<AiOrderCmd>> = Vec::new();
        if p + 8 <= d.len() {
            if let Some(blen) = r_u32(d, &mut p) {
                let table_end = (p + blen as usize).min(d.len());
                if let Some(nslots) = r_u32(d, &mut p) {
                    let nslots = (nslots as usize).min(256);
                    ai_orders.reserve(nslots);
                    let mut ok = true;
                    for _ in 0..nslots {
                        if p + 4 > table_end {
                            ok = false;
                            break;
                        }
                        let cnt = r_u32(d, &mut p).unwrap_or(0) as usize;
                        let mut slot_cmds = Vec::with_capacity(cnt.min(32));
                        for _ in 0..cnt {
                            let Some(ct) = r_i32(d, &mut p) else {
                                ok = false;
                                break;
                            };
                            let Some(gid_i) = r_i32(d, &mut p) else {
                                ok = false;
                                break;
                            };
                            let group_id = gid_i.max(0) as u32;
                            match ct {
                                0 | 3 => {
                                    // (ct, group_id, x, y, prio)
                                    let (Some(x), Some(y), Some(_prio)) = (r_i32(d, &mut p), r_i32(d, &mut p), r_i32(d, &mut p)) else {
                                        ok = false;
                                        break;
                                    };
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: x as f32,
                                        target_y: y as f32,
                                        radius: 0.0,
                                        target_group: 0,
                                        waypoints: Vec::new(),
                                    });
                                }
                                1 => {
                                    // (1, group_id, x, y)
                                    let (Some(x), Some(y)) = (r_i32(d, &mut p), r_i32(d, &mut p)) else {
                                        ok = false;
                                        break;
                                    };
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: x as f32,
                                        target_y: y as f32,
                                        radius: 0.0,
                                        target_group: 0,
                                        waypoints: Vec::new(),
                                    });
                                }
                                2 => {
                                    // (2, group_id, flags, npts, x0, y0, ...)
                                    let (Some(_flags), Some(npts_i)) = (r_i32(d, &mut p), r_i32(d, &mut p)) else {
                                        ok = false;
                                        break;
                                    };
                                    let npts = npts_i.clamp(0, 64) as usize;
                                    let mut wps = Vec::with_capacity(npts);
                                    for _ in 0..npts {
                                        let (Some(wx), Some(wy)) = (r_i32(d, &mut p), r_i32(d, &mut p)) else {
                                            ok = false;
                                            break;
                                        };
                                        wps.push((wx as f32, wy as f32));
                                    }
                                    if !ok {
                                        break;
                                    }
                                    let (tx, ty) = wps.first().copied().unwrap_or((0.0, 0.0));
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: tx,
                                        target_y: ty,
                                        radius: 0.0,
                                        target_group: 0,
                                        waypoints: wps,
                                    });
                                }
                                4 => {
                                    // (4, group_id, x, y, radius, flag, prio)
                                    let (Some(x), Some(y), Some(rad), Some(_flag), Some(_prio)) = (
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                    ) else {
                                        ok = false;
                                        break;
                                    };
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: x as f32,
                                        target_y: y as f32,
                                        radius: rad.max(0) as f32,
                                        target_group: 0,
                                        waypoints: Vec::new(),
                                    });
                                }
                                5 | 7 => {
                                    // (5|7, group_id, x, y, prio, flag)
                                    let (Some(x), Some(y), Some(_prio), Some(_flag)) = (
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                        r_i32(d, &mut p),
                                    ) else {
                                        ok = false;
                                        break;
                                    };
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: x as f32,
                                        target_y: y as f32,
                                        radius: 0.0,
                                        target_group: 0,
                                        waypoints: Vec::new(),
                                    });
                                }
                                6 => {
                                    // (6, group_id, target_group, dist)
                                    let (Some(tg), Some(dist)) = (r_i32(d, &mut p), r_i32(d, &mut p)) else {
                                        ok = false;
                                        break;
                                    };
                                    slot_cmds.push(AiOrderCmd {
                                        cmd_type: ct,
                                        group_id,
                                        target_x: 0.0,
                                        target_y: 0.0,
                                        radius: dist.max(0) as f32,
                                        target_group: tg.max(0) as u32,
                                        waypoints: Vec::new(),
                                    });
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            break;
                        }
                        ai_orders.push(slot_cmds);
                    }
                    if !ok {
                        ai_orders.clear();
                    }
                }
            }
        }

        Some(Self {
            filename: filename.to_string(),
            min_x,
            min_y,
            max_x,
            max_y,
            textures,
            raw_tex_names,
            ground_meshes,
            nav_verts,
            nav_tris,
            veh_nav_verts,
            veh_nav_tris,
            heightmap,
            object_catalog,
            instances,
            unit_configs,
            triggers,
            ai_orders,
        })
    }

    pub fn is_collision_or_meta_tex(&self, tex_id: usize) -> bool {
        if let Some(name) = self.raw_tex_names.get(tex_id) {
            let low = name.to_ascii_lowercase();
            return low.contains("collision")
                || low.contains("passable")
                || low.contains("notavailable")
                || low.contains("hotspot_");
        }
        false
    }
}
