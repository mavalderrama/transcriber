//! Plays a file back, at any speed, keeping its pitch, with Windows' media player. Use from the main thread.
use std::path::Path;
use windows::Foundation::{TimeSpan, Uri};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackSession, MediaPlayer};
use windows::core::HSTRING;

pub struct Player {
    player: MediaPlayer,
    speed: f32,
    playing: bool,
}

impl Player {
    pub fn open(path: &Path) -> Option<Self> {
        let address = url::Url::from_file_path(path).ok()?;
        let source = MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(address.as_str())).ok()?).ok()?;
        let player = MediaPlayer::new().ok()?;
        player.SetAutoPlay(false).ok()?;
        player.SetSource(&source).ok()?;
        Some(Self { player, speed: 1.0, playing: false })
    }

    fn session(&self) -> Option<MediaPlaybackSession> {
        self.player.PlaybackSession().ok()
    }

    fn set_rate(&self, rate: f32) {
        if let Some(session) = self.session() {
            let _ = session.SetPlaybackRate(f64::from(rate));
        }
    }

    pub fn play(&mut self) {
        self.playing = true;
        let _ = self.player.Play();
        self.set_rate(self.speed);
    }

    pub fn pause(&mut self) {
        self.playing = false;
        let _ = self.player.Pause();
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
        if self.playing {
            self.set_rate(speed);
        }
    }

    /// Plays at another speed for a while, without changing the chosen one.
    pub fn hurry(&mut self, times: f32) {
        let rate = self.speed * times;
        let now = self.session().and_then(|s| s.PlaybackRate().ok()).unwrap_or(f64::from(self.speed));
        if self.playing && (now as f32 - rate).abs() > 0.01 {
            self.set_rate(rate);
        }
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn position(&self) -> f64 {
        let t = self.session().and_then(|s| s.Position().ok()).map_or(0.0, |t| t.Duration as f64 / 1e7);
        if t.is_finite() { t.max(0.0) } else { 0.0 }
    }

    pub fn seek(&mut self, seconds: f64) {
        if let Some(session) = self.session() {
            let _ = session.SetPosition(TimeSpan { Duration: (seconds.max(0.0) * 1e7) as i64 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing is ever heard: the file is silent, and muted too.
    fn silent(home: &Path) -> Player {
        let path = home.join("silencio.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut out = hound::WavWriter::create(&path, spec).unwrap();
        (0..160_000).for_each(|_| out.write_sample(0i16).unwrap());
        out.finalize().unwrap();
        let p = Player::open(&path).unwrap();
        p.player.SetIsMuted(true).unwrap();
        p
    }

    /// The speed Windows is told to play at.
    fn rate(p: &Player) -> f64 {
        p.session().unwrap().PlaybackRate().unwrap()
    }

    #[test]
    fn it_starts_still_at_the_beginning() {
        let home = tempfile::tempdir().unwrap();
        let p = silent(home.path());
        assert_eq!((p.is_playing(), p.position(), p.speed()), (false, 0.0, 1.0));
        assert!(p.player.IsMuted().unwrap());
    }

    #[test]
    fn the_speed_chosen_waits_until_it_plays() {
        let home = tempfile::tempdir().unwrap();
        let mut p = silent(home.path());
        p.set_speed(1.5);
        p.hurry(3.0); // nor does hurrying start it
        assert_eq!((p.speed(), rate(&p)), (1.5, 1.0));
        p.play();
        assert_eq!((p.is_playing(), rate(&p)), (true, 1.5));
        p.hurry(2.0);
        assert_eq!((p.speed(), rate(&p)), (1.5, 3.0)); // what was chosen is kept
        p.hurry(1.0);
        assert_eq!(rate(&p), 1.5);
        p.pause();
        p.hurry(2.0); // paused, it stays as it was
        assert_eq!((p.is_playing(), rate(&p)), (false, 1.5));
    }

    #[test]
    fn what_cant_be_named_isnt_opened() {
        assert!(Player::open(Path::new("relative.wav")).is_none());
    }
}
