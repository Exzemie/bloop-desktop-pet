//! The song that is playing, and its buttons, through Windows' media session (what the volume flyout shows).
use crate::audio;
use std::{sync::{mpsc::{channel, RecvTimeoutError, Sender}, Arc, Mutex}, thread::{sleep, spawn}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use windows::{core::Result, Media::Control::{GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status}};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone)]
pub struct Song { pub title: String, pub artist: String, pub playing: bool, pos: f64, pub dur: f64, pub vol: f32, at: Instant }

impl Default for Song {
    fn default() -> Self { Song { title: String::new(), artist: String::new(), playing: false, pos: 0.0, dur: 0.0, vol: 0.0, at: Instant::now() } }
}
impl Song {
    /// Seconds into the song by now.
    pub fn pos(&self) -> f64 { (self.pos + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 }).clamp(0.0, self.dur.max(0.0)) }
    pub fn move_to(&mut self, pos: f64) { self.pos = pos; self.at = Instant::now(); }
    pub fn toggle(&mut self) { let p = self.pos(); self.move_to(p); self.playing = !self.playing; }
}

pub enum Cmd { Watch(bool), Toggle, Next, Prev, Seek(f64), Volume(f32) }

pub struct Remote { tx: Sender<Cmd>, song: Arc<Mutex<Song>> }

impl Remote {
    pub fn start() -> Self {
        let (tx, rx) = channel();
        let song = Arc::new(Mutex::new(Song::default()));
        let shared = song.clone();
        spawn(move || {
            audio::init();
            let mut watching = false;
            loop {
                let cmd = if watching { rx.recv_timeout(Duration::from_secs(1)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
                match cmd {
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(Cmd::Watch(on)) => watching = on,
                    Ok(Cmd::Volume(v)) => { let _ = audio::set_volume(v); continue; } // sent many times while the slider moves
                    Ok(c) => { let _ = press(&c); sleep(Duration::from_millis(300)); } // the player takes a moment to settle
                }
                if !watching { continue; }
                let mut now = session().unwrap_or_default();
                now.vol = audio::volume().unwrap_or(0.0);
                if let Ok(mut s) = shared.lock() { *s = now; }
            }
        });
        Remote { tx, song }
    }
    pub fn send(&self, cmd: Cmd) { let _ = self.tx.send(cmd); }
    pub fn song(&self) -> Song { self.song.lock().map(|s| s.clone()).unwrap_or_default() }
}

fn press(cmd: &Cmd) -> Result<()> {
    let key = match cmd { Cmd::Toggle => VK_MEDIA_PLAY_PAUSE, Cmd::Next => VK_MEDIA_NEXT_TRACK, Cmd::Prev => VK_MEDIA_PREV_TRACK, _ => 0 };
    let Ok(s) = Manager::RequestAsync()?.get()?.GetCurrentSession() else {
        // a player Windows does not know about may still listen to the media keys
        if key != 0 { unsafe { keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY, 0); keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0); } }
        return Ok(());
    };
    match cmd {
        Cmd::Toggle => s.TryTogglePlayPauseAsync()?.get()?,
        Cmd::Next => s.TrySkipNextAsync()?.get()?,
        Cmd::Prev => s.TrySkipPreviousAsync()?.get()?,
        Cmd::Seek(secs) => s.TryChangePlaybackPositionAsync((secs * 1e7) as i64)?.get()?,
        Cmd::Watch(_) | Cmd::Volume(_) => true,
    };
    Ok(())
}

fn session() -> Result<Song> {
    let s = Manager::RequestAsync()?.get()?.GetCurrentSession()?;
    let about = s.TryGetMediaPropertiesAsync()?.get()?;
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let line = s.GetTimelineProperties()?;
    let secs = |ticks: i64| ticks as f64 / 1e7;
    let start = line.StartTime()?.Duration;
    let mut pos = secs(line.Position()?.Duration - start);
    if playing { // the player reports now and then; Windows counts from 1601
        let updated = secs(line.LastUpdatedTime()?.UniversalTime) - 11_644_473_600.0;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        if updated > 0.0 { pos += (now - updated).max(0.0); }
    }
    let dur = secs(line.EndTime()?.Duration - start);
    Ok(Song { title: about.Title()?.to_string(), artist: about.Artist()?.to_string(), playing, pos, dur, vol: 0.0, at: Instant::now() })
}
