use crate::name::VOICE;
use crate::paths;
use anyhow::{Context, Result};
use misaki_rs::{G2P, Language};
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STYLE_DIM: usize = 256;

pub struct VoiceEngine {
    session: Mutex<Session>,
    vocab: HashMap<char, i64>,
    style: Vec<f32>,
    g2p: G2P,
    pub backend: String,
}

impl VoiceEngine {
    pub fn open() -> Result<Self> {
        let lib = find_runtime()?;
        prepare_library_path(&lib);
        // SAFETY: the runtime path is a real ONNX Runtime library on this machine.
        unsafe {
            std::env::set_var("ORT_DYLIB_PATH", &lib);
        }
        let model = paths::model_dir().join("kokoro/onnx/model.onnx");
        let voice = paths::model_dir().join("kokoro/voices/af_heart.bin");
        let tokenizer = paths::model_dir().join("kokoro/tokenizer.json");
        let mut builder = Session::builder().map_err(|e| anyhow::anyhow!(e.to_string()))?;
        if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_none() {
            builder = builder
                .with_execution_providers([
                    ort::execution_providers::MIGraphXExecutionProvider::default()
                        .with_device_id(0)
                        .build(),
                ])
                .map_err(|e| anyhow::anyhow!("GPU voice provider: {e}"))?;
        }
        let session = builder
            .commit_from_file(&model)
            .map_err(|e| anyhow::anyhow!("load Kokoro: {e}"))?;
        let vocab = load_vocab(&tokenizer)?;
        let style = load_style(&voice)?;
        let g2p = G2P::new(Language::EnglishUS);
        Ok(Self {
            session: Mutex::new(session),
            vocab,
            style,
            g2p,
            backend: if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_some() {
                "cpu-fixture".into()
            } else {
                "MIGraphX".into()
            },
        })
    }

    pub fn speak(&self, text: &str) -> Result<Vec<f32>> {
        let _ = VOICE;
        let phonemes = self
            .g2p
            .g2p(text)
            .map_err(|e| anyhow::anyhow!("phonemes: {e}"))?
            .0;
        let mut ids = vec![0i64];
        for ch in phonemes.chars() {
            if let Some(id) = self.vocab.get(&ch) {
                ids.push(*id);
            }
        }
        ids.push(0);
        if ids.len() <= 2 {
            anyhow::bail!("no speakable phonemes");
        }
        let style = style_row(&self.style, ids.len().saturating_sub(2));
        let mut session = self.session.lock().expect("voice session");
        let outputs = session
            .run(ort::inputs![
                "input_ids" => Tensor::from_array(([1i64, ids.len() as i64], ids))?,
                "style" => Tensor::from_array(([1i64, STYLE_DIM as i64], style))?,
                "speed" => Tensor::from_array(([1i64], vec![1.0f32]))?,
            ])
            .map_err(|e| anyhow::anyhow!("synth: {e}"))?;
        let (_shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow::anyhow!("waveform: {e}"))?;
        Ok(data.to_vec())
    }

    pub fn speak_to_wav(&self, text: &str, wav: &Path) -> Result<()> {
        let samples = self.speak(text)?;
        write_wav(wav, &samples, 24_000)
    }
}

/// Speak on the GPU when that path works. On this RX 6700 the ROCm kernels fail,
/// so Heart falls back to the CPU runtime and still returns audio.
pub fn speak_reply(text: &str) -> Result<(Vec<f32>, String)> {
    if std::env::var_os("OLU_ALLOW_CPU_VOICE").is_none() {
        if let Ok(engine) = VoiceEngine::open() {
            if let Ok(samples) = engine.speak(text) {
                return Ok((samples, engine.backend));
            }
        }
    }
    let wav = paths::runtime_dir().join("reply.wav");
    std::fs::create_dir_all(paths::runtime_dir())?;
    let cpu = paths::data_dir().join("runtime/onnxruntime-linux-x64-1.22.0/lib/libonnxruntime.so");
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["speak", text, &wav.display().to_string()])
        .env("OLU_ALLOW_CPU_VOICE", "1")
        .env("OLU_RUNTIME_READY", "1")
        .env("ORT_DYLIB_PATH", cpu)
        .status()?;
    if !status.success() {
        anyhow::bail!("Heart fallback produced no audio");
    }
    Ok((read_wav(&wav)?, "cpu-fallback".into()))
}

fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let samples = reader
        .samples::<i16>()
        .map(|s| s.unwrap_or(0) as f32 / i16::MAX as f32)
        .collect();
    Ok(samples)
}

pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for sample in samples {
        let clipped = sample.clamp(-1.0, 1.0);
        writer.write_sample((clipped * i16::MAX as f32) as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

fn load_vocab(path: &Path) -> Result<HashMap<char, i64>> {
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let vocab = json["model"]["vocab"]
        .as_object()
        .context("tokenizer vocab")?;
    let mut map = HashMap::new();
    for (token, id) in vocab {
        if let Some(ch) = token.chars().next() {
            if token.chars().count() == 1 {
                map.insert(ch, id.as_i64().unwrap_or(0));
            }
        }
    }
    Ok(map)
}

fn load_style(path: &Path) -> Result<Vec<f32>> {
    let bytes = std::fs::read(path)?;
    if bytes.len() % (STYLE_DIM * 4) != 0 {
        anyhow::bail!("voice pack is not Heart style rows");
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

fn style_row(style: &[f32], phonemes: usize) -> Vec<f32> {
    let rows = style.len() / STYLE_DIM;
    let row = phonemes.saturating_sub(1).min(rows.saturating_sub(1));
    style[row * STYLE_DIM..(row + 1) * STYLE_DIM].to_vec()
}

pub fn find_runtime() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("ORT_DYLIB_PATH") {
        let path = PathBuf::from(path);
        if path.exists() {
            return Ok(path);
        }
    }
    let preferred = paths::data_dir()
        .join("runtime/onnxruntime-linux-x64-rocm-1.23.2/lib/libonnxruntime.so");
    if preferred.exists() {
        return Ok(preferred);
    }
    let older = paths::data_dir()
        .join("runtime/onnxruntime-linux-x64-rocm-1.22.2/lib/libonnxruntime.so");
    if older.exists() {
        return Ok(older);
    }
    let root = paths::data_dir().join("runtime");
    find_lib(&root).or_else(|_| {
        for candidate in ["/usr/lib/libonnxruntime.so", "/usr/lib/libonnxruntime.so.1"] {
            let path = PathBuf::from(candidate);
            if path.exists() {
                return Ok(path);
            }
        }
        anyhow::bail!("no ONNX Runtime library for the spoken voice")
    })
}

fn find_lib(root: &Path) -> Result<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "libonnxruntime.so" || n.starts_with("libonnxruntime.so."))
            {
                if path.file_name().and_then(|n| n.to_str()) == Some("libonnxruntime.so") {
                    return Ok(path);
                }
            }
        }
    }
    anyhow::bail!("runtime library missing")
}

fn prepare_library_path(lib: &Path) {
    let mut parts = Vec::new();
    if let Some(dir) = lib.parent() {
        parts.push(dir.display().to_string());
    }
    parts.push("/opt/rocm/lib".into());
    // Native ROCm math libraries already present for the local voice stack.
    if let Some(home) = std::env::var_os("HOME") {
        let lib_root = PathBuf::from(home).join(".local/share/aloud/venv-gpu/lib");
        if let Ok(entries) = std::fs::read_dir(lib_root) {
            for entry in entries.flatten() {
                let site = entry.path().join("site-packages");
                if site.is_dir() {
                    parts.push(site.join("_rocm_sdk_libraries/lib").display().to_string());
                    parts.push(site.join("_rocm_sdk_core/lib").display().to_string());
                }
            }
        }
    }
    if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
        if !existing.is_empty() {
            parts.push(existing);
        }
    }
    unsafe {
        std::env::set_var("LD_LIBRARY_PATH", parts.join(":"));
    }
}
