//! Tempo detection: an onset-strength envelope, autocorrelated over plausible
//! tempos, then the beat phase with the strongest onsets.

use crate::AudioData;

const HOP: usize = 512;

/// Returns `(bpm, first_beat_ms)`, or `None` for silence or very short audio.
pub fn detect_bpm(audio: &AudioData) -> Option<(f32, u64)> {
    let ch = audio.channels as usize;
    let frames = audio.frames();
    if frames < audio.sample_rate as usize * 5 {
        return None;
    }
    // Log energy per hop, then its positive change (onset strength).
    let energy: Vec<f32> = (0..frames / HOP)
        .map(|i| {
            let s = &audio.samples[i * HOP * ch..(i + 1) * HOP * ch];
            (1.0 + 1000.0 * s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).ln()
        })
        .collect();
    let mut onset: Vec<f32> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
    let mean = onset.iter().sum::<f32>() / onset.len().max(1) as f32;
    if mean <= 1e-6 {
        return None;
    }
    for o in &mut onset {
        *o = (*o - mean).max(0.0);
    }

    let hop_s = HOP as f32 / audio.sample_rate as f32;
    let lag_for = |bpm: f32| 60.0 / (bpm * hop_s);
    let (min_lag, max_lag) = (lag_for(200.0).floor() as usize, lag_for(60.0).ceil() as usize);
    let ac: Vec<f32> = (0..=max_lag + 1)
        .map(|lag| if lag < min_lag { 0.0 } else { onset.iter().zip(&onset[lag.min(onset.len())..]).map(|(a, b)| a * b).sum() })
        .collect();
    // Mild preference for tempos around 120 BPM to avoid half/double picks.
    let weight = |lag: usize| {
        let bpm = 60.0 / (lag as f32 * hop_s);
        (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp()
    };
    let best = (min_lag..=max_lag).max_by(|&a, &b| (ac[a] * weight(a)).total_cmp(&(ac[b] * weight(b))))?;
    if ac[best] <= 0.0 {
        return None;
    }
    // Parabolic refinement around the peak.
    let (y0, y1, y2) = (ac[best - 1], ac[best], ac[best + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-9 { (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5) } else { 0.0 };
    let rough = best as f32 + shift;

    // Joint fine search of period and phase: the beat grid that lands on the most
    // onset energy. A tiny period error drifts a lot over a whole song.
    let score = |period: f32, ph: usize| {
        (0..).map(|k| (ph as f32 + k as f32 * period).round() as usize).take_while(|&i| i < onset.len()).map(|i| onset[i]).sum::<f32>()
    };
    let mut best_fit = (f32::MIN, rough, 0usize);
    for step in -200..=200 {
        let period = rough * (1.0 + step as f32 * 0.0001);
        for ph in 0..period.ceil() as usize {
            let s = score(period, ph);
            if s > best_fit.0 {
                best_fit = (s, period, ph);
            }
        }
    }
    let (_, period, phase) = best_fit;
    // Not rounded: 0.05 BPM off is a tenth of a second by the end of a song.
    let bpm = 60.0 / (period * hop_s);
    // onset[i] measures the change into hop i + 1.
    let offset_ms = ((phase + 1) as f32 * hop_s * 1000.0).round() as u64;
    Some((bpm, offset_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(bpm: f32, offset_s: f32, seconds: f32) -> AudioData {
        let sr = crate::SAMPLE_RATE as f32;
        let n = (seconds * sr) as usize;
        let mut samples = vec![0.0f32; n * 2];
        let period = 60.0 / bpm;
        let mut t = offset_s;
        while t < seconds {
            let start = (t * sr) as usize;
            for i in 0..(0.03 * sr) as usize {
                if start + i < n {
                    let v = (i as f32 * 0.3).sin() * (1.0 - i as f32 / (0.03 * sr));
                    samples[(start + i) * 2] = v;
                    samples[(start + i) * 2 + 1] = v;
                }
            }
            t += period;
        }
        AudioData { sample_rate: crate::SAMPLE_RATE, channels: 2, samples }
    }

    #[test]
    fn finds_tempo_and_phase_of_a_click_track() {
        for (bpm, off) in [(120.0, 0.25), (95.0, 0.6), (140.0, 0.1)] {
            let (got, offset) = detect_bpm(&clicks(bpm, off, 30.0)).unwrap();
            assert!((got - bpm).abs() < 1.5, "expected {bpm}, got {got}");
            let period_ms = 60_000.0 / bpm;
            let diff = (offset as f32 - off * 1000.0).rem_euclid(period_ms);
            assert!(diff < 25.0 || period_ms - diff < 25.0, "offset {offset} vs {off}");
        }
    }
}
