//! Audio from audio and video files, through Symphonia: MP3, AAC and MP4/M4A, FLAC, WAV, Ogg Vorbis, MKV/WebM.
use crate::Resampler;
use anyhow::{Context, Result, bail};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Decodes a file's first audio track to 16 kHz mono. `progress` gets the seconds decoded and the total, and stops
/// the decoding by returning false.
pub fn decode(path: &Path, mut progress: impl FnMut(f64, f64) -> bool) -> Result<Vec<f32>> {
    let file = std::fs::File::open(path).context("can't open the file")?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .context("can't open the file: its format isn't one that can be read")?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .context("the file has no audio that can be read")?;
    let (id, rate) = (track.id, track.codec_params.sample_rate.unwrap_or(48_000));
    let total = track.codec_params.n_frames.map_or(0.0, |n| n as f64 / f64::from(rate));
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .context("can't decode the file's audio")?;
    let mut resampler = Resampler::new(f64::from(rate));
    let mut out: Vec<f32> = Vec::with_capacity((total * super::SAMPLE_RATE as f64) as usize);
    let mut read = 0usize;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => bail!("decoding failed: {e}"),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // a damaged piece is left out, as players do
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => bail!("decoding failed: {e}"),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        let mono: Vec<f32> =
            samples.samples().chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
        read += mono.len();
        out.extend(resampler.push(&mono));
        if !progress(out.len() as f64 / super::SAMPLE_RATE as f64, total) {
            bail!("cancelled");
        }
    }
    // the resampler holds back the last few samples, which some silence lets out
    out.extend(resampler.push(&vec![0.0; rate as usize / 10]));
    out.truncate((read as f64 * super::SAMPLE_RATE as f64 / f64::from(rate)).round() as usize);
    // the last word is all of it
    progress(out.len() as f64 / super::SAMPLE_RATE as f64, total);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(path: &Path, rate: u32, channels: u16, seconds: f32) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut out = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(rate as f32 * seconds) as usize {
            let s = 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
            (0..channels).for_each(|_| out.write_sample((s * 32767.0) as i16).unwrap());
        }
        out.finalize().unwrap();
    }

    #[test]
    fn any_rate_and_channels_become_what_the_models_hear() {
        let home = tempfile::tempdir().unwrap();
        for (rate, channels) in [(16_000, 1), (48_000, 2), (44_100, 1)] {
            let path = home.path().join(format!("año {rate}.wav"));
            wav(&path, rate, channels, 2.0);
            let mut told = (0.0, 0.0);
            let audio = decode(&path, |done, total| {
                told = (done, total);
                true
            })
            .unwrap();
            let seconds = audio.len() as f64 / crate::SAMPLE_RATE as f64;
            assert!((seconds - 2.0).abs() < 0.02, "{rate}: {seconds}");
            assert!((told.0 - seconds).abs() < 1e-6 && (told.1 - 2.0).abs() < 0.01, "{told:?}");
            // the same tone: it crosses zero twice in each cycle
            let middle = &audio[8000..24_000];
            let crossings = middle.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
            assert!((crossings as i64 - 880).abs() <= 4, "{rate}: {crossings}");
            let loudest = middle.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            // the channels are averaged: the same in both is as loud as one
            assert!((loudest - 0.5).abs() < 0.02, "{rate}: {loudest}");
        }
    }

    #[test]
    fn what_has_no_sound_says_so() {
        let home = tempfile::tempdir().unwrap();
        let text = home.path().join("nota.m4a");
        std::fs::write(&text, "esto no es un audio").unwrap();
        assert!(decode(&text, |_, _| true).is_err());
        assert!(decode(&home.path().join("no-está.wav"), |_, _| true).is_err());
    }

    #[test]
    fn it_can_be_given_up() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("largo.wav");
        wav(&path, 16_000, 1, 60.0);
        let mut asked = 0;
        let e = decode(&path, |_, _| {
            asked += 1;
            false
        });
        assert_eq!((e.unwrap_err().to_string().as_str(), asked), ("cancelled", 1));
    }
}
