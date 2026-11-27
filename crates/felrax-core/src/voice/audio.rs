#[cfg(not(target_os = "android"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{Receiver, Sender, bounded};
use crossbeam_queue::ArrayQueue;
#[cfg(target_os = "android")]
use oboe::{
    AudioInputCallback, AudioInputStreamSafe, AudioOutputCallback, AudioOutputStreamSafe,
    AudioStream, AudioStreamAsync, AudioStreamBuilder, ContentType, DataCallbackResult, Input,
    InputPreset, Mono, Output, PerformanceMode, Usage,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const SAMPLE_RATE: u32 = 48_000;
const FRAME_SAMPLES: usize = 960;
const CAPTURE_QUEUE_FRAMES: usize = 8;

type CaptureQueue = Arc<ArrayQueue<[f32; FRAME_SAMPLES]>>;

#[cfg(target_os = "android")]
type InputAudioStream = AudioStreamAsync<Input, AndroidInputCallback>;
#[cfg(not(target_os = "android"))]
type InputAudioStream = cpal::Stream;
#[cfg(target_os = "android")]
type OutputAudioStream = AudioStreamAsync<Output, AndroidOutputCallback>;
#[cfg(not(target_os = "android"))]
type OutputAudioStream = cpal::Stream;

pub(super) struct AudioSession {
    pub encoded_packets: Receiver<Vec<u8>>,
    pub(super) decoded_frames: Sender<DecodedFrame>,
    stop: Arc<AtomicBool>,
    input_stream: Option<InputAudioStream>,
    _output_stream: OutputAudioStream,
    encoder_thread: Option<JoinHandle<()>>,
    mixer_thread: Option<JoinHandle<()>>,
}

impl AudioSession {
    pub(super) fn microphone_available(&self) -> bool {
        self.input_stream.is_some()
    }

    pub fn start(
        capture: bool,
        transmit: Arc<AtomicBool>,
        volume: Arc<AtomicU32>,
    ) -> Result<(Self, Option<String>), String> {
        let (decoded_tx, decoded_rx) = bounded::<DecodedFrame>(32);
        let (mixed_tx, mixed_rx) = bounded::<Vec<f32>>(6);
        let stop = Arc::new(AtomicBool::new(false));
        #[cfg(not(target_os = "android"))]
        let host = cpal::default_host();
        #[cfg(not(target_os = "android"))]
        let output_device = host
            .default_output_device()
            .ok_or_else(|| "No system audio output device is available".to_owned())?;
        #[cfg(not(target_os = "android"))]
        let output_config = output_device
            .default_output_config()
            .map_err(|error| format!("Unable to open the system audio output: {error}"))?;
        #[cfg(target_os = "android")]
        let mut output_stream = build_output_stream(mixed_rx, volume)?;
        #[cfg(target_os = "android")]
        output_stream
            .start()
            .map_err(|error| format!("Unable to start audio playback: {error}"))?;
        #[cfg(not(target_os = "android"))]
        let output_stream = build_output_stream(
            &output_device,
            output_config.config(),
            output_config.sample_format(),
            mixed_rx,
            volume,
        )?;
        #[cfg(not(target_os = "android"))]
        output_stream
            .play()
            .map_err(|error| format!("Unable to start audio playback: {error}"))?;

        let capture_queue = Arc::new(ArrayQueue::new(CAPTURE_QUEUE_FRAMES));
        let (encoded_tx, encoded_packets) = bounded::<Vec<u8>>(8);
        let encoder_thread = if capture {
            let encoder_stop = stop.clone();
            let encoder_transmit = transmit;
            let encoder_capture = capture_queue.clone();
            Some(
                thread::Builder::new()
                    .name("felrax-voice-encoder".to_owned())
                    .spawn(move || {
                        encode_captured_audio(
                            encoder_capture,
                            encoded_tx,
                            encoder_stop,
                            encoder_transmit,
                        )
                    })
                    .map_err(|error| format!("Unable to start the voice encoder: {error}"))?,
            )
        } else {
            None
        };
        let mixer_stop = stop.clone();
        let mixer_thread = match thread::Builder::new()
            .name("felrax-voice-mixer".to_owned())
            .spawn(move || mix_remote_audio(decoded_rx, mixed_tx, mixer_stop))
        {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                if let Some(encoder_thread) = encoder_thread {
                    let _ = encoder_thread.join();
                }
                return Err(format!("Unable to start the voice mixer: {error}"));
            }
        };
        let (input_stream, input_error) = if capture {
            #[cfg(target_os = "android")]
            {
                match build_input_stream(capture_queue) {
                    Ok(mut stream) => match stream.start() {
                        Ok(()) => (Some(stream), None),
                        Err(error) => (
                            None,
                            Some(format!("Unable to start microphone capture: {error}")),
                        ),
                    },
                    Err(error) => (None, Some(error)),
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                match host.default_input_device() {
                    Some(device) => match build_input_stream(&device, capture_queue) {
                        Ok(stream) => match stream.play() {
                            Ok(()) => (Some(stream), None),
                            Err(error) => (
                                None,
                                Some(format!("Unable to start microphone capture: {error}")),
                            ),
                        },
                        Err(error) => (None, Some(error)),
                    },
                    None => (None, Some("No microphone is available".to_owned())),
                }
            }
        } else {
            (None, None)
        };

        Ok((
            Self {
                encoded_packets,
                decoded_frames: decoded_tx,
                stop,
                input_stream,
                _output_stream: output_stream,
                encoder_thread,
                mixer_thread: Some(mixer_thread),
            },
            input_error,
        ))
    }
}

impl Drop for AudioSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.input_stream.take();
        for worker in [&mut self.encoder_thread, &mut self.mixer_thread] {
            if let Some(worker) = worker.take() {
                let _ = worker.join();
            }
        }
    }
}

pub(super) struct DecodedFrame {
    pub(super) speaker: String,
    pub(super) samples: Vec<f32>,
}

struct SpeakerQueue {
    frames: VecDeque<Vec<f32>>,
    last_frame: std::time::Instant,
}

fn mix_remote_audio(rx: Receiver<DecodedFrame>, tx: Sender<Vec<f32>>, stop: Arc<AtomicBool>) {
    let mut speakers = HashMap::<String, SpeakerQueue>::new();
    while !stop.load(Ordering::Acquire) {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(frame) => queue_speaker_frame(&mut speakers, frame),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(frame) = rx.try_recv() {
            queue_speaker_frame(&mut speakers, frame);
        }
        speakers.retain(|_, queue| queue.last_frame.elapsed() < Duration::from_secs(2));

        let mut mixed = vec![0.0; FRAME_SAMPLES];
        for queue in speakers.values_mut() {
            if let Some(frame) = queue.frames.pop_front() {
                for (out, sample) in mixed.iter_mut().zip(frame) {
                    *out += sample;
                }
            }
        }
        let _ = tx.try_send(mixed);
    }
}

fn queue_speaker_frame(speakers: &mut HashMap<String, SpeakerQueue>, frame: DecodedFrame) {
    let speaker = speakers
        .entry(frame.speaker)
        .or_insert_with(|| SpeakerQueue {
            frames: VecDeque::new(),
            last_frame: std::time::Instant::now(),
        });
    speaker.last_frame = std::time::Instant::now();
    if speaker.frames.len() >= 4 {
        speaker.frames.pop_front();
    }
    speaker.frames.push_back(frame.samples);
}

struct CaptureBuffer {
    source_rate: u32,
    channels: usize,
    phase: u64,
    samples: [f32; FRAME_SAMPLES],
    length: usize,
    tx: CaptureQueue,
}

impl CaptureBuffer {
    fn new(source_rate: u32, channels: usize, tx: CaptureQueue) -> Self {
        Self {
            source_rate,
            channels,
            phase: 0,
            samples: [0.0; FRAME_SAMPLES],
            length: 0,
            tx,
        }
    }

    #[cfg(target_os = "android")]
    fn set_source_rate(&mut self, source_rate: u32) {
        self.source_rate = source_rate;
    }

    fn push<T: Copy>(&mut self, input: &[T], convert: fn(T) -> f32) {
        for frame in input.chunks(self.channels.max(1)) {
            let mono = frame.iter().map(|sample| convert(*sample)).sum::<f32>()
                / frame.len().max(1) as f32;
            self.phase += u64::from(SAMPLE_RATE);
            while self.phase >= u64::from(self.source_rate.max(1)) {
                self.phase -= u64::from(self.source_rate.max(1));
                self.samples[self.length] = mono;
                self.length += 1;
                if self.length == FRAME_SAMPLES {
                    let completed = self.samples;
                    self.samples = [0.0; FRAME_SAMPLES];
                    self.length = 0;
                    if let Err(completed) = self.tx.push(completed) {
                        let _ = self.tx.pop();
                        let _ = self.tx.push(completed);
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn build_input_stream(device: &cpal::Device, tx: CaptureQueue) -> Result<cpal::Stream, String> {
    let supported = device
        .default_input_config()
        .map_err(|error| format!("Unable to read microphone format: {error}"))?;
    let config = supported.config();
    let sample_rate = config.sample_rate;
    let channels = usize::from(config.channels);
    let error_callback = |error| log::error!("Felrax microphone stream failed: {error}");
    match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let mut capture = CaptureBuffer::new(sample_rate, channels, tx);
            device
                .build_input_stream(
                    config,
                    move |data: &[f32], _| capture.push(data, |value| value),
                    error_callback,
                    None,
                )
                .map_err(|error| format!("Unable to open microphone capture: {error}"))
        }
        cpal::SampleFormat::I16 => {
            let mut capture = CaptureBuffer::new(sample_rate, channels, tx);
            device
                .build_input_stream(
                    config,
                    move |data: &[i16], _| capture.push(data, |value| f32::from(value) / 32_768.0),
                    error_callback,
                    None,
                )
                .map_err(|error| format!("Unable to open microphone capture: {error}"))
        }
        cpal::SampleFormat::U16 => {
            let mut capture = CaptureBuffer::new(sample_rate, channels, tx);
            device
                .build_input_stream(
                    config,
                    move |data: &[u16], _| {
                        capture.push(data, |value| (f32::from(value) - 32_768.0) / 32_768.0)
                    },
                    error_callback,
                    None,
                )
                .map_err(|error| format!("Unable to open microphone capture: {error}"))
        }
        format => Err(format!(
            "Microphone sample format {format:?} is unsupported"
        )),
    }
}

#[cfg(target_os = "android")]
struct AndroidInputCallback {
    capture: CaptureBuffer,
}

#[cfg(target_os = "android")]
impl AudioInputCallback for AndroidInputCallback {
    type FrameType = (f32, Mono);

    fn on_audio_ready(
        &mut self,
        stream: &mut dyn AudioInputStreamSafe,
        audio_data: &[f32],
    ) -> DataCallbackResult {
        self.capture
            .set_source_rate(stream.get_sample_rate().max(1) as u32);
        self.capture.push(audio_data, |sample| sample);
        DataCallbackResult::Continue
    }

    fn on_error_after_close(&mut self, _stream: &mut dyn AudioInputStreamSafe, error: oboe::Error) {
        log::error!("Felrax microphone stream closed after an audio error: {error:?}");
    }
}

#[cfg(target_os = "android")]
fn build_input_stream(tx: CaptureQueue) -> Result<InputAudioStream, String> {
    let callback = AndroidInputCallback {
        capture: CaptureBuffer::new(SAMPLE_RATE, 1, tx),
    };
    AudioStreamBuilder::default()
        .set_input()
        .set_mono()
        .set_f32()
        .set_sample_rate(SAMPLE_RATE as i32)
        .set_input_preset(InputPreset::VoiceCommunication)
        .set_performance_mode(PerformanceMode::LowLatency)
        .set_callback(callback)
        .open_stream()
        .map_err(|error| format!("Unable to open microphone capture: {error}"))
}

struct PlaybackReader {
    frames: Receiver<Vec<f32>>,
    current: Vec<f32>,
    position: f64,
    source_rate: f64,
    output_rate: f64,
}

impl PlaybackReader {
    fn next_sample(&mut self) -> f32 {
        while self.current.is_empty() || self.position >= self.current.len() as f64 {
            self.position = (self.position - self.current.len() as f64).max(0.0);
            let Ok(frame) = self.frames.try_recv() else {
                self.current.clear();
                self.position = 0.0;
                return 0.0;
            };
            self.current = frame;
        }
        let index = self.position as usize;
        let sample = self.current[index];
        self.position += self.source_rate / self.output_rate.max(1.0);
        sample
    }
}

#[cfg(target_os = "android")]
struct AndroidOutputCallback {
    reader: PlaybackReader,
    volume: Arc<AtomicU32>,
}

#[cfg(target_os = "android")]
impl AudioOutputCallback for AndroidOutputCallback {
    type FrameType = (f32, Mono);

    fn on_audio_ready(
        &mut self,
        stream: &mut dyn AudioOutputStreamSafe,
        audio_data: &mut [f32],
    ) -> DataCallbackResult {
        self.reader.output_rate = f64::from(stream.get_sample_rate().max(1));
        let gain = f32::from_bits(self.volume.load(Ordering::Relaxed)) / 100.0;
        for output in audio_data {
            *output = (self.reader.next_sample() * gain).clamp(-1.0, 1.0);
        }
        DataCallbackResult::Continue
    }

    fn on_error_after_close(
        &mut self,
        _stream: &mut dyn AudioOutputStreamSafe,
        error: oboe::Error,
    ) {
        log::error!("Felrax playback stream closed after an audio error: {error:?}");
    }
}

#[cfg(target_os = "android")]
fn build_output_stream(
    frames: Receiver<Vec<f32>>,
    volume: Arc<AtomicU32>,
) -> Result<OutputAudioStream, String> {
    let callback = AndroidOutputCallback {
        reader: PlaybackReader {
            frames,
            current: Vec::new(),
            position: 0.0,
            source_rate: f64::from(SAMPLE_RATE),
            output_rate: f64::from(SAMPLE_RATE),
        },
        volume,
    };
    AudioStreamBuilder::default()
        .set_output()
        .set_mono()
        .set_f32()
        .set_sample_rate(SAMPLE_RATE as i32)
        .set_usage(Usage::VoiceCommunication)
        .set_content_type(ContentType::Speech)
        .set_performance_mode(PerformanceMode::LowLatency)
        .set_callback(callback)
        .open_stream()
        .map_err(|error| format!("Unable to open audio playback: {error}"))
}

#[cfg(not(target_os = "android"))]
fn build_output_stream(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    format: cpal::SampleFormat,
    frames: Receiver<Vec<f32>>,
    volume: Arc<AtomicU32>,
) -> Result<cpal::Stream, String> {
    let channels = usize::from(config.channels);
    let output_rate = f64::from(config.sample_rate);
    let error_callback = |error| log::error!("Felrax playback stream failed: {error}");
    macro_rules! output {
        ($sample:ty, $convert:expr) => {{
            let mut reader = PlaybackReader {
                frames: frames.clone(),
                current: Vec::new(),
                position: 0.0,
                source_rate: f64::from(SAMPLE_RATE),
                output_rate,
            };
            device
                .build_output_stream(
                    config,
                    move |data: &mut [$sample], _| {
                        let gain = f32::from_bits(volume.load(Ordering::Relaxed)) / 100.0;
                        for output in data.chunks_mut(channels.max(1)) {
                            let sample = (reader.next_sample() * gain).clamp(-1.0, 1.0);
                            for channel in output {
                                *channel = ($convert)(sample);
                            }
                        }
                    },
                    error_callback,
                    None,
                )
                .map_err(|error| format!("Unable to open audio playback: {error}"))
        }};
    }
    match format {
        cpal::SampleFormat::F32 => output!(f32, |sample: f32| sample),
        cpal::SampleFormat::I16 => output!(i16, |sample: f32| (sample * 32_767.0) as i16),
        cpal::SampleFormat::U16 => {
            output!(u16, |sample: f32| ((sample * 32_767.0) + 32_768.0) as u16)
        }
        format => Err(format!(
            "Audio output sample format {format:?} is unsupported"
        )),
    }
}

fn encode_captured_audio(
    rx: CaptureQueue,
    tx: Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    transmit: Arc<AtomicBool>,
) {
    let mut encoder =
        match opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip) {
            Ok(encoder) => encoder,
            Err(error) => {
                log::error!("Unable to initialize Opus voice encoder: {error}");
                return;
            }
        };
    if let Err(error) = encoder
        .set_bitrate(opus::Bitrate::Bits(16_000))
        .and_then(|()| encoder.set_inband_fec(true))
        .and_then(|()| encoder.set_packet_loss_perc(10))
        .and_then(|()| encoder.set_dtx(true))
    {
        log::warn!("Unable to apply Opus voice settings: {error}");
    }
    let mut sequence = 0u32;
    let mut packet = vec![0; 400];
    while !stop.load(Ordering::Acquire) {
        let Some(frame) = rx.pop() else {
            thread::sleep(Duration::from_millis(2));
            continue;
        };
        if !transmit.load(Ordering::Acquire) {
            continue;
        }
        match encoder.encode_float(&frame, &mut packet[4..]) {
            Ok(size) if size > 0 => {
                packet[..4].copy_from_slice(&sequence.to_be_bytes());
                let _ = tx.try_send(packet[..size + 4].to_vec());
                sequence = sequence.wrapping_add(1);
            }
            Ok(_) => {}
            Err(error) => log::warn!("Unable to encode voice frame: {error}"),
        }
    }
}

pub(super) fn decode_voice_packet(
    decoder: &mut opus::Decoder,
    packet: &[u8],
    previous_sequence: &mut Option<u32>,
    speaker: &str,
    decoded_frames: &Sender<DecodedFrame>,
) {
    if packet.len() < 5 {
        return;
    }
    let sequence = u32::from_be_bytes(packet[..4].try_into().unwrap_or_default());
    if let Some(previous) = *previous_sequence {
        let delta = sequence.wrapping_sub(previous);
        if delta == 0 || delta > i32::MAX as u32 {
            return;
        }
        let missing = delta - 1;
        if (1..=4).contains(&missing) {
            for _ in 0..missing.saturating_sub(1) {
                decode_packet_loss(decoder, speaker, decoded_frames, &[]);
            }
            decode_packet_loss(decoder, speaker, decoded_frames, &packet[4..]);
        } else if missing > 4 {
            decoder.reset_state().ok();
        }
    }
    *previous_sequence = Some(sequence);
    let mut decoded = vec![0.0; FRAME_SAMPLES];
    if let Ok(samples) = decoder.decode_float(&packet[4..], &mut decoded, false) {
        decoded.truncate(samples);
        let _ = decoded_frames.try_send(DecodedFrame {
            speaker: speaker.to_owned(),
            samples: decoded,
        });
    }
}

fn decode_packet_loss(
    decoder: &mut opus::Decoder,
    speaker: &str,
    decoded_frames: &Sender<DecodedFrame>,
    fec_packet: &[u8],
) {
    let mut recovered = vec![0.0; FRAME_SAMPLES];
    if let Ok(samples) = decoder.decode_float(fec_packet, &mut recovered, !fec_packet.is_empty()) {
        recovered.truncate(samples);
        let _ = decoded_frames.try_send(DecodedFrame {
            speaker: speaker.to_owned(),
            samples: recovered,
        });
    }
}
