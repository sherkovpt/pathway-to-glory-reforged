use crate::assets::gamedata::GameLanguage;
use crate::assets::pak::PakArchive;
use crate::render::RenderAssets;
use macroquad::prelude::*;

#[derive(Clone, Debug)]
pub struct FloatTrack {
    pub from: f32,
    pub to: f32,
    pub time_s: f32,
    pub time_e: f32,
}

#[derive(Clone, Debug)]
pub struct Vec2Track {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub time_s: f32,
    pub time_e: f32,
}

#[derive(Clone, Debug)]
pub struct SlideItem {
    pub image_path: String,
    pub caption: Option<String>,
    pub blends: Vec<FloatTrack>,
    pub scales: Vec<FloatTrack>,
    pub rotates: Vec<FloatTrack>,
    pub moves: Vec<Vec2Track>,
    pub start_ms: f32,
    pub delete_ms: f32,
}

#[derive(Clone, Debug)]
pub struct SlideSample {
    pub path: String,
    pub play_ms: f32,
    pub looping: bool,
    pub triggered: bool,
}

pub struct SlideshowPlayer {
    pub slides: Vec<SlideItem>,
    pub samples: Vec<SlideSample>,
    pub elapsed_ms: f32,
    pub total_ms: f32,
}

pub fn eval_tracks(tracks: &[FloatTrack], t: f32, default_val: f32) -> f32 {
    if tracks.is_empty() {
        return default_val;
    }
    // Hold initial `from` value BEFORE the first track starts (fixes 100%-opacity pre-fade flash on 6 official slides!)
    let mut val = tracks[0].from;
    for tr in tracks {
        if t < tr.time_s {
            continue;
        }
        if tr.time_e <= tr.time_s {
            val = tr.to;
        } else {
            let p = ((t - tr.time_s) / (tr.time_e - tr.time_s)).clamp(0.0, 1.0);
            val = tr.from + (tr.to - tr.from) * p;
        }
    }
    val
}

fn eval_vec2_tracks(tracks: &[Vec2Track], t: f32) -> (f32, f32) {
    if tracks.is_empty() {
        return (0.0, 0.0);
    }
    let mut val = tracks[0].from;
    for tr in tracks {
        if t < tr.time_s {
            continue;
        }
        if tr.time_e <= tr.time_s {
            val = tr.to;
        } else {
            let p = ((t - tr.time_s) / (tr.time_e - tr.time_s)).clamp(0.0, 1.0);
            val = (
                tr.from.0 + (tr.to.0 - tr.from.0) * p,
                tr.from.1 + (tr.to.1 - tr.from.1) * p,
            );
        }
    }
    val
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackKind {
    None,
    Blend,
    Scale,
    Move,
    Rotate,
    Delete,
    Play,
}

impl SlideshowPlayer {
    /// Parses an authentic RedLynx slideshow script (`data/slideshow/ptg_intro.txt`, `sp_victory.txt`, etc.).
    pub fn load(pak: &PakArchive, script_path: &str) -> Option<Self> {
        let text = pak.read_text(script_path)?;
        let mut slides: Vec<SlideItem> = Vec::new();
        let mut samples: Vec<SlideSample> = Vec::new();

        let mut cur_slide: Option<SlideItem> = None;
        let mut cur_sample: Option<SlideSample> = None;
        let mut track_kind = TrackKind::None;
        let mut t_from = (0.0f32, 0.0f32);
        let mut t_to = (0.0f32, 0.0f32);
        let mut t_s = 0.0f32;
        let mut t_e = 0.0f32;

        let flush_track = |slide: &mut Option<SlideItem>,
                           kind: &mut TrackKind,
                           from: (f32, f32),
                           to: (f32, f32),
                           ts: f32,
                           te: f32| {
            if let Some(ref mut sl) = slide {
                match *kind {
                    TrackKind::Blend => sl.blends.push(FloatTrack {
                        from: from.0,
                        to: to.0,
                        time_s: ts,
                        time_e: te,
                    }),
                    TrackKind::Scale => sl.scales.push(FloatTrack {
                        from: from.0,
                        to: to.0,
                        time_s: ts,
                        time_e: te,
                    }),
                    TrackKind::Rotate => sl.rotates.push(FloatTrack {
                        from: from.0,
                        to: to.0,
                        time_s: ts,
                        time_e: te,
                    }),
                    TrackKind::Move => sl.moves.push(Vec2Track {
                        from,
                        to,
                        time_s: ts,
                        time_e: te,
                    }),
                    _ => {}
                }
            }
            *kind = TrackKind::None;
        };

        let finish_item = |cur_slide: &mut Option<SlideItem>,
                           cur_sample: &mut Option<SlideSample>,
                           slides: &mut Vec<SlideItem>,
                           samples: &mut Vec<SlideSample>| {
            if let Some(mut sl) = cur_slide.take() {
                let first_s = sl
                    .blends
                    .iter()
                    .map(|b| b.time_s)
                    .chain(sl.scales.iter().map(|s| s.time_s))
                    .chain(sl.moves.iter().map(|m| m.time_s))
                    .chain(sl.rotates.iter().map(|r| r.time_s))
                    .fold(f32::MAX, f32::min);
                sl.start_ms = if first_s.is_finite() { first_s } else { 0.0 };
                if sl.delete_ms <= sl.start_ms {
                    sl.delete_ms = sl.start_ms + 3000.0;
                }
                slides.push(sl);
            }
            if let Some(smp) = cur_sample.take() {
                samples.push(smp);
            }
        };

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('-') || line.starts_with("//") {
                continue;
            }
            // Capture quoted `TEXT` captions (used throughout `data/slideshow/credits.txt`!)
            if line.starts_with('"') {
                let caption = line.trim_matches('"').trim().to_string();
                if !caption.is_empty() {
                    if let Some(ref mut sl) = cur_slide {
                        if let Some(ref mut existing) = sl.caption {
                            existing.push_str("  •  ");
                            existing.push_str(&caption);
                        } else {
                            sl.caption = Some(caption);
                        }
                    }
                }
                continue;
            }
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.is_empty() {
                continue;
            }
            match toks[0].to_ascii_uppercase().as_str() {
                "IMAGE" if toks.len() >= 2 => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    finish_item(&mut cur_slide, &mut cur_sample, &mut slides, &mut samples);
                    cur_slide = Some(SlideItem {
                        image_path: toks[1].to_string(),
                        caption: None,
                        blends: Vec::new(),
                        scales: Vec::new(),
                        rotates: Vec::new(),
                        moves: Vec::new(),
                        start_ms: 0.0,
                        delete_ms: 0.0,
                    });
                }
                "SAMPLE" if toks.len() >= 2 => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    finish_item(&mut cur_slide, &mut cur_sample, &mut slides, &mut samples);
                    cur_sample = Some(SlideSample {
                        path: toks[1].to_string(),
                        play_ms: 0.0,
                        looping: false,
                        triggered: false,
                    });
                }
                "LOOPING" => {
                    if let Some(ref mut smp) = cur_sample {
                        smp.looping = true;
                    }
                }
                "BLEND" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Blend;
                    t_from = (0.0, 0.0);
                    t_to = (15.0, 0.0);
                    t_s = 0.0;
                    t_e = 0.0;
                }
                "SCALE" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Scale;
                    t_from = (100.0, 0.0);
                    t_to = (100.0, 0.0);
                    t_s = 0.0;
                    t_e = 0.0;
                }
                "MOVE" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Move;
                    t_from = (0.0, 0.0);
                    t_to = (0.0, 0.0);
                    t_s = 0.0;
                    t_e = 0.0;
                }
                "ROTATE" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Rotate;
                    t_from = (0.0, 0.0);
                    t_to = (0.0, 0.0);
                    t_s = 0.0;
                    t_e = 0.0;
                }
                "DELETE" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Delete;
                }
                "PLAY" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    track_kind = TrackKind::Play;
                }
                "END" => {
                    flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
                    finish_item(&mut cur_slide, &mut cur_sample, &mut slides, &mut samples);
                }
                "FROM:" if toks.len() >= 2 => {
                    t_from.0 = toks[1].parse().unwrap_or(0.0);
                    if toks.len() >= 3 {
                        t_from.1 = toks[2].parse().unwrap_or(0.0);
                    }
                }
                "TO:" if toks.len() >= 2 => {
                    t_to.0 = toks[1].parse().unwrap_or(0.0);
                    if toks.len() >= 3 {
                        t_to.1 = toks[2].parse().unwrap_or(0.0);
                    }
                }
                "TIME_S:" if toks.len() >= 2 => {
                    let v = toks[1].parse().unwrap_or(0.0);
                    if track_kind == TrackKind::Play {
                        if let Some(ref mut smp) = cur_sample {
                            smp.play_ms = v;
                        }
                    } else if t_s > 0.0 && t_e == 0.0 && v > t_s {
                        // Tolerate RedLynx typo: duplicate `time_s:` instead of `time_e:` (sp_level4/6/8)
                        t_e = v;
                    } else {
                        t_s = v;
                    }
                }
                "TIME_E:" if toks.len() >= 2 => {
                    t_e = toks[1].parse().unwrap_or(0.0);
                }
                "TIME:" if toks.len() >= 2 => {
                    let v = toks[1].parse().unwrap_or(0.0);
                    if track_kind == TrackKind::Delete {
                        if let Some(ref mut sl) = cur_slide {
                            sl.delete_ms = v;
                        }
                    } else if track_kind != TrackKind::None {
                        // Tolerate RedLynx typo: `time:` instead of `time_e:` inside animation tracks!
                        if t_e == 0.0 {
                            t_e = v;
                        }
                    }
                }
                _ => {}
            }
        }
        flush_track(&mut cur_slide, &mut track_kind, t_from, t_to, t_s, t_e);
        finish_item(&mut cur_slide, &mut cur_sample, &mut slides, &mut samples);

        if slides.is_empty() {
            return None;
        }
        // Compute true duration ignoring sentinel `DELETE time: 990000` (16.5 min) in `credits.txt`!
        let mut max_finite = 1000.0f32;
        for s in &slides {
            if s.delete_ms < 300_000.0 {
                max_finite = max_finite.max(s.delete_ms);
            }
            for tr in s.blends.iter().chain(&s.scales).chain(&s.rotates) {
                if tr.time_e < 300_000.0 {
                    max_finite = max_finite.max(tr.time_e + 1200.0);
                }
            }
            for tr in &s.moves {
                if tr.time_e < 300_000.0 {
                    max_finite = max_finite.max(tr.time_e + 1200.0);
                }
            }
        }
        let total_ms = max_finite;
        Some(Self {
            slides,
            samples,
            elapsed_ms: 0.0,
            total_ms,
        })
    }

    /// Advances the slideshow, draws all active slides in 4× HD cinema framing, and returns
    /// `(finished_or_skipped, optional_(audio_path, looping))`.
    pub fn update_and_draw(
        &mut self,
        dt: f32,
        pak: &PakArchive,
        assets: &mut RenderAssets,
        lang: GameLanguage,
    ) -> (bool, Option<(String, bool)>) {
        self.elapsed_ms += dt * 1000.0;

        let mut music_trigger = None;
        for smp in &mut self.samples {
            if !smp.triggered && self.elapsed_ms >= smp.play_ms {
                smp.triggered = true;
                music_trigger = Some((smp.path.clone(), smp.looping));
            }
        }

        clear_background(BLACK);
        let sw = screen_width();
        let sh = screen_height();

        // Original N-Gage slideshow frames are 176×208 portrait / square comic key art.
        // Present them crisp & centered in a dramatic WWII cinema frame with Ken Burns zoom/pan!
        let frame_h = (sh * 0.80).clamp(360.0, 860.0);
        let frame_w = (frame_h * (176.0 / 208.0)).min(sw * 0.72);
        let cx = sw * 0.5;
        let cy = sh * 0.48;

        // Subtle warm dark backdrop & cinema vignette
        draw_rectangle(
            cx - frame_w * 0.5 - 6.0,
            cy - frame_h * 0.5 - 6.0,
            frame_w + 12.0,
            frame_h + 12.0,
            Color::new(0.08, 0.09, 0.07, 1.0),
        );

        let t = self.elapsed_ms;
        let mut active_caption: Option<(String, f32)> = None;
        for sl in &self.slides {
            if t < sl.start_ms || t > sl.delete_ms {
                continue;
            }
            let blend_raw = eval_tracks(&sl.blends, t, 15.0);
            let alpha = (blend_raw / 15.0).clamp(0.0, 1.0);
            if alpha <= 0.01 {
                continue;
            }
            if let Some(ref cap) = sl.caption {
                // Keep highest-opacity caption during crossfades so outgoing credits never snap prematurely!
                if active_caption.as_ref().map(|(_, a)| alpha > *a).unwrap_or(true) {
                    active_caption = Some((cap.clone(), alpha));
                }
            }
            let scale_pct = eval_tracks(&sl.scales, t, 100.0);
            let zoom = (100.0 / scale_pct.max(50.0)).clamp(0.88, 1.32);
            // RedLynx angles are in 256 = 360° units (e.g. `258..254` in sp_level1.txt = +2.8°..-2.8°)!
            let rot_raw = eval_tracks(&sl.rotates, t, 0.0);
            let rot_rad = rot_raw * (std::f32::consts::TAU / 256.0);
            let (mv_x, mv_y) = eval_vec2_tracks(&sl.moves, t);

            if let Some((tex, orig_w, orig_h)) = assets.get_slideshow_frame(pak, &sl.image_path) {
                // Respect authentic 212×252 overscan art relative to the 176×208 virtual N-Gage stage!
                // (No squashing into 176px width -> zero black gaps exposed during MOVE/ROTATE!)
                let stage_sx = frame_w / 176.0;
                let stage_sy = frame_h / 208.0;
                let mut draw_w = orig_w * stage_sx * zoom;
                let mut draw_h = orig_h * stage_sy * zoom;
                if draw_w < frame_w * zoom {
                    let mul = (frame_w * zoom) / draw_w.max(1.0);
                    draw_w *= mul;
                    draw_h *= mul;
                }
                if draw_h < frame_h * zoom {
                    let mul = (frame_h * zoom) / draw_h.max(1.0);
                    draw_w *= mul;
                    draw_h *= mul;
                }
                let ox = mv_x * stage_sx;
                let oy = mv_y * stage_sy;
                draw_texture_ex(
                    &tex,
                    cx - draw_w * 0.5 + ox,
                    cy - draw_h * 0.5 + oy,
                    Color::new(1.0, 1.0, 1.0, alpha),
                    DrawTextureParams {
                        dest_size: Some(vec2(draw_w, draw_h)),
                        rotation: rot_rad,
                        ..Default::default()
                    },
                );
            }
        }

        // Clean cinema matte masks around the 176:208 viewport so zoomed/panned edges stay razor-sharp
        let x0 = cx - frame_w * 0.5;
        let y0 = cy - frame_h * 0.5;
        draw_rectangle(0.0, 0.0, sw, y0.max(0.0), BLACK);
        draw_rectangle(0.0, y0 + frame_h, sw, (sh - (y0 + frame_h)).max(0.0), BLACK);
        draw_rectangle(0.0, 0.0, x0.max(0.0), sh, BLACK);
        draw_rectangle(x0 + frame_w, 0.0, (sw - (x0 + frame_w)).max(0.0), sh, BLACK);
        draw_rectangle_lines(
            x0,
            y0,
            frame_w,
            frame_h,
            2.5,
            Color::new(0.56, 0.50, 0.34, 0.85),
        );

        // Render authentic `TEXT` caption banner (used in `data/slideshow/credits.txt`!)
        if let Some((cap, cap_a)) = active_caption {
            let fnt = assets.font_bold.as_ref().or(assets.font_regular.as_ref());
            let mut scale = 20.0 / 16.0;
            let max_cap_w = (sw - 120.0).max(320.0);
            while scale > 0.72 && measure_text(&cap, fnt, 16, scale).width > max_cap_w {
                scale -= 0.06;
            }
            let cdims = measure_text(&cap, fnt, 16, scale);
            let bar_h = 40.0;
            let bar_w = (cdims.width + 36.0).max(frame_w);
            let bx = cx - bar_w * 0.5;
            let by = y0 + frame_h - bar_h - 14.0;
            draw_rectangle(bx, by, bar_w, bar_h, Color::new(0.05, 0.05, 0.04, 0.84 * cap_a));
            draw_rectangle_lines(bx, by, bar_w, bar_h, 1.5, Color::new(0.88, 0.74, 0.34, 0.88 * cap_a));
            draw_text_ex(
                &cap,
                (cx - cdims.width * 0.5).round(),
                (by + 27.0).round(),
                TextParams {
                    font: fnt,
                    font_size: 16,
                    font_scale: scale,
                    color: Color::new(0.98, 0.94, 0.80, cap_a),
                    ..Default::default()
                },
            );
        }

        // Progress bar & localized skip prompt
        let prog = (self.elapsed_ms / self.total_ms).clamp(0.0, 1.0);
        let bar_w = frame_w.max(360.0);
        let bar_x = cx - bar_w * 0.5;
        let bar_y = sh - 54.0;
        draw_rectangle(bar_x, bar_y, bar_w, 5.0, Color::new(0.18, 0.20, 0.16, 0.85));
        draw_rectangle(bar_x, bar_y, bar_w * prog, 5.0, Color::new(0.88, 0.74, 0.34, 0.95));

        let skip_lbl = match lang {
            GameLanguage::Portuguese => "CLIQUE OU PRIMA [ESPAÇO / ESC] PARA CONTINUAR",
            GameLanguage::Spanish => "HAZ CLIC O PULSA [ESPACIO / ESC] PARA CONTINUAR",
            GameLanguage::French => "CLIQUEZ OU APPUYEZ SUR [ESPACE / ÉCHAP] POUR PASSER",
            GameLanguage::German => "KLICKEN ODER [LEERTASTE / ESC] ZUM ÜBERSPRINGEN",
            GameLanguage::Italian => "CLICCA O PREMI [SPAZIO / ESC] PER CONTINUARE",
            GameLanguage::English => "CLICK OR PRESS [SPACE / ESC] TO SKIP",
        };
        let fnt = assets.font_bold.as_ref().or(assets.font_regular.as_ref());
        let fsz = 16u16;
        let fsc = 15.0 / 16.0;
        let dims = measure_text(skip_lbl, fnt, fsz, fsc);
        draw_text_ex(
            skip_lbl,
            cx - dims.width * 0.5,
            sh - 24.0,
            TextParams {
                font: fnt,
                font_size: fsz,
                font_scale: fsc,
                color: Color::new(0.86, 0.82, 0.68, 0.90),
                ..Default::default()
            },
        );

        let skipped = self.elapsed_ms > 350.0
            && (is_key_pressed(KeyCode::Space)
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Escape)
                || is_mouse_button_pressed(MouseButton::Left));
        let done = self.elapsed_ms >= self.total_ms || skipped;
        (done, music_trigger)
    }
}
