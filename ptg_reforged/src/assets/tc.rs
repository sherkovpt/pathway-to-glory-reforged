/// Decoded Pathway to Glory `.tc` image/sprite (all frames as RGBA8).
#[derive(Clone, Debug)]
pub struct TcImage {
    pub flags: u16,
    pub width: u16,
    pub height: u16,
    pub frames: Vec<Vec<u8>>, // each frame is width * height * 4 bytes (RGBA8)
}

#[inline]
fn argb4444_to_rgba(c: u16, force_opaque: bool) -> [u8; 4] {
    let a = if force_opaque {
        255
    } else {
        (((c >> 12) & 0xf) * 17) as u8
    };
    let r = (((c >> 8) & 0xf) * 17) as u8;
    let g = (((c >> 4) & 0xf) * 17) as u8;
    let b = ((c & 0xf) * 17) as u8;
    [r, g, b, a]
}

fn read_u16(data: &[u8], pos: &mut usize) -> Option<u16> {
    if *pos + 2 > data.len() {
        return None;
    }
    let v = u16::from_le_bytes([data[*pos], data[*pos + 1]]);
    *pos += 2;
    Some(v)
}

fn read_u32(data: &[u8], pos: &mut usize) -> Option<u32> {
    if *pos + 4 > data.len() {
        return None;
    }
    let v = u32::from_le_bytes([data[*pos], data[*pos + 1], data[*pos + 2], data[*pos + 3]]);
    *pos += 4;
    Some(v)
}

impl TcImage {
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < 8 {
            return None;
        }
        let flags = u16::from_le_bytes([data[0], data[1]]);
        let width = u16::from_le_bytes([data[2], data[3]]);
        let height = u16::from_le_bytes([data[4], data[5]]);
        let nframes = u16::from_le_bytes([data[6], data[7]]).max(1);
        if width == 0 || height == 0 || width > 1024 || height > 1024 {
            return None;
        }
        let w = width as usize;
        let h = height as usize;
        let mut frames = Vec::with_capacity(nframes as usize);

        match flags {
            0 => {
                // Opaque 4x4 block-compressed 12-bit RGB444 (12 bytes per 4x4 block)
                let mut pos = 8;
                let bw = w / 4;
                let bh = h / 4;
                let bw_eff = if bw == 0 { w.div_ceil(4) } else { bw };
                let bh_eff = if bh == 0 { h.div_ceil(4) } else { bh };
                for _ in 0..nframes {
                    let mut img = vec![0u8; w * h * 4];
                    for by in 0..bh_eff {
                        for bx in 0..bw_eff {
                            if pos + 12 > data.len() {
                                break;
                            }
                            let idxs = read_u32(data, &mut pos)?;
                            let pal = [
                                read_u16(data, &mut pos)?,
                                read_u16(data, &mut pos)?,
                                read_u16(data, &mut pos)?,
                                read_u16(data, &mut pos)?,
                            ];
                            for py in 0..4 {
                                let y = by * 4 + py;
                                if y >= h {
                                    continue;
                                }
                                for px in 0..4 {
                                    let x = bx * 4 + px;
                                    if x >= w {
                                        continue;
                                    }
                                    let ci = ((idxs >> ((py * 4 + px) * 2)) & 3) as usize;
                                    let rgba = argb4444_to_rgba(pal[ci], true);
                                    let o = (y * w + x) * 4;
                                    img[o..o + 4].copy_from_slice(&rgba);
                                }
                            }
                        }
                    }
                    // Fill any edge remainder row/col if height/width wasn't multiple of 4
                    if bh_eff * 4 < h && bh_eff > 0 {
                        let src_y = bh_eff * 4 - 1;
                        for y in (bh_eff * 4)..h {
                            for x in 0..w {
                                let so = (src_y * w + x) * 4;
                                let do_ = (y * w + x) * 4;
                                let px = [img[so], img[so + 1], img[so + 2], img[so + 3]];
                                img[do_..do_ + 4].copy_from_slice(&px);
                            }
                        }
                    }
                    if bw_eff * 4 < w && bw_eff > 0 {
                        let src_x = bw_eff * 4 - 1;
                        for y in 0..h {
                            let so = (y * w + src_x) * 4;
                            let px = [img[so], img[so + 1], img[so + 2], img[so + 3]];
                            for x in (bw_eff * 4)..w {
                                let do_ = (y * w + x) * 4;
                                img[do_..do_ + 4].copy_from_slice(&px);
                            }
                        }
                    }
                    frames.push(img);
                }
            }
            1 | 3 => {
                // Single-span per row RLE ARGB4444
                let mut pos = 8;
                for _ in 0..nframes {
                    let mut img = vec![0u8; w * h * 4];
                    for y in 0..h {
                        if pos + 2 > data.len() {
                            break;
                        }
                        let skip = data[pos] as usize;
                        let cnt = data[pos + 1] as usize;
                        pos += 2;
                        if skip == 0xff && cnt == 0xff {
                            continue;
                        }
                        for i in 0..cnt {
                            let Some(c) = read_u16(data, &mut pos) else {
                                break;
                            };
                            let x = skip + i;
                            if x < w {
                                let rgba = argb4444_to_rgba(c, false);
                                let o = (y * w + x) * 4;
                                img[o..o + 4].copy_from_slice(&rgba);
                            }
                        }
                    }
                    frames.push(img);
                }
            }
            4 | 8 => {
                // Multi-span RLE (skip, alpha_cnt, alpha_pixels..., opaque_cnt(u16), opaque_pixels...)
                let mut pos = 12; // skip u32 total_size at [8..12]
                if pos > data.len() {
                    return None;
                }
                for _ in 0..nframes {
                    let fend = if flags == 8 {
                        let Some(fsz) = read_u32(data, &mut pos) else {
                            break;
                        };
                        (pos + fsz as usize).min(data.len())
                    } else {
                        data.len()
                    };
                    let mut img = vec![0u8; w * h * 4];
                    for y in 0..h {
                        if pos >= fend {
                            break;
                        }
                        if pos + 2 <= fend && data[pos] == 0xff && data[pos + 1] == 0xff {
                            pos += 2;
                            continue;
                        }
                        let mut x = 0usize;
                        while x < w && pos + 2 <= fend {
                            let skip = data[pos] as usize;
                            let acnt = data[pos + 1] as usize;
                            pos += 2;
                            x += skip;
                            for _ in 0..acnt {
                                if pos + 2 > fend {
                                    break;
                                }
                                let c = u16::from_le_bytes([data[pos], data[pos + 1]]);
                                pos += 2;
                                if x < w {
                                    let rgba = argb4444_to_rgba(c, false);
                                    let o = (y * w + x) * 4;
                                    img[o..o + 4].copy_from_slice(&rgba);
                                }
                                x += 1;
                            }
                            if pos + 2 > fend {
                                break;
                            }
                            let ocnt = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
                            pos += 2;
                            for _ in 0..ocnt {
                                if pos + 2 > fend {
                                    break;
                                }
                                let c = u16::from_le_bytes([data[pos], data[pos + 1]]);
                                pos += 2;
                                if x < w {
                                    let rgba = argb4444_to_rgba(c, true);
                                    let o = (y * w + x) * 4;
                                    img[o..o + 4].copy_from_slice(&rgba);
                                }
                                x += 1;
                            }
                        }
                    }
                    if flags == 8 {
                        pos = fend;
                    }
                    frames.push(img);
                }
            }
            _ => return None,
        }

        if frames.is_empty() {
            return None;
        }
        Some(Self {
            flags,
            width,
            height,
            frames,
        })
    }
}
