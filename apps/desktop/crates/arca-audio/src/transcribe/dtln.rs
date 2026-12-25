//! DTLN-aec, the echo model by Nils L. Westhausen (MIT, apps/electron/resources/LICENSE-dtln-aec).
//! The published weights in half precision, run block by block on one core.
//! `mic` and `reference` are on the same clock and in the range -1 to 1.
use sonora_fft::fft4g::Fft4g;
use std::sync::OnceLock;

static WEIGHTS: &[u8] = include_bytes!("dtln-aec.f16");

const BLOCK: usize = 512;
const SHIFT: usize = 128;
const BINS: usize = BLOCK / 2 + 1;
const UNITS: usize = 256;
const EPS: f32 = 1e-7;
const LANES: usize = 16;

/// Rows of weights, one per output.
struct Matrix {
    columns: usize,
    weights: Vec<f32>,
}

impl Matrix {
    fn times(&self, x: &[f32], out: &mut [f32]) {
        let (blocks, rest) = x.as_chunks::<LANES>();
        for (y, row) in out.iter_mut().zip(self.weights.chunks_exact(self.columns)) {
            let (weights, tail) = row.as_chunks::<LANES>();
            let mut sums = [0_f32; LANES];
            for (w, x) in weights.iter().zip(blocks) {
                for i in 0..LANES {
                    sums[i] = fused(w[i], x[i], sums[i]);
                }
            }
            let rest = tail.iter().zip(rest).map(|(w, x)| w * x).sum::<f32>();
            *y = sums.iter().sum::<f32>() + rest;
        }
    }
}

struct Dense {
    matrix: Matrix,
    bias: Vec<f32>,
}

impl Dense {
    /// A share between 0 and 1 for every output.
    fn mask(&self, x: &[f32], out: &mut [f32]) {
        self.matrix.times(x, out);
        for (y, b) in out.iter_mut().zip(&self.bias) {
            *y = sigmoid(*y + b);
        }
    }
}

/// Every frame is brought to zero mean and unit variance on its own.
struct Norm {
    scale: Vec<f32>,
    offset: Vec<f32>,
}

impl Norm {
    fn apply(&self, x: &mut [f32]) {
        let n = x.len() as f32;
        let mean = x.iter().sum::<f32>() / n;
        let variance = x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
        let gain = (variance + EPS).sqrt().recip();
        for ((x, scale), offset) in x.iter_mut().zip(&self.scale).zip(&self.offset) {
            *x = (*x - mean) * gain * scale + offset;
        }
    }
}

struct Lstm {
    input: Matrix,
    recurrent: Matrix,
    bias: Vec<f32>,
}

struct Memory {
    output: Vec<f32>,
    cell: Vec<f32>,
    gates: Vec<f32>,
    fed_back: Vec<f32>,
}

impl Memory {
    fn new() -> Self {
        Self {
            output: vec![0.; UNITS],
            cell: vec![0.; UNITS],
            gates: vec![0.; 4 * UNITS],
            fed_back: vec![0.; 4 * UNITS],
        }
    }
}

impl Lstm {
    fn step(&self, x: &[f32], memory: &mut Memory) {
        let Memory {
            output,
            cell,
            gates,
            fed_back,
        } = memory;
        self.input.times(x, gates);
        self.recurrent.times(output, fed_back);
        for ((gate, back), bias) in gates.iter_mut().zip(fed_back).zip(&self.bias) {
            *gate += *back + bias;
        }
        // The order Keras keeps them in: input, forget, candidate, output.
        for i in 0..UNITS {
            let [admit, forget, new, show] = [0, 1, 2, 3].map(|k| gates[k * UNITS + i]);
            cell[i] = sigmoid(forget) * cell[i] + sigmoid(admit) * new.tanh();
            output[i] = sigmoid(show) * cell[i].tanh();
        }
    }
}

/// Both tracks go in, a mask for the microphone comes out.
struct Stage {
    mic: Norm,
    reference: Norm,
    first: Lstm,
    second: Lstm,
    mask: Dense,
}

impl Stage {
    fn run(
        &self,
        mic: &mut [f32],
        reference: &mut [f32],
        memory: &mut [Memory; 2],
        out: &mut [f32],
    ) {
        self.mic.apply(mic);
        self.reference.apply(reference);
        let [first, second] = memory;
        self.first.step(&[&*mic, &*reference].concat(), first);
        self.second.step(&first.output, second);
        self.mask.mask(&second.output, out);
    }
}

struct Model {
    spectrum: Stage,
    encoder: Matrix,
    waveform: Stage,
    decoder: Matrix,
}

struct Reader(std::slice::Iter<'static, [u8; 2]>);

impl Reader {
    fn take(&mut self, n: usize) -> Vec<f32> {
        let bytes = self.0.by_ref().take(n);
        let values: Vec<_> = bytes.map(|b| half(u16::from_le_bytes(*b))).collect();
        assert_eq!(values.len(), n, "the bundled echo model is incomplete");
        values
    }

    fn matrix(&mut self, rows: usize, columns: usize) -> Matrix {
        Matrix {
            columns,
            weights: self.take(rows * columns),
        }
    }

    fn norm(&mut self, n: usize) -> Norm {
        Norm {
            scale: self.take(n),
            offset: self.take(n),
        }
    }

    fn lstm(&mut self, inputs: usize) -> Lstm {
        Lstm {
            input: self.matrix(4 * UNITS, inputs),
            recurrent: self.matrix(4 * UNITS, UNITS),
            bias: self.take(4 * UNITS),
        }
    }

    fn stage(&mut self, n: usize) -> Stage {
        Stage {
            mic: self.norm(n),
            reference: self.norm(n),
            first: self.lstm(2 * n),
            second: self.lstm(UNITS),
            mask: Dense {
                matrix: self.matrix(n, UNITS),
                bias: self.take(n),
            },
        }
    }
}

fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| {
        let mut read = Reader(WEIGHTS.as_chunks::<2>().0.iter());
        let model = Model {
            spectrum: read.stage(BINS),
            encoder: read.matrix(BLOCK, BLOCK),
            waveform: read.stage(BLOCK),
            decoder: read.matrix(BLOCK, BLOCK),
        };
        assert!(
            read.0.next().is_none(),
            "the bundled echo model is too long"
        );
        model
    })
}

fn half(bits: u16) -> f32 {
    let magnitude = f32::from(bits & 0x3ff);
    let value = match i32::from(bits >> 10 & 0x1f) {
        0 => magnitude * 2_f32.powi(-24),
        exponent => (1. + magnitude / 1024.) * 2_f32.powi(exponent - 15),
    };
    if bits >> 15 == 0 { value } else { -value }
}

// One instruction on Apple silicon, a slow library call where it is not.
fn fused(a: f32, b: f32, sum: f32) -> f32 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, sum)
    } else {
        a * b + sum
    }
}

fn sigmoid(x: f32) -> f32 {
    ((-x).exp() + 1.).recip()
}

/// Log power per frequency. fft4g keeps DC and Nyquist in the first pair.
fn log_power(spectrum: &[f32], out: &mut [f32]) {
    out[0] = spectrum[0].powi(2);
    out[BINS - 1] = spectrum[1].powi(2);
    for (y, bin) in out[1..].iter_mut().zip(&spectrum.as_chunks::<2>().0[1..]) {
        *y = bin[0].powi(2) + bin[1].powi(2);
    }
    for y in out {
        *y = (*y + EPS).ln();
    }
}

/// The microphone without what the speaker played. Same length as `mic`.
pub(super) fn clean(mic: &[f32], reference: &[f32]) -> Vec<f32> {
    let model = model();
    let fft = Fft4g::new(BLOCK);
    let mut memory = [(); 2].map(|()| [Memory::new(), Memory::new()]);
    // The newest samples are at the end of each block. A sample is finished
    // once four blocks have covered it.
    let mut near = [0_f32; BLOCK];
    let mut far = [0_f32; BLOCK];
    let mut sum = [0_f32; BLOCK];
    let mut mask = [0_f32; BINS];
    let mut share = [0_f32; BLOCK];
    let mut out = Vec::with_capacity(mic.len() + BLOCK);
    let delay = BLOCK - SHIFT;
    // Like the author's script, three silent blocks go first.
    for step in (0..mic.len() + 2 * delay).step_by(SHIFT) {
        for (block, track) in [(&mut near, mic), (&mut far, reference)] {
            block.copy_within(SHIFT.., 0);
            let new = step.checked_sub(delay).and_then(|at| track.get(at..));
            let new = new.unwrap_or_default();
            for (i, x) in block[delay..].iter_mut().enumerate() {
                *x = new.get(i).copied().unwrap_or(0.);
            }
        }
        let (mut spectrum, mut played) = (near, far);
        fft.rdft(&mut spectrum);
        fft.rdft(&mut played);
        let (mut a, mut b) = ([0.; BINS], [0.; BINS]);
        log_power(&spectrum, &mut a);
        log_power(&played, &mut b);
        model
            .spectrum
            .run(&mut a, &mut b, &mut memory[0], &mut mask);
        spectrum[0] *= mask[0];
        spectrum[1] *= mask[BINS - 1];
        for (bin, m) in spectrum.as_chunks_mut::<2>().0[1..]
            .iter_mut()
            .zip(&mask[1..])
        {
            *bin = bin.map(|x| x * m);
        }
        fft.irdft(&mut spectrum);
        let spectrum = spectrum.map(|x| x * 2. / BLOCK as f32);

        let mut encoded = [0.; BLOCK];
        model.encoder.times(&spectrum, &mut encoded);
        let (mut a, mut b) = (encoded, [0.; BLOCK]);
        model.encoder.times(&far, &mut b);
        model
            .waveform
            .run(&mut a, &mut b, &mut memory[1], &mut share);
        for (x, m) in encoded.iter_mut().zip(&share) {
            *x *= m;
        }
        let mut voice = [0.; BLOCK];
        model.decoder.times(&encoded, &mut voice);
        sum.copy_within(SHIFT.., 0);
        sum[delay..].fill(0.);
        for (x, y) in sum.iter_mut().zip(&voice) {
            *x += y;
        }
        if step >= 2 * delay {
            out.extend_from_slice(&sum[..SHIFT]);
        }
    }
    out.truncate(mic.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buzz with overtones, in syllables.
    fn voice(i: usize, pitch: f32, rate: f32, phase: f32) -> f32 {
        let turn = std::f32::consts::TAU * i as f32 / 16_000.;
        let tones = (1..16)
            .map(|k| k as f32)
            .map(|k| (pitch * k * turn + k).sin() / k);
        0.08 * tones.sum::<f32>() * (rate * turn + phase).sin().max(0.)
    }

    fn noise(mut state: u32) -> impl FnMut() -> f32 {
        move || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            f32::from((state >> 16) as i16) / 32768.
        }
    }

    /// The same signal through the published tflite files with the author's
    /// block handling gives these levels and samples.
    #[test]
    fn matches_the_published_model() {
        let (mut room, mut hiss) = (noise(5), noise(11));
        let far: Vec<_> = (0..24_000)
            .map(|i| voice(i, 140., 3.1, 0.) + hiss() * 0.0005)
            .collect();
        let mic: Vec<_> = (0..24_000)
            .map(|i| {
                let echo = if i < 240 { 0. } else { far[i - 240] * 0.4 };
                let near = if i > 12_000 {
                    voice(i, 215., 2.3, 1.)
                } else {
                    0.
                };
                near + room() * 0.001 + echo
            })
            .collect();
        let out = clean(&mic, &far);
        assert_eq!(out.len(), mic.len());
        let levels = [
            0.000113, 0.000055, 0.000094, 0.000232, 0.052226, 0.003152, 0.049446,
        ];
        for (part, expected) in out.chunks(3_200).zip(levels) {
            let level = (part.iter().map(|x| x * x).sum::<f32>() / 3_200.).sqrt();
            assert!((level - expected).abs() < 0.0003, "{level} for {expected}");
        }
        let samples = [
            -0.017533, 0.048992, -0.051158, 0.024558, 0.000356, 0.000585, 0.000221, -0.024273,
            0.038666, -0.069426, 0.014364,
        ];
        for (at, expected) in (13_000..).step_by(1_000).zip(samples) {
            assert!((out[at] - expected).abs() < 0.001, "{} at {at}", out[at]);
        }
    }
}
