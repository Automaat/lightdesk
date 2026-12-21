use super::{Files, Job, Kind, Source};
use crate::archive::Config;
use anyhow::{Context, Result, ensure};
use cinebase_catalog::{Catalog, Moment, inventory};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Engine {
    pub(super) cinebase: PathBuf,
    pub(super) cache: PathBuf,
    pub(in crate::archive) tools: PathBuf,
}

impl Engine {
    pub(crate) fn load() -> Result<Option<Self>> {
        let Some(dir) = crate::config_dir() else {
            return Ok(None);
        };
        let path = dir.join("renderer.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        let engine: Self = serde_json::from_str(&crate::oauth::private_file(&path)?)
            .context("invalid renderer.json")?;
        ensure!(
            engine.cache.is_absolute()
                && engine.cinebase.is_absolute()
                && engine.tools.is_absolute(),
            "absolute renderer paths required"
        );
        Ok(Some(engine))
    }

    pub(super) fn run(&self, dir: &Path, cmd: Command) -> Result<()> {
        self.run_with_output(dir, cmd, Stdio::null())
    }

    pub(super) fn run_with_output(
        &self,
        dir: &Path,
        mut cmd: Command,
        output: Stdio,
    ) -> Result<()> {
        let path = std::env::join_paths([
            self.tools.as_path(),
            Path::new("/usr/bin"),
            Path::new("/bin"),
        ])?;
        let mut child = cmd
            .env_clear()
            .env("PATH", path)
            .env("TMPDIR", dir)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "renderer exited with {status}");
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(300) {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("renderer timeout");
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn image(&self, dir: &Path, src: &Path, focus: f64, height: u32) -> Result<Vec<u8>> {
        let dest = dir.join("frame.jpg");
        let filter = format!(
            "scale=1080:{height}:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:{height}:'clip(iw*{focus}-ow/2,0,iw-ow)':(ih-oh)/2,setsar=1"
        );
        let mut ff = Command::new(self.tools.join("ffmpeg"));
        ff.args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(src)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &filter,
            "-map_metadata",
            "-1",
            "-q:v",
            "2",
        ])
        .arg(&dest);
        self.run(dir, ff)?;
        let bytes = bounded(&dest, 8 * MIB)?;
        fs::remove_file(dest)?;
        ensure!(
            bytes.starts_with(&[255, 216]) && bytes.ends_with(&[255, 217]),
            "invalid JPEG"
        );
        Ok(bytes)
    }

    pub(super) fn render(&self, cfg: &Config, job: &Job, music: Option<&[u8]>) -> Result<Files> {
        ensure!(
            self.cache.canonicalize()? == self.cache && self.cache.is_dir(),
            "unexpected cache"
        );
        let stage = tempfile::Builder::new()
            .prefix("lightdesk-job-")
            .tempdir()?;
        let dir = stage.path().canonicalize()?;
        let spec = &job.request;
        let catalog = dir.join("job.sqlite");
        let mut db = Catalog::open(&catalog)?;
        let mut shots = vec![];
        let mut paths = vec![];
        let focus = f64::from(spec.focus) / 100.;
        let mut budget = 2048 * MIB;
        let mut media = read_sources(cfg, &job.sources)?;
        for (i, source) in job.sources.iter().enumerate() {
            let id = i as i64 + 1;
            let video = source.kind == "video";
            let ext = if video { "mp4" } else { "jpg" };
            let dst = dir.join(format!("{id}.{ext}"));
            let original = self.cache.join(format!("{}.{ext}", source.asset));
            if source.kind == "lightroom" {
                let catalog = Catalog::read_view(&cfg.catalog)?;
                ensure!(
                    catalog.export_digest(source.asset)?.as_deref() == Some(&source.revision),
                    "export changed"
                );
                let bytes = catalog
                    .studio_image(source.asset)?
                    .context("missing export")?;
                ensure!(
                    bytes.starts_with(&[255, 216]) && bytes.len() <= 32 * 1024 * 1024,
                    "invalid preview"
                );
                fs::write(&dst, bytes)?;
            } else {
                let meta = original.symlink_metadata()?;
                ensure!(
                    meta.is_file() && meta.len() > 0 && meta.len() <= budget,
                    "missing cached input"
                );
                let mut file = fs::File::create_new(&dst)?;
                let n = std::io::copy(
                    &mut fs::File::open(&original)?.take(meta.len() + 1),
                    &mut file,
                )?;
                ensure!(
                    n == meta.len() && meta.modified()? == original.metadata()?.modified()?,
                    "cache changed"
                );
                budget -= n;
            }
            // The CLI may migrate its database. Give it only the selected inputs and a fresh index.
            let entry = format!("{}\0{id}.{ext}\0", dst.metadata()?.len());
            db.import(&format!("shot{id}"), &inventory(entry.as_bytes())?)?;
            let src = media.remove(&source.asset).context("source missing")?;
            let duration = src.duration.max(1);
            let frames = if video {
                (duration.min(5000) * 30 / 1000).min(120)
            } else {
                90
            };
            ensure!(frames >= 3, "clip too short");
            db.replace_moments(
                id,
                "lightdesk",
                &[Moment {
                    start_ms: 0,
                    end_ms: duration,
                    transcript: String::new(),
                    labels: String::new(),
                    preview: src.preview,
                    embedding: vec![1.0],
                }],
            )?;
            shots.push(
                json!({"asset":id,"start_ms":0,"frames":frames,"focus_x":focus,"zoom_to":1.0}),
            );
            paths.push(dst);
        }
        drop(db);
        let plan = dir.join("plan.json");
        fs::write(
            &plan,
            serde_json::to_vec(&json!({"version":1,"name":"Lightdesk","shots":shots,"audio":[]}))?,
        )?;
        let out = dir.join("bundle");
        let mut command = Command::new(&self.cinebase);
        command
            .arg("--db")
            .arg(catalog)
            .arg("render")
            .arg(plan)
            .arg(&dir)
            .arg(&out)
            .arg("--hd");
        self.run(&dir, command)?;
        let mut files = self.videos(&dir, &out.join("vertical.mp4"), spec.audio.as_ref(), music)?;
        let album = matches!(spec.kind, Kind::Still | Kind::Carousel);
        let cover = &paths[spec.cover.unwrap_or(if spec.kind == Kind::Makingof {
            paths.len() - 1
        } else {
            0
        })];
        for (i, path) in paths.iter().enumerate() {
            if !album && i > 0 {
                break;
            }
            let src = if album { path } else { cover };
            let n = i + 1;
            for (name, height) in [("portrait", 1350), ("square", 1080)] {
                files.insert(
                    format!("{name}-{n}.jpg"),
                    self.image(&dir, src, focus, height)?,
                );
            }
        }
        if !album {
            files.insert("cover.jpg".into(), self.image(&dir, cover, focus, 1920)?);
        }
        ensure!(
            files.values().map(Vec::len).sum::<usize>() <= 128 * 1024 * 1024,
            "bundle too large"
        );
        read_sources(cfg, &job.sources)?;
        Ok(files)
    }
}

pub(super) fn bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file() && meta.len() <= limit, "invalid artifact");
    Ok(fs::read(path)?)
}

fn read_sources(
    cfg: &Config,
    sources: &[Source],
) -> Result<BTreeMap<i64, super::super::source::Asset>> {
    let mut result = BTreeMap::new();
    for trip in sources
        .iter()
        .map(|s| s.trip)
        .collect::<std::collections::BTreeSet<_>>()
    {
        let mut items = cfg.read(trip)?;
        for s in sources.iter().filter(|s| s.trip == trip) {
            let item = items.remove(&s.asset).context("missing asset")?;
            ensure!(
                item.revision == s.revision && item.kind == s.kind,
                "stale revision"
            );
            result.insert(s.asset, item);
        }
    }
    Ok(result)
}
