//! Signal level metering.
//!
//! The PipeWire implementation records the input with
//! `pw-record --format s16 --rate 48000 --channels 2 -` and computes peak / RMS
//! levels over 100 ms windows from the raw PCM on stdout.

use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::command::spawn_error;
use crate::error::Result;

/// Floor used for digital silence.
pub const SILENCE_DB: f32 = -120.0;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// Samples (not frames) per 100 ms window.
const WINDOW_SAMPLES: usize = (SAMPLE_RATE * CHANNELS / 10) as usize;

/// One level measurement, in dBFS.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LevelReading {
    pub peak_db: f32,
    pub rms_db: f32,
}

impl LevelReading {
    pub const SILENT: Self = Self { peak_db: SILENCE_DB, rms_db: SILENCE_DB };
}

/// A running level meter. Dropping it stops the underlying process.
pub struct LevelMeter {
    rx: mpsc::Receiver<LevelReading>,
    task: JoinHandle<()>,
}

impl LevelMeter {
    /// Build a meter from a channel fed by `task`. Used by backends.
    pub fn new(rx: mpsc::Receiver<LevelReading>, task: JoinHandle<()>) -> Self {
        Self { rx, task }
    }

    /// Next reading, or `None` once the meter has died.
    pub async fn recv(&mut self) -> Option<LevelReading> {
        self.rx.recv().await
    }
}

impl Drop for LevelMeter {
    fn drop(&mut self) {
        // Aborting the task drops the child process, which is `kill_on_drop`.
        self.task.abort();
    }
}

/// Spawn `pw-record` against `target` and meter its output.
pub fn spawn_pw_record(program: &str, target: &str) -> Result<LevelMeter> {
    let rate = SAMPLE_RATE.to_string();
    let channels = CHANNELS.to_string();
    let args = ["--target", target, "--rate", &rate, "--channels", &channels, "--format", "s16", "-"];
    tracing::info!("starting level meter: {program} {}", args.join(" "));

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| spawn_error(program, e))?;

    let mut stdout = child.stdout.take().expect("stdout is piped");
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::warn!("pw-record: {line}");
            }
        });
    }

    let (tx, rx) = mpsc::channel(32);
    let task = tokio::spawn(async move {
        let _child = child; // keep alive; killed when this task ends / is aborted
        let mut analyzer = PcmAnalyzer::default();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => {
                    tracing::warn!("level meter: pw-record closed its output");
                    break;
                }
                Ok(n) => {
                    for reading in analyzer.feed(&buf[..n]) {
                        if tx.send(reading).await.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("level meter: read error: {e}");
                    break;
                }
            }
        }
    });

    Ok(LevelMeter::new(rx, task))
}

/// Convert a linear amplitude (0..=1) to dBFS.
pub fn to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        SILENCE_DB
    } else {
        (20.0 * linear.log10()).max(SILENCE_DB)
    }
}

#[derive(Debug, Default, PartialEq)]
enum State {
    /// Waiting for the first 4 bytes to see whether a WAV header precedes the PCM.
    #[default]
    Detect,
    /// Skipping RIFF chunks until `data`.
    Header,
    Samples,
}

/// Turns a stream of s16le bytes (optionally prefixed by a WAV header) into
/// level readings over fixed windows.
#[derive(Debug, Default)]
pub struct PcmAnalyzer {
    state: State,
    pending: Vec<u8>,
    peak: i32,
    sum_sq: f64,
    count: usize,
}

impl PcmAnalyzer {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<LevelReading> {
        self.pending.extend_from_slice(bytes);
        let mut out = Vec::new();

        if self.state == State::Detect {
            if self.pending.len() < 4 {
                return out;
            }
            self.state = if &self.pending[..4] == b"RIFF" { State::Header } else { State::Samples };
        }

        if self.state == State::Header && !self.skip_header() {
            return out;
        }

        let whole = self.pending.len() / 2 * 2;
        for pair in self.pending[..whole].as_chunks::<2>().0 {
            let s = i16::from_le_bytes([pair[0], pair[1]]) as i32;
            self.peak = self.peak.max(s.abs());
            self.sum_sq += (s as f64) * (s as f64);
            self.count += 1;
            if self.count == WINDOW_SAMPLES {
                let peak = self.peak as f32 / 32768.0;
                let rms = ((self.sum_sq / self.count as f64).sqrt() / 32768.0) as f32;
                out.push(LevelReading { peak_db: to_db(peak), rms_db: to_db(rms) });
                self.peak = 0;
                self.sum_sq = 0.0;
                self.count = 0;
            }
        }
        self.pending.drain(..whole);
        out
    }

    /// Returns `true` once the header has been consumed.
    fn skip_header(&mut self) -> bool {
        // "RIFF" <size> "WAVE", followed by chunks until "data".
        let mut pos = 12;
        loop {
            if self.pending.len() < pos + 8 {
                return false;
            }
            let id = &self.pending[pos..pos + 4];
            let size = u32::from_le_bytes(self.pending[pos + 4..pos + 8].try_into().unwrap()) as usize;
            if id == b"data" || size > 1 << 20 {
                self.pending.drain(..pos + 8);
                self.state = State::Samples;
                return true;
            }
            let next = pos + 8 + size + (size & 1);
            if self.pending.len() < next {
                return false;
            }
            pos = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(value: i16, samples: usize) -> Vec<u8> {
        std::iter::repeat_n(value.to_le_bytes(), samples).flatten().collect()
    }

    #[test]
    fn silence_reads_as_floor() {
        let mut a = PcmAnalyzer::default();
        let r = a.feed(&pcm(0, WINDOW_SAMPLES));
        assert_eq!(r, vec![LevelReading::SILENT]);
    }

    #[test]
    fn full_scale_square_is_zero_db() {
        let mut a = PcmAnalyzer::default();
        let r = a.feed(&pcm(i16::MIN, WINDOW_SAMPLES));
        assert!(r[0].peak_db.abs() < 0.01 && r[0].rms_db.abs() < 0.01, "{r:?}");
    }

    #[test]
    fn half_scale_is_minus_six_db() {
        let mut a = PcmAnalyzer::default();
        let r = a.feed(&pcm(16384, WINDOW_SAMPLES));
        assert!((r[0].peak_db + 6.02).abs() < 0.05, "{r:?}");
    }

    #[test]
    fn handles_split_samples_and_wav_header() {
        let mut stream = Vec::new();
        stream.extend_from_slice(b"RIFF\xff\xff\xff\xffWAVE");
        stream.extend_from_slice(b"fmt \x10\x00\x00\x00");
        stream.extend_from_slice(&[0u8; 16]);
        stream.extend_from_slice(b"data\xff\xff\xff\xff");
        stream.extend(pcm(16384, WINDOW_SAMPLES * 2));

        let mut a = PcmAnalyzer::default();
        let mut readings = Vec::new();
        for chunk in stream.chunks(333) {
            readings.extend(a.feed(chunk));
        }
        assert_eq!(readings.len(), 2);
        assert!(readings.iter().all(|r| (r.peak_db + 6.02).abs() < 0.05), "{readings:?}");
    }
}
