use super::{Engine, Error, Files, hash};
#[cfg(test)]
mod tests;
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, process::Command};

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Choice {
    Silent {},
    Music {
        licensed_sha256: String,
        #[serde(skip_serializing)]
        mp3: Option<String>,
    },
}

pub(super) fn take_music(choice: &mut Option<Choice>) -> Result<Option<Vec<u8>>, Error> {
    let Some(Choice::Music {
        licensed_sha256,
        mp3,
    }) = choice
    else {
        return Ok(None);
    };
    let bytes = STANDARD
        .decode(mp3.take().ok_or(Error::Plan)?)
        .map_err(|_| Error::Plan)?;
    if bytes.is_empty() || bytes.len() > 2_800_000 || hash(&bytes) != *licensed_sha256 {
        return Err(Error::Plan);
    }
    Ok(Some(bytes))
}

impl Engine {
    fn ffmpeg(&self) -> Command {
        let mut cmd = Command::new(self.tools.join("ffmpeg"));
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "file",
        ]);
        cmd
    }

    fn duration(&self, dir: &Path, path: &Path, music: bool) -> Result<f64> {
        let report = dir.join("streams.json");
        let mut cmd = Command::new(self.tools.join("ffprobe"));
        cmd.args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_entries",
            "stream=codec_type,codec_name,duration,start_time",
            "-of",
            "json",
        ])
        .arg(path);
        self.run_with_output(dir, cmd, fs::File::create_new(&report)?.into())?;
        let data: serde_json::Value = serde_json::from_slice(&fs::read(&report)?)?;
        fs::remove_file(report)?;
        let streams = data["streams"].as_array().context("missing streams")?;
        ensure!(
            streams.len() == 1 + usize::from(music) && streams[0]["codec_type"] == "video",
            "unexpected streams"
        );
        let duration = streams[0]["duration"]
            .as_str()
            .context("missing duration")?
            .parse::<f64>()?;
        ensure!((0.05..=60.).contains(&duration), "invalid duration");
        if music {
            ensure!(
                streams[1]["codec_name"] == "aac" && streams[1]["codec_type"] == "audio",
                "missing AAC"
            );
            let seconds = |n: usize, key: &str| -> Result<f64> {
                Ok(streams[n][key]
                    .as_str()
                    .context("missing timing")?
                    .parse()?)
            };
            ensure!(
                (seconds(1, "start_time")? + seconds(1, "duration")?
                    - seconds(0, "start_time")?
                    - duration)
                    .abs()
                    < 0.06
                    && (seconds(1, "start_time")? - seconds(0, "start_time")?).abs() < 0.10,
                "audio out of sync {streams:?}"
            );
        }
        Ok(duration)
    }

    fn verify_final(&self, dir: &Path, path: &Path, reference: Option<&[u8]>) -> Result<()> {
        self.duration(dir, path, reference.is_some())?;
        let Some(expected) = reference else {
            return Ok(());
        };
        // Compare the actual muxed packets with the licensed encode, then check decoded sound.
        let extracted = dir.join("extracted.aac");
        let samples = dir.join("samples.pcm");
        let mut cmd = self.ffmpeg();
        cmd.arg("-i")
            .arg(path)
            .args(["-map", "0:a:0", "-c:a", "copy", "-f", "adts"])
            .arg(&extracted)
            .args(["-map", "0:a:0", "-ac", "2", "-ar", "12000", "-f", "s16le"])
            .arg(&samples);
        self.run(dir, cmd)?;
        ensure!(fs::read(&extracted)? == expected, "soundtrack mismatch");
        let pcm = fs::read(&samples)?;
        ensure!(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .any(|s| i16::from_le_bytes(*s).unsigned_abs() > 32),
            "inaudible track"
        );
        Ok(())
    }

    pub(super) fn videos(
        &self,
        dir: &Path,
        video: &Path,
        choice: Option<&Choice>,
        music: Option<&[u8]>,
    ) -> Result<Files> {
        let mut files = Files::new();
        let preview = dir.join("preview.mp4");
        let mut cmd = self.ffmpeg();
        cmd.arg("-i")
            .arg(video)
            .args([
                "-map",
                "0:v:0",
                "-c:v",
                "copy",
                "-an",
                "-map_metadata",
                "-1",
                "-movflags",
                "+faststart",
                "-use_editlist",
                "0",
            ])
            .arg(&preview);
        self.run(dir, cmd)?;
        let duration = self.duration(dir, &preview, false)?;
        files.insert(
            "preview.mp4".into(),
            super::engine::bounded(&preview, 96 * 1024 * 1024)?,
        );
        let Some(choice) = choice else {
            return Ok(files);
        };
        let track = dir.join("licensed.aac");
        let reference = match (choice, music) {
            (Choice::Silent {}, None) => None,
            (
                Choice::Music {
                    licensed_sha256, ..
                },
                Some(bytes),
            ) if &hash(bytes) == licensed_sha256 => {
                let source = dir.join("source.mp3");
                fs::write(&source, bytes)?;
                let mut cmd = self.ffmpeg();
                cmd.args(["-f", "mp3", "-i"])
                    .arg(&source)
                    .args([
                        "-map",
                        "0:a:0",
                        "-t",
                        &duration.to_string(),
                        "-ar",
                        "48000",
                        "-ac",
                        "2",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "128k",
                        "-f",
                        "adts",
                    ])
                    .arg(&track);
                self.run(dir, cmd)?;
                Some(fs::read(&track)?)
            }
            _ => anyhow::bail!("missing licensed track"),
        };
        let delivery = dir.join("final.mp4");
        let mut cmd = self.ffmpeg();
        cmd.arg("-i").arg(&preview);
        if reference.is_some() {
            cmd.args(["-f", "aac", "-i"]).arg(track).args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-bsf:a",
                "aac_adtstoasc",
            ]);
        } else {
            cmd.args(["-map", "0:v:0", "-an"]);
        }
        cmd.args([
            "-c",
            "copy",
            "-map_metadata",
            "-1",
            "-movflags",
            "+faststart",
            "-use_editlist",
            "0",
        ])
        .arg(&delivery);
        self.run(dir, cmd)?;
        self.verify_final(dir, &delivery, reference.as_deref())?;
        files.insert(
            "final.mp4".into(),
            super::engine::bounded(&delivery, 96 * 1024 * 1024)?,
        );
        Ok(files)
    }
}
