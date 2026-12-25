//! Take the other side of a call out of a microphone that heard it from the
//! loudspeaker. Nothing is touched unless that echo is actually there.
use super::dtln;
use super::echo::{DELAY, STEP};
use sonora_fft::fft4g::Fft4g;

const RATE: usize = crate::SAMPLE_RATE as usize;
/// Playback is compared with the microphone one second at a time.
const N: usize = 32_768;
/// The way from the speaker to the microphone is measured again this often.
/// Devices change, and the two run on separate clocks.
const BLOCK: usize = 10 * RATE;
/// Fewer comparisons with playback cannot tell an echo from a coincidence.
const EVIDENCE: usize = 8;
/// How far the best delay stands out from all others. Calls on headphones
/// stayed below 8, an echo 20 dB under the voice was above 25.
const CLEAR: f32 = 12.;
/// The model expects playback slightly before its echo.
const AHEAD: usize = 15 * RATE / 1000;
/// Clock differences to try, in steps of 8 parts per million either way.
const DRIFTS: std::ops::RangeInclusive<i32> = -50..=50;
const DRIFT_STEP: f32 = 8e-6;
const FULL: f32 = 32_768.;

/// Removes the echo from `mic`. `reference` starts `lead` samples earlier.
/// Returns what was removed as RMS per 10 ms, or `None` without a clear echo.
pub(super) fn remove(mic: &mut [i16], reference: &[i16], lead: usize) -> Option<Vec<f32>> {
    let len = mic.len();
    let near: Vec<_> = mic.iter().map(|&s| f32::from(s) / FULL).collect();
    let played: Vec<_> = (0..lead + len)
        .map(|i| reference.get(i).map_or(0., |&s| f32::from(s) / FULL))
        .collect();
    let paths = paths(&near, &played[lead..]);
    if paths.iter().all(Option::is_none) {
        return None;
    }
    let echo = echo_frames(&played[lead..], &paths);
    // Playback moved to where the microphone heard it.
    let aligned: Vec<_> = (0..len)
        .map(|i| {
            let shift = paths[i / BLOCK].map_or(0, |path| path.shift(i));
            (lead + i).checked_sub(shift).map_or(0., |at| played[at])
        })
        .collect();
    let cleaned = clean(&near, &aligned, &echo);
    let voice = voice_frames(&near, &cleaned, &echo);
    let (share, open) = (smooth(&echo), smooth(&voice));
    let mut removed = vec![0.; echo.len()];
    for (frame, level) in removed.iter_mut().enumerate() {
        let from = frame * STEP;
        let to = (from + STEP).min(len);
        for i in from..to {
            let share = between(&share, i);
            if share == 0. {
                continue;
            }
            let kept = near[i] * (1. - share) + cleaned[i] * share;
            let sample = (kept * between(&open, i) * FULL).round();
            *level += (f32::from(mic[i]) - sample).powi(2);
            mic[i] = sample as i16;
        }
        *level = (*level / (to - from) as f32).sqrt();
    }
    Some(removed)
}

/// How much later than the playback the microphone hears it.
#[derive(Clone, Copy)]
struct Path {
    delay: f32,
    /// Samples the delay grows by per sample, from this one on.
    drift: f32,
    from: usize,
}

impl Path {
    fn at(&self, sample: usize) -> f32 {
        self.delay + self.drift * (sample as f32 - self.from as f32)
    }

    /// The delay less the head start the model wants.
    fn shift(&self, sample: usize) -> usize {
        (self.at(sample) - AHEAD as f32).max(0.).round() as usize
    }
}

/// The path for each block, or `None` where the microphone hears no playback.
fn paths(mic: &[f32], played: &[f32]) -> Vec<Option<Path>> {
    let matches = matches(mic, played);
    (0..mic.len().div_ceil(BLOCK))
        .map(|block| {
            let middle = block * BLOCK + BLOCK / 2;
            // Look further only when this block alone cannot tell.
            for reach in 0..mic.len().div_ceil(BLOCK).max(2) {
                let nearby = (block.saturating_sub(reach) * BLOCK)..(block + reach + 1) * BLOCK;
                let from = matches.partition_point(|m| m.at < nearby.start);
                let to = matches.partition_point(|m| m.at < nearby.end);
                if to - from < EVIDENCE {
                    continue;
                }
                let path = path(&matches[from..to], middle);
                if path.is_some() || reach > 0 {
                    return path;
                }
            }
            None
        })
        .collect()
}

/// One second of both tracks compared at every delay.
struct Match {
    at: usize,
    delays: Vec<f32>,
}

/// Phase agreement from 150 to 6000 Hz, wherever the speaker plays.
fn matches(mic: &[f32], played: &[f32]) -> Vec<Match> {
    const BAND: std::ops::Range<usize> = 2 * (150 * N / RATE)..2 * (6000 * N / RATE);
    let fft = Fft4g::new(N);
    let window: Vec<_> = (0..RATE)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / RATE as f32).cos())
        .collect();
    let spectrum = |x: &[f32]| {
        let mut out = vec![0.; N];
        for ((y, x), w) in out.iter_mut().zip(x).zip(&window) {
            *y = x * w;
        }
        fft.rdft(&mut out);
        out
    };
    let quiet = (0.1 * rms(played)).max(0.001);
    (0..mic.len().saturating_sub(RATE))
        .step_by(RATE / 2)
        .filter(|&at| rms(&played[at..at + RATE]) >= quiet)
        .map(|at| {
            let mut phases = spectrum(&mic[at..at + RATE]);
            let speaker = spectrum(&played[at..at + RATE]);
            phases[..BAND.start].fill(0.);
            phases[BAND.end..].fill(0.);
            let bins = phases[BAND].as_chunks_mut::<2>().0;
            for (x, y) in bins.iter_mut().zip(speaker[BAND].as_chunks::<2>().0) {
                let cross = [x[0] * y[0] + x[1] * y[1], x[1] * y[0] - x[0] * y[1]];
                let size = cross[0].hypot(cross[1]) + 1e-9;
                *x = cross.map(|v| v / size);
            }
            fft.irdft(&mut phases);
            let delays = phases[..DELAY].to_vec();
            Match { at, delays }
        })
        .collect()
}

/// The delay and clock difference on which the matches agree, if one stands out.
fn path(matches: &[Match], middle: usize) -> Option<Path> {
    let mut best = (0., None);
    let mut sum = vec![0_f32; DELAY];
    for step in DRIFTS {
        let drift = step as f32 * DRIFT_STEP;
        sum.fill(0.);
        for m in matches {
            let time = m.at as f32 + RATE as f32 / 2. - middle as f32;
            let moved = (drift * time).round() as isize;
            let ahead = moved.max(0) as usize;
            let behind = (-moved).max(0) as usize;
            let delays = m.delays.get(ahead..).unwrap_or_default();
            for (x, y) in sum.iter_mut().skip(behind).zip(delays) {
                *x += y;
            }
        }
        let peak = sum.iter().map(|x| x.abs()).enumerate();
        let (delay, peak) = peak.max_by(|a, b| a.1.total_cmp(&b.1))?;
        let clear = peak / rms(&sum).max(f32::MIN_POSITIVE);
        // A loopback monitor can carry our own voice at zero delay.
        if clear > best.0 && delay >= RATE / 1000 {
            let path = Path {
                delay: delay as f32,
                drift,
                from: middle,
            };
            best = (clear, Some(path));
        }
    }
    best.1.filter(|_| best.0 > CLEAR)
}

/// The 10 ms frames in which the microphone can hear the speaker: from just
/// before the playback until the room has gone quiet again.
fn echo_frames(played: &[f32], paths: &[Option<Path>]) -> Vec<bool> {
    let levels: Vec<_> = played.chunks(STEP).map(rms).collect();
    let mut ranked = levels.clone();
    ranked.sort_unstable_by(f32::total_cmp);
    let loud = ranked[(ranked.len() - 1) * 95 / 100];
    let threshold = (0.02 * loud).max(0.001_78);
    let mut echo = vec![false; levels.len()];
    for (i, _) in levels.iter().enumerate().filter(|(_, l)| **l > threshold) {
        echo[i.saturating_sub(5)..(i + 40).min(levels.len())].fill(true);
    }
    for (i, echo) in echo.iter_mut().enumerate() {
        *echo &= paths[i * STEP / BLOCK].is_some();
    }
    echo
}

/// Runs the model over each stretch with an echo, with a second to settle in.
fn clean(mic: &[f32], reference: &[f32], echo: &[bool]) -> Vec<f32> {
    const SETTLE: usize = RATE / STEP;
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for i in (0..echo.len()).filter(|&i| echo[i]) {
        match stretches.last_mut() {
            Some((_, to)) if i < *to + SETTLE => *to = i + 1,
            _ => stretches.push((i, i + 1)),
        }
    }
    let mut out = mic.to_vec();
    for (from, to) in stretches {
        // One extra frame on each side for the soft edges.
        let from = from.saturating_sub(3);
        let start = from.saturating_sub(SETTLE) * STEP;
        let end = ((to + 3) * STEP).min(mic.len());
        let cleaned = dtln::clean(&mic[start..end], &reference[start..end]);
        out[from * STEP..end].copy_from_slice(&cleaned[from * STEP - start..]);
    }
    out
}

/// Where somebody at the microphone is still heard after the echo is gone,
/// with a quarter second around it. The rest is only what the echo left.
fn voice_frames(mic: &[f32], cleaned: &[f32], echo: &[bool]) -> Vec<bool> {
    let before: Vec<_> = mic.chunks(STEP).map(rms).collect();
    let around = average(&before, 9);
    let speaks: Vec<_> = cleaned
        .chunks(STEP)
        .zip(&around)
        .map(|(x, around)| f32::from(rms(x) > (0.12 * around).max(0.002_51)))
        .collect();
    let mut voice: Vec<_> = echo.iter().map(|echo| !echo).collect();
    for (i, share) in average(&speaks, 9).into_iter().enumerate() {
        if share > 0.55 {
            voice[i.saturating_sub(25)..(i + 25).min(echo.len())].fill(true);
        }
    }
    voice
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn average(x: &[f32], width: usize) -> Vec<f32> {
    let last = x.len() - 1;
    (0..x.len())
        .map(|i| {
            let window = (0..width).map(|k| (i + k).saturating_sub(width / 2).min(last));
            window.map(|at| x[at]).sum::<f32>() / width as f32
        })
        .collect()
}

/// Frames as a share with soft edges, so that switching makes no click.
fn smooth(frames: &[bool]) -> Vec<f32> {
    let values: Vec<_> = frames.iter().map(|&on| f32::from(on)).collect();
    average(&values, 5)
}

fn between(frames: &[f32], sample: usize) -> f32 {
    let position = (sample as f32 / STEP as f32 - 0.5).clamp(0., (frames.len() - 1) as f32);
    let i = position as usize;
    let next = frames[(i + 1).min(frames.len() - 1)];
    frames[i] + (next - frames[i]) * (position - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice whose pitch wanders, in syllables, as PCM.
    fn voice(i: usize, pitch: f32, rate: f32) -> f32 {
        let turn = std::f32::consts::TAU * i as f32 / RATE as f32;
        let bend = 3. * (0.7 * turn).sin() + 2. * (1.9 * turn).sin();
        let tones = (1..24).map(|k| k as f32);
        let tones = tones.map(|k| (k * (pitch * turn + bend) + k).sin() / k);
        2_600. * tones.sum::<f32>() * (rate * turn).sin().max(0.)
    }

    fn noise(state: &mut u32) -> f32 {
        *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        f32::from((*state >> 16) as i16) / 32_768.
    }

    /// The other side speaks for the first two thirds.
    fn playback(seconds: usize) -> Vec<i16> {
        let mut state = 11;
        (0..seconds * RATE)
            .map(|i| {
                let speaks = i < seconds * RATE * 2 / 3;
                let hiss = 60. * noise(&mut state);
                if speaks {
                    (voice(i, 140., 3.1) + hiss) as i16
                } else {
                    0
                }
            })
            .collect()
    }

    /// Room tone, and someone at the microphone in the last quarter.
    fn room(len: usize) -> Vec<i16> {
        let mut state = 5;
        (0..len)
            .map(|i| {
                let speaks = i > len * 3 / 4;
                let tone = 16. * noise(&mut state);
                (tone + if speaks { voice(i, 215., 2.3) } else { 0. }) as i16
            })
            .collect()
    }

    fn with_echo(room: &[i16], played: &[i16], delay: impl Fn(usize) -> usize) -> Vec<i16> {
        let mut mic = room.to_vec();
        for (i, x) in mic.iter_mut().enumerate() {
            *x += i.checked_sub(delay(i)).map_or(0, |at| played[at] / 3);
        }
        mic
    }

    #[test]
    fn a_microphone_without_an_echo_is_not_touched() {
        let played = playback(24);
        let mut mic = room(played.len());
        let before = mic.clone();
        assert!(remove(&mut mic, &played, 0).is_none());
        assert_eq!(mic, before);
    }

    #[test]
    fn the_echo_goes_and_the_reply_after_it_stays_exact() {
        let played = playback(24);
        let room = room(played.len());
        // The second one drifts by 4 ms while the call lasts.
        for drift in [0, 6_000] {
            let mut mic = with_echo(&room, &played, |i| 900 + i.checked_div(drift).unwrap_or(0));
            let removed = remove(&mut mic, &played, 0).expect("an echo");
            assert_eq!(removed.len(), mic.len() / STEP);
            assert!(removed[100..1500].iter().any(|&level| level > 500.));
            let left = mic[RATE..15 * RATE].iter().filter(|x| x.abs() > 100);
            assert!(left.count() < RATE / 10, "drift {drift}");
            assert_eq!(mic[18 * RATE..], room[18 * RATE..], "drift {drift}");
        }
    }

    #[test]
    fn playback_from_before_this_piece_counts() {
        let played = playback(24);
        let room = room(played.len());
        let whole = with_echo(&room, &played, |_| 4_000);
        let from = 2 * RATE;
        let mut mic = whole[from..].to_vec();
        assert!(remove(&mut mic, &played[from - DELAY..], DELAY).is_some());
        assert!(mic[..RATE].iter().filter(|x| x.abs() > 100).count() < RATE / 10);
    }

    #[test]
    fn playback_that_ended_early_or_never_started_is_no_echo() {
        for played in [Vec::new(), vec![0; 100], vec![0; 12 * RATE]] {
            let mut mic = room(12 * RATE);
            assert!(remove(&mut mic, &played, 0).is_none());
        }
        assert!(remove(&mut [], &[], 0).is_none());
    }
}
