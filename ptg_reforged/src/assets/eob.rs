use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct CoverPoly {
    pub verts: Vec<(i16, i16)>,
    pub z_base: i16,
    pub height: i16,
}

#[derive(Clone, Debug)]
pub struct EobAnim {
    pub tc_file: String,
    pub name: String,
    pub offset_x: i16,
    pub offset_y: i16,
    pub poly: Option<CoverPoly>,
    pub polys: Vec<CoverPoly>,
}

#[derive(Clone, Debug)]
pub struct EobObject {
    pub id: u32,
    pub dir: String, // e.g. "sprites/export/pantelleria/lighthouse"
    pub default_hp: u32,
    pub anims: Vec<EobAnim>,
    pub anim_map: HashMap<String, usize>,
    pub primary_poly: Option<CoverPoly>,
    pub primary_polys: Vec<CoverPoly>,
}

impl EobObject {
    pub fn parse(data: &[u8], full_path: &str) -> Option<Self> {
        if data.len() < 20 {
            return None;
        }
        let id = u32::from_le_bytes(data[0..4].try_into().ok()?);
        let default_hp = u32::from_le_bytes(data[8..12].try_into().ok()?);
        let dir = match full_path.rfind('/') {
            Some(idx) => full_path[..idx].to_string(),
            None => String::new(),
        };

        let mut anims = Vec::new();
        let mut anim_map = HashMap::new();
        let mut primary_poly: Option<CoverPoly> = None;
        let mut primary_polys: Vec<CoverPoly> = Vec::new();

        let mut search_from = 16usize;
        while search_from + 4 < data.len() {
            let Some(rel) = data[search_from..].windows(3).position(|w| w == b".tc") else {
                break;
            };
            let tc_end = search_from + rel + 3;
            let mut lpos = None;
            let max_back = (tc_end.saturating_sub(12)).min(64);
            for back in 4..=max_back {
                let cand = tc_end - back;
                if data[cand] as usize == back - 1 {
                    let slice = &data[cand + 1..tc_end];
                    if slice.iter().all(|&b| (0x20..0x7f).contains(&b)) {
                        lpos = Some(cand);
                        break;
                    }
                }
            }
            if let Some(lp) = lpos {
                // The 4 bytes immediately before the .tc length byte are exact signed (offset_x, offset_y)!
                let (offset_x, offset_y) = if lp >= 4 {
                    let ox = i16::from_le_bytes([data[lp - 4], data[lp - 3]]);
                    let oy = i16::from_le_bytes([data[lp - 2], data[lp - 1]]);
                    // Sanity clamp in case of rare uninitialized header bytes on non-prop EOBs
                    if ox.abs() <= 160 && oy.abs() <= 160 {
                        (ox, oy)
                    } else {
                        (0, 0)
                    }
                } else {
                    (0, 0)
                };

                let tc_file = String::from_utf8_lossy(&data[lp + 1..tc_end]).to_string();
                let mut pos = tc_end;
                let anim_name = if pos < data.len() {
                    let nlen = data[pos] as usize;
                    pos += 1;
                    if pos + nlen <= data.len() {
                        let s = String::from_utf8_lossy(&data[pos..pos + nlen]).to_string();
                        pos += nlen;
                        s
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };

                // Optional multi-polygon or circle cover/collision geometry
                let mut polys: Vec<CoverPoly> = Vec::new();
                if pos < data.len() {
                    let npolys = data[pos] as usize;
                    let mut cur = pos + 1;
                    let mut parsed_polys = Vec::new();
                    let mut poly_ok = true;
                    if (1..=16).contains(&npolys) {
                        for _ in 0..npolys {
                            if cur >= data.len() {
                                poly_ok = false;
                                break;
                            }
                            let nv = data[cur] as usize;
                            cur += 1;
                            if !(2..=64).contains(&nv) || cur + nv * 8 > data.len() {
                                poly_ok = false;
                                break;
                            }
                            let mut verts = Vec::with_capacity(nv);
                            let mut min_z = i16::MAX;
                            let mut max_h = 0i16;
                            for vi in 0..nv {
                                let vo = cur + vi * 8;
                                let x = i16::from_le_bytes([data[vo], data[vo + 1]]);
                                let y = i16::from_le_bytes([data[vo + 2], data[vo + 3]]);
                                let z_base = i16::from_le_bytes([data[vo + 4], data[vo + 5]]);
                                let h = i16::from_le_bytes([data[vo + 6], data[vo + 7]]);
                                verts.push((x, y));
                                if z_base < min_z {
                                    min_z = z_base;
                                }
                                if h > max_h {
                                    max_h = h;
                                }
                            }
                            parsed_polys.push(CoverPoly {
                                verts,
                                z_base: if min_z == i16::MAX { 0 } else { min_z },
                                height: max_h,
                            });
                            cur += nv * 8;
                        }
                        if poly_ok && !parsed_polys.is_empty() {
                            polys.extend(parsed_polys);
                            pos = cur;
                        } else {
                            cur = pos + 1;
                        }
                    } else if npolys != 0 {
                        poly_ok = false;
                    }
                    // Circle colliders follow sequentially right after polygons (even when npolys > 0!):
                    // ncircles × 11 bytes [flags, cx, cy, r, z_base, h]
                    if poly_ok && cur < data.len() {
                        let ncircles = data[cur] as usize;
                        if (1..=16).contains(&ncircles) && cur + 1 + ncircles * 11 <= data.len() {
                            let mut ccur = cur + 1;
                            let mut parsed_circles = Vec::with_capacity(ncircles);
                            let mut all_ok = true;
                            for _ in 0..ncircles {
                                let _flags = data[ccur];
                                let cx = i16::from_le_bytes([data[ccur + 1], data[ccur + 2]]);
                                let cy = i16::from_le_bytes([data[ccur + 3], data[ccur + 4]]);
                                let r = i16::from_le_bytes([data[ccur + 5], data[ccur + 6]]);
                                let z_base = i16::from_le_bytes([data[ccur + 7], data[ccur + 8]]);
                                let h = i16::from_le_bytes([data[ccur + 9], data[ccur + 10]]);
                                if !(2..=256).contains(&r) || !(0..=512).contains(&h) || cx.abs() > 512 || cy.abs() > 512 {
                                    all_ok = false;
                                    break;
                                }
                                // Approximate circle as 8-vertex octagon for unified polygon LOS/cover/damage
                                let mut verts = Vec::with_capacity(8);
                                for k in 0..8 {
                                    let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                                    let vx = (cx as f32 + (r as f32) * ang.cos()).round() as i16;
                                    let vy = (cy as f32 + (r as f32) * ang.sin()).round() as i16;
                                    verts.push((vx, vy));
                                }
                                parsed_circles.push(CoverPoly { verts, z_base, height: h });
                                ccur += 11;
                            }
                            if all_ok && !parsed_circles.is_empty() {
                                polys.extend(parsed_circles);
                                pos = ccur;
                            }
                        }
                    }
                }
                let poly = polys
                    .iter()
                    .max_by_key(|p| p.height)
                    .cloned();
                if !polys.is_empty() && (anim_name.eq_ignore_ascii_case("idle") || primary_polys.is_empty()) {
                    primary_poly = poly.clone();
                    primary_polys = polys.clone();
                }

                let idx = anims.len();
                anim_map.insert(anim_name.to_ascii_lowercase(), idx);
                anims.push(EobAnim {
                    tc_file,
                    name: anim_name,
                    offset_x,
                    offset_y,
                    poly,
                    polys,
                });
                search_from = pos.max(tc_end);
            } else {
                search_from = tc_end;
            }
        }

        Some(Self {
            id,
            dir,
            default_hp,
            anims,
            anim_map,
            primary_poly,
            primary_polys,
        })
    }

    pub fn resolve_anim(&self, anim_name: &str) -> Option<(String, f32, f32)> {
        let key = anim_name.to_ascii_lowercase();
        let mut idx = self.anim_map.get(&key).copied();
        if idx.is_none() {
            // Split trailing direction digits (e.g. "shootmgstand5" -> ("shootmgstand", "5"), "dead1" -> ("dead", "1"))
            let split_at = key
                .rfind(|c: char| !c.is_ascii_digit())
                .map(|i| i + 1)
                .unwrap_or(0);
            let (stem, dir) = (&key[..split_at], &key[split_at..]);
            let stance = if stem.ends_with("crouch") {
                "crouch"
            } else if stem.ends_with("lie") {
                "lie"
            } else {
                "stand"
            };
            let mut try_key = |cand: &str| -> bool {
                if idx.is_none() {
                    if let Some(&found) = self.anim_map.get(cand) {
                        idx = Some(found);
                        return true;
                    }
                }
                idx.is_some()
            };
            if stem == "dead" {
                // Destroyed single-dir mortars (`us_mortar.eob` / `ger_mortar.eob`) use `"dead"` (no number!)
                let _ = try_key("dead");
            } else if stem.starts_with("shoot") && !dir.is_empty() {
                for pref in ["shootpistol", "shootrifle", "shootmg"] {
                    if try_key(&format!("{}{}{}", pref, stance, dir)) {
                        break;
                    }
                }
                let _ = try_key(&format!("{}{}", stance, dir));
            } else if stem.starts_with("hit") && !dir.is_empty() {
                let _ = try_key(&format!("hitcrouch{}", dir))
                    || try_key(&format!("{}{}", stance, dir));
            } else if stem.starts_with("throw") && !dir.is_empty() {
                let _ = try_key(&format!("throw{}", dir))
                    || try_key(&format!("{}{}", stance, dir));
            }
            if !dir.is_empty() {
                // Preserve exact facing direction `dir` instead of snapping to NW (`stand1` / `idle1`)!
                let _ = try_key(&format!("{}{}", stance, dir))
                    || try_key(&format!("stand{}", dir))
                    || try_key(&format!("idle{}", dir));
            }
        }
        let idx = idx
            .or_else(|| self.anim_map.get("idle").copied())
            .or_else(|| self.anim_map.get("idle1").copied())
            .or_else(|| self.anim_map.get("stand1").copied())
            .or(if self.anims.is_empty() { None } else { Some(0) })?;
        let a = &self.anims[idx];
        let path = if self.dir.is_empty() {
            a.tc_file.clone()
        } else {
            format!("{}/{}", self.dir, a.tc_file)
        };
        Some((path, a.offset_x as f32, a.offset_y as f32))
    }

    pub fn has_interior_anim(&self) -> bool {
        self.anim_map.contains_key("in")
    }

    /// Resolves authentic 4-stage destruction sprite for map props/buildings,
    /// OR the roof-off interior sprite (`"in"` / `*in.tc`) when a soldier is inside / hovering an enterable building!
    pub fn resolve_prop_stage_ex(
        &self,
        hp: i32,
        max_hp: i32,
        destroyed: bool,
        show_interior: bool,
    ) -> Option<(String, f32, f32)> {
        if !destroyed && show_interior {
            if let Some(&idx) = self.anim_map.get("in") {
                let a = &self.anims[idx];
                let path = if self.dir.is_empty() {
                    a.tc_file.clone()
                } else {
                    format!("{}/{}", self.dir, a.tc_file)
                };
                return Some((path, a.offset_x as f32, a.offset_y as f32));
            }
        }
        self.resolve_prop_stage(hp, max_hp, destroyed)
    }

    /// Resolves authentic 4-stage destruction sprite for map props/buildings!
    pub fn resolve_prop_stage(&self, hp: i32, max_hp: i32, destroyed: bool) -> Option<(String, f32, f32)> {
        let frac = if destroyed || hp <= 0 {
            0.0
        } else {
            hp as f32 / max_hp.max(1) as f32
        };
        let candidates: &[&str] = if frac <= 0.0 {
            &["vanished", "vansihed", "dead", "broken", "idle"]
        } else if frac <= 0.34 {
            &["dead", "broken", "idle"]
        } else if frac <= 0.67 {
            &["broken", "idle"]
        } else {
            &["idle"]
        };
        for &c in candidates {
            if let Some(&idx) = self.anim_map.get(c) {
                let a = &self.anims[idx];
                let path = if self.dir.is_empty() {
                    a.tc_file.clone()
                } else {
                    format!("{}/{}", self.dir, a.tc_file)
                };
                return Some((path, a.offset_x as f32, a.offset_y as f32));
            }
        }
        self.resolve_anim("idle")
    }

    pub fn approx_radius(&self) -> f32 {
        if !self.primary_polys.is_empty() {
            let mut max_r = 6.0f32;
            for poly in &self.primary_polys {
                for &(x, y) in &poly.verts {
                    let r = ((x as f32).powi(2) + (y as f32).powi(2)).sqrt();
                    if r > max_r {
                        max_r = r;
                    }
                }
            }
            max_r.min(220.0)
        } else {
            10.0
        }
    }

    pub fn cover_height(&self) -> i16 {
        self.primary_polys
            .iter()
            .map(|p| p.height)
            .max()
            .unwrap_or(0)
    }
}
