use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
    io::Write,
    process::ChildStdin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub struct Desktop {
    stream: cpal::Stream,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    pub rate: u32,
    pub channels: u16,
    running: Arc<AtomicBool>,
}

impl Desktop {
    pub fn open() -> Result<Self, &'static str> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("No hay salida de audio predeterminada.")?;
        let format = device
            .default_output_config()
            .map_err(|_| "Revisa la salida de audio de Windows.")?;
        if format.sample_format() != cpal::SampleFormat::F32 {
            return Err("La salida de Windows requiere un formato de audio distinto.");
        }
        let rate = format.sample_rate().0;
        let channels = format.channels();
        let limit = rate as usize * channels as usize / 5;
        let buffer = Arc::new(Mutex::new(VecDeque::with_capacity(limit)));
        let data = buffer.clone();
        let running = Arc::new(AtomicBool::new(true));
        let active = running.clone();
        let stream = device
            .build_input_stream(
                &format.config(),
                move |samples: &[f32], _| {
                    if let Ok(mut q) = data.try_lock() {
                        let samples = &samples[samples.len().saturating_sub(limit)..];
                        let excess = (q.len() + samples.len()).saturating_sub(limit);
                        q.drain(..excess);
                        q.extend(samples);
                    }
                },
                move |_| active.store(false, Ordering::Release),
                None,
            )
            .map_err(|_| "No se pudo capturar el audio de Windows.")?;
        stream
            .play()
            .map_err(|_| "No se pudo activar el audio del escritorio.")?;
        Ok(Self {
            stream,
            buffer,
            rate,
            channels,
            running,
        })
    }
    pub fn feed(self, mut pipe: ChildStdin) -> AudioHandle {
        let active = self.running.clone();
        let count = (self.rate / 50) as usize * self.channels as usize;
        let buffer = self.buffer;
        // WASAPI can stop delivering packets during silence. Keep the audio clock running.
        thread::spawn(move || {
            let mut next = Instant::now();
            let mut bytes = Vec::with_capacity(count * 4);
            while active.load(Ordering::Acquire) {
                next += Duration::from_millis(20);
                thread::sleep(next.saturating_duration_since(Instant::now()));
                bytes.clear();
                {
                    let mut q = buffer.lock().unwrap();
                    for _ in 0..count {
                        bytes.extend_from_slice(&q.pop_front().unwrap_or_default().to_le_bytes());
                    }
                }
                if pipe.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        AudioHandle {
            _stream: self.stream,
            running: self.running,
        }
    }
}
pub struct AudioHandle {
    _stream: cpal::Stream,
    running: Arc<AtomicBool>,
}
impl Drop for AudioHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}
