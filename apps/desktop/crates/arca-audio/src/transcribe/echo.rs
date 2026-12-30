//! Estimate delayed speaker playback on a copy of the microphone track.
//! Work on the same part only. No calibration or voice data survives a read.
use sonora_fft::fft4g::Fft4g;

const MS: usize = crate::SAMPLE_RATE as usize / 1000;
pub(super) const DELAY: usize = 384 * MS;
// Tap and microphone buffers can reach the writer in either order.
pub(super) const LOOKAHEAD: usize = 64 * MS;
const N: usize = 16_384;
const WINDOW: usize = N - DELAY;
pub(super) const STEP: usize = 10 * MS;
const FRAME: usize = 3 * STEP;
// Input gain on the physical microphone is independent of the system tap.
const MAX_GAIN: f32 = 2.;

fn power(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

fn similarity(x: &[f32], y: &[f32]) -> (f32, f32) {
    let xy = x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>();
    let yy = power(y).max(1.);
    (xy / (power(x).max(1.) * yy).sqrt(), xy / yy)
}

// Apply a real frequency response. fft4g packs DC and Nyquist into
// the first pair, then stores one complex value per frequency.
fn apply(fft: &Fft4g, signal: &mut [f32], response: &[f32]) {
    fft.rdft(signal);
    signal[0] *= response[0];
    signal[1] *= response[1];
    let bins = signal[2..].as_chunks_mut::<2>().0;
    for (x, y) in bins.iter_mut().zip(response[2..].as_chunks::<2>().0) {
        let (a, b) = (x[0], x[1]);
        x[0] = a * y[0] - b * y[1];
        x[1] = b * y[0] + a * y[1];
    }
    fft.irdft(signal);
    for s in signal {
        *s *= 2. / N as f32;
    }
}

// Regularized inverse. Limit the contribution of frequencies that were
// barely present in the playback, including gaps between remote words.
fn inverse(spectrum: &[f32]) -> Vec<f32> {
    let floor = 1. + 0.001 * power(spectrum) / N as f32;
    let mut inv = spectrum.to_vec();
    for x in &mut inv[..2] {
        *x /= *x * *x + floor;
    }
    for pair in inv[2..].as_chunks_mut::<2>().0 {
        let scale = (power(pair) + floor).recip();
        pair[0] *= scale;
        pair[1] *= -scale;
    }
    inv
}

fn predict(fft: &Fft4g, speaker: &[f32], path: &[f32]) -> Vec<f32> {
    let mut prediction = path.to_vec();
    apply(fft, &mut prediction, speaker);
    prediction
}

// Learn late reflections only when the block already agrees with the
// playback prediction. Smooth the inverse power across such blocks so
// quiet frequencies and a single reply cannot dominate the update.
fn reflections(
    fft: &Fft4g,
    mic: &[f32],
    speaker: &[f32],
    path: &[f32],
    average: &mut [f32],
    prediction: &[f32],
) -> Option<Vec<f32>> {
    let valid = DELAY..DELAY + mic.len();
    let (score, gain) = similarity(mic, &prediction[valid.clone()]);
    // Even a 0.997 match can mask someone 30 dB below the playback.
    // Stop learning only at the quantization limit of a near-exact copy.
    if !(0.87..0.99999).contains(&score) || !(0.72..1.24).contains(&gain) {
        return None;
    }
    let mut inv = speaker.to_vec();
    let floor = 1. + 0.01 * power(speaker) / N as f32;
    inv[..2].fill(0.);
    for (bin, prev) in inv[2..].as_chunks_mut::<2>().0.iter_mut().zip(average) {
        let energy = power(bin);
        *prev = 0.5 * (*prev + energy);
        let scale = 0.75 / (0.4 * energy + 0.65 * *prev + floor);
        bin[0] *= scale;
        bin[1] *= -scale;
    }
    let mut proposed = path.to_vec();
    let mut predicted = prediction.to_vec();
    for _ in 0..4 {
        predicted[..DELAY].fill(0.);
        for (x, &y) in predicted[valid.clone()].iter_mut().zip(mic) {
            *x = y - *x;
        }
        predicted[valid.end..].fill(0.);
        apply(fft, &mut predicted, &inv);
        for (x, y) in proposed[MS..DELAY].iter_mut().zip(&predicted[MS..DELAY]) {
            *x += y;
        }
        predicted = predict(fft, speaker, &proposed);
    }
    let change = proposed
        .iter()
        .zip(path.iter())
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>();
    (change < 0.6 * power(path) && similarity(mic, &predicted[valid]).0 > score).then_some(proposed)
}

// Overlap-save. Playback includes DELAY history samples, so only
// prediction[DELAY..] corresponds to the microphone block. A change in
// either track needs fresh waveform evidence before replacing an old path.
fn estimate(
    fft: &Fft4g,
    mic: &[f32],
    reference: &[f32],
    speaker: &[f32],
    path: &mut Vec<f32>,
    advance: &mut usize,
) -> Vec<f32> {
    let mut prediction = predict(fft, speaker, path);
    let previous = similarity(mic, &prediction[DELAY..DELAY + mic.len()]).0;
    if previous > 0.996 || mic.len() < 200 * MS || !mic.iter().any(|x| x.abs() >= 32.) {
        return prediction;
    }
    let inv = inverse(speaker);
    let mut trial = vec![0.; N];
    trial[DELAY..DELAY + mic.len()].copy_from_slice(mic);
    apply(fft, &mut trial, &inv);
    // A negative lag wraps around the inverse FFT. Retry with a shifted
    // reference only when the strongest peak is early. Leave the normal
    // path, including its block boundaries, unchanged otherwise.
    if *advance == 0 {
        let early = trial[N - LOOKAHEAD + MS..]
            .iter()
            .chain(&trial[..MS])
            .map(|x| x.abs())
            .fold(0., f32::max);
        if early > (8. * (power(&trial) / N as f32).sqrt()).max(0.001)
            && early <= MAX_GAIN
            && trial[MS..DELAY].iter().all(|x| x.abs() < early)
        {
            *advance = LOOKAHEAD;
            return prediction;
        }
    }
    trial[DELAY..].fill(0.);
    let (delay, peak) = trial[..DELAY]
        .iter()
        .map(|x| x.abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let rms = (power(&trial) / DELAY as f32).sqrt();
    // Ignore a peak outside the supported window.
    if delay < MS || peak < (8. * rms).max(0.001) || peak > MAX_GAIN {
        return prediction;
    }
    let from = DELAY - delay;
    let direct = &reference[from..from + mic.len()];
    let (_, gain) = similarity(mic, direct);
    let error = mic
        .iter()
        .zip(direct)
        .map(|(a, b)| (a - gain * b).powi(2))
        .sum::<f32>();
    if gain.abs() <= MAX_GAIN && error < 2. * mic.len() as f32 {
        if delay < *advance + MS {
            return prediction;
        }
        // A nearly bit-exact copy has no room response to estimate.
        path.fill(0.);
        path[delay] = gain;
        for (y, x) in prediction[DELAY..].iter_mut().zip(direct) {
            *y = gain * x;
        }
        return prediction;
    }

    // Retain only distinct peaks and their immediate neighbours. Diffuse
    // correlation (music or two voices) is not enough to learn a filter.
    let cutoff = (peak * 0.025).max(3. * rms);
    let mut keep = vec![false; DELAY];
    let mut peaks = 0;
    for (i, x) in trial[..DELAY].iter().enumerate() {
        if x.abs() > cutoff {
            peaks += 1;
            if peaks > 72 {
                return prediction;
            }
            keep[i.saturating_sub(2)..(i + 3).min(DELAY)].fill(true);
        }
    }
    for (x, k) in trial.iter_mut().zip(&keep) {
        if !k {
            *x = 0.;
        }
    }
    // Refine the sparse impulse response against the actual error.
    // The fixed iteration count bounds the work for each 640 ms block.
    for _ in 0..5 {
        let mut residual = predict(fft, speaker, &trial);
        residual[..DELAY].fill(0.);
        for (p, &x) in residual[DELAY..].iter_mut().zip(mic) {
            *p = x - *p;
        }
        residual[DELAY + mic.len()..].fill(0.);
        apply(fft, &mut residual, &inv);
        for (i, &k) in keep.iter().enumerate() {
            if k {
                trial[i] += residual[i];
            }
        }
    }
    // A digital monitor can play our own voice back. For earlier peaks
    // require distinct room reflections and a nontrivial direct response.
    if delay < *advance + MS {
        let direct = trial[delay].abs();
        if trial[delay + MS..DELAY]
            .iter()
            .filter(|x| x.abs() > 0.08 * direct)
            .take(2)
            .count()
            < 2
            || similarity(mic, &reference[from..from + mic.len()]).0.abs() > 0.985
        {
            return prediction;
        }
    }
    let proposed = predict(fft, speaker, &trial);
    if power(&trial) < MAX_GAIN * MAX_GAIN
        && similarity(mic, &proposed[DELAY..DELAY + mic.len()]).0 > (previous + 0.001).max(0.6)
    {
        *path = trial;
        return proposed;
    }
    prediction
}

// A weak local voice can be hidden under much louder playback. Subtract
// only the correlated component in consecutive matching frames. Keep the
// original on a mismatch, and never touch a microphone-only tail.
pub(super) fn suppress(
    mic: &mut [i16],
    reference: &[i16],
    lead: usize,
    for_decoder: bool,
) -> Vec<f32> {
    let len = mic.len().min(reference.len().saturating_sub(lead));
    if len < 200 * MS || !reference.iter().any(|s| s.unsigned_abs() >= 65) {
        return Vec::new();
    }
    let fft = Fft4g::new(N);
    let mut path = vec![0.; N];
    let mut average = vec![0.; N / 2 - 1];
    let mut pending: Option<Vec<f32>> = None;
    let mut prediction = Vec::with_capacity(len);
    let mut history = vec![0.; N];
    let mut advance = 0;
    'blocks: for (i, block) in mic[..len].chunks(WINDOW).enumerate() {
        let samples = block.iter().map(|&s| f32::from(s)).collect::<Vec<_>>();
        let (speaker, mut estimated) = loop {
            let start = lead + i * WINDOW + advance;
            let begin = start.saturating_sub(DELAY);
            let end = (start + block.len()).min(reference.len());
            history.fill(0.);
            for (to, &s) in history[DELAY.saturating_sub(start)..]
                .iter_mut()
                .zip(&reference[begin..end])
            {
                *to = f32::from(s);
            }
            if block.iter().all(|&x| x == 0) || !history.iter().any(|x| x.abs() >= 65.) {
                prediction.resize(prediction.len() + block.len(), 0.);
                continue 'blocks;
            }
            let mut speaker = history.clone();
            fft.rdft(&mut speaker);
            let current = advance;
            let estimated = estimate(&fft, &samples, &history, &speaker, &mut path, &mut advance);
            if current == advance {
                break (speaker, estimated);
            }
            path.fill(0.);
            pending = None;
            average.fill(0.);
        };
        // Never subtract a dense filter from its own training window. It
        // can fit part of a quiet reply coincidentally. Require the proposed
        // path to predict the next independent block better as well.
        let score = |x: &[f32]| similarity(&samples, &x[DELAY..DELAY + block.len()]).0;
        if let Some(proposed) = pending.take() {
            let next = predict(&fft, &speaker, &proposed);
            if score(&next) > score(&estimated).max(0.80) {
                estimated = next;
                path = proposed;
            }
        }
        pending = reflections(&fft, &samples, &speaker, &path, &mut average, &estimated);
        prediction.extend_from_slice(&estimated[DELAY..DELAY + block.len()]);
    }
    let gains = mic[..len]
        .chunks(FRAME)
        .zip(prediction.chunks(FRAME))
        .map(|(x, y)| {
            let mut samples = [0.; FRAME];
            for (to, &s) in samples.iter_mut().zip(x) {
                *to = f32::from(s);
            }
            let (score, gain) = similarity(&samples[..x.len()], y);
            if score > 0.6 && (0.4..1.75).contains(&gain) && x.len() >= 10 * MS {
                gain
            } else {
                0.
            }
        })
        .collect::<Vec<_>>();
    let mut removed = 0;
    let mut playback = if for_decoder {
        vec![0.; len.div_ceil(STEP)]
    } else {
        Vec::new()
    };
    for (i, (x, y)) in mic[..len]
        .chunks_mut(FRAME)
        .zip(prediction.chunks(FRAME))
        .enumerate()
    {
        let gain = gains[i];
        if gain == 0. || !(i > 0 && gains[i - 1] > 0. || gains.get(i + 1).is_some_and(|g| *g > 0.))
        {
            continue;
        }
        removed += x.len();
        if for_decoder {
            for (level, frame) in playback[i * (FRAME / STEP)..]
                .iter_mut()
                .zip(y.chunks(STEP))
            {
                *level = gain * (power(frame) / frame.len() as f32).sqrt();
            }
        }
        for (a, &b) in x.iter_mut().zip(y) {
            *a = (f32::from(*a) - gain * b).round() as i16;
        }
        // Remove quantization error after an exact copy, never a whole
        // matched frame that could contain an independent interjection.
        if x.iter().all(|s| s.unsigned_abs() <= 2) {
            x.fill(0);
        }
    }
    if !for_decoder || removed < 500 * MS {
        return Vec::new();
    }
    condition(&mut mic[..len], &playback);
    playback
}

/// Faint room tone left by speaker cancellation otherwise fills Whisper's
/// entire context with apparent speech. Only condition an already matched
/// microphone when there is a large dynamic range. Use 10 ms RMS, require
/// sustained activity rather than a click, and keep 250 ms of context.
fn condition(mic: &mut [i16], playback: &[f32]) {
    if mic.len() < 2000 * MS {
        return;
    }
    let levels: Vec<_> = mic
        .chunks(STEP)
        .map(|frame| {
            let power = frame.iter().map(|&x| f32::from(x).powi(2)).sum::<f32>();
            (power / frame.len() as f32).sqrt()
        })
        .collect();
    let mut ranked = levels.clone();
    ranked.sort_unstable_by(f32::total_cmp);
    let floor = ranked[ranked.len() / 10];
    let speech = ranked[ranked.len() * 99 / 100];
    let threshold = (3.5 * floor).clamp(24., 85.).min(speech / 25.);
    if threshold < 4. || speech < 10. * floor {
        return;
    }
    // A nearby speaker and someone across the table can be tens of dB
    // apart. Use the stronger threshold only near actual cancellations.
    // Even there, preserve a sustained rise above the microphone floor.
    let quiet = (1.5 * floor).max(5.).min(threshold);
    let mut keep_to = 0;
    for (i, window) in levels.windows(8).enumerate() {
        let mid = i + 4;
        let echo = playback[mid.saturating_sub(10)..(mid + 11).min(levels.len())]
            .iter()
            .any(|&v| v > quiet);
        let rises = |level, cap| window.iter().map(|v| v.min(cap)).sum::<f32>() > level * 8.;
        if rises(threshold, threshold * 2.66)
            || (!echo && rises(quiet, quiet * 2.))
            || window.iter().all(|&v| v > 2.25 * floor && v > 5.)
        {
            let start = mid.saturating_sub(25) * STEP;
            if start > keep_to {
                mic[keep_to..start].fill(0);
            }
            keep_to = ((mid + 26) * STEP).min(mic.len());
        }
    }
    if keep_to == 0 {
        return;
    }
    mic[keep_to..].fill(0);
    // Only boost a very quiet input, with 6 dB of headroom after gain.
    let peak = mic.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    if (200..=4096).contains(&peak) {
        for v in mic {
            *v *= 4;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_gain(cleaned: &[i16], local: &[i16]) -> f64 {
        let dot = |a: &[i16]| {
            a.iter()
                .zip(local)
                .map(|(&x, &y)| f64::from(x) * f64::from(y))
                .sum::<f64>()
        };
        dot(cleaned) / dot(local)
    }

    fn speech(seed: u32, n: usize) -> Vec<i16> {
        let mut state = seed;
        (0..n)
            .map(|i| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (state >> 16) as i16;
                if (i / 80) % 32 >= 23 { 0 } else { noise / 3 }
            })
            .collect()
    }

    fn echo(audio: &[i16], delay: usize) -> Vec<i16> {
        let mut out = vec![0; audio.len()];
        for (v, source) in out[delay..].iter_mut().zip(audio) {
            *v = source / 5;
        }
        out
    }

    #[test]
    fn a_delayed_playback_copy_is_not_a_second_speaker() {
        let system = speech(11, 48_000);
        for delay in [112, 817, 2400, 3715] {
            let mut mic = echo(&system, delay);
            suppress(&mut mic, &system, 0, false);
            assert_eq!(mic.len(), system.len());
            assert!(
                mic.iter().filter(|&&x| x.abs() > 4).count() < 240,
                "delay {delay}"
            );
        }
    }

    #[test]
    fn a_high_gain_microphone_can_pick_up_a_loud_delayed_copy() {
        let system = speech(117, 48_000);
        for gain in [0.8, 1., 1.25] {
            let mut mic = vec![0; system.len()];
            for (to, x) in mic[770..].iter_mut().zip(&system) {
                *to = (f32::from(*x) * gain).round() as i16;
            }
            suppress(&mut mic, &system, 0, false);
            assert!(
                mic.iter().filter(|s| s.unsigned_abs() > 4).count() < 240,
                "playback gain {gain}"
            );
        }
    }

    fn check_removed(mixed: &[i16], local: &[i16], cleaned: &[i16]) {
        let residual = |x: &[i16]| {
            x.iter()
                .zip(local)
                .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
                .sum::<f64>()
        };
        let ratio = residual(cleaned) / residual(mixed);
        assert!(
            ratio < 0.1,
            "residual echo power during simultaneous speech {ratio}"
        );
    }

    #[test]
    fn keep_concurrent_speech_and_the_mic_only_tail() {
        let system = speech(31, 48_000);
        let mut mic = echo(&system, 912);
        let local = speech(71, 4_800);
        for (x, v) in mic[18_240..23_040].iter_mut().zip(local) {
            *x += v;
        }
        mic.extend(speech(47, 3_200));
        let before = mic.clone();
        suppress(&mut mic, &system, 0, false);
        assert_eq!(&mic[18_240..23_040], &before[18_240..23_040]);
        assert_eq!(&mic[48_000..], &before[48_000..]);
        assert!(mic[..15_360].iter().all(|&x| x.abs() <= 4));
    }

    #[test]
    fn a_quiet_interjection_over_playback_survives() {
        let system = speech(31, 48_000);
        let mut mic = echo(&system, 912);
        let local: Vec<_> = speech(71, 4_800).iter().map(|v| v / 8).collect();
        for (x, v) in mic[18_240..23_040].iter_mut().zip(&local) {
            *x += v;
        }
        let mixed = mic[18_240..23_040].to_vec();
        suppress(&mut mic, &system, 0, false);
        check_removed(&mixed, &local, &mic[18_240..23_040]);
        // Projection onto the clean local signal tests retained speech even
        // when the amplitude of the mixed waveform changes.
        let gain = local_gain(&mic[18_240..23_040], &local);
        assert!((0.9..1.1).contains(&gain), "local gain {gain}");
    }

    #[test]
    fn reflected_playback_and_a_quieter_simultaneous_reply() {
        let system = speech(957, 80_000);
        let mut room = vec![0i16; system.len()];
        for (delay, scale) in [(970, 8), (971, 8), (1241, -16), (2663, 26)] {
            for (dest, value) in room[delay..].iter_mut().zip(&system) {
                *dest += value / scale;
            }
        }
        let local = speech(77, 8_000).iter().map(|x| x / 13).collect::<Vec<_>>();
        for (dest, value) in room[32_000..40_000].iter_mut().zip(&local) {
            *dest += value;
        }
        let power = |x: &[i16]| x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        let before = power(&room[16_000..32_000]);
        let mixed = room[32_000..40_000].to_vec();
        suppress(&mut room, &system, 0, false);
        check_removed(&mixed, &local, &room[32_000..40_000]);
        let remaining = power(&room[16_000..32_000]) / before;
        assert!(
            remaining < 0.01,
            "reflected playback power ratio {remaining}"
        );
        let gain = local_gain(&room[32_000..40_000], &local);
        assert!((0.9..1.1).contains(&gain), "reply gain {gain}");
    }

    #[test]
    fn diffuse_reflections_are_learned_without_learning_the_local_voice() {
        let system = speech(787, 128_000);
        let mut seed = 7953u32;
        let mut mic: Vec<_> = echo(&system, 760).into_iter().map(f32::from).collect();
        for i in 0..256 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let gain = if seed & 1 == 0 { 0.004 } else { -0.004 };
            let delay = 800 + i * 14 + ((seed >> 16) % 13) as usize;
            for (mix, &s) in mic[delay..].iter_mut().zip(&system) {
                *mix += f32::from(s) * gain;
            }
        }
        let mut mic = mic
            .into_iter()
            .map(|v| v.round() as i16)
            .collect::<Vec<_>>();
        let local: Vec<_> = speech(85, 9_000).iter().map(|s| s / 16).collect();
        for (x, &sample) in mic[96_000..105_000].iter_mut().zip(&local) {
            *x += sample;
        }
        let mixed = mic.clone();
        suppress(&mut mic, &system, 0, false);
        let energy = |x: &[i16]| x.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>();
        let left = energy(&mic[48_000..96_000]) / energy(&mixed[48_000..96_000]);
        assert!(left < 0.02, "residual reflection power {left}");
        let gain = local_gain(&mic[96_000..105_000], &local);
        assert!((0.9..1.1).contains(&gain), "retained voice {gain}");
        check_removed(&mixed[96_000..105_000], &local, &mic[96_000..105_000]);
    }

    #[test]
    fn modest_late_reflections_do_not_obscure_quiet_speech() {
        let system = speech(919, 128_000);
        let mut mic = echo(&system, 450);
        // Low reflections can hide quiet speech despite > 0.997 correlation
        // between the direct path and the microphone.
        for i in 0..48 {
            let delay = 1000 + 41 * i;
            for (mix, &x) in mic[delay..].iter_mut().zip(&system) {
                *mix += x / if i % 2 == 0 { 850 } else { -850 };
            }
        }
        suppress(&mut mic, &system, 0, false);
        let tail = &mic[96_000..];
        let rms =
            (tail.iter().map(|&s| f32::from(s).powi(2)).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(rms < 16., "late reflections {rms}");
    }

    #[test]
    fn room_playback_can_arrive_before_the_system_track() {
        let system = speech(927, 48_000);
        for lag in [-960, -64, 0, 8, 5600] {
            let mut mic = vec![0; system.len()];
            for (i, sample) in mic.iter_mut().enumerate() {
                for (offset, scale) in [(0, 5), (58, -16), (123, 32)] {
                    if let Some(x) = system.get((i as i32 - lag - offset) as usize) {
                        *sample += x / scale;
                    }
                }
            }
            let before = mic.clone();
            suppress(&mut mic, &system, 0, false);
            check_removed(&before, &vec![0; mic.len()], &mic);
        }
    }

    #[test]
    fn monitoring_the_mic_with_a_buffer_delay_keeps_the_voice() {
        let original = speech(27, 48_000);
        for delay in [0, 64, 960] {
            let mut system = vec![0; original.len()];
            system[delay..].copy_from_slice(&original[..original.len() - delay]);
            let mut mic = original.clone();
            suppress(&mut mic, &system, 0, true);
            assert_eq!(mic, original);
        }
    }

    #[test]
    fn a_microphone_monitor_with_no_delay_is_not_a_playback_echo() {
        let system = speech(927, 48_000);
        let mut mic = echo(&system, 0);
        let original = mic.clone();
        suppress(&mut mic, &system, 0, false);
        assert!(mic == original);
    }

    #[test]
    fn an_unrelated_track_or_similar_cadence_alone_cannot_mute_a_turn() {
        let system = speech(35, 48_000);
        for original in [
            speech(71, 48_000),
            speech(7, 2_300),
            vec![i16::MIN; 32_000],
            vec![12; 32_000],
            vec![0; 32_000],
            system.clone(),
        ] {
            let mut mic = original.clone();
            suppress(&mut mic, &system, 0, false);
            assert_eq!(mic, original);
        }
        let mut mic = echo(&system, 650);
        let original = mic.clone();
        suppress(&mut mic, &[], 0, false);
        assert_eq!(mic, original);
    }
}
