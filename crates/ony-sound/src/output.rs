// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The system's audio output, through cpal. The stream lives on a thread of its own, which
//! holds it until told to stop: some systems' streams may not move between threads.

use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use crossbeam_queue::ArrayQueue;

use crate::engine::Engine;
use crate::Command;

pub(crate) struct Output {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Output {
    pub(crate) fn start(queue: Arc<ArrayQueue<Command>>) -> Result<Output, String> {
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("ony-sound".into())
            .spawn(move || match open(queue) {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    // Until the Output is dropped: then the stream goes with this thread.
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let output = Output { stop: Some(stop_tx), thread: Some(thread) };
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(output),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the audio output did not start".into()),
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open(queue: Arc<ArrayQueue<Command>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("this computer has no audio output")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let engine = Engine::new(config.sample_rate as f32, queue);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, engine),
        SampleFormat::I16 => build::<i16>(&device, config, engine),
        SampleFormat::U16 => build::<u16>(&device, config, engine),
        SampleFormat::I32 => build::<i32>(&device, config, engine),
        other => return Err(format!("the audio output takes {other} samples, which Ony does not make")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T>(device: &cpal::Device, config: StreamConfig, mut engine: Engine) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                let len = data.len();
                engine.render_with(len, channels, |i, s| data[i] = T::from_sample(s));
            },
            |e| eprintln!("ony-sound: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
