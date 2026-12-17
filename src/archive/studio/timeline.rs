use super::{Clip, Cut, Error, Studio, Transaction, Value, contract::digest, json, progress};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Open,
    Save {
        binding: String,
        audio: Audio,
        caption: Option<String>,
    },
    Template {
        binding: String,
        design: Design,
    },
    Render {
        binding: String,
    },
    Accept {
        binding: String,
        id: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Audio {
    Keep,
    Original,
    Silent,
}

#[derive(Deserialize)]
pub(super) enum Design {
    None,
    LocationIntro,
    PhotoReveal,
    ExposureSettings,
}

pub(super) struct Timeline {
    pub version: i64,
    pub source: String,
    pub draft: Value,
}

impl Timeline {
    pub async fn read(studio: &Studio, project: i64, library: &str) -> Result<Self, Error> {
        let data = studio
            .request(&format!("/api/projects/{project}/timeline"), None)
            .await?;
        Self::parse(data, library)
    }

    fn parse(mut data: Value, library: &str) -> Result<Self, Error> {
        let version = data["version"]
            .as_i64()
            .filter(|v| *v > 0)
            .ok_or(Error::Studio)?;
        let source = digest(&data["source"])?;
        let draft = data["draft"].take();
        let snapshot = draft["version"].as_i64().ok_or(Error::Studio)?;
        if data["stale"] != false
            || data["namespace"] != library
            || !(0..=version).contains(&snapshot)
            || (snapshot != 0 && draft["source"] != source)
        {
            return Err(Error::CutChanged);
        }
        Ok(Self {
            version,
            source,
            draft,
        })
    }

    pub fn snapshot(&self) -> Option<i64> {
        self.draft["version"]
            .as_i64()
            .filter(|v| *v > 0 && self.draft["plan"]["version"] == 1)
    }

    pub fn binding(&self) -> String {
        crate::archive::renders::hash(&serde_json::to_vec(&self.revision()).unwrap())
    }

    fn revision(&self) -> Value {
        json!({"version":self.version,"source":self.source})
    }

    pub fn template(&self) -> &'static str {
        match self.draft["remotion"]["design"]["composition"].as_str() {
            Some("LocationIntro") => "LocationIntro",
            Some("PhotoReveal") => "PhotoReveal",
            Some("ExposureSettings") => "ExposureSettings",
            Some("ContactSheet") => "ContactSheet",
            Some("BehindTheShot") => "BehindTheShot",
            Some("TravelRoute") => "TravelRoute",
            _ if !self.draft["remotion"].is_null() || !self.draft["opening"].is_null() => "Studio",
            _ => "None",
        }
    }

    pub(super) fn plan(
        &self,
        clips: &[Clip],
        audio: Audio,
        caption: Option<String>,
    ) -> Result<Value, Error> {
        let mut plan = self.draft["plan"].clone();
        if plan.is_null() {
            if clips.iter().any(|c| c.frames < 1) {
                return Err(Error::CutInput);
            }
            let shots = clips
                .iter()
                .map(|c| json!({"asset":c.id,"start_ms":0,"frames":c.frames}))
                .collect::<Vec<_>>();
            plan = json!({"version":1,"name":"Lightdesk","shots":shots,"audio":[]});
        }
        if plan["version"] != 1 {
            return Err(Error::CutInput);
        }
        let shots = plan["shots"]
            .as_array_mut()
            .filter(|s| !s.is_empty())
            .ok_or(Error::CutInput)?;
        if let Some(text) = caption {
            if text.len() > 120 || text.contains(char::is_control) {
                return Err(Error::CutInput);
            }
            shots[0]["subtitle"] = json!(text);
        }
        if !matches!(audio, Audio::Keep) {
            let mut tracks = vec![];
            if matches!(audio, Audio::Original) {
                let mut at = 0;
                for shot in shots {
                    if shot["speed"]
                        .as_array()
                        .is_some_and(|spans| !spans.is_empty())
                    {
                        return Err(Error::CutInput);
                    }
                    let frames = shot["frames"]
                        .as_u64()
                        .filter(|n| *n <= 18000)
                        .ok_or(Error::CutInput)?;
                    let clip = clips
                        .iter()
                        .find(|c| shot["asset"] == c.id)
                        .ok_or(Error::CutChanged)?;
                    if clip.video {
                        tracks.push(json!({"asset":clip.id,"start_ms":shot["start_ms"],"at_frame":at,"frames":frames}));
                    }
                    at += frames;
                }
                if tracks.is_empty() {
                    return Err(Error::CutInput);
                }
            }
            plan["audio"] = json!(tracks);
        }
        Ok(plan)
    }
}

impl Cut<'_> {
    async fn save(&mut self, change: Value) -> Result<(), Error> {
        let project = self.selection.project;
        let mut body = self.timeline.revision();
        body["change"] = change;
        let result = self
            .studio
            .request(&format!("/api/projects/{project}/timeline"), Some(body))
            .await?;
        let current = Timeline::read(self.studio, project, &self.cfg.library).await?;
        if result["version"] != current.version
            || current.draft["version"] != current.version
            || current.source != self.timeline.source
            || current.version <= self.timeline.version
        {
            return Err(Error::CutChanged);
        }
        self.timeline = current;
        Ok(())
    }

    pub async fn apply(
        &mut self,
        tx: &Transaction<'_>,
        action: Action,
        clips: &[Clip],
    ) -> Result<(), Error> {
        let binding = match &action {
            Action::Open => return Ok(()),
            Action::Save { binding, .. }
            | Action::Template { binding, .. }
            | Action::Render { binding }
            | Action::Accept { binding, .. } => binding,
        };
        if *binding != self.timeline.binding() {
            return Err(Error::CutChanged);
        }
        match action {
            Action::Open => unreachable!(),
            Action::Save { audio, caption, .. } => {
                let plan = self.timeline.plan(clips, audio, caption)?;
                if plan != self.timeline.draft["plan"] {
                    self.save(json!({"plan":plan})).await?
                }
            }
            Action::Template { design, .. } => {
                let choice = self.opening(design).await?;
                if self.timeline.draft["remotion"] != choice {
                    self.save(json!({"remotion":choice})).await?
                }
            }
            Action::Render { .. } => self.render(tx).await?,
            Action::Accept { id, .. } => self.accept(tx, &id).await?,
        }
        Ok(())
    }

    async fn opening(&self, design: Design) -> Result<Value, Error> {
        let project = self.selection.project;
        let choice = match design {
            Design::None => return Ok(Value::Null),
            Design::LocationIntro => {
                json!({"composition":"LocationIntro","location":"W podróży","serif":true})
            }
            Design::PhotoReveal => json!({"composition":"PhotoReveal","shot":0}),
            Design::ExposureSettings => json!({"composition":"ExposureSettings","shot":0}),
        };
        let mut design = choice;
        let projection = self.projection(None, None).await?;
        design["start"] = json!(0);
        design["end"] = json!(projection.frames.min(45));
        design["color"] = json!("amber");
        let body = json!({"revision":self.timeline.revision(),"design":design});
        let reply = self
            .studio
            .request(&format!("/api/v1/projects/{project}/openings"), Some(body))
            .await?;
        if reply["version"] != 1
            || reply["fps"] != 30
            || reply["frames"] != projection.frames
            || reply["renderer"] != true
        {
            return Err(Error::Studio);
        }
        Ok(json!({"design":design,"fingerprint":digest(&reply["fingerprint"])?}))
    }

    async fn render(&self, tx: &Transaction<'_>) -> Result<(), Error> {
        let p = self.selection;
        let plan = self.projection(None, None).await?;
        let version = self.timeline.snapshot().ok_or(Error::CutChanged)?;
        if let Some(row) = tx.query_opt("SELECT job FROM reel_cuts WHERE draft=$1 AND library=$2 AND project=$3 AND plan_id=$4",
            &[&self.id,&self.cfg.library,&p.project,&plan.id]).await? {
            let runs=self.studio.request("/api/direction/runs",None).await?;
            let cuts=self.studio.request("/api/cuts",None).await?;
            if matches!(progress(&runs,&cuts,row.get(0))?, "rendering"|"ready") { return Ok(()) }
        }
        let fresh = Timeline::read(self.studio, p.project, &self.cfg.library).await?;
        if fresh.binding() != self.timeline.binding() || fresh.snapshot() != Some(version) {
            return Err(Error::CutChanged);
        }
        let job = self
            .studio
            .request(
                &format!("/api/projects/{}/timeline/render", p.project),
                Some(fresh.revision()),
            )
            .await?;
        let slug = job["id"].as_str().ok_or(Error::Studio)?;
        super::validate_job(slug)?;
        if !matches!(job["status"].as_str(), Some("rendering" | "ready")) {
            return Err(Error::Studio);
        }
        let typography = plan
            .design
            .as_ref()
            .and_then(|d| d["serif"].as_bool())
            .map(|serif| if serif { "serif" } else { "sans" });
        tx.execute("INSERT INTO reel_cuts(draft,draft_revision,library,trip,project,source,studio_revision,plan_id,job,template,audio,captions,frames,hook,typography)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
            ON CONFLICT (draft,library,project,plan_id) DO UPDATE SET job=excluded.job WHERE reel_cuts.accepted_at IS NULL",
            &[&self.id,&self.revision,&self.cfg.library,&p.trip,&p.project,&fresh.source,&version,&plan.id,&slug,
              &fresh.template(),&plan.audio,&plan.captions,&plan.frames,&plan.hook,&typography]).await?;
        Ok(())
    }

    async fn accept(&self, tx: &Transaction<'_>, id: &str) -> Result<(), Error> {
        let p = self.selection;
        let version = self.timeline.snapshot().ok_or(Error::CutChanged)?;
        let row = tx
            .query_opt(
                "SELECT job FROM reel_cuts WHERE draft=$1 AND library=$2 AND trip=$3 AND project=$4
            AND source=$5 AND studio_revision=$6 AND plan_id=$7",
                &[
                    &self.id,
                    &self.cfg.library,
                    &p.trip,
                    &p.project,
                    &self.timeline.source,
                    &version,
                    &id,
                ],
            )
            .await?
            .ok_or(Error::CutChanged)?;
        let job: &str = row.get(0);
        let runs = self.studio.request("/api/direction/runs", None).await?;
        let cuts = self.studio.request("/api/cuts", None).await?;
        if progress(&runs, &cuts, job)? != "ready" {
            return Err(Error::CutChanged);
        }
        let plan = self.projection(Some(id), None).await?;
        let rendered = self.projection(None, Some(job)).await?;
        if plan.frames != rendered.frames
            || plan.edit != rendered.edit
            || plan.media != rendered.media
            || plan.design != rendered.design
            || Timeline::read(self.studio, p.project, &self.cfg.library)
                .await?
                .binding()
                != self.timeline.binding()
        {
            return Err(Error::CutChanged);
        }
        tx.execute("UPDATE reel_cuts SET accepted_at=NULL WHERE draft=$1 AND accepted_at IS NOT NULL AND plan_id<>$2",&[&self.id,&id]).await?;
        tx.execute("UPDATE reel_cuts SET accepted_at=coalesce(accepted_at,now()),draft_revision=$1,rendered_id=$2
            WHERE draft=$3 AND library=$4 AND project=$5 AND plan_id=$6",
            &[&self.revision,&rendered.id,&self.id,&self.cfg.library,&p.project,&id]).await?;
        Ok(())
    }
}
