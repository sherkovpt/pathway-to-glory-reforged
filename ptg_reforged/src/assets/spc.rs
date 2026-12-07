/// Decodes Pathway to Glory `.spc` 4-bit DPCM audio files (8000 Hz mono)
/// into clean 16000 Hz 16-bit PCM WAV bytes ready for `macroquad::audio::load_sound_from_bytes`.
pub fn decode_spc_to_wav(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 32 {
        return None;
    }
    let num_blocks = u16::from_le_bytes([data[2], data[3]]) as usize;
    let samples_per_block = u16::from_le_bytes([data[4], data[5]]) as usize;
    let sample_rate = u16::from_le_bytes([data[6], data[7]]) as u32;
    if num_blocks == 0 || samples_per_block == 0 || sample_rate == 0 {
        return None;
    }
    let block_bytes = 34 + samples_per_block / 2;
    let mut pcm8k = Vec::with_capacity(num_blocks * samples_per_block);

    for b in 0..num_blocks {
        let off = 32 + b * block_bytes;
        if off + block_bytes > data.len() {
            break;
        }
        let blk = &data[off..off + block_bytes];
        let mut s = i16::from_le_bytes([blk[0], blk[1]]);
        let mut cb = [0i16; 16];
        for i in 0..16 {
            cb[i] = i16::from_le_bytes([blk[2 + i * 2], blk[3 + i * 2]]);
        }
        for &byte in &blk[34..] {
            let lo = (byte & 0x0f) as usize;
            let hi = (byte >> 4) as usize;
            s = s.wrapping_add(cb[lo]);
            pcm8k.push(s);
            s = s.wrapping_add(cb[hi]);
            pcm8k.push(s);
        }
    }

    if pcm8k.is_empty() {
        return None;
    }
    // 4 ms fade-in / fade-out: many samples start or end on a large non-zero value, which the
    // mixer turns into a sharp click when the sound starts or stops.
    let fade = (sample_rate as usize * 4 / 1000).max(1).min(pcm8k.len() / 2);
    let n = pcm8k.len();
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        pcm8k[i] = (pcm8k[i] as f32 * g) as i16;
        pcm8k[n - 1 - i] = (pcm8k[n - 1 - i] as f32 * g) as i16;
    }

    // 2x linear upsample (8kHz -> 16kHz) for smoother modern Windows audio output
    let out_rate = sample_rate * 2;
    let mut pcm16k = Vec::with_capacity(pcm8k.len() * 2);
    for i in 0..pcm8k.len() {
        let a = pcm8k[i] as i32;
        let b = if i + 1 < pcm8k.len() {
            pcm8k[i + 1] as i32
        } else {
            a
        };
        pcm16k.push(a as i16);
        pcm16k.push(((a + b) >> 1) as i16);
    }

    // Wrap in standard 44-byte RIFF/WAVE PCM header
    let data_bytes = (pcm16k.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&out_rate.to_le_bytes());
    wav.extend_from_slice(&(out_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in pcm16k {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    Some(wav)
}
