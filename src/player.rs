use anyhow::Result;
use rodio::{OutputStreamBuilder, Sink, Source};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Player {
    stop: Arc<AtomicBool>,
}

impl Player {
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn cut(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn play(&self, samples: &[f32], rate: u32) -> Result<()> {
        self.stop.store(false, Ordering::SeqCst);
        let stream = OutputStreamBuilder::open_default_stream()?;
        let sink = Sink::connect_new(stream.mixer());
        let stop = self.stop.clone();
        let source = Samples {
            data: samples.to_vec(),
            index: 0,
            rate,
            stop,
        };
        sink.append(source);
        sink.sleep_until_end();
        Ok(())
    }
}

struct Samples {
    data: Vec<f32>,
    index: usize,
    rate: u32,
    stop: Arc<AtomicBool>,
}

impl Iterator for Samples {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.stop.load(Ordering::SeqCst) || self.index >= self.data.len() {
            return None;
        }
        let sample = self.data[self.index];
        self.index += 1;
        Some(sample)
    }
}

impl Source for Samples {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        1
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
