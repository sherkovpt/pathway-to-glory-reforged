use crate::assets::gamedata::GameDatabase;
use crate::game::unit::{AiState, Stance};
use crate::game::world::{BattleOutcome, BattleWorld, CoverLevel};

pub struct TacticalAi {
    pub active_unit_cursor: usize,
    pub actions_for_current: u8,
    pub step_timer: f32,
    pub focus_target: Option<(f32, f32)>,
}

enum UnitActionResult {
    Done,
    HiddenInstant, // Resolved invisibly inside Fog of War (no camera wait!)
    VisibleAction, // Unit is spotted or fired — focus camera & play animation cleanly!
}

impl TacticalAi {
    pub fn new() -> Self {
        Self {
            active_unit_cursor: 0,
            actions_for_current: 0,
            step_timer: 0.22,
            focus_target: None,
        }
    }

    pub fn reset(&mut self) {
        self.active_unit_cursor = 0;
        self.actions_for_current = 0;
        self.step_timer = 0.24;
        self.focus_target = None;
    }

    /// Drives the AI faction turn following the original Pathway to Glory state machine
    /// (`InactiveState`, `GuardState`, `DefendState`, `AttackState`):
    /// - Inactive / unalerted distant guards take 0ms (holding their trenches/bunkers in Overwatch).
    /// - Hidden out-of-Fog-of-War repositions resolve instantaneously unless the unit steps into
    ///   player sight or triggers Overwatch (at which point live animation + camera focus takes over!).
    /// - Visible enemy combat actions animate smoothly with snappy N-Gage pacing.
    pub fn update(&mut self, world: &mut BattleWorld, db: &GameDatabase, dt: f32) {
        if world.outcome != BattleOutcome::Ongoing {
            return;
        }
        if world.any_unit_moving() {
            return;
        }
        self.step_timer -= dt;
        if self.step_timer > 0.0 {
            return;
        }

        let ai_fac = world.active_faction;

        // Process all inactive / guard-idle / hidden units in a single frame with zero artificial stalls!
        loop {
            while self.active_unit_cursor < world.units.len() {
                let u = &world.units[self.active_unit_cursor];
                // Only act with operational AI-controlled units (never empty vehicles, mounted passengers,
                // human player soldiers during Allied AI phase, or unarmed SP14 scientists!)
                if u.is_operational()
                    && u.faction == ai_fac
                    && (u.is_ai_controlled || world.sim_autoplay)
                    && !u.weapons.is_empty()
                    && u.ap >= 2
                {
                    break;
                }
                self.active_unit_cursor += 1;
                self.actions_for_current = 0;
            }

            if self.active_unit_cursor >= world.units.len() {
                world.end_turn(db);
                self.reset();
                return;
            }

            if self.actions_for_current >= 3 {
                self.active_unit_cursor += 1;
                self.actions_for_current = 0;
                continue;
            }

            let ui = self.active_unit_cursor;
            match self.decide_for_unit(world, db, ui) {
                UnitActionResult::VisibleAction => {
                    self.actions_for_current += 1;
                    self.focus_target = Some((world.units[ui].x, world.units[ui].y));
                    self.step_timer = 0.24;
                    return;
                }
                UnitActionResult::HiddenInstant => {
                    self.actions_for_current += 1;
                    // Continue immediately in the same frame — no stalling for unseen Fog-of-War units!
                }
                UnitActionResult::Done => {
                    self.active_unit_cursor += 1;
                    self.actions_for_current = 0;
                    // Zero delay when skipping units that hold position / Overwatch!
                }
            }
        }
    }

    fn decide_for_unit(
        &self,
        world: &mut BattleWorld,
        db: &GameDatabase,
        ui: usize,
    ) -> UnitActionResult {
        let enemy_fac = world.units[ui].faction.enemy();
        let (ux, uy, uap, is_veh, mut ai_state, gx, gy) = {
            let u = &world.units[ui];
            (u.x, u.y, u.ap, u.is_vehicle, u.ai_state, u.guard_x, u.guard_y)
        };

        // Find all alive operational enemies (never target mounted invisible crew or empty parked vehicles!)
        let mut enemies: Vec<(usize, f32, f32, f32)> = world
            .units
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_operational() && e.faction == enemy_fac)
            .map(|(i, e)| {
                let d = ((e.x - ux).powi(2) + (e.y - uy).powi(2)).sqrt();
                (i, e.x, e.y, d)
            })
            .collect();
        enemies.sort_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));
        if enemies.is_empty() {
            return UnitActionResult::Done;
        }

        let (nearest_i, ex, ey, nearest_dist) = enemies[0];
        let _ = nearest_i;
        let sees_any_enemy = enemies.iter().any(|&(ei, x, y, _)| {
            world.units[ui].is_in_vision_cone(x, y, world.units[ei].stance)
                && world.has_los(ux, uy, x, y)
        });

        // Authentic Pathway to Glory state transitions:
        // - `Inactive`: sleeps until any enemy enters directional vision cone or close hearing (or gunfire/damage wakes them).
        // - `Guard`: holds defensive trench/bunker; fires if any enemy enters sight, otherwise stays on Overwatch!
        match ai_state {
            AiState::Inactive => {
                if sees_any_enemy || nearest_dist <= 165.0 {
                    ai_state = AiState::Defend;
                    world.units[ui].ai_state = ai_state;
                    world.alert_nearby_ai(ux, uy, 210.0, world.units[ui].faction, false);
                } else {
                    Self::restore_primary_overwatch_weapon(world, ui);
                    return UnitActionResult::Done;
                }
            }
            AiState::Guard => {
                if sees_any_enemy || nearest_dist <= 155.0 {
                    ai_state = AiState::Defend;
                    world.units[ui].ai_state = ai_state;
                    world.alert_nearby_ai(ux, uy, 190.0, world.units[ui].faction, false);
                }
            }
            AiState::Defend | AiState::Attack => {}
        }

        // 0) AI Medic healing: if this unit carries a Medkit and has >= 5 AP, patch up self or an adjacent wounded comrade!
        if !is_veh && uap >= 5 {
            if let Some(med_wi) = world.units[ui]
                .weapons
                .iter()
                .position(|w| w.category == "medikit")
            {
                let my_fac = world.units[ui].faction;
                let mut best_patient: Option<(usize, f32, f32, i32)> = None;
                for (pi, pu) in world.units.iter().enumerate() {
                    if !pu.alive || pu.is_vehicle || pu.mounted_in.is_some() || pu.faction != my_fac {
                        continue;
                    }
                    let hurt = pu.bleeding || pu.hp * 100 < pu.max_hp * 65;
                    if !hurt {
                        continue;
                    }
                    let d = ((pu.x - ux).powi(2) + (pu.y - uy).powi(2)).sqrt();
                    if d <= 65.0 {
                        let missing = pu.max_hp - pu.hp + if pu.bleeding { 40 } else { 0 };
                        if best_patient.map(|b| missing > b.3).unwrap_or(true) {
                            best_patient = Some((pi, pu.x, pu.y, missing));
                        }
                    }
                }
                if let Some((pi, px, py, _)) = best_patient {
                    world.units[ui].active_weapon = med_wi;
                    let healed = world.execute_attack(ui, px, py, Some(pi), db, false);
                    Self::restore_primary_overwatch_weapon(world, ui);
                    if healed {
                        return if world.units[ui].spotted || world.units[pi].spotted {
                            UnitActionResult::VisibleAction
                        } else {
                            UnitActionResult::HiddenInstant
                        };
                    }
                }
            }
        }

        // 0.5) AI Radio Operator: call Air Strike ONLY on enemies actually spotted by AI faction,
        // without double-stacking onto an existing pending strike, and safely clear of friendlies (>= 128px)!
        if !is_veh && uap >= 8 && matches!(ai_state, AiState::Defend | AiState::Attack) {
            if let Some(rad_wi) = world.units[ui]
                .weapons
                .iter()
                .position(|w| w.category == "radio" && w.ammo > 0)
            {
                let my_fac = world.units[ui].faction;
                let already_called_this_turn = world
                    .pending_artillery
                    .iter()
                    .any(|a| a.faction == my_fac && a.turns_until_impact >= 1);
                if !already_called_this_turn {
                    let spotted_enemies: Vec<(usize, f32, f32, f32)> = enemies
                        .iter()
                        .copied()
                        .filter(|&(ei, tx, ty, _)| world.is_unit_spotted_by_faction(ei, tx, ty, my_fac))
                        .collect();
                    let mut best_strike: Option<(f32, f32, usize)> = None;
                    for &(_ei, tx, ty, _d) in &spotted_enemies {
                        let ally_near = world.units.iter().any(|ally| {
                            ally.alive
                                && ally.mounted_in.is_none()
                                && ally.faction == my_fac
                                && ((ally.x - tx).powi(2) + (ally.y - ty).powi(2)).sqrt() < 128.0
                        });
                        if ally_near {
                            continue;
                        }
                        let cluster = spotted_enemies
                            .iter()
                            .filter(|&&(_, ox, oy, _)| ((ox - tx).powi(2) + (oy - ty).powi(2)).sqrt() <= 85.0)
                            .count();
                        if cluster >= 2 && best_strike.map(|b| cluster > b.2).unwrap_or(true) {
                            best_strike = Some((tx, ty, cluster));
                        }
                    }
                    if let Some((tx, ty, _)) = best_strike {
                        world.units[ui].active_weapon = rad_wi;
                        let called = world.execute_attack(ui, tx, ty, None, db, false);
                        Self::restore_primary_overwatch_weapon(world, ui);
                        if called {
                            return UnitActionResult::VisibleAction;
                        }
                    }
                }
            }
        }

        // 1) Try shooting best VISIBLE enemy (respecting 450px sight, Prone stealth 279px & vision cones!)
        let my_fac = world.units[ui].faction;
        let mut best_shot: Option<(usize, usize, f32, f32, f32, i32)> = None;
        let n_weapons = world.units[ui].weapons.len();
        for wi in 0..n_weapons {
            let slot = &world.units[ui].weapons[wi];
            if slot.ammo == 0 {
                continue;
            }
            let needs_reload = slot.mag_size > 1 && slot.mag == 0;
            if needs_reload && uap < 3 {
                continue;
            }
            let cat = slot.category.clone();
            if cat == "medikit" || cat == "radio" {
                continue;
            }
            world.units[ui].active_weapon = wi;
            if world.units[ui].rounds_left_this_turn(db) == 0 {
                continue; // weaponinfo column 3: fire rate limit for this turn reached
            }
            let (max_r, blast_r) = world.units[ui]
                .active_weapon_def(db)
                .map(|w| (w.max_world_range(), w.blast_world_radius()))
                .unwrap_or((360.0, 0.0));
            for &(ei, tx, ty, dist) in &enemies {
                if dist > max_r {
                    break;
                }
                // Respect Prone stealth (`450 * 0.62 = 279px`), sight range (`450px`), and directional vision cone!
                let target_stance = world.units[ei].stance;
                let max_spot_r = 450.0 * target_stance.visibility_factor();
                // Detection requires real Line of Sight (or a squadmate spotting the target, or hearing it
                // at point-blank range). Without this, grenades/mortars (which need no LOS to fire) let the
                // AI hit players hidden behind walls or in the fog at their exact position.
                let heard_close = dist <= 115.0;
                let own_sight = if ai_state == AiState::Attack {
                    dist <= max_spot_r
                } else {
                    world.units[ui].is_in_vision_cone(tx, ty, target_stance)
                };
                let can_detect = (own_sight && world.has_los(ux, uy, tx, ty))
                    || heard_close
                    || world.is_unit_spotted_by_faction(ei, tx, ty, my_fac);
                if !can_detect {
                    continue;
                }
                // Never fire/throw explosives at point-blank range or onto our own AI comrades!
                if blast_r > 0.0 {
                    let safe_r = blast_r + 24.0;
                    if dist < safe_r {
                        continue;
                    }
                    let hits_ally = world.units.iter().any(|ally| {
                        ally.alive
                            && ally.mounted_in.is_none()
                            && ally.faction == my_fac
                            && ((ally.x - tx).powi(2) + (ally.y - ty).powi(2)).sqrt() < safe_r
                    });
                    if hits_ally {
                        continue;
                    }
                }
                // Never torch friendly comrades inside the Flamethrower's 44-degree cone!
                if cat == "flamethrower" {
                    let aim_ang = (ty - uy).atan2(tx - ux);
                    let half_cone = 24.0f32.to_radians();
                    let torches_ally = world.units.iter().enumerate().any(|(ai, ally)| {
                        if ai == ui || !ally.alive || ally.mounted_in.is_some() || ally.faction != my_fac {
                            return false;
                        }
                        let ad = ((ally.x - ux).powi(2) + (ally.y - uy).powi(2)).sqrt();
                        if ad > max_r + 8.0 {
                            return false;
                        }
                        let aa = (ally.y - uy).atan2(ally.x - ux);
                        let mut diff = (aa - aim_ang).rem_euclid(std::f32::consts::TAU);
                        if diff > std::f32::consts::PI {
                            diff = std::f32::consts::TAU - diff;
                        }
                        diff <= half_cone && world.has_los(ux, uy, ally.x, ally.y)
                    });
                    if torches_ally {
                        continue;
                    }
                }
                let (chance, _, ap_cost) = world.calc_hit_chance(ui, tx, ty, Some(ei), db);
                let total_ap_needed = ap_cost + if needs_reload { 3 } else { 0 };
                let can_act = if needs_reload {
                    uap >= total_ap_needed && self.actions_for_current < 2
                } else {
                    uap >= ap_cost
                };
                if chance >= 0.24 && can_act {
                    let bonus = if cat == "grenade" || cat == "rocketlauncherheavy" {
                        if world.units[ei].is_vehicle { 0.45 } else { 0.15 }
                    } else if needs_reload {
                        -0.18
                    } else {
                        0.0
                    };
                    let score = chance + bonus;
                    if best_shot.map(|b| score > b.2).unwrap_or(true) {
                        best_shot = Some((wi, ei, score, tx, ty, ap_cost));
                    }
                }
            }
        }

        if let Some((wi, ei, _score, tx, ty, ap_cost)) = best_shot {
            world.units[ui].active_weapon = wi;
            // Reload automatically if magazine is empty on a magazine-fed weapon!
            if let Some(slot) = world.units[ui].weapons.get(wi) {
                if slot.mag_size > 1 && slot.mag == 0 && slot.ammo > 0
                    && world.reload_weapon(ui) {
                        return if world.units[ui].spotted {
                            UnitActionResult::VisibleAction
                        } else {
                            UnitActionResult::HiddenInstant
                        };
                    }
            }
            // Crouch first only if we still have another action step AND enough AP to fire afterward!
            if !is_veh
                && self.actions_for_current < 2
                && world.units[ui].stance == Stance::Stand
                && world.units[ui].ap >= ap_cost + 2
                && world.change_stance(ui, Stance::Crouch) {
                    return if world.units[ui].spotted {
                        UnitActionResult::VisibleAction
                    } else {
                        UnitActionResult::HiddenInstant
                    };
                }
            let fired = world.execute_attack(ui, tx, ty, Some(ei), db, false);
            // If we threw a grenade/satchel, switch back to our primary gun so Overwatch stays active!
            let was_grenade = world.units[ui]
                .weapons
                .get(wi)
                .map(|s| s.category == "grenade" || s.category == "heavygrenade")
                .unwrap_or(false);
            if was_grenade {
                Self::restore_primary_overwatch_weapon(world, ui);
            }
            if fired {
                return UnitActionResult::VisibleAction;
            }
        }

        // CRITICAL: Always restore primary Overwatch-capable weapon after scanning weapons!
        // (Otherwise Guard & stationary units remain holding `grenade`, disabling Overwatch!)
        Self::restore_primary_overwatch_weapon(world, ui);

        // Reload empty primary magazine before holding Overwatch!
        if world.units[ui].ap >= 3 {
            let need_ow_reload = world.units[ui]
                .weapons
                .get(world.units[ui].active_weapon)
                .map(|s| s.mag_size > 1 && s.mag == 0 && s.ammo > 0)
                .unwrap_or(false);
            if need_ow_reload && world.reload_weapon(ui) {
                return if world.units[ui].spotted {
                    UnitActionResult::VisibleAction
                } else {
                    UnitActionResult::HiddenInstant
                };
            }
        }

        // Guard units without a target stay disciplined at their defensive post in Overwatch!
        if ai_state == AiState::Guard {
            world.units[ui].set_facing_toward(ex, ey);
            if !is_veh && world.units[ui].stance == Stance::Stand && world.units[ui].ap >= 8 {
                let _ = world.change_stance(ui, Stance::Crouch);
            }
            return UnitActionResult::Done;
        }

        // 2) No clear shot — Stationary guns (88mm, HMG, Mortar) stay in position and watch!
        if world.units[ui].is_stationary {
            world.units[ui].set_facing_toward(ex, ey);
            return UnitActionResult::Done;
        }
        // Defend units reposition locally around their post/cover; Attack units advance!
        // Keep primary Overwatch weapon selected (do NOT overwrite `active_weapon = 0`!)
        if uap < 5 {
            // Reserve remaining AP for Overwatch!
            return UnitActionResult::Done;
        }
        if !is_veh && world.units[ui].stance == Stance::Prone && nearest_dist > 180.0 && uap >= 7
            && world.change_stance(ui, Stance::Stand) {
                return if world.units[ui].spotted {
                    UnitActionResult::VisibleAction
                } else {
                    UnitActionResult::HiddenInstant
                };
            }

        // Defend units already in good cover near their post hold position for Overwatch!
        if ai_state == AiState::Defend {
            let cur_cov = world.cover_at(ux, uy, ex, ey);
            let dist_from_post = ((ux - gx).powi(2) + (uy - gy).powi(2)).sqrt();
            if (cur_cov != CoverLevel::None || world.is_in_trench(ux, uy)) && dist_from_post <= 140.0
            {
                if !is_veh && world.units[ui].stance == Stance::Stand && uap >= 7 {
                    let _ = world.change_stance(ui, Stance::Crouch);
                }
                return UnitActionResult::Done;
            }
        }

        let upa = if is_veh {
            34.0
        } else {
            world.units[ui].stance.units_per_ap()
        };
        let max_step = ((uap - 4).max(2) as f32) * upa * 0.85;
        let cap = if ai_state == AiState::Defend { 115.0 } else { 195.0 };
        let step_dist = max_step.min((nearest_dist - 110.0).max(40.0)).clamp(35.0, cap);
        let base_ang = (ey - uy).atan2(ex - ux);

        let mut best_pos: Option<(f32, f32, f32)> = None;
        let mut astar_probes = 0usize;
        for ring_mul in [1.0f32, 0.55] {
            let r_dist = (step_dist * ring_mul).max(24.0);
            for ang_deg in [0.0f32, 22.0, -22.0, 45.0, -45.0, 75.0, -75.0, 105.0, -105.0, 135.0, -135.0] {
                let ang = base_ang + ang_deg.to_radians();
                let cx = ux + ang.cos() * r_dist;
                let cy = uy + ang.sin() * r_dist;
                if ai_state == AiState::Defend {
                    let post_d = ((cx - gx).powi(2) + (cy - gy).powi(2)).sqrt();
                    if post_d > 190.0 {
                        continue;
                    }
                }
                if world.is_point_blocked(cx, cy, Some(ui)) {
                    continue;
                }
                // Fast straight-line check first; cap expensive full-grid A* probes per AI step to avoid frame stalls!
                let cost = if world.is_straight_walkable(ux, uy, cx, cy, Some(ui)) {
                    (r_dist / upa).ceil().max(1.0) as i32
                } else {
                    if astar_probes >= 3 {
                        continue;
                    }
                    astar_probes += 1;
                    world.move_ap_cost(ui, cx, cy)
                };
                if cost > uap - 2 {
                    continue;
                }
                let cov = world.cover_at(cx, cy, ex, ey);
                let cov_score = match cov {
                    CoverLevel::Full => 3.0,
                    CoverLevel::Half => 2.0,
                    CoverLevel::Light => 1.0,
                    CoverLevel::None => 0.0,
                };
                let los_score = if world.has_los(cx, cy, ex, ey) { 1.5 } else { 0.0 };
                let total = cov_score + los_score - (ang_deg.abs() * 0.025) - (1.0 - ring_mul) * 0.8;
                if best_pos.map(|b| total > b.2).unwrap_or(true) {
                    best_pos = Some((cx, cy, total));
                }
            }
            if best_pos.is_some() {
                break;
            }
        }

        // Fallback: if all radial probes were blocked (walls, doorways, hedgerows, bridge ramps),
        // compute ONE actual A* path toward the enemy and walk along it without calling A* per waypoint!
        if best_pos.is_none() && ai_state == AiState::Attack {
            let mut goal_spot = None;
            for deg in (0..360).step_by(45) {
                let rad = (deg as f32).to_radians();
                let gx_t = ex + rad.cos() * 44.0;
                let gy_t = ey + rad.sin() * 44.0;
                if !world.is_point_blocked(gx_t, gy_t, Some(ui)) {
                    goal_spot = Some((gx_t, gy_t));
                    break;
                }
            }
            if let Some((gx_t, gy_t)) = goal_spot {
                if let Some((pts, _d, _ap)) = world.compute_path(ui, gx_t, gy_t) {
                    let budget_dist = ((uap - 2).max(1) as f32) * upa;
                    let mut walked = 0.0f32;
                    let mut prev = (ux, uy);
                    for &(px, py) in &pts {
                        let seg = ((px - prev.0).powi(2) + (py - prev.1).powi(2)).sqrt();
                        if walked + seg <= budget_dist {
                            walked += seg;
                            prev = (px, py);
                            if !world.is_point_blocked(px, py, Some(ui)) {
                                best_pos = Some((px, py, 0.0));
                            }
                        } else if seg > 1.0 {
                            let rem = (budget_dist - walked).max(0.0);
                            let frac = (rem / seg).clamp(0.0, 1.0);
                            let mx = prev.0 + (px - prev.0) * frac;
                            let my = prev.1 + (py - prev.1) * frac;
                            if !world.is_point_blocked(mx, my, Some(ui)) {
                                best_pos = Some((mx, my, 0.0));
                            }
                            break;
                        }
                    }
                }
            }
        }

        if let Some((tx, ty, _)) = best_pos {
            if world.units[ui].spotted || world.is_world_visible(tx, ty) {
                if world.order_move(ui, tx, ty) {
                    return UnitActionResult::VisibleAction;
                }
            } else {
                let (moved, became_visible) = world.order_move_hidden_fast(ui, tx, ty, db);
                if moved {
                    return if became_visible {
                        UnitActionResult::VisibleAction
                    } else {
                        UnitActionResult::HiddenInstant
                    };
                }
            }
        }

        UnitActionResult::Done
    }

    /// Selects the unit's primary Overwatch-capable firearm (skipping grenades, medikits, radios, and empty weapons).
    fn restore_primary_overwatch_weapon(world: &mut BattleWorld, ui: usize) {
        let u = &mut world.units[ui];
        let best = u.weapons.iter().position(|s| {
            let is_gun = !matches!(
                s.category.as_str(),
                "grenade" | "heavygrenade" | "medikit" | "radio" | "mortar" | "portablemortar"
            );
            let loaded = if s.mag_size > 1 { s.mag > 0 } else { s.ammo > 0 };
            is_gun && loaded
        });
        if let Some(wi) = best {
            u.active_weapon = wi;
        } else if !u.weapons.is_empty() {
            u.active_weapon = 0;
        }
    }
}
