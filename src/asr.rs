use crate::paths;
use anyhow::{Context, Result};
use hound::WavReader;
use std::path::Path;

pub struct Recognizer {
    pub(crate) models: tinyasr::Models,
}

impl Recognizer {
    pub fn load() -> Result<Self> {
        let dir = paths::model_dir();
        let asr = std::fs::read(dir.join("en-fa.tzf")).context("en-fa.tzf")?;
        let vad = std::fs::read(dir.join("silero_vad.onnx")).context("silero_vad.onnx")?;
        let models = tinyasr::Models::load(tinyasr::Files {
            asr: &asr,
            vad: &vad,
        })
        .map_err(|err| anyhow::anyhow!("tinyasr models: {err}"))?;
        // Models keeps pointers into the file bytes only while loading; the crate copies what it needs.
        std::mem::forget(asr);
        std::mem::forget(vad);
        Ok(Self { models })
    }

    pub fn transcribe_wav(&self, path: &Path) -> Result<String> {
        let samples = read_wav_16k(path)?;
        self.transcribe_samples(&samples)
    }

    pub fn wav_samples(path: &Path) -> Result<Vec<f32>> {
        read_wav_16k(path)
    }

    pub fn transcribe_samples(&self, samples: &[f32]) -> Result<String> {
        let mut session = tinyasr::Session::new(&self.models, &["en"], Default::default());
        let mut words = Vec::new();
        for event in session.push(samples).into_iter().chain(session.finish()) {
            if let tinyasr::Event::Commit(committed) = event {
                for word in committed {
                    words.push(word.text);
                }
            }
        }
        Ok(words.join(" "))
    }
}

fn read_wav_16k(path: &Path) -> Result<Vec<f32>> {
    let mut reader = WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    let spec = reader.spec();
    let mut samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.unwrap_or(0.0)).collect(),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.unwrap_or(0) as f32 / max)
                .collect()
        }
    };
    if spec.channels > 1 {
        samples = samples
            .chunks(spec.channels as usize)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
    }
    if spec.sample_rate != 16_000 {
        samples = resample(&samples, spec.sample_rate, 16_000);
    }
    Ok(samples)
}

fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if input.is_empty() || from == 0 {
        return Vec::new();
    }
    let out_len = (input.len() as u64 * to as u64 / from as u64) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f32 * from as f32 / to as f32;
        let idx = src.floor() as usize;
        let frac = src - idx as f32;
        let a = input[idx.min(input.len() - 1)];
        let b = input[(idx + 1).min(input.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}
