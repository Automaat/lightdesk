use super::{Cut, Error, Value};
use std::{
    io::{Read, Seek},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn digest(value: &Value) -> Result<String, Error> {
    value
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_owned)
        .ok_or(Error::Studio)
}

pub(super) struct Projection {
    pub id: String,
    pub frames: i32,
    pub audio: bool,
    pub captions: bool,
    pub edit: Value,
    pub hook: &'static str,
    pub media: Value,
    pub design: Option<Value>,
}

impl Projection {
    fn parse(
        mut data: Value,
        project: i64,
        version: i64,
        source: &str,
        cut: bool,
        expect: Option<&str>,
    ) -> Result<Self, Error> {
        if data["version"] != 2 || data["fps"] != 30 || data["edit"]["version"] != 1 {
            return Err(Error::Studio);
        }
        let studio = &data["studio"];
        let id = digest(&data["id"])?;
        if ((!cut || !studio.is_null())
            && (studio["project"] != project
                || studio["version"] != version
                || studio["source"] != source))
            || expect.is_some_and(|s| s != id)
        {
            return Err(Error::CutChanged);
        }
        let frames = data["schedule"]["frames"]
            .as_i64()
            .filter(|n| (1..=18000).contains(n))
            .ok_or(Error::Studio)? as i32;
        let edit = data["edit"].take();
        let media = data["inputs"]["media"].take();
        let first = edit["shots"][0]["asset"].as_i64().ok_or(Error::Studio)?;
        let hook = match media[first.to_string()]["kind"].as_str() {
            Some("photo") => "photo",
            Some("video") => "video",
            _ => return Err(Error::Studio),
        };
        let design = data["overlays"]
            .as_array()
            .ok_or(Error::Studio)?
            .iter()
            .find(|layer| layer["kind"] == "remotion")
            .map(|layer| layer["design"].clone());
        let audio = edit["audio"].as_array().is_some_and(|a| !a.is_empty())
            || !edit["sound"].is_null()
            || !data["inputs"]["music"].is_null();
        let captions = data["captions"].as_array().is_some_and(|a| !a.is_empty())
            || edit["shots"]
                .as_array()
                .ok_or(Error::Studio)?
                .iter()
                .any(|s| s["subtitle"].as_str().is_some_and(|text| !text.is_empty()));
        Ok(Self {
            id,
            frames,
            audio,
            captions,
            edit,
            hook,
            media,
            design,
        })
    }
}

impl Cut<'_> {
    pub async fn projection(
        &self,
        expect: Option<&str>,
        job: Option<&str>,
    ) -> Result<Projection, Error> {
        let project = self.selection.project;
        let version = self.timeline.snapshot().ok_or(Error::CutChanged)?;
        let mut cmd = Command::new(&self.studio.cinebase);
        cmd.arg("--db")
            .arg(&self.cfg.catalog)
            .arg("edit-plan")
            .arg(&self.studio.cache);
        if let Some(slug) = job {
            cmd.arg("--cut")
                .arg(self.studio.cache.join("edits").join(slug));
        } else {
            cmd.arg("--project")
                .arg(project.to_string())
                .arg("--version")
                .arg(version.to_string());
        }
        if let Some(expected) = expect {
            cmd.arg("--expect").arg(expected);
        }
        let data = tokio::task::spawn_blocking(move || read_plan(cmd))
            .await
            .map_err(|_| Error::Studio)?
            .map_err(|_| {
                if expect.is_some() {
                    Error::CutChanged
                } else {
                    Error::Studio
                }
            })?;
        if data["inputs"]["namespace"] != self.cfg.library
            || !data["inputs"]["media"].as_object().is_some_and(|m| {
                m.keys()
                    .all(|id| id.parse().is_ok_and(|n| self.selection.assets.contains(&n)))
            })
        {
            return Err(Error::CutChanged);
        }
        Projection::parse(
            data,
            project,
            version,
            &self.timeline.source,
            job.is_some(),
            expect,
        )
    }
}

fn read_plan(mut cmd: Command) -> anyhow::Result<Value> {
    let mut file = tempfile::tempfile()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(file.try_clone()?)
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            anyhow::ensure!(status.success(), "edit-plan failed");
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("edit-plan timeout");
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    file.rewind()?;
    Ok(serde_json::from_reader(file.take(16 * 1024 * 1024))?)
}
