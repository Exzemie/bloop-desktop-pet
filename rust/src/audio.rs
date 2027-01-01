//! Sound in and out of this PC. Everything stays in memory; nothing is saved.
use std::{
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc},
    thread::{sleep, spawn, JoinHandle},
    time::{Duration, Instant},
};
use windows::{core::Result, Win32::{Media::Audio::{Endpoints::*, *}, System::Com::*}};

/// Every thread that uses this file calls it once first.
pub fn init() { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } }

fn device(flow: EDataFlow) -> Result<IMMDevice> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(flow, eMultimedia)
    }
}

/// How loud the speakers are right now, 0..1. Costs next to nothing.
pub fn peak() -> Result<f32> { unsafe { device(eRender)?.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)?.GetPeakValue() } }
pub fn volume() -> Result<f32> { unsafe { device(eRender)?.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?.GetMasterVolumeLevelScalar() } }
pub fn set_volume(v: f32) -> Result<()> {
    unsafe { device(eRender)?.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null()) }
}

/// The microphone, or what the speakers play, as one channel of samples.
pub struct Listener { client: IAudioClient, capture: IAudioCaptureClient }

impl Listener {
    pub fn open(mic: bool, rate: u32) -> Result<Self> {
        let format = WAVEFORMATEX { wFormatTag: 3 /* float */, nChannels: 1, nSamplesPerSec: rate, nAvgBytesPerSec: rate * 4, nBlockAlign: 4, wBitsPerSample: 32, cbSize: 0 };
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | if mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK };
        unsafe {
            let client: IAudioClient = device(if mic { eCapture } else { eRender })?.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000 /* half a second */, 0, &format, None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Listener { client, capture })
        }
    }

    /// Adds what came in since the last call. Nothing comes in while the speakers are silent.
    pub fn read(&self, out: &mut Vec<f32>) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() { out.resize(out.len() + n as usize, 0.0); }
                else { out.extend_from_slice(std::slice::from_raw_parts(data.cast::<f32>(), n as usize)); }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}
impl Drop for Listener { fn drop(&mut self) { unsafe { let _ = self.client.Stop(); } } }

/// A recording from the microphone, 16 kHz as the speech model wants it.
pub struct Recording { stop: Arc<AtomicBool>, thread: JoinHandle<Result<Vec<f32>>> }

impl Recording {
    const LONGEST: Duration = Duration::from_secs(120);

    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = spawn(move || {
            init();
            let mic = Listener::open(true, 16_000)?;
            let (mut heard, begun) = (vec![], Instant::now());
            loop {
                let last = stopped.load(Relaxed) || begun.elapsed() > Self::LONGEST;
                mic.read(&mut heard)?;
                if last { return Ok(heard); }
                sleep(Duration::from_millis(20));
            }
        });
        Recording { stop, thread }
    }

    pub fn finish(self) -> std::result::Result<Vec<f32>, String> {
        self.stop.store(true, Relaxed);
        match self.thread.join() { Ok(Ok(heard)) => Ok(heard), Ok(Err(e)) => Err(e.message()), Err(_) => Err("the recording stopped".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs speakers: cargo test -- --ignored. Sets the volume to what it already is.
    #[test]
    #[ignore]
    fn volume_can_be_read_and_set() {
        init();
        let v = volume().unwrap();
        set_volume(v).unwrap();
        assert!((volume().unwrap() - v).abs() < 0.01 && (0.0..=1.0).contains(&peak().unwrap()));
    }
}
