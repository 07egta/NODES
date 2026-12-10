//! Bounded local PCM/WAV analysis. No network, codec dependency or implicit normalization.

use crate::engine::{cancelled, finite_point};
use crate::model::Curve;
use std::f64::consts::TAU;
use std::io::Read;

pub const MAX_WAV_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_AUDIO_FRAMES: usize = 1_048_576;
pub const MAX_FFT: usize = 16_384;
pub const MAX_FEATURE_POINTS: usize = 16_384;
const MAX_WINDOW_WORK: usize = 8_388_608;

#[derive(Clone, Debug, PartialEq)]
pub struct Pcm {
    rate: u32,
    samples: Vec<f64>,
}

fn valid_rate(rate: u32) -> bool {
    (8_000..=192_000).contains(&rate)
}

fn validate_samples(samples: &[f64]) -> Result<(), String> {
    if samples.is_empty()
        || samples.len() > MAX_AUDIO_FRAMES
        || samples.iter().any(|x| !(-1. ..=1.).contains(x))
    {
        return Err("PCM の長さまたは正規化振幅が範囲外です。".into());
    }
    Ok(())
}

impl Pcm {
    /// Mono samples normalized to [-1, 1]. The input is not peak-normalized.
    pub fn new(rate: u32, samples: Vec<f64>) -> Result<Self, String> {
        if !valid_rate(rate) {
            return Err("サンプルレートは 8000～192000 Hz です。".into());
        }
        validate_samples(&samples)?;
        Ok(Self { rate, samples })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn samples(&self) -> &[f64] {
        &self.samples
    }

    /// Linear interpolation over the original sample-time interval.
    /// This is not a band-limited or anti-aliasing resampler.
    pub fn resample(&self, rate: u32, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        cancelled(stop)?;
        if !valid_rate(rate) {
            return Err("変換先サンプルレートが範囲外です。".into());
        }
        let count = (self.samples.len() - 1) as u64 * u64::from(rate) / u64::from(self.rate) + 1;
        if count > MAX_AUDIO_FRAMES as u64 {
            return Err("変換後の PCM が容量上限を超えます。".into());
        }
        let mut samples = Vec::with_capacity(count as usize);
        for i in 0..count {
            if i % 256 == 0 {
                cancelled(stop)?;
            }
            let position = i * u64::from(self.rate);
            let left = (position / u64::from(rate)) as usize;
            let right = (left + 1).min(self.samples.len() - 1);
            let fraction = (position % u64::from(rate)) as f64 / f64::from(rate);
            let value = self.samples[left] * (1. - fraction) + self.samples[right] * fraction;
            samples.push(value.clamp(-1., 1.));
        }
        Self::new(rate, samples)
    }

    /// Complete windows only; no implicit zero padding or peak normalization.
    pub fn window_rms(
        &self,
        window: usize,
        hop: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<f64>, String> {
        cancelled(stop)?;
        if window == 0 || hop == 0 || hop > window || window > self.samples.len() {
            return Err("RMS の窓長または移動幅が無効です。".into());
        }
        let count = (self.samples.len() - window) / hop + 1;
        if count > MAX_FEATURE_POINTS
            || count
                .checked_mul(window)
                .is_none_or(|n| n > MAX_WINDOW_WORK)
        {
            return Err("RMS の出力数または計算量が上限を超えます。".into());
        }
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let start = i * hop;
            let mut sum = 0.;
            for (j, x) in self.samples[start..start + window].iter().enumerate() {
                if j % 256 == 0 {
                    cancelled(stop)?;
                }
                sum += x * x;
            }
            out.push((sum / window as f64).sqrt());
        }
        Ok(out)
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// Read a user-selected local stream with a hard byte ceiling before parsing.
/// Blocking I/O itself cannot be interrupted by this cooperative stop callback.
pub fn read_wave(mut reader: impl Read, stop: &dyn Fn() -> bool) -> Result<Pcm, String> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        cancelled(stop)?;
        let remaining = MAX_WAV_BYTES + 1 - bytes.len();
        let limit = remaining.min(buffer.len());
        let read = reader
            .read(&mut buffer[..limit])
            .map_err(|e| format!("WAV の読込に失敗しました: {e}"))?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read]);
        if bytes.len() > MAX_WAV_BYTES {
            return Err("WAV が容量上限を超えます。".into());
        }
    }
    parse_wave(&bytes, stop)
}

/// Strict RIFF/WAVE PCM (8/16/24/32-bit integer, 1–8 channels).
/// Channels are averaged; compressed, floating and extensible formats are rejected.
pub fn parse_wave(bytes: &[u8], stop: &dyn Fn() -> bool) -> Result<Pcm, String> {
    cancelled(stop)?;
    if !(12..=MAX_WAV_BYTES).contains(&bytes.len())
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WAVE"
        || u64::from(u32_at(bytes, 4)) + 8 != bytes.len() as u64
    {
        return Err("RIFF/WAVE のヘッダーまたはサイズが無効です。".into());
    }

    let mut pos = 12;
    let mut chunks = 0;
    let mut fmt = None;
    let mut data = None;
    while pos < bytes.len() {
        cancelled(stop)?;
        chunks += 1;
        if chunks > 1024 || bytes.len() - pos < 8 {
            return Err("WAV チャンク数またはヘッダーが無効です。".into());
        }
        let size = u32_at(bytes, pos + 4) as usize;
        let start = pos + 8;
        let end = start
            .checked_add(size)
            .ok_or("WAV チャンクが大きすぎます。")?;
        let next = end
            .checked_add(size % 2)
            .ok_or("WAV パディングが無効です。")?;
        if next > bytes.len() {
            return Err("WAV チャンクが途中で切れています。".into());
        }
        let chunk = &bytes[start..end];
        match &bytes[pos..pos + 4] {
            b"fmt " => {
                if fmt.replace(chunk).is_some() {
                    return Err("WAV fmt チャンクが重複しています。".into());
                }
            }
            b"data" => {
                if data.replace(chunk).is_some() {
                    return Err("WAV data チャンクが重複しています。".into());
                }
            }
            _ => {}
        }
        pos = next;
    }

    let fmt = fmt.ok_or("WAV fmt チャンクがありません。")?;
    let data = data.ok_or("WAV data チャンクがありません。")?;
    if fmt.len() < 16 || u16_at(fmt, 0) != 1 {
        return Err("整数 PCM WAV のみ対応しています。".into());
    }
    let channels = usize::from(u16_at(fmt, 2));
    let rate = u32_at(fmt, 4);
    let bits = u16_at(fmt, 14);
    if !(1..=8).contains(&channels) || !valid_rate(rate) || !matches!(bits, 8 | 16 | 24 | 32) {
        return Err("PCM のチャンネル数・レート・ビット数が範囲外です。".into());
    }
    let width = usize::from(bits / 8);
    let align = channels * width;
    if usize::from(u16_at(fmt, 12)) != align
        || u32_at(fmt, 8) != rate * align as u32
        || data.is_empty()
        || data.len() % align != 0
        || data.len() / align > MAX_AUDIO_FRAMES
    {
        return Err("PCM フレームサイズまたは容量が無効です。".into());
    }

    let mut samples = Vec::with_capacity(data.len() / align);
    for (i, frame) in data.chunks_exact(align).enumerate() {
        if i % 256 == 0 {
            cancelled(stop)?;
        }
        let mut sum = 0.;
        for sample in frame.chunks_exact(width) {
            let value = match bits {
                8 => (f64::from(sample[0]) - 128.) / 128.,
                16 => f64::from(i16::from_le_bytes([sample[0], sample[1]])) / 32768.,
                24 => {
                    let signed = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
                    f64::from(signed) / 8388608.
                }
                32 => {
                    f64::from(i32::from_le_bytes([
                        sample[0], sample[1], sample[2], sample[3],
                    ])) / 2147483648.
                }
                _ => unreachable!("validated integer PCM width"),
            };
            sum += value;
        }
        samples.push(sum / channels as f64);
    }
    Pcm::new(rate, samples)
}

/// One-sided, rectangular-window amplitude spectrum (not power or dB).
/// DC and Nyquist use |X|/N; the remaining bins use 2|X|/N.
/// Bin k represents k * sample_rate / N Hz.
pub fn fft_magnitudes(samples: &[f64], stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    cancelled(stop)?;
    let n = samples.len();
    if !(2..=MAX_FFT).contains(&n) || !n.is_power_of_two() {
        return Err("FFT の点数は 2～16384 の 2 の累乗です。".into());
    }
    validate_samples(samples)?;

    let mut z = vec![[0., 0.]; n];
    let shift = usize::BITS - n.trailing_zeros();
    for (i, x) in samples.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(stop)?;
        }
        z[i.reverse_bits() >> shift][0] = *x;
    }
    let mut width = 2;
    while width <= n {
        cancelled(stop)?;
        let half = width / 2;
        for offset in 0..half {
            if offset % 64 == 0 {
                cancelled(stop)?;
            }
            let (s, c) = (-TAU * offset as f64 / width as f64).sin_cos();
            for start in (0..n).step_by(width) {
                let a = start + offset;
                let b = a + half;
                let [br, bi] = z[b];
                let [ar, ai] = z[a];
                let tr = br * c - bi * s;
                let ti = br * s + bi * c;
                z[a] = [ar + tr, ai + ti];
                z[b] = [ar - tr, ai - ti];
            }
        }
        width *= 2;
    }
    Ok(z[..=n / 2]
        .iter()
        .enumerate()
        .map(|(k, [re, im])| {
            let scale = if k == 0 || k == n / 2 { 1. } else { 2. };
            re.hypot(*im) / n as f64 * scale
        })
        .collect())
}

/// Band RMS by Parseval's identity. Bands are [low, high), except the final
/// Nyquist bin is included when high equals Nyquist.
pub fn band_rms(spectrum: &[f64], rate: u32, low: f64, high: f64) -> Result<f64, String> {
    let n = spectrum.len().saturating_sub(1).saturating_mul(2);
    let nyquist = f64::from(rate) * 0.5;
    if !valid_rate(rate)
        || !(2..=MAX_FFT).contains(&n)
        || !n.is_power_of_two()
        || !(0. ..=nyquist).contains(&low)
        || !(low < high && high <= nyquist)
        || spectrum.iter().any(|v| !(0. ..=2.).contains(v))
    {
        return Err("周波数帯または振幅スペクトルが無効です。".into());
    }
    let mut power = 0.;
    for (k, &amplitude) in spectrum.iter().enumerate() {
        let hz = k as f64 * f64::from(rate) / n as f64;
        if hz >= low && (hz < high || (high == nyquist && hz == nyquist)) {
            let factor = if k == 0 || k == n / 2 { 1. } else { 0.5 };
            power += factor * amplitude * amplitude;
        }
    }
    Ok(power.sqrt())
}

/// Map waveform, RMS or spectrum samples to an ordinary editable polyline.
/// Caller chooses the model-unit spacing (time or frequency) and height scale.
pub fn feature_curve(
    values: &[f64],
    spacing: f64,
    height: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Curve, String> {
    cancelled(stop)?;
    if !(2..=MAX_FEATURE_POINTS).contains(&values.len())
        || !spacing.is_finite()
        || spacing <= 0.
        || !height.is_finite()
        || height < 0.
    {
        return Err("音声曲線の長さまたは尺度が無効です。".into());
    }
    let mut points = Vec::with_capacity(values.len());
    for (i, value) in values.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(stop)?;
        }
        let p = [i as f64 * spacing, value * height, 0.];
        if !finite_point(p) {
            return Err("音声曲線の座標が範囲外です。".into());
        }
        points.push(p);
    }
    Ok(Curve {
        points,
        closed: false,
        geometry: None,
    })
}
