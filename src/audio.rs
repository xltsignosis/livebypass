use super::*;
mod application;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
    io::Read,
    sync::{
        atomic::{AtomicBool, AtomicU32},
        Mutex,
    },
};

const RATE: usize = 48000;
const BLOCK: usize = RATE / 50;
type Stereo = [f32; 2];
type Queue = Arc<Mutex<VecDeque<Stereo>>>;

pub fn microphones() -> Vec<String> {
    let mut names = vec!["Sin micrófono".into()];
    if let Ok(devices) = cpal::default_host().input_devices() {
        names.extend(devices.filter_map(|d| d.name().ok()));
    }
    names
}

struct Strip {
    callbacks: AtomicU32,
    volume: AtomicU32,
    mute: AtomicBool,
    peak: AtomicU32,
    lost: AtomicBool,
}
impl Default for Strip {
    fn default() -> Self {
        Self {
            callbacks: AtomicU32::new(0),
            volume: 100.into(),
            mute: false.into(),
            peak: 0.into(),
            lost: false.into(),
        }
    }
}
impl Strip {
    fn gain(&self) -> f32 {
        if self.mute.load(Ordering::Relaxed) {
            0.
        } else {
            self.volume.load(Ordering::Relaxed) as f32 / 100.
        }
    }
}
#[derive(Default)]
pub struct Mix {
    strips: [Strip; 6],
    voice: AtomicBool,
}
impl Mix {
    pub fn toggle_mic(&self) -> bool {
        !self.strips[1].mute.fetch_xor(true, Ordering::Relaxed)
    }
    pub fn lost(&self) -> [bool; 6] {
        std::array::from_fn(|i| self.strips[i].lost.load(Ordering::Acquire))
    }

    pub fn silent(&self, enabled: [bool; 6]) -> bool {
        self.strips
            .iter()
            .zip(enabled)
            .all(|(s, on)| !on || s.gain() == 0.)
    }
    pub fn ui(
        &self,
        ui: &mut egui::Ui,
        enabled: [bool; 6],
        live: bool,
        apps: &[Option<source::Source>; 3],
    ) {
        for (i, on) in enabled.into_iter().enumerate() {
            if !on {
                continue;
            }
            let strip = &self.strips[i];
            ui.push_id(("mix", i), |ui| {
                let mut muted = strip.mute.load(Ordering::Relaxed);
                let mut percent = strip.volume.load(Ordering::Relaxed);
                ui.horizontal_wrapped(|ui| {
                    if i < 3 {
                        ui.strong(["Escritorio", "Micrófono", "Vídeo"][i]);
                    } else if let Some(app) = &apps[i - 3] {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("App {} · {}", i - 2, app.name())).strong(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(app.name());
                    }
                    if ui
                        .selectable_label(muted, if muted { "Silenciado" } else { "Silenciar" })
                        .clicked()
                    {
                        muted = !muted;
                        strip.mute.store(muted, Ordering::Relaxed);
                    }
                    if ui.small_button("100 %").clicked() {
                        percent = 100;
                    }
                });
                ui.add(egui::Slider::new(&mut percent, 0..=200).suffix(" %"));
                strip.volume.store(percent, Ordering::Relaxed);
                if live {
                    let peak = strip.peak.load(Ordering::Relaxed) as f32 / 10000.;
                    let db = 20. * peak.max(0.001).log10();
                    ui.add(
                        egui::ProgressBar::new(((db + 60.) / 60.).clamp(0., 1.))
                            .fill(if peak > 0.98 {
                                Color32::LIGHT_RED
                            } else {
                                GREEN
                            })
                            .text(if muted {
                                "Silencio".into()
                            } else if peak <= 0.001 {
                                "Sin señal".into()
                            } else {
                                format!("{db:.0} dBFS")
                            }),
                    );
                    if strip.lost.load(Ordering::Relaxed) {
                        ui.colored_label(Color32::GOLD, "Fuente de audio no disponible.");
                    }
                }
                if i == 1 {
                    let mut on = self.voice.load(Ordering::Relaxed);
                    if ui
                        .checkbox(&mut on, "Filtro de voz")
                        .on_hover_text("Reduce graves y comprime los picos de voz.")
                        .changed()
                    {
                        self.voice.store(on, Ordering::Relaxed);
                    }
                }
            });
        }
    }
}

struct Input {
    queue: Queue,
    rate: usize,
    fraction: f64,
    _stream: Option<cpal::Stream>,
}
impl Input {
    fn new(rate: usize) -> Self {
        Self {
            queue: Default::default(),
            rate,
            fraction: 0.,
            _stream: None,
        }
    }
    fn open(device: cpal::Device, desktop: bool, mix: Arc<Mix>) -> Result<Self, &'static str> {
        let cfg = if desktop {
            device.default_output_config()
        } else {
            device.default_input_config()
        }
        .map_err(|_| "Revisa el formato de audio de Windows.")?;
        let mut input = Self::new(cfg.sample_rate().0 as usize);
        let index = usize::from(!desktop);
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => input.capture::<f32>(&device, &cfg.config(), mix, index),
            cpal::SampleFormat::I16 => input.capture::<i16>(&device, &cfg.config(), mix, index),
            cpal::SampleFormat::U16 => input.capture::<u16>(&device, &cfg.config(), mix, index),
            cpal::SampleFormat::I32 => input.capture::<i32>(&device, &cfg.config(), mix, index),
            _ => return Err("Formato de audio no compatible."),
        }
        .map_err(|_| {
            if desktop {
                "No se pudo abrir el audio de Windows."
            } else {
                "No se pudo abrir el micrófono. Revisa los permisos."
            }
        })?;
        stream
            .play()
            .map_err(|_| "No se pudo iniciar el dispositivo de audio.")?;
        input._stream = Some(stream);
        Ok(input)
    }
    fn capture<T: cpal::SizedSample>(
        &self,
        device: &cpal::Device,
        cfg: &cpal::StreamConfig,
        mix: Arc<Mix>,
        index: usize,
    ) -> Result<cpal::Stream, cpal::BuildStreamError>
    where
        f32: cpal::FromSample<T>,
    {
        let q = self.queue.clone();
        let channels = cfg.channels as usize;
        let limit = self.rate / 5;
        let monitor = mix.clone();
        device.build_input_stream(
            cfg,
            move |samples: &[T], _| {
                monitor.strips[index]
                    .callbacks
                    .fetch_add(1, Ordering::Relaxed);
                if let Ok(mut q) = q.try_lock() {
                    for frame in samples.chunks_exact(channels) {
                        let a = frame[0].to_sample::<f32>();
                        let b = frame.get(1).map(|s| s.to_sample::<f32>()).unwrap_or(a);
                        if q.len() >= limit {
                            q.pop_front();
                        }
                        q.push_back([a, b]);
                    }
                }
            },
            move |_| mix.strips[index].lost.store(true, Ordering::Release),
            None,
        )
    }
}
// Keep CPAL device handles on the creating thread. Only sample queues cross into the mixer.
struct Reader {
    queue: Queue,
    rate: usize,
    fraction: f64,
}
impl Reader {
    // Convert each device clock to the same stereo output rate, including mono microphones.
    fn read(&mut self, block: &mut [Stereo]) {
        let mut q = self.queue.lock().unwrap();
        let ratio = self.rate as f64 / RATE as f64;
        for frame in block {
            let Some(a) = q.front().copied() else {
                *frame = [0.; 2];
                self.fraction = 0.;
                continue;
            };
            let b = q.get(1).copied().unwrap_or(a);
            *frame = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * self.fraction as f32);
            self.fraction += ratio;
            while self.fraction >= 1. {
                self.fraction -= 1.;
                q.pop_front();
            }
        }
    }
}

#[derive(Default)]
struct Processor {
    previous: Stereo,
    high: Stereo,
    gain: [f32; 6],
}
impl Processor {
    fn add(&mut self, mix: &Mix, index: usize, block: &[Stereo], sum: &mut [Stereo]) {
        let strip = &mix.strips[index];
        let gain = strip.gain();
        let voice = index == 1 && mix.voice.load(Ordering::Relaxed);
        let mut peak = 0f32;
        for (n, (source, out)) in block.iter().zip(sum).enumerate() {
            let g = self.gain[index] + (gain - self.gain[index]) * ((n + 1) as f32 / 240.).min(1.);
            for c in 0..2 {
                let mut sample = source[c];
                if index == 1 {
                    self.high[c] = 0.989 * (self.high[c] + sample - self.previous[c]);
                    self.previous[c] = sample;
                    if voice {
                        let v = self.high[c];
                        sample = v.signum() * (v.abs().min(0.45) + (v.abs() - 0.45).max(0.) * 0.25);
                    }
                }
                let value = sample * g;
                peak = peak.max(value.abs());
                out[c] += value;
            }
        }
        self.gain[index] = gain;
        let old = strip.peak.load(Ordering::Relaxed);
        strip.peak.store(
            ((peak * 10000.) as u32).max(old * 9 / 10),
            Ordering::Relaxed,
        );
    }
}

struct Decoder(Child);
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[derive(Default)]
pub struct Media {
    queue: Queue,
    decoder: Option<Decoder>,
    generation: Arc<AtomicU64>,
}
impl Media {
    pub fn change(&mut self, mix: &Arc<Mix>, video: Option<(&str, bool)>) {
        let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.decoder = None;
        self.queue.lock().unwrap().clear();
        mix.strips[2].lost.store(false, Ordering::Relaxed);
        let Some((file, repeat)) = video else { return };
        let mut cmd = ff();
        cmd.args(["-nostdin", "-v", "error", "-re"]);
        if repeat {
            cmd.args(["-stream_loop", "-1"]);
        }
        crate::layers::local_input(&mut cmd, file);
        let Ok(mut child) = cmd
            .args([
                "-map", "0:a:0", "-vn", "-ar", "48000", "-ac", "2", "-f", "f32le", "pipe:1",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        else {
            mix.strips[2].lost.store(true, Ordering::Relaxed);
            return;
        };
        let mut stdout = child.stdout.take().unwrap();
        self.decoder = Some(Decoder(child));
        let q = self.queue.clone();
        let current = self.generation.clone();
        let mix = mix.clone();
        thread::spawn(move || {
            let mut raw = [0; BLOCK * 8];
            let mut started = false;
            while stdout.read_exact(&mut raw).is_ok() {
                let mut q = q.lock().unwrap();
                if current.load(Ordering::Acquire) != id {
                    return;
                }
                started = true;
                for pair in raw.chunks_exact(8) {
                    if q.len() >= RATE / 5 {
                        q.pop_front();
                    }
                    q.push_back([
                        f32::from_le_bytes(pair[..4].try_into().unwrap()),
                        f32::from_le_bytes(pair[4..].try_into().unwrap()),
                    ]);
                }
            }
            if current.load(Ordering::Acquire) == id && (!started || repeat) {
                mix.strips[2].lost.store(true, Ordering::Relaxed);
            }
        });
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

pub struct Inputs {
    captures: Vec<application::Capture>,
    channels: [Option<Input>; 6],
    media: Media,
    mix: Arc<Mix>,
}
impl Inputs {
    pub fn open(app: &Studio) -> Result<Self, &'static str> {
        let host = cpal::default_host();
        let mix = app.mix.clone();
        for strip in &mix.strips {
            strip.peak.store(0, Ordering::Relaxed);
            strip.lost.store(false, Ordering::Relaxed);
        }
        let mut channels = std::array::from_fn(|_| None);
        let mut captures = Vec::new();
        for (i, source) in app.apps.iter().enumerate() {
            if let Some(source) = source {
                if app.desktop || !source.still_same_process() {
                    return Err("Vuelve a elegir la aplicación de audio.");
                }
                let input = Input::new(RATE);
                captures.push(application::Capture::start(
                    source.pid,
                    input.queue.clone(),
                    mix.clone(),
                    i + 3,
                )?);
                channels[i + 3] = Some(input);
            }
        }
        if app.desktop {
            channels[0] = Some(Input::open(
                host.default_output_device()
                    .ok_or("No hay salida de audio predeterminada.")?,
                true,
                mix.clone(),
            )?);
        }
        if app.mic != 0 && !cfg!(test) {
            let name = app.mics.get(app.mic).ok_or("Selecciona un micrófono.")?;
            let device = host
                .input_devices()
                .map_err(|_| "Revisa el micrófono.")?
                .find(|d| d.name().as_ref().ok() == Some(name))
                .ok_or("Micrófono no disponible.")?;
            channels[1] = Some(Input::open(device, false, mix.clone())?);
        } else if app.mic != 0 {
            channels[1] = Some(Input::new(RATE));
        }
        let media = Media::default();
        channels[2] = Some(Input {
            queue: media.queue.clone(),
            ..Input::new(RATE)
        });
        Ok(Self {
            captures,
            channels,
            media,
            mix,
        })
    }
    pub fn feed(mut self, mut pipe: std::process::ChildStdin, app: &Studio) -> AudioHandle {
        let running = Arc::new(AtomicBool::new(true));
        let active = running.clone();
        let streams =
            std::array::from_fn(|i| self.channels[i].as_mut().and_then(|c| c._stream.take()));
        let (replace, replacements) = std::sync::mpsc::channel::<(usize, Reader)>();
        let microphone = if app.mic != 0 && !cfg!(test) {
            app.mics.get(app.mic).cloned()
        } else {
            None
        };
        let output = if app.desktop {
            cpal::default_host()
                .default_output_device()
                .and_then(|d| d.name().ok())
        } else {
            None
        };
        self.media
            .change(&self.mix, app.deck.current().audio_video());
        let mut inputs = self.channels.map(|channel| {
            channel.map(|input| Reader {
                queue: input.queue,
                rate: input.rate,
                fraction: input.fraction,
            })
        });
        let mix = self.mix;
        thread::spawn(move || {
            let mut processor = Processor::default();
            let mut next = Instant::now();
            let mut bytes = Vec::with_capacity(BLOCK * 8);
            let mut input = [[0f32; 2]; BLOCK];
            let mut sum = input;
            #[cfg(test)]
            let mut phase = 0f32;
            while active.load(Ordering::Acquire) {
                next += Duration::from_millis(20);
                thread::sleep(next.saturating_duration_since(Instant::now()));
                sum.fill([0.; 2]);
                while let Ok((index, reader)) = replacements.try_recv() {
                    inputs[index] = Some(reader);
                    processor.gain[index] = 0.;
                    if index == 1 {
                        processor.high = [0.; 2];
                        processor.previous = [0.; 2];
                    }
                }
                for (index, ch) in inputs.iter_mut().enumerate() {
                    let Some(ch) = ch else { continue };
                    ch.read(&mut input);
                    #[cfg(test)]
                    if index == 1 {
                        for f in &mut input {
                            *f = [phase.sin() * 0.125; 2];
                            phase += std::f32::consts::TAU * 440. / RATE as f32;
                        }
                    }
                    processor.add(&mix, index, &input, &mut sum);
                }
                bytes.clear();
                for v in sum.iter().flatten() {
                    bytes.extend_from_slice(&v.clamp(-1., 1.).to_le_bytes());
                }
                if pipe.write_all(&bytes).is_err() {
                    break;
                }
                if next.elapsed() > Duration::from_millis(200) {
                    next = Instant::now();
                }
            }
        });
        AudioHandle {
            _captures: self.captures,
            streams,
            replace,
            microphone,
            output,
            desktop: app.desktop,
            checked: Instant::now(),
            last_callbacks: 0,
            running,
            media: self.media,
        }
    }
}
pub struct AudioHandle {
    _captures: Vec<application::Capture>,
    streams: [Option<cpal::Stream>; 2],
    replace: std::sync::mpsc::Sender<(usize, Reader)>,
    microphone: Option<String>,
    output: Option<String>,
    desktop: bool,
    checked: Instant,
    last_callbacks: u32,
    running: Arc<AtomicBool>,
    pub media: Media,
}
impl AudioHandle {
    // Keep the mixer clock and all other strips alive during device replacement.
    pub fn recover(&mut self, mix: &Arc<Mix>) {
        if self.checked.elapsed() < Duration::from_secs(4) {
            return;
        }
        self.checked = Instant::now();
        let host = cpal::default_host();
        for index in 0..2 {
            let strip = &mix.strips[index];
            let device = if index == 0 {
                if !self.desktop {
                    continue;
                }
                let d = host.default_output_device();
                let name = d.as_ref().and_then(|d| d.name().ok());
                if self.streams[0].is_some()
                    && d.is_some()
                    && self.output == name
                    && !strip.lost.load(Ordering::Acquire)
                {
                    continue;
                }
                self.output = name;
                d
            } else {
                let Some(name) = self.microphone.as_ref() else {
                    continue;
                };
                let now = strip.callbacks.load(Ordering::Relaxed);
                let active = now != self.last_callbacks;
                self.last_callbacks = now;
                if self.streams[1].is_some() && active && !strip.lost.load(Ordering::Acquire) {
                    continue;
                }
                host.input_devices()
                    .ok()
                    .and_then(|mut devices| devices.find(|d| d.name().as_ref().ok() == Some(name)))
            };
            self.streams[index] = None;
            strip.lost.store(true, Ordering::Release);
            let Some(device) = device else { continue };
            if let Ok(mut input) = Input::open(device, index == 0, mix.clone()) {
                self.streams[index] = input._stream.take();
                let _ = self.replace.send((
                    index,
                    Reader {
                        queue: input.queue,
                        rate: input.rate,
                        fraction: 0.,
                    },
                ));
                strip.lost.store(false, Ordering::Release);
            }
        }
    }
}
impl Drop for AudioHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "WASAPI loopback device recovery"]
    fn audio_recovery() {
        let mut app = Studio {
            desktop: true,
            ..Default::default()
        };
        app.deck.list[0].card = true;
        let mut s = app.start(Mode::Rehearse).unwrap();
        let wait_for_video = |frames: &AtomicU64, before: u64| {
            let start = Instant::now();
            while frames.load(Ordering::Relaxed) <= before {
                assert!(
                    start.elapsed() < Duration::from_secs(8),
                    "Vídeo detenido en {before}"
                );
                thread::sleep(Duration::from_millis(100));
            }
        };
        wait_for_video(&s.frames, 0);
        let handle = s.audio.as_mut().unwrap();
        handle.streams[0] = None;
        app.mix.strips[0].lost.store(true, Ordering::Release);
        handle.checked = Instant::now() - Duration::from_secs(5);
        handle.recover(&app.mix);
        assert!(handle.streams[0].is_some());
        assert!(!app.mix.strips[0].lost.load(Ordering::Acquire));
        let before = s.frames.load(Ordering::Relaxed);
        wait_for_video(&s.frames, before + 30);
    }
    #[test]
    fn independent_application_strips() {
        let mix = Mix::default();
        let mut p = Processor::default();
        let mut sum = [[0.; 2]; BLOCK];
        mix.strips[3].volume.store(50, Ordering::Relaxed);
        mix.strips[4].mute.store(true, Ordering::Relaxed);
        mix.strips[5].volume.store(150, Ordering::Relaxed);
        assert!(mix.toggle_mic());
        for (i, sample) in [[0.5, 0.], [0.8, 0.8], [0., 0.25]].into_iter().enumerate() {
            p.add(&mix, i + 3, &[sample; BLOCK], &mut sum);
        }
        assert_eq!(sum[BLOCK - 1], [0.25, 0.375]);
        assert!(!mix.toggle_mic());
        assert!(mix.silent([false, false, false, false, true, false]));
    }
    #[test]
    fn independent_gains_and_live_mute() {
        let mix = Mix::default();
        let mut p = Processor::default();
        let mut sum = [[0.; 2]; BLOCK];
        mix.strips[0].volume.store(50, Ordering::Relaxed);
        mix.strips[2].volume.store(150, Ordering::Relaxed);
        for index in 0..3 {
            p.add(&mix, index, &[[0.25; 2]; BLOCK], &mut sum);
        }
        assert_eq!(sum[BLOCK - 1], [0.75; 2]);
        mix.strips[1].mute.store(true, Ordering::Relaxed);
        sum.fill([0.; 2]);
        for index in 0..3 {
            p.add(&mix, index, &[[0.25; 2]; BLOCK], &mut sum);
        }
        assert_eq!(sum[BLOCK - 1], [0.5; 2]);
        assert!(mix.silent([false, true, false, false, false, false]));
        assert!(!mix.silent([true, true, false, false, false, false]));
        mix.strips[1].mute.store(false, Ordering::Relaxed);
        mix.voice.store(true, Ordering::Relaxed);
        sum.fill([0.; 2]);
        p.add(&mix, 1, &[[0.25; 2]; BLOCK], &mut sum);
        assert!(sum[BLOCK - 1][0].abs() < 0.001);
    }
    #[test]
    fn resamples_without_changing_duration() {
        let mut reader = Reader {
            queue: Default::default(),
            rate: 44100,
            fraction: 0.,
        };
        reader.queue.lock().unwrap().extend([[0.25, -0.5]; 882]);
        let mut block = [[0.; 2]; BLOCK];
        reader.read(&mut block);
        assert_eq!(block[BLOCK - 1], [0.25, -0.5]);
        reader.read(&mut block);
        assert_eq!(block[2], [0.; 2]);
    }
}
