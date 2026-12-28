use crate::effects::MediaEffects;
use crate::graphics::{GraphicPlan, GraphicSpec, title_valid};
use crate::keyframes::{self, Keyframe, Property};
use crate::presentation::ScenePresentation;
use crate::transitions::SceneTransition;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: String,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::sources::Provenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceover: Option<crate::voiceover::Provenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efhub_capture: Option<crate::efhub_capture::Provenance>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Clip {
    pub id: String,
    pub track: String,
    pub start: f64,
    pub duration: f64,
    #[serde(default)]
    pub text: String,
    /// Optional exact factual narration script for a Scene. Old clips omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration: Option<String>,
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub motion: String,
    #[serde(default)]
    pub effects: MediaEffects,
    #[serde(default)]
    pub transition: SceneTransition,
    #[serde(default, skip_serializing_if = "ScenePresentation::is_legacy")]
    pub presentation: ScenePresentation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphic: Option<GraphicSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<crate::diagram::DiagramSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<crate::typography::Typography>,
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default)]
    pub source_in: f64,
    #[serde(default = "one")]
    pub volume: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default = "one")]
    pub opacity: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub motion_offset: f64,
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
}
fn default_layout() -> String {
    "editorial".into()
}
fn one() -> f64 {
    1.0
}
impl Clip {
    pub fn base(&self, p: Property) -> f64 {
        match p {
            Property::X => self.x,
            Property::Y => self.y,
            Property::Scale => self.scale,
            Property::Rotation => self.rotation,
            Property::Opacity => self.opacity,
            Property::CropFocusX => self.effects.crop_focus_x.unwrap_or(0.5),
            Property::CropFocusY => self.effects.crop_focus_y.unwrap_or(0.5),
            Property::CropZoom => self.effects.crop_zoom.unwrap_or(1.),
        }
    }
    pub fn visible_track(&self) -> bool {
        ["Scenes", "Media", "Graphics", "Captions"].contains(&self.track.as_str())
    }
    // Split in a clip-relative integer frame, preserving both cubic subsegments.
    fn split_at(&self, frame: u32, fps: u32) -> Result<(Self, Self), String> {
        let offset = frame as f64 / fps as f64;
        if frame == 0 || self.duration - offset < 1. / fps as f64 - 0.0001 {
            return Err("Split requires at least one frame on each side".into());
        }
        let (lk, rk) = keyframes::split(&self.keyframes, |p| self.base(p), frame);
        let mut l = self.clone();
        let mut r = self.clone();
        l.duration = offset;
        // A measured anchor is bound to one exact unsplit original interval.
        l.effects.context_detail = None;
        r.effects.context_detail = None;
        l.keyframes = lk;
        // On split/trim, keep outer fades and clamp them to the new clip.
        // Newly cut edges start without an artificial fade.
        l.fade_in = l.fade_in.min(l.duration);
        l.fade_out = 0.;
        r.id = Uuid::new_v4().simple().to_string();
        // A split must never duplicate the exact spoken script. Left retains it.
        r.narration = None;
        r.start += offset;
        r.duration -= offset;
        r.fade_in = 0.;
        r.transition = SceneTransition::default();
        r.fade_out = r.fade_out.min(r.duration);
        r.motion_offset += offset;
        r.keyframes = rk;
        if !r.asset_id.is_empty() {
            r.source_in += offset
        }
        Ok((l, r))
    }
    pub fn new(track: &str, start: f64, duration: f64, text: &str) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            track: track.into(),
            start,
            duration,
            text: text.into(),
            narration: None,
            asset_id: String::new(),
            style: "paper".into(),
            color: "#c2ef54".into(),
            motion: "rise".into(),
            effects: MediaEffects::default(),
            transition: SceneTransition::default(),
            presentation: ScenePresentation::Legacy,
            graphic: None,
            diagram: None,
            typography: None,
            layout: default_layout(),
            source_in: 0.,
            volume: 1.,
            fade_in: 0.,
            fade_out: 0.,
            x: 0.,
            y: 0.,
            scale: 1.,
            opacity: 1.,
            rotation: 0.,
            motion_offset: 0.,
            keyframes: vec![],
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub revision: u64,
    pub title: String,
    pub duration: f64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub brief: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sports_dataset: Option<crate::sports::SportsDataset>,
    #[serde(default,skip_serializing_if = "Option::is_none")]
    pub fact_research: Option<crate::topic_research::FactPack>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub data_story: Option<crate::data_story::DataStory>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub data_story_images: Vec<crate::data_story::DataStoryImage>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub research_comparison: Option<crate::research_comparison::ResearchComparison>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub reference_edit: Option<crate::reference_edit::ReferenceEditSnapshot>,
    #[serde(default,skip_serializing_if="crate::sports_build::BuildMode::is_base")]
    pub sports_build_mode:crate::sports_build::BuildMode,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sports_media: std::collections::BTreeMap<String, String>,
    pub assets: Vec<Asset>,
    pub clips: Vec<Clip>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            revision: 0,
            title: "Untitled Reel".into(),
            duration: 30.,
            fps: 30,
            width: 1080,
            height: 1920,
            brief: "".into(),
            sports_dataset: None,
            fact_research: None,
            data_story: None,
            data_story_images:vec![],
            research_comparison: None,
            reference_edit: None,
            sports_build_mode:Default::default(),
            sports_media: Default::default(),
            assets: vec![],
            clips: vec![],
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Add {
        clip: Clip,
    },
    Update {
        clip: Clip,
    },
    Remove {
        id: String,
    },
    Split {
        id: String,
        at: f64,
    },
    Trim {
        id: String,
        start: f64,
        end: f64,
    },
    Reset {
        title: String,
        duration: f64,
        brief: String,
    },
    ResetSports {
        title: String,
        duration: f64,
        brief: String,
        dataset: crate::sports::SportsDataset,
        #[serde(default)]
        mode:crate::sports_build::BuildMode,
        #[serde(default)]
        media: std::collections::BTreeMap<String, String>,
    },
    AddAsset {
        asset: Asset,
    },
}
impl Project {
    pub fn is_landscape(&self) -> bool { (self.width, self.height) == (1920, 1080) }

    pub fn export_dimensions(&self, quality: &str) -> Option<(u32, u32)> {
        let (w, h) = match quality {
            "720p" => (720, 1280),
            "1080p" => (1080, 1920),
            _ => return None,
        };
        Some(if self.is_landscape() { (h, w) } else { (w, h) })
    }

    /// Strictly scoped native effect. The renderer must still validate the
    /// *decoded* source aspect; project metadata alone is not such evidence.
    fn context_detail_valid(&self, c: &Clip) -> bool {
        let Some(detail) = &c.effects.context_detail else { return true };
        if detail.validate().is_err() || !c.effects.supports_context_detail()
            || (self.width,self.height)!=(1080,1920)
            || ![24,25,30].contains(&self.fps)
            || c.track!="Media" || c.asset_id.is_empty() || c.style!="media"
            || c.motion!="none" || c.motion_offset!=0. || c.x!=0. || c.y!=0.
            || c.scale!=1. || c.opacity!=1. || c.rotation!=0. || !c.keyframes.is_empty()
            || self.clips.iter().filter(|s|s.track=="Media").count()!=1 {
            return false;
        }
        let f=self.fps as f64;
        let on_grid=|n:f64| n.is_finite() && n>=0. && (n*f-(n*f).round()).abs()<1e-6;
        if !on_grid(c.duration) || !on_grid(c.start) || !on_grid(c.source_in)
            || !on_grid(self.duration) || c.start!=0. || (c.duration-self.duration).abs()>1e-6
            || detail.anchor_offset_frames<3*self.fps
            || detail.anchor_frames<(3*self.fps).div_ceil(2) || detail.anchor_frames>6*self.fps
            || detail.anchor_offset_frames.checked_add(detail.anchor_frames)!=Some((c.duration*f).round() as u32) {
            return false;
        }
        let mut scenes=self.clips.iter().filter(|s|s.track=="Scenes");
        let Some(scene)=scenes.next() else { return false };
        if scenes.next().is_some() || scene.presentation.is_legacy()
            || (scene.start-c.start).abs()>1e-6 || (scene.duration-c.duration).abs()>1e-6 {
            return false;
        }
        let Some(a)=self.assets.iter().find(|a|a.id==c.asset_id) else { return false };
        let Some(src)=a.source.as_ref() else { return false };
        let Some((kind,id))=src.source_id.split_once(':') else { return false };
        let canonical=!id.starts_with('0') && id.bytes().all(|b|b.is_ascii_digit())
            && id.parse::<u64>().ok().is_some_and(|n|n>0&&(kind!="commons-video"||n<=i64::MAX as u64));
        a.kind=="video" && a.efhub_capture.is_none() && a.voiceover.is_none()
            && canonical && matches!(kind,"pexels"|"commons-video")
            && crate::proxy::valid_id(&a.id)
            && (a.url==format!("/media/{}.mp4",a.id)&&kind=="pexels"
                ||a.url==format!("/media/{}.webm",a.id)&&kind=="commons-video")
            && a.duration.is_finite() && a.duration>0.
            && c.source_in+c.duration<=a.duration+1e-6
    }

    /// Public manual and MCP edits may remove an existing measured field,
    /// or pass it through unchanged; they cannot invent/rebind evidence.
    pub fn validate_context_detail_edit(&self, cmd:&Command)->Result<(),String>{
        let invented=match cmd {
            Command::Add{clip}=>clip.effects.context_detail.is_some(),
            Command::Update{clip}=>clip.effects.context_detail.is_some()
                && !self.clips.iter().any(|old|old.id==clip.id
                    && old.effects.context_detail==clip.effects.context_detail),
            _=>false,
        };
        if invented { Err("Measured context detail is native-generated only; disable it to edit manually".into()) }
        else { Ok(()) }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.duration.is_finite() || self.duration < 1. || self.duration > 120. {
            return Err("Duration must be between 1 and 120 seconds".into());
        }
        if ![24, 25, 30].contains(&self.fps) || (!self.is_landscape() && (self.width, self.height) != (1080, 1920)) {
            return Err("Unsupported project format".into());
        }
        if self.is_landscape() && (self.sports_dataset.is_some() || self.clips.iter().any(|c|
            (c.track == "Scenes" && c.presentation == ScenePresentation::Legacy)
            || c.diagram.is_some() || c.graphic.is_some()
        )) {
            return Err("Landscape supports Clean/Cinema footage and text, not legacy layouts or sports graphics".into());
        }
        if let Some(comparison)=&self.research_comparison {
            if self.is_landscape() || self.data_story.is_some() || self.fact_research.is_some() || self.reference_edit.is_some() || self.sports_dataset.is_some(){
                return Err("Research Comparison is a separate portrait workflow".into());
            }
            crate::research_comparison::validate(comparison)?;
        }
        if let Some(story)=&self.data_story {
            if self.is_landscape() || self.fact_research.is_some() || self.reference_edit.is_some() || self.sports_dataset.is_some(){
                return Err("Data Story is a separate portrait workflow".into());
            }
            crate::data_story::validate(story)?;
            crate::data_story::validate_images(story,&self.assets,&self.data_story_images,true)?;
        }else if !self.data_story_images.is_empty(){
            return Err("Data Story illustrations require their reviewed Data Story".into());
        }
        if let Some(style)=&self.reference_edit {
            crate::reference_edit::validate_snapshot(style)?;
            if self.fact_research.is_some()||self.sports_dataset.is_some(){
                return Err("Reference editing is a separate source workflow".into());
            }
            let original=|id:&str|self.assets.iter().any(|a|a.id==id&&a.kind=="video"&&a.source.is_none()&&a.efhub_capture.is_none());
            if !original(&style.reference_asset_id)||!original(&style.raw_asset_id)
                ||self.clips.iter().any(|c|c.asset_id==style.reference_asset_id){
                return Err("Reference media is analysis-only; only raw footage belongs in the reference edit".into());
            }
        }
        if let Some(pack)=&self.fact_research {
            if self.sports_dataset.is_some(){return Err("Fact research and sports dataset are separate modes".into());}
            crate::fact_explainer::validate_pack(pack)?;
        }
        if let Some(dataset) = &self.sports_dataset {
            dataset.validate_mode(self.sports_build_mode)?;
            crate::sports::validate_media_mode(dataset, &self.sports_media, &self.assets,self.sports_build_mode)?;
        } else if !self.sports_media.is_empty() || !self.sports_build_mode.is_base() {
            return Err("Sports media mapping requires its supplied dataset".into());
        }
        for asset in &self.assets {
            if let Some(capture) = &asset.efhub_capture {
                capture.validate_asset(asset)?;
            }
            if let Some(v) = &asset.voiceover {
                if asset.kind != "audio"
                    || asset.source.is_some()
                    || !v.synthetic
                    || !asset.duration.is_finite()
                    || !(8000..=48000).contains(&v.sample_rate)
                    || !matches!(v.channels, 1 | 2)
                    || !v.valid_processing()
                    || v.original_samples == 0
                    || v.original_samples > 60 * v.sample_rate as u64
                    || v.padded_samples < v.original_samples
                    || v.padded_samples > v.original_samples + v.sample_rate as u64 / 24 + 2
                    || (asset.duration - v.padded_samples as f64 / v.sample_rate as f64).abs()
                        > 1e-6
                {
                    return Err("Invalid synthetic voiceover provenance".into());
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for c in &self.clips {
            if !seen.insert(&c.id)
                || ![
                    "Scenes", "Media", "Graphics", "Captions", "Voice", "Music", "SFX",
                ]
                .contains(&c.track.as_str())
            {
                return Err("Duplicate ID or invalid track".into());
            }
            if !c.start.is_finite()
                || !c.duration.is_finite()
                || !c.source_in.is_finite()
                || !c.x.is_finite()
                || !c.y.is_finite()
                || !c.scale.is_finite()
                || !c.volume.is_finite()
                || c.start < 0.
                || c.duration < 1. / self.fps as f64 - 0.0001
                || c.start + c.duration > self.duration + 0.0001
                || c.source_in < 0.
                || c.scale < 0.1
                || c.scale > 4.
                || !c.opacity.is_finite()
                || c.opacity < 0.
                || c.opacity > 1.
                || !c.rotation.is_finite()
                || c.rotation.abs() > 360.
                || !c.motion_offset.is_finite()
                || c.motion_offset < 0.
                || c.volume < 0.
                || c.volume > 2.
                || !c.fade_in.is_finite()
                || !c.fade_out.is_finite()
                || c.fade_in < 0.
                || c.fade_out < 0.
                || c.fade_in + c.fade_out > c.duration + 1e-6
                || (c.fade_in != 0. || c.fade_out != 0.)
                    && !["Voice", "Music", "SFX"].contains(&c.track.as_str())
                || c.text.len() > 1024
                || !["editorial", "hero", "poster"].contains(&c.layout.as_str())
            {
                return Err("Invalid clip properties or time range".into());
            }
            if let Some(script) = &c.narration {
                if c.track != "Scenes" {
                    return Err("Narration scripts belong only to Scene clips".into());
                }
                crate::voiceover::valid_text(script)?;
            }
            c.transition.validate(c.track == "Scenes")?;
            c.presentation.validate(c.track == "Scenes")?;
            if c.graphic.is_some() && c.typography.is_some() {
                return Err(
                    "A Motion card owns its typography; choose either card or custom text".into(),
                );
            }
            if let Some(diagram) = &c.diagram {
                if c.track != "Graphics"
                    || !c.asset_id.is_empty()
                    || c.graphic.is_some()
                    || c.typography.is_some()
                {
                    return Err("Diagram requires a separate Graphics clip without media, Motion card or typography".into());
                }
                diagram.validate()?;
            }
            if let Some(graphic) = &c.graphic {
                if c.track != "Graphics"
                    || !c.asset_id.is_empty()
                    || !title_valid(&c.text)
                    || !valid_color(&c.color)
                {
                    return Err("Motion card requires a Graphics clip, valid title/accent and no media asset".into());
                }
                graphic.validate()?;
            }
            if let Some(t) = &c.typography {
                if !["Scenes", "Graphics", "Captions"].contains(&c.track.as_str()) {
                    return Err("Typography requires Scenes, Graphics or Captions".into());
                }
                t.validate()?;
            }
            c.effects.validate()?;
            if !self.context_detail_valid(c) {
                return Err("Context detail requires the exact portrait original interval, a single full-bleed Scene and neutral media geometry".into());
            }
            if c.effects.inset.is_some() && (c.track != "Media" || c.asset_id.is_empty()) {
                return Err("Full-source inset requires an actual imported Media asset".into());
            }
            if c.track != "Media" && c.effects != MediaEffects::default() {
                return Err("Media effects require a Media clip".into());
            }
            if !c.visible_track() && !c.keyframes.is_empty() {
                return Err("Keyframes require a visual clip".into());
            }
            let crop_keys=c.keyframes.iter().any(|k|k.property.is_crop());
            if let Some(panel)=c.effects.foreground_panel{
                let ratio=self.width as f64/self.height as f64;
                let panel_end=c.start+c.duration;
                let source_scene=self.clips.iter().find(|s|s.track=="Scenes"&&s.start<=c.start+1e-6&&s.start+s.duration>=panel_end-1e-6&&!s.presentation.is_legacy());
                if c.track!="Media"||c.asset_id.is_empty()||!ratio.is_finite()||(ratio-9./16.).abs()>1e-6||ratio>=panel.aspect()||source_scene.is_none()
                    ||c.x!=0.||c.y!=0.||c.scale!=1.||c.rotation!=0.||c.motion!="none"
                    ||c.keyframes.iter().any(|k|matches!(k.property,Property::CropZoom|Property::X|Property::Y|Property::Scale|Property::Rotation)){
                    return Err("Foreground panel requires portrait full-bleed original Media within one Scene and neutral layer geometry".into())
                }
            }
            if c.effects.active_picture.is_some()&&(c.track!="Media"||c.asset_id.is_empty()||c.keyframes.iter().any(|k|k.property==Property::CropZoom)){
                return Err("Sampled active picture requires actual Media without crop magnification keyframes".into())
            }
            if crop_keys && (c.track!="Media"||c.asset_id.is_empty()||c.effects.fit!="cover"||c.effects.inset.is_some()) {
                return Err("Crop keyframes require source-backed cover Media without a full-source inset".into());
            }
            keyframes::validate(
                &c.keyframes,
                (c.duration * self.fps as f64 + 1e-6).floor() as u32,
            )?;
            if !c.asset_id.is_empty() {
                let a = self
                    .assets
                    .iter()
                    .find(|a| a.id == c.asset_id)
                    .ok_or("Unknown asset")?;
                if (c.effects.active_picture.is_some()||c.effects.foreground_panel.is_some())&&(a.kind!="video"||a.efhub_capture.is_some()){
                    return Err("Sampled active picture requires original video Media".into())
                }
                if crop_keys && (!matches!(a.kind.as_str(),"image"|"video")||a.efhub_capture.is_some()) {
                    return Err("Crop keyframes require actual image/video Media without a protected EFHub capture".into());
                }
                if c.track == "Media" && a.kind == "audio"
                    || ["Voice", "Music", "SFX"].contains(&c.track.as_str()) && a.kind != "audio"
                {
                    return Err("Asset has incompatible track type".into());
                }
                if a.kind == "video" || a.kind == "audio" {
                    if a.duration > 0. && c.source_in + c.duration > a.duration + 0.05 {
                        return Err("Clip exceeds source duration".into());
                    }
                }
            }
        }
        Ok(())
    }
    fn contains_matte_evidence(old:&Clip,new:&Clip)->bool{
        old.asset_id==new.asset_id&&old.effects.active_picture.is_some()
            &&old.effects.active_picture==new.effects.active_picture
            &&new.source_in.is_finite()&&new.duration.is_finite()&&new.duration>0.
            &&new.source_in>=old.source_in-1e-6
            &&new.source_in+new.duration<=old.source_in+old.duration+1e-6
    }
    pub fn apply(&self, cmd: Command) -> Result<Self, String> {
        let mut p = self.clone();
        match cmd {
            Command::Add { clip } => {
                if clip.effects.active_picture.is_some()&&!p.clips.iter().any(|old|Self::contains_matte_evidence(old,&clip)){
                    return Err("Sampled matte evidence requires an already measured original interval".into());
                }
                p.clips.push(clip)
            }
            Command::Update { mut clip } => {
                let old = p
                    .clips
                    .iter_mut()
                    .find(|x| x.id == clip.id)
                    .ok_or("Clip missing")?;
                // Changing an existing proof is not a supported operation.
                // Timing, source, transform or fit changes discard instead
                // of rebasing the anchor onto unmeasured footage.
                if clip.effects.context_detail.is_some() {
                    if old.effects.context_detail!=clip.effects.context_detail {
                        return Err("Measured context detail cannot be manually invented".into());
                    }
                    if old.asset_id!=clip.asset_id || old.start!=clip.start
                        || old.duration!=clip.duration || old.source_in!=clip.source_in
                        || old.track!=clip.track || old.style!=clip.style
                        || !clip.effects.supports_context_detail()
                        || clip.x!=0. || clip.y!=0. || clip.scale!=1.
                        || clip.rotation!=0. || clip.opacity!=1. || clip.motion!="none"
                        || clip.motion_offset!=0. || !clip.keyframes.is_empty() {
                        clip.effects.context_detail=None;
                    }
                }
                if old.effects.foreground_panel.is_some(){
                    let stale=old.asset_id!=clip.asset_id||old.effects.active_picture!=clip.effects.active_picture||clip.source_in<old.source_in-1e-6||clip.source_in+clip.duration>old.source_in+old.duration+1e-6;
                    if stale||clip.effects.foreground_panel!=old.effects.foreground_panel{
                        clip.effects.foreground_panel=None;clip.effects.crop_focus_x=None;clip.effects.crop_focus_y=None;clip.effects.crop_zoom=None;
                        clip.keyframes.retain(|k|!k.property.is_crop());
                        if stale{clip.effects.fit="contain".into();clip.effects.ambient=true;clip.effects.frame=false;clip.effects.active_picture=None;}
                    }
                }
                if clip.effects.active_picture.is_some(){
                    if old.effects.active_picture!=clip.effects.active_picture{
                        return Err("Sampled matte evidence cannot be manually invented".into());
                    }
                    if !Self::contains_matte_evidence(old,&clip){clip.effects.active_picture=None;}
                }
                *old = clip;
            }
            Command::Remove { id } => {
                let n = p.clips.len();
                p.clips.retain(|c| c.id != id);
                if n == p.clips.len() {
                    return Err("Clip missing".into());
                }
            }
            Command::Split { id, at } => {
                let idx = p
                    .clips
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or("Clip missing")?;
                let c = &p.clips[idx];
                if !at.is_finite() || at <= c.start || at >= c.start + c.duration {
                    return Err("Split must be inside clip".into());
                }
                let frame = ((at - c.start) * p.fps as f64).round() as u32;
                let (l, r) = c.split_at(frame, p.fps)?;
                p.clips[idx] = l;
                p.clips.insert(idx + 1, r);
            }
            Command::Trim { id, start, end } => {
                let idx = p
                    .clips
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or("Clip missing")?;
                let original = p.clips[idx].clone();
                if !start.is_finite()
                    || !end.is_finite()
                    || start < original.start - 1e-6
                    || end > original.start + original.duration + 1e-6
                    || end <= start
                {
                    return Err("Trim must stay inside existing clip".into());
                }
                let mut c = original.clone();
                let first = ((start - original.start) * p.fps as f64).round() as u32;
                if first > 0 {
                    let (_, r) = c.split_at(first, p.fps)?;
                    c = r;
                    c.id = id.clone();
                }
                let keep = ((end - c.start) * p.fps as f64).round() as u32;
                if end < c.start + c.duration - 1e-6 {
                    let (l, _) = c.split_at(keep, p.fps)?;
                    c = l
                }
                c.id = id;
                c.transition = original.transition;
                // Trim derives a subclip via split_at, but is not a separate
                // scene. Preserve the exact script; measured narration may
                // later reject the shortened frame range rather than cut it.
                c.narration = original.narration;
                c.effects.context_detail=None;
                p.clips[idx] = c;
            }
            Command::Reset {
                title,
                duration,
                brief,
            } => {
                p.title = title;
                p.duration = duration;
                p.brief = brief;
                (p.width,p.height) = (1080,1920);
                p.sports_dataset = None;
                p.fact_research = None;
                p.data_story = None;
                p.data_story_images.clear();
                p.research_comparison = None;
                p.reference_edit = None;
                p.sports_build_mode=Default::default();
                p.sports_media.clear();
                p.clips.clear()
            }
            Command::ResetSports {
                title,
                duration,
                brief,
                dataset,
                mode,
                media,
            } => {
                p.title = title;
                p.duration = duration;
                p.brief = brief;
                (p.width,p.height) = (1080,1920);
                p.sports_dataset = Some(dataset);
                p.fact_research = None;
                p.data_story = None;
                p.data_story_images.clear();
                p.research_comparison = None;
                p.reference_edit = None;
                p.sports_build_mode=mode;
                p.sports_media = media;
                p.clips.clear();
            }
            Command::AddAsset { asset } => {
                if p.assets.iter().any(|x| x.id == asset.id) {
                    return Err("Asset exists".into());
                }
                p.assets.push(asset)
            }
        }
        // Scene topology changes (or adding another Media layer) invalidate
        // only existing evidence. Do not silently accept an invalid newly
        // added effect by clearing it; generated Add must fully validate.
        let stale=self.clips.iter().filter(|old|old.effects.context_detail.is_some())
            .filter_map(|old|p.clips.iter().find(|c|c.id==old.id
                && c.effects.context_detail==old.effects.context_detail))
            .filter(|c|!p.context_detail_valid(c)).map(|c|c.id.clone()).collect::<Vec<_>>();
        for c in &mut p.clips {
            if stale.contains(&c.id){c.effects.context_detail=None;}
        }
        p.validate()?;
        p.revision += 1;
        Ok(p)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub worker: String,
    pub phase: String,
    pub message: String,
    pub revision: u64,
    pub target: Option<String>,
    pub track: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Creative {
    pub weight: u32,
    pub layout: String,
    pub theme: String,
    pub accent: String,
    pub visual: String,
    pub motion: String,
    pub sticker: String,
    pub effects: MediaEffects,
    pub transition: SceneTransition,
    #[serde(default, skip_serializing_if = "ScenePresentation::is_legacy")]
    pub presentation: ScenePresentation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphic: Option<GraphicPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<crate::diagram::DiagramPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<crate::typography::Typography>,
}
impl Default for Creative {
    fn default() -> Self {
        Self {
            weight: 1,
            layout: default_layout(),
            theme: "paper".into(),
            accent: "#b5ec43".into(),
            visual: "auto".into(),
            motion: "drift".into(),
            sticker: String::new(),
            effects: MediaEffects::default(),
            transition: SceneTransition::default(),
            presentation: ScenePresentation::Legacy,
            graphic: None,
            diagram: None,
            typography: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub headline: String,
    pub detail: String,
    #[serde(default)]
    pub creative: Creative,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    pub scenes: Vec<Scene>,
}
pub const SHAPES: [&str; 5] = ["orbit", "steps", "rings", "cards", "spark"];
pub fn valid_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
impl Creative {
    pub fn validate(&self, visuals: usize) -> Result<(), String> {
        self.transition.validate(true)?;
        if let Some(g) = &self.graphic {
            g.validate()?;
        }
        if let Some(d) = &self.diagram {
            if self.graphic.is_some()
                || !self.sticker.trim().is_empty()
                || self.presentation != ScenePresentation::Clean
            {
                return Err("A model diagram requires clean presentation and no competing Motion card or sticker".into());
            }
            d.validate()?;
        }
        if let Some(t) = &self.typography {
            t.validate()?;
        }
        self.effects.validate()?;
        let visual_ok = self.visual == "auto"
            || SHAPES.contains(&self.visual.as_str())
            || self
                .visual
                .strip_prefix("asset_")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|n| n >= 1 && n <= visuals);
        if !(1..=5).contains(&self.weight)
            || !["editorial", "hero", "poster"].contains(&self.layout.as_str())
            || !["paper", "ink"].contains(&self.theme.as_str())
            || !valid_color(&self.accent)
            || !["none", "rise", "pop", "drift"].contains(&self.motion.as_str())
            || !visual_ok
            || self.sticker.chars().count() > 24
        {
            return Err(
                "Invalid creative direction: use supported layout, palette, motion and asset alias"
                    .into(),
            );
        }
        Ok(())
    }
}
/// Allocate all frames to contiguous scenes. Every scene receives at least 12
/// frames, remaining frames follow the supplied editorial pacing weights.
pub fn scene_spans(plan: &Plan, total: u32) -> Vec<(u32, u32)> {
    let n = plan.scenes.len() as u32;
    if n == 0 {
        return vec![];
    }
    let minimum = 12.min(total / n);
    let left = total - minimum * n;
    let sum = plan
        .scenes
        .iter()
        .map(|s| s.creative.weight)
        .sum::<u32>()
        .max(1);
    let mut cumulative = 0;
    let mut start = 0;
    plan.scenes
        .iter()
        .map(|s| {
            let before = cumulative;
            cumulative += s.creative.weight;
            let len = minimum + (left * cumulative / sum) - (left * before / sum);
            let span = (start, len);
            start += len;
            span
        })
        .collect()
}
/// Local semantic filename matching. Never transmit labels unless the user
/// explicitly enables the external provider's label-sharing option.
pub fn match_visual(scene: &Scene, assets: &[Asset], fallback: usize) -> Option<usize> {
    if let Some(v) = scene
        .creative
        .visual
        .strip_prefix("asset_")
        .and_then(|v| v.parse::<usize>().ok())
    {
        return v.checked_sub(1).filter(|n| *n < assets.len());
    }
    if scene.creative.visual != "auto" || assets.is_empty() {
        return None;
    }
    let text = format!("{} {}", scene.headline, scene.detail).to_lowercase();
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .collect::<std::collections::HashSet<_>>();
    let mut best = (0, fallback % assets.len());
    for (k, a) in assets.iter().enumerate() {
        let name = a.name.to_lowercase();
        let score = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| words.contains(w))
            .count();
        if score > best.0 {
            best = (score, k);
        }
    }
    Some(best.1)
}
/// A local sourced-photo showcase follows the explicitly supplied topic and
/// ordered visual inventory, not inferred facts or the unverified file labels.
fn scoped_visual_title(brief:&str,fallback:&str)->String{
    let compact=brief.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title=compact.trim();
    let lower=title.to_ascii_lowercase();
    for prefix in ["topic:","photo montage of ","photo showcase of ","montage of ","showcase of ","show me "]{
        if lower.starts_with(prefix){title=title[prefix.len()..].trim();break;}
    }
    let lower=title.to_ascii_lowercase();
    if ["make ","create ","generate ","produce ","prepare ","edit "].iter().any(|p|lower.starts_with(p)){
        if let Some((at,len))=[" about "," featuring "," showcasing "," of "].iter()
            .filter_map(|p|lower.find(p).map(|i|(i,p.len()))).min_by_key(|(at,_)|*at){
            title=title[at+len..].trim();
        }
    }
    let title=title.trim_matches(|c:char|c.is_whitespace()||matches!(c,'.'|'!'|'?'|':'|';'|'“'|'”'|'"'));
    if title.is_empty(){return fallback.into();}
    let mut clipped=title.chars().take(72).collect::<String>();
    if title.chars().count()>72 {
        if let Some(last)=clipped.rfind(char::is_whitespace){if last>30{clipped.truncate(last);}}
    }
    clipped.trim().to_owned()
}
/// The selected photo aliases are exact and exhaust the scoped inventory
/// before any reuse. Reuse is non-adjacent when multiple distinct photos
/// exist; the sole photo gets one continuous scene, not duplicate cuts.
pub fn scoped_photo_plan(brief:&str,duration:f64,photo_count:usize)->Plan{
    debug_assert!(photo_count>0);
    let title=scoped_visual_title(brief,"Selected photos");
    let count=if photo_count<=1{1}else{((duration/4.5).round()as usize).clamp(3,8).max(photo_count)};
    let scenes=(0..count).map(|k|{
        let mut creative=Creative{
            visual:format!("asset_{}",k%photo_count.max(1)+1),
            presentation:ScenePresentation::Clean,
            theme:"ink".into(),
            layout:"editorial".into(),
            accent:"#e7c79a".into(),
            motion:"none".into(),
            ..Creative::default()
        };
        creative.effects.fit="contain".into();
        creative.effects.frame=false;
        creative.effects.ambient=true;
        Scene{headline:if k==0{title.clone()}else{String::new()},detail:String::new(),creative}
    }).collect();
    Plan{title,scenes}
}
/// One original, distinct moving source per beat. No inferred facts,
/// placeholder graphics or image-only camera movement are authored.
pub fn scoped_video_plan(brief:&str,video_count:usize)->Plan{
    let title=scoped_visual_title(brief,"Selected footage");
    let scenes=(0..video_count).map(|k|{
        let mut creative=Creative{visual:format!("asset_{}",k+1),presentation:ScenePresentation::Clean,
            theme:"ink".into(),layout:"editorial".into(),accent:"#e7c79a".into(),motion:"none".into(),..Creative::default()};
        creative.effects.fit="cover".into();creative.effects.frame=false;
        Scene{headline:if k==0{title.clone()}else{String::new()},detail:String::new(),creative}
    }).collect();
    Plan{title,scenes}
}
/// Exact capacity-constrained allocation. Preserve order, use each selected
/// source once, never create a repeated clip or a generated filler tail.
pub fn scoped_video_spans(assets:&[Asset],requested:u32,fps:u32)->Result<Vec<(u32,u32)>,String>{
    if assets.is_empty()||assets.len()>3||!(24..=60).contains(&fps){return Err("Invalid sourced-video inventory".into());}
    let caps=assets.iter().map(|a|{
        if a.kind!="video"||a.source.is_none()||!a.duration.is_finite()||a.duration<=0.||a.duration>120.{return Err("Invalid sourced-video duration");}
        let n=(a.duration*fps as f64+1e-6).floor()as u32;
        if n==0{return Err("Selected footage is shorter than one frame");}Ok(n)
    }).collect::<Result<Vec<_>,_>>()?;
    let target=requested.min(caps.iter().sum());
    if target<fps||target<assets.len()as u32{return Err("Selected footage cannot supply at least one second without repetition".into());}
    let mut lengths=vec![1u32;assets.len()];let mut remain=target-assets.len()as u32;
    while remain>0{
        let eligible=lengths.iter().zip(&caps).filter(|(n,c)|n<c).count()as u32;
        if eligible==0{return Err("Insufficient sourced-video capacity".into());}
        let share=(remain/eligible).max(1);
        for (len,cap) in lengths.iter_mut().zip(&caps){
            let add=share.min(*cap-*len).min(remain);*len+=add;remain-=add;
            if remain==0{break}
        }
    }
    let mut start=0;Ok(lengths.into_iter().map(|n|{let a=start;start+=n;(a,n)}).collect())
}
/// Coherent mode is explicitly allowed to choose one of the supplied stock
/// originals. Validation never silently reduces an exact requested duration.
pub fn validate_coherent_stock_scope(assets:&[Asset],requested:u32,fps:u32,concise:bool)->Result<(),String>{
    if !(1..=3).contains(&assets.len())||!matches!(fps,24|25|30|60)||requested<fps*5{
        return Err("Coherent time-lapse requires one to three original videos and at least five seconds".into());
    }
    let mut ids=std::collections::HashSet::new();let mut sources=std::collections::HashSet::new();let mut provider=None;let mut feasible=false;
    let required=if concise{fps*5}else{requested};
    for a in assets{
        let src=a.source.as_ref().ok_or("Coherent edit requires verified stock originals")?;
        let(kind,num)=src.source_id.split_once(':').ok_or("Invalid stock provenance")?;
        let canonical=num.bytes().all(|b|b.is_ascii_digit())&&!num.starts_with('0')&&num.parse::<u64>().ok().is_some_and(|n|n>0&&(kind!="commons-video"||n<=i64::MAX as u64));
        if a.kind!="video"||a.voiceover.is_some()||a.efhub_capture.is_some()||!matches!(kind,"pexels"|"commons-video")||!canonical||provider.is_some_and(|p|p!=kind)||!ids.insert(a.id.as_str())||!sources.insert(src.source_id.as_str())||!a.duration.is_finite()||a.duration<=0.||a.duration>120.{
            return Err("Coherent edit requires distinct verified originals from one stock provider".into());
        }
        provider=Some(kind);feasible|=(a.duration*fps as f64+1e-6).floor()as u32>=required;
    }
    if !feasible{return Err("No supplied original covers the required coherent edit duration".into())}
    Ok(())
}
// Same explicit ASCII-token policy as web/sources.mjs. Keep unsupported
// non-ASCII characters as word blockers. Common punctuation is normalized,
// but slash/dot/multiple-space spellings cannot activate a time-lapse mode.
fn coherent_brief_text(brief:&str)->String{
    brief.chars().map(|c|match c{
        '\u{2018}'|'\u{2019}'=>'\'',
        '\u{00a0}'|'\u{2013}'|'\u{2014}'|'\u{201c}'|'\u{201d}'|'\u{2026}'|'\u{3000}'|'\u{3001}'|'\u{3002}'=>';',
        c if c.is_ascii()=>c.to_ascii_lowercase(),
        _=>'_',
    }).collect::<String>()
}
pub fn coherent_brief_allowed(brief:&str,concise:bool)->bool{
    let normalized=coherent_brief_text(brief);
    let word=|c:char|c.is_ascii_alphanumeric()||c=='_'||c=='\'';
    let words=normalized.split(|c:char|!word(c)).filter(|s|!s.is_empty()).collect::<Vec<_>>();
    let has=|phrase:&str|{let p=phrase.split(' ').collect::<Vec<_>>();words.windows(p.len()).any(|w|w==p.as_slice())};
    let flags=["timelapse","time lapse","time-lapse"].iter().any(|marker|normalized.match_indices(*marker).any(|(i,m)|{
        let previous=normalized[..i].chars().next_back();
        let after=normalized[i+m.len()..].chars().next();
        !previous.is_some_and(word)&&!after.is_some_and(word)
    }));
    if !flags||["no timelapse","no time lapse","not a timelapse","not a time lapse","not timelapse","not time lapse","without timelapse","without time lapse","avoid timelapse","avoid time lapse","do not use timelapse","do not use time lapse","don't use timelapse","don't use time lapse"].iter().any(|p|has(p)){return false}
    let use_all=words.iter().enumerate().any(|(i,w)|["use","include","keep","show","retain","preserve"].contains(w)&&(words.get(i+1).is_some_and(|w|["all","every","each","both"].contains(w))||(words.get(i+1)==Some(&"the")&&words.get(i+2).is_some_and(|w|["two","three","both"].contains(w)))));
    let only_source=words.iter().enumerate().any(|(i,w)|{
        if *w!="only"{return false}
        let rest=&words[i+1..words.len().min(i+6)];
        if rest.first()==Some(&"one")&&rest.get(1).is_some_and(|w|["source","sources","clip","clips","original","originals","footage","video","videos"].contains(w)){return false}
        rest.iter().any(|v|["source","sources","clip","clips","original","originals","footage","video","videos"].contains(v))
    });
    let keep_opening=words.iter().enumerate().any(|(i,w)|{
        if !["keep","preserve","retain","maintain"].contains(w){return false}
        let mut j=i+1;
        while words.get(j).is_some_and(|w|["the","original","source","existing"].contains(w)){j+=1;}
        words.get(j).is_some_and(|w|["intro","opening","opener","title","credits","ending","end","outro","closing","final","entire","whole","full","complete","order"].contains(w))
    });
    if ["no cuts","uncut","full footage","full length","entire video","entire footage","whole video","whole footage","no trim","no trimming","do not trim","don't trim","do not cut","don't cut","no edits","keep everything","retain everything","use everything","original order","source order","clip order","footage order","same order","order provided","preserve sequence","keep sequence","all sources","all clips","all footage","all originals","every source","every clip","every original","each source","each clip","each original","both sources","both clips","both originals","full source","full original","complete source","complete original","no truncation","do not truncate","don't truncate","no source changes","no source omissions","do not omit","don't omit"].iter().any(|p|has(p))||use_all||only_source||keep_opening{return false}
    if concise&&["exact duration","do not shorten","don't shorten","original duration","same duration","keep duration","keep the duration"].iter().any(|p|has(p)){return false}
    true
}
/// Arc is a stricter opt-in on top of coherent stock mode: an embedded
/// original source cut may remain, so explicitly requested uninterrupted
/// footage is incompatible. Mirror sourceArcBriefIssue in the web client.
pub fn source_arc_brief_allowed(brief:&str,concise:bool)->bool{
    if !coherent_brief_allowed(brief,concise){return false}
    let normalized=coherent_brief_text(brief);
    let word=|c:char|c.is_ascii_alphanumeric()||c=='_'||c=='\'';
    let words=normalized.split(|c:char|!word(c)).filter(|s|!s.is_empty()).collect::<Vec<_>>();
    let has=|phrase:&str|{let p=phrase.split(' ').collect::<Vec<_>>();words.windows(p.len()).any(|w|w==p.as_slice())};
    !["single shot","one continuous shot","continuous shot","uninterrupted","no jump cuts","no scene changes","without cuts","no discontinuities","no hard cuts","no transitions","one shot","single take","one take","continuous take","without transitions","without hard cuts","without scene changes","no cutaways"].iter().any(|p|has(p))
}
/// Explicit concise montage: use distinct originals rather than stretching
/// each selected source to fill an arbitrary target. The shorter opener and
/// longer final view are timing defaults, not a claim about source semantics.
/// No repeated footage, synthetic scenes, speed changes or audio truncation.
pub fn scoped_concise_video_spans(assets:&[Asset],requested:u32,fps:u32)->Result<Vec<(u32,u32)>,String>{
    if !(2..=3).contains(&assets.len())||!(24..=60).contains(&fps)||requested<fps*5{
        return Err("Concise edit requires 2–3 distinct stock videos and a target of at least five seconds".into());
    }
    let mut ids=std::collections::HashSet::new();
    let mut sources=std::collections::HashSet::new();
    let mut provider=None;
    let mut caps=Vec::new();
    let minimum=(fps*3).div_ceil(2);
    for (i,a) in assets.iter().enumerate(){
        let source=a.source.as_ref().ok_or("Concise edit requires verified stock originals")?;
        let (kind,number)=source.source_id.split_once(':').ok_or("Invalid stock provenance")?;
        if a.kind!="video"||a.voiceover.is_some()||a.efhub_capture.is_some()||
            !matches!(kind,"pexels"|"commons-video")||!number.bytes().all(|b|b.is_ascii_digit())||number.starts_with('0')||number.parse::<u64>().ok().is_none_or(|n|n==0)||
            provider.is_some_and(|p|p!=kind)||
            !ids.insert(a.id.as_str())||!sources.insert(source.source_id.as_str())||
            !a.duration.is_finite()||a.duration<=0.||a.duration>120.{
            return Err("Concise edit requires distinct verified stock originals".into());
        }
        provider=Some(kind);
        let desired=if i==0{fps*5/2}else if i+1==assets.len(){fps*9/2}else{fps*7/2};
        let available=((a.duration*fps as f64+1e-6).floor()as u32).min(desired);
        if available<minimum{return Err("Concise edit requires at least 1.5 seconds in each source".into());}
        caps.push(available);
    }
    let target=requested.min(caps.iter().sum());
    if target<fps*5{return Err("Not enough distinct source footage for a five-second concise montage".into());}
    let mut lengths=vec![minimum;assets.len()];
    // Allocate toward the editorial cap proportions, with deterministic
    // tie-breaking and exact integer frame totals at every supported fps.
    while lengths.iter().sum::<u32>()<target{
        let i=(0..lengths.len()).filter(|&i|lengths[i]<caps[i])
            .min_by_key(|&i|((lengths[i] as u64)*10000/caps[i] as u64,i))
            .ok_or("Concise source capacity exhausted")?;
        lengths[i]+=1;
    }
    let mut start=0;Ok(lengths.into_iter().map(|n|{let old=start;start+=n;(old,n)}).collect())
}
/// A shorter opener is permitted only when the exact original duration
/// remains covered by the remaining distinct sources. Keep later beats
/// within the bounded seven-second subject analysis interval.
pub fn scoped_short_hook_spans(assets:&[Asset],spans:&[(u32,u32)],fps:u32)->Option<Vec<(u32,u32)>>{
    if assets.len()!=spans.len()||assets.len()<2||assets.len()>3||!matches!(fps,24|25|30|60){return None}
    let hook=fps*5/2;
    if spans[0].1<hook+fps{return None}
    if spans[0].0!=0||spans.iter().any(|(_,n)|*n==0)||spans.windows(2).any(|p|p[0].0.checked_add(p[0].1)!=Some(p[1].0)){return None}
    let target=spans.last()?.0.checked_add(spans.last()?.1)?;
    let mut lengths=spans.iter().map(|p|p.1).collect::<Vec<_>>();
    let mut remain=lengths[0]-hook;lengths[0]=hook;
    let caps=assets.iter().map(|a|if a.kind=="video"&&a.source.is_some()&&a.duration.is_finite()&&a.duration>0.&&a.duration<=120.{Some(((a.duration*fps as f64+1e-6).floor()as u32).min(fps*7))}else{None}).collect::<Option<Vec<_>>>()?;
    if lengths.iter().zip(&caps).any(|(l,c)|l>c){return None}
    while remain>0{
        let i=(1..lengths.len()).filter(|&i|lengths[i]<caps[i]).min_by_key(|&i|lengths[i])?;
        lengths[i]+=1;remain-=1;
    }
    let mut start=0;let revised=lengths.into_iter().map(|n|{let old=start;start+=n;(old,n)}).collect::<Vec<_>>();
    (start==target).then_some(revised)
}
/// Allow the middle beat of a three-source montage to shorten modestly
/// when a better continuous interval is found. The final source must
/// supply every transferred frame, without exceeding seven seconds.
pub fn scoped_middle_short_spans(assets:&[Asset],spans:&[(u32,u32)],fps:u32)->Option<Vec<(u32,u32)>>{
    if assets.len()!=3||spans.len()!=3||!matches!(fps,24|25|30|60)||spans[0].0!=0||spans.iter().any(|(_,n)|*n==0)||spans.windows(2).any(|p|p[0].0.checked_add(p[0].1)!=Some(p[1].0)){return None}
    let last=assets.get(2)?;
    if last.kind!="video"||last.source.is_none()||!last.duration.is_finite()||last.duration<=0.||last.duration>120.{return None}
    let cap=((last.duration*fps as f64+1e-6).floor()as u32).min(fps*7);
    let room=cap.checked_sub(spans[2].1)?;
    let take=room.min(fps*5/4).min(spans[1].1.checked_sub(fps*4)?);
    if take<fps/2{return None}
    let middle=spans[1].1-take;
    Some(vec![spans[0],(spans[1].0,middle),(spans[1].0+middle,spans[2].1+take)])
}
pub fn rule_plan(brief: &str) -> Plan {
    rule_plan_with_defaults(brief, false)
}
/// Local footage-first planning does not add generic stamps or placeholder
/// captions, and avoids repeating a supplied sentence already shown in full.
pub fn rule_plan_for_cinema(brief: &str) -> Plan {
    rule_plan_with_defaults(brief, true)
}
fn rule_plan_with_defaults(brief: &str, footage_first: bool) -> Plan {
    // A period inside a numeric token is not a sentence boundary. The
    // deterministic local planner must not turn 35.5% into 35 and 5%.
    let bytes = brief.as_bytes();
    let mut start = 0;
    let mut segments = Vec::new();
    for (i, ch) in brief.char_indices() {
        let decimal = ch == '.'
            && i > 0
            && bytes[i - 1].is_ascii_digit()
            && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
        if matches!(ch, '.' | '!' | '?' | '\n' | ';') && !decimal {
            let part = brief[start..i].trim();
            if !part.is_empty() {
                segments.push(part);
            }
            start = i + ch.len_utf8();
        }
    }
    let tail = brief[start..].trim();
    if !tail.is_empty() {
        segments.push(tail);
    }
    let words: Vec<&str> = brief.split_whitespace().collect();
    let mut scenes = vec![];
    if segments.len() >= 3 {
        for s in segments.iter().take(8) {
            let w: Vec<&str> = s.split_whitespace().collect();
            scenes.push(Scene {
                headline: w.iter().take(6).copied().collect::<Vec<_>>().join(" "),
                detail: s.chars().take(180).collect(),
                creative: Creative::default(),
            })
        }
    } else {
        let topic = if words.is_empty() {
            "A story worth telling".to_owned()
        } else {
            words.iter().take(8).copied().collect::<Vec<_>>().join(" ")
        };
        for (h, d) in [
            (topic.clone(), "Start with the big idea".to_string()),
            ("Why it matters".into(), brief.chars().take(150).collect()),
            ("Look closer".into(), "A different point of view".into()),
            ("Make it count".into(), "Focus on what changes".into()),
            ("The takeaway".into(), topic.clone()),
        ] {
            scenes.push(Scene {
                headline: h,
                detail: d,
                creative: Creative::default(),
            })
        }
    }
    // Cinema uses the local descriptive headlines as its visible editorial
    // titles. Keep details not already represented by those titles, but do
    // not add boilerplate overlays. This is only the local rule planner;
    // provider-authored graphics and details are never rewritten here.
    let fallback = segments.len() < 3;
    let fallback_topic = scenes
        .first()
        .map(|s| s.headline.chars().take(80).collect::<String>())
        .unwrap_or_default();
    // Rules provide restrained variation without pretending to be a model.
    for (k, scene) in scenes.iter_mut().enumerate() {
        scene.headline = scene.headline.chars().take(80).collect();
        if footage_first {
            let duplicate = scene
                .detail
                .split_whitespace()
                .eq(scene.headline.split_whitespace());
            let redundant_fallback = fallback
                && (k != 1
                    || scene
                        .detail
                        .split_whitespace()
                        .eq(fallback_topic.split_whitespace()));
            if duplicate || redundant_fallback {
                scene.detail.clear();
            }
        }
        scene.creative.layout = ["editorial", "hero", "poster"][k % 3].into();
        scene.creative.theme = if k % 2 == 0 { "paper" } else { "ink" }.into();
        scene.creative.accent = ["#b5ec43", "#ff9d73", "#e9c457", "#a58efa"][k % 4].into();
        scene.creative.motion = ["drift", "rise", "pop"][k % 3].into();
        if !footage_first {
            scene.creative.sticker = ["INTRO", "FOCUS", "TAKEAWAY", "DETAIL", "NEXT"][k % 5].into();
        }
    }
    Plan {
        title: scenes
            .first()
            .map(|s| s.headline.clone())
            .unwrap_or_else(|| "Untitled".into()),
        scenes,
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn sourced_video_capacity_allocates_once_and_shortens_without_filler(){
        let make=|id:&str,duration:f64|Asset{id:id.into(),name:format!("{id}.mp4"),kind:"video".into(),url:format!("/media/{id}.mp4"),duration,source:Some(crate::sources::Provenance{source_id:format!("fixture:{id}"),title:id.into(),author:"fixture".into(),page:"https://example.invalid".into(),license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),voiceover:None,efhub_capture:None};
        let assets=vec![make("a",2.),make("b",10.),make("c",2.)];
        assert_eq!(scoped_video_spans(&assets,300,30).unwrap(),vec![(0,60),(60,180),(240,60)]);
        assert_eq!(scoped_video_spans(&assets,600,30).unwrap(),vec![(0,60),(60,300),(360,60)]);
        let p=scoped_video_plan("Create a cinematic short about real forest footage",assets.len());
        assert_eq!(p.scenes.len(),3);
        assert!(p.scenes.iter().enumerate().all(|(i,s)|s.creative.visual==format!("asset_{}",i+1)&&s.creative.presentation==ScenePresentation::Clean&&s.creative.motion=="none"&&s.detail.is_empty()));
        let mut unscoped=assets.clone();unscoped[0].source=None;assert!(scoped_video_spans(&unscoped,300,30).is_err());
        assert!(scoped_short_hook_spans(&assets,&[(0,60),(60,180),(240,60)],30).is_none());
        let long=vec![make("a",10.),make("b",10.),make("c",10.)];
        let equal=scoped_video_spans(&long,450,30).unwrap();
        assert_eq!(equal,vec![(0,150),(150,150),(300,150)]);
        assert_eq!(scoped_short_hook_spans(&long,&equal,30),Some(vec![(0,75),(75,188),(263,187)]));
        assert_eq!(scoped_middle_short_spans(&long,&[(0,75),(75,188),(263,187)],30),Some(vec![(0,75),(75,165),(240,210)]));

        let limited=vec![make("a",10.),make("b",5.),make("c",5.)];
        assert!(scoped_middle_short_spans(&limited,&[(0,75),(75,188),(263,187)],30).is_none());
        assert!(scoped_short_hook_spans(&limited,&equal,30).is_none());
        assert!(scoped_short_hook_spans(&long,&[(0,150),(151,150),(301,150)],30).is_none());
        assert!(scoped_short_hook_spans(&long,&[(0,300),(300,300),(600,300)],30).is_none());

    }

    #[test]
    fn coherent_mode_requires_single_source_capacity_and_literal_opt_in(){
        let make=|id:&str,duration:f64|Asset{id:id.into(),name:format!("{id}.webm"),kind:"video".into(),url:format!("/media/{id}.webm"),duration,source:Some(crate::sources::Provenance{source_id:format!("commons-video:{}",id.as_bytes()[0]),title:id.into(),author:"fixture".into(),page:"https://example.invalid".into(),license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),voiceover:None,efhub_capture:None};
        let sources=vec![make("a",7.),make("b",9.),make("c",15.)];
        assert!(validate_coherent_stock_scope(&sources,450,30,false).is_ok());
        assert!(validate_coherent_stock_scope(&sources[..2],450,30,false).is_err());
        assert!(validate_coherent_stock_scope(&sources[..1],450,30,true).is_ok());
        assert!(validate_coherent_stock_scope(&[make("a",3.),make("b",3.)],450,30,true).is_err());
        assert!(validate_coherent_stock_scope(&[sources[0].clone(),sources[0].clone()],450,30,true).is_err());
        let mut mixed=sources.clone();mixed[1].source.as_mut().unwrap().source_id="pexels:321".into();
        assert!(validate_coherent_stock_scope(&mixed,450,30,true).is_err());
        for id in ["commons-video:0","commons-video:01","commons-video:9223372036854775808","pexels:18446744073709551616"]{let mut a=sources[0].clone();a.source.as_mut().unwrap().source_id=id.into();assert!(validate_coherent_stock_scope(&[a],450,30,true).is_err());}
        for b in ["plant timelapse","plant time-lapse","plant time lapse","TIMELAPSE of a seed"]{assert!(coherent_brief_allowed(b,false),"{b}")}
        for b in ["not a timelapse","no time-lapse","without timelapse","retimelapse","timelapses","timelapse no cuts","timelapse keep intro","timelapse full-length","timelapse use every clip","timelapse preserve original source order","timelapse no trimming"]{assert!(!coherent_brief_allowed(b,false),"{b}")}
        assert!(coherent_brief_allowed("timelapse exact duration",false));
        assert!(!coherent_brief_allowed("timelapse exact duration",true));
        // Mirrored in tests/source_recommendations.test.mjs.
        for b in ["plant timelapse","plant time-lapse","plant time lapse","TIMELAPSE of a seed","Time-lapse—germination","(Timelapse), plant","plant timelapse exact duration","timelapse only one plant","timelapse use only one source","timelapse in order to show growth"]{assert!(coherent_brief_allowed(b,false),"{b}")}
        for b in ["plant growth","retimelapse","timelapses","time lapse2","time/lapse","time.lapse","time  lapse","time–lapse","my_timelapse","étimelapse","no time-lapse","not a timelapse","without timelapse","without time/lapse timelapse","avoid time-lapse","don’t use timelapse","do not use time lapse","timelapse use every clip","timelapse retain both","timelapse all clips must appear","timelapse no cuts","timelapse no-cuts","timelapse keep whole footage","timelapse preserve the original source order","timelapse keep intro","timelapse preserve the existing intro","timelapse keep original title","timelapse full-length","timelapse no trimming","timelapse don’t trim","timelapse keep the order","timelapse preserve sequence","timelapse original order","timelapse entire video","timelapse use the two clips","timelapse include the three originals","timelapse retain full source","timelapse keep the ending","timelapse preserve final frame","timelapse use only the first source","timelapse only lettuce clip","timelapse only source 2"]{assert!(!coherent_brief_allowed(b,false),"{b}")}
        for b in ["timelapse exact duration","timelapse keep the duration","timelapse don’t shorten"]{assert!(coherent_brief_allowed(b,false),"{b}");assert!(!coherent_brief_allowed(b,true),"{b}");}
        // Mirror the explicit source-arc conflicts in the web client;
        // strict coherent behavior itself remains unchanged.
        assert!(source_arc_brief_allowed("plant timelapse, chronological visual progression",false));
        for b in ["timelapse single shot","timelapse one continuous shot","timelapse uninterrupted","timelapse no-jump-cuts","timelapse no scene changes","timelapse without cuts","timelapse no discontinuities","timelapse no hard cuts","timelapse no transitions","timelapse one shot","timelapse single take","timelapse one take","timelapse continuous take","timelapse without transitions","timelapse without hard cuts","timelapse without scene changes","timelapse no cutaways"]{
            assert!(coherent_brief_allowed(b,false),"{b}: ordinary coherent must not inherit arc-only exclusions");
            assert!(!source_arc_brief_allowed(b,false),"{b}");
        }
        for b in ["plant timelapse keep all clips","plant timelapse no cuts","plant timelapse original order"]{assert!(!source_arc_brief_allowed(b,false),"{b}");}
        assert!(source_arc_brief_allowed("plant timelapse exact duration",false));
        assert!(!source_arc_brief_allowed("plant timelapse exact duration",true));
    }
    #[test]
    fn concise_stock_montage_has_exact_shorter_cadence_and_distinct_capacity(){
        let make=|id:&str,duration:f64|Asset{id:id.into(),name:format!("{id}.webm"),kind:"video".into(),url:format!("/media/{id}.webm"),duration,source:Some(crate::sources::Provenance{source_id:format!("commons-video:{}",id.as_bytes()[0]),title:id.into(),author:"fixture".into(),page:"https://example.invalid".into(),license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),voiceover:None,efhub_capture:None};
        let long=vec![make("a",15.),make("b",20.),make("c",12.)];
        assert_eq!(scoped_concise_video_spans(&long,450,30).unwrap(),vec![(0,75),(75,105),(180,135)]);
        assert_eq!(scoped_concise_video_spans(&long[..2],450,30).unwrap(),vec![(0,75),(75,135)]);
        assert_eq!(scoped_video_spans(&long,450,30).unwrap(),vec![(0,150),(150,150),(300,150)]);
        for fps in [24,25,30,60]{
            for seconds in [5,6,7,8,10,15,30,60]{
                let out=scoped_concise_video_spans(&long,fps*seconds,fps).unwrap();
                assert_eq!(out[0].0,0);
                assert!(out.windows(2).all(|p|p[0].0+p[0].1==p[1].0));
                assert_eq!(out.iter().map(|x|x.1).sum::<u32>(),(fps*seconds).min(fps*5/2+fps*7/2+fps*9/2));
                assert!(out.iter().all(|x|x.1>=(fps*3).div_ceil(2)));
            }
        }
        let short=vec![make("a",2.),make("b",9.),make("c",2.)];
        assert_eq!(scoped_concise_video_spans(&short,450,30).unwrap(),vec![(0,60),(60,105),(165,60)]);
        assert!(scoped_concise_video_spans(&long[..1],450,30).is_err());
        assert!(scoped_concise_video_spans(&[make("a",1.),make("b",12.)],450,30).is_err());
        assert!(scoped_concise_video_spans(&[make("a",2.),make("b",2.)],450,30).is_err());
        let dup=vec![make("a",10.),make("a",10.)];
        assert!(scoped_concise_video_spans(&dup,450,30).is_err());
        let mut duplicate_source=long.clone();duplicate_source[1].source=duplicate_source[0].source.clone();
        assert!(scoped_concise_video_spans(&duplicate_source,450,30).is_err());
        let mut mixed=long.clone();mixed[1].source.as_mut().unwrap().source_id="pexels:123".into();
        assert!(scoped_concise_video_spans(&mixed,450,30).is_err());
    }

    use super::*;
    #[test]
    fn scoped_photo_plan_uses_all_aliases_without_placeholder_copy(){
        for n in 1..=3{
            for duration in [5.,15.,30.,45.,60.]{
                let plan=scoped_photo_plan("Create a video about Kerala waterfalls",duration,n);
                assert_eq!(plan.title,"Kerala waterfalls");
                assert_eq!(plan.scenes[0].headline,plan.title);
                let alias=plan.scenes.iter().map(|s|s.creative.visual.clone()).collect::<Vec<_>>();
                assert_eq!(alias.iter().collect::<std::collections::HashSet<_>>().len(),n);
                if n>1{assert!(alias.windows(2).all(|p|p[0]!=p[1]));}else{assert_eq!(alias.len(),1);}
                for (k,s) in plan.scenes.iter().enumerate(){
                    assert!(s.detail.is_empty()&&s.creative.sticker.is_empty()&&s.creative.graphic.is_none()&&s.creative.diagram.is_none());
                    if k>0{assert!(s.headline.is_empty());}
                    assert_eq!(s.creative.presentation,ScenePresentation::Clean);
                    assert_eq!(s.creative.effects.fit,"contain");
                    assert!(!s.creative.effects.frame);
                    assert!(s.creative.effects.ambient);
                    s.creative.validate(n).unwrap();
                }
                let total=(duration*30.)as u32;
                let spans=scene_spans(&plan,total);
                assert_eq!(spans[0].0,0);
                assert!(spans.windows(2).all(|p|p[0].0+p[0].1==p[1].0));
                assert_eq!(spans.last().map(|(s,n)|s+n),Some(total));
            }
        }
        let topic="കേരളത്തിലെ വെള്ളച്ചാട്ടങ്ങൾ";
        assert_eq!(scoped_photo_plan(topic,15.,2).title,topic);
    }
    #[test]
    fn native_landscape_format_preserves_default_and_restricts_legacy() {
        let portrait = Project::default();
        assert_eq!(portrait.export_dimensions("720p"), Some((720, 1280)));
        assert_eq!(portrait.export_dimensions("1080p"), Some((1080, 1920)));
        let mut p = Project { width: 1920, height: 1080, ..portrait };
        p.validate().unwrap();
        assert_eq!(p.export_dimensions("720p"), Some((1280, 720)));
        assert_eq!(p.export_dimensions("1080p"), Some((1920, 1080)));
        assert_eq!(p.export_dimensions("2160p"), None);
        let mut clip = Clip::new("Scenes", 0., 2., "A scene");
        p.clips.push(clip.clone());
        assert!(p.validate().is_err());
        clip.presentation = ScenePresentation::Clean;
        p.clips[0] = clip;
        p.validate().unwrap();
        let reset = p.apply(Command::Reset { title: "Classic".into() ,duration: 5.,brief:"".into() }).unwrap();
        assert_eq!((reset.width,reset.height), (1080,1920));
    }
    #[test]
    fn local_cinema_omits_only_redundant_rule_overlays() {
        let brief = "First original fixture. Second beat. End.";
        let cinema = rule_plan_for_cinema(brief);
        assert!(
            cinema
                .scenes
                .iter()
                .all(|s| s.detail.is_empty() && s.creative.sticker.is_empty())
        );
        let classic = rule_plan(brief);
        assert_eq!(classic.scenes[0].creative.sticker, "INTRO");
        assert_eq!(classic.scenes[1].detail, "Second beat");
        let facts = "A deliberately longer supplied sentence has detail beyond the headline. Second beat. End.";
        let cinema = rule_plan_for_cinema(facts);
        assert_eq!(
            cinema.scenes[0].detail,
            "A deliberately longer supplied sentence has detail beyond the headline"
        );
        assert!(cinema.scenes[1].detail.is_empty());
        let short = rule_plan_for_cinema("A quiet observatory.");
        assert!(
            short
                .scenes
                .iter()
                .all(|s| s.detail.is_empty() && s.creative.sticker.is_empty())
        );
        let long = "A longer premise with an extra important detail to preserve";
        let cinema = rule_plan_for_cinema(long);
        assert_eq!(cinema.scenes[1].detail, long);
        assert!(
            cinema
                .scenes
                .iter()
                .enumerate()
                .all(|(k, s)| k == 1 || s.detail.is_empty())
        );
        assert_eq!(
            rule_plan("A quiet observatory").scenes[0].detail,
            "Start with the big idea"
        );
    }
    #[test]
    fn local_scene_split_preserves_decimal_facts() {
        let p =
            rule_plan("Fixture A is 35.5%. Fixture B is 75%. These are supplied synthetic facts.");
        assert_eq!(p.scenes.len(), 3);
        assert_eq!(p.scenes[0].detail, "Fixture A is 35.5%");
        assert_eq!(p.scenes[1].detail, "Fixture B is 75%");
        assert!(p.scenes[0].headline.contains("35.5%"));
    }
    #[test]
    fn panel_geometry_requires_full_bleed_scene_and_stays_within_original_interval(){
        let id="a".repeat(32);let asset=Asset{id:id.clone(),name:"original.webm".into(),kind:"video".into(),url:format!("/media/{id}.webm"),duration:10.,source:None,voiceover:None,efhub_capture:None};
        let mut scene=Clip::new("Scenes",0.,3.,"Subject");scene.presentation=ScenePresentation::Clean;
        let mut clip=Clip::new("Media",0.,2.,"");clip.asset_id=id;clip.source_in=1.;clip.motion="none".into();clip.effects.frame=false;
        clip.effects.foreground_panel=Some(crate::effects::ForegroundPanel::FourFive);
        clip.effects.crop_focus_x=Some(0.4);clip.keyframes.push(Keyframe::new(Property::CropFocusX,0,0.4,keyframes::LINEAR));
        let mut p=Project::default();p.assets.push(asset);p.clips.push(scene.clone());p.clips.push(clip.clone());
        assert!(p.validate().is_ok());let mut legacy=p.clone();legacy.clips[0].presentation=ScenePresentation::Legacy;assert!(legacy.validate().is_err());
        let mut wide=p.clone();wide.width=1920;wide.height=1080;assert!(wide.validate().is_err());
        let mut zoom=p.clone();zoom.clips[1].keyframes.push(Keyframe::new(Property::CropZoom,0,1.,keyframes::LINEAR));assert!(zoom.validate().is_err());
        let mut extended=clip.clone();extended.duration=2.5;
        let result=p.apply(Command::Update{clip:extended}).unwrap();let changed=&result.clips[1];assert!(changed.effects.foreground_panel.is_none()&&changed.effects.crop_focus_x.is_none()&&changed.keyframes.is_empty()&&changed.effects.fit=="contain");
        let trimmed=p.apply(Command::Trim{id:clip.id.clone(),start:0.,end:1.}).unwrap();assert!(trimmed.clips[1].effects.foreground_panel.is_some());
    }
    #[test]
    fn measured_matte_is_inherited_only_within_original_source_interval(){
        let id="a".repeat(32);
        let asset=Asset{id:id.clone(),name:"original.webm".into(),kind:"video".into(),url:format!("/media/{id}.webm"),duration:10.,source:None,voiceover:None,efhub_capture:None};
        let mut clip=Clip::new("Media",0.,2.,"");clip.asset_id=id;clip.source_in=1.;
        clip.effects.active_picture=Some(crate::effects::ActivePicture{top:0.125,bottom:0.875});
        let mut project=Project::default();project.assets.push(asset);project.clips.push(clip.clone());
        assert!(project.validate().is_ok());
        let mut focused=clip.clone();
        focused.effects.crop_focus_x=Some(0.1);focused.effects.crop_focus_y=Some(0.9);
        focused.effects.crop_zoom=Some(1.);
        focused.keyframes=vec![Keyframe::new(Property::CropFocusX,0,0.1,keyframes::LINEAR),
                               Keyframe::new(Property::CropFocusY,30,0.8,keyframes::LINEAR)];
        let focused_project=project.apply(Command::Update{clip:focused.clone()}).unwrap();
        assert!(focused_project.clips[0].effects.active_picture.is_some());
        assert!(focused_project.apply(Command::Split{id:focused.id.clone(),at:1.}).unwrap().clips.iter().all(|c|c.effects.active_picture.is_some()));
        focused.keyframes.push(Keyframe::new(Property::CropZoom,0,1.,keyframes::LINEAR));
        assert!(project.apply(Command::Update{clip:focused}).is_err());
        let split=project.apply(Command::Split{id:clip.id.clone(),at:1.}).unwrap();
        assert!(split.clips.iter().all(|c|c.effects.active_picture.is_some()));
        let mut subset=clip.clone();subset.source_in=1.25;subset.duration=1.;
        assert!(project.apply(Command::Update{clip:subset}).unwrap().clips[0].effects.active_picture.is_some());
        let mut shifted=clip.clone();shifted.start=1.;
        assert!(project.apply(Command::Update{clip:shifted}).unwrap().clips[0].effects.active_picture.is_some());
        let mut extended=clip.clone();extended.duration=3.;
        assert!(project.apply(Command::Update{clip:extended}).unwrap().clips[0].effects.active_picture.is_none());
        let mut moved=clip.clone();moved.source_in=3.;
        assert!(project.apply(Command::Update{clip:moved}).unwrap().clips[0].effects.active_picture.is_none());
        let mut invented=clip.clone();invented.effects.active_picture=Some(crate::effects::ActivePicture{top:0.09,bottom:0.91});
        assert!(project.apply(Command::Update{clip:invented}).is_err());
    }
    #[test]
    fn media_effects_are_validated_and_survive_split() {
        let mut clip = Clip::new("Media", 0., 2., "");
        clip.effects.saturation = 0.35;
        clip.effects.layer = 3;
        let project = Project::default()
            .apply(Command::Add { clip: clip.clone() })
            .unwrap();
        let split = project
            .apply(Command::Split {
                id: clip.id.clone(),
                at: 1.,
            })
            .unwrap();
        assert_eq!(split.clips.len(), 2);
        assert!(split.clips.iter().all(|c| c.effects == clip.effects));
        clip.effects.blur = 21.;
        assert!(
            project
                .apply(Command::Update { clip: clip.clone() })
                .is_err()
        );
        clip.effects.blur = 0.;
        clip.track = "Voice".into();
        assert!(project.apply(Command::Update { clip }).is_err());
        let mut legacy = serde_json::to_value(&project.clips[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("effects");
        let restored: Clip = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.effects, MediaEffects::default());
    }
    #[test]
    fn creative_pacing_covers_exact_frames() {
        let mut p = rule_plan("First. Second. Third.");
        p.scenes[1].creative.weight = 5;
        let spans = scene_spans(&p, 151);
        assert_eq!(spans[0].0, 0);
        assert_eq!(spans[0].1, spans[1].0);
        assert_eq!(spans[2].0 + spans[2].1, 151);
        assert!(spans[1].1 > spans[0].1 * 2);
    }
    #[test]
    fn creative_selection_is_bounded_and_semantic() {
        let a = |name: &str| Asset {
            id: name.into(),
            name: name.into(),
            kind: "image".into(),
            url: String::new(),
            duration: 0.,
            source: None,
            voiceover: None,
            efhub_capture: None,
        };
        let assets = vec![a("forest.jpg"), a("ocean-wave.jpg")];
        let mut scene = rule_plan("Ocean waves. Second. Third.").scenes.remove(0);
        assert_eq!(match_visual(&scene, &assets, 0), Some(1));
        scene.creative.visual = "asset_1".into();
        assert_eq!(match_visual(&scene, &assets, 1), Some(0));
        scene.creative.visual = "asset_3".into();
        assert!(scene.creative.validate(2).is_err());
        scene.creative.visual = "orbit".into();
        assert_eq!(match_visual(&scene, &assets, 0), None);
        assert!(scene.creative.validate(2).is_ok());
    }
    #[test]
    fn invalid_edit_is_atomic() {
        let p = Project::default();
        let c = Clip::new("Graphics", 29., 2., "bad");
        assert!(p.apply(Command::Add { clip: c }).is_err());
        assert_eq!(p.revision, 0)
    }
    #[test]
    fn revision_changes() {
        let p = Project::default();
        let c = Clip::new("Scenes", 0., 2., "good");
        let p = p.apply(Command::Add { clip: c }).unwrap();
        assert_eq!(p.revision, 1);
        assert_eq!(p.clips.len(), 1)
    }
    #[test]
    fn trims_preserve_animated_clip() {
        let mut c = Clip::new("Graphics", 2., 3., "test");
        c.keyframes = vec![
            Keyframe::new(Property::X, 0, 0., crate::keyframes::EASE_OUT),
            Keyframe::new(Property::X, 60, 180., crate::keyframes::LINEAR),
        ];
        let id = c.id.clone();
        let p = Project::default()
            .apply(Command::Add { clip: c.clone() })
            .unwrap();
        let p = p
            .apply(Command::Trim {
                id,
                start: 2.5,
                end: 4.5,
            })
            .unwrap();
        let n = &p.clips[0];
        assert_eq!(n.start, 2.5);
        assert_eq!(n.duration, 2.);
        for frame in 0..=60 {
            let a = crate::keyframes::sample(&c.keyframes, Property::X, 0., (frame + 15) as f64);
            let b = crate::keyframes::sample(&n.keyframes, Property::X, 0., frame as f64);
            assert!((a - b).abs() < 1e-6, "{frame}: {a} {b}")
        }
    }
    #[test]
    fn plan_has_scenes() {
        assert!(rule_plan("hello world").scenes.len() >= 3)
    }
}

/// Bounded single-original duration choices. Exact mode never shortens or
/// combines capacity. Concise permission permits measured alternatives
/// up to fifteen seconds, including individual original capacities.
pub fn coherent_duration_ladder(requested:u32,fps:u32,capacities:&[u32],concise:bool)->Result<Vec<u32>,String>{
 if !matches!(fps,24|25|30|60)||!(1..=3).contains(&capacities.len())||requested<fps*5||capacities.iter().any(|&c|c==0||c>fps*120){return Err("Invalid coherent source duration budget".into())}
 let available=*capacities.iter().max().ok_or("Missing coherent source capacity")?;
 if !concise{return if available>=requested{Ok(vec![requested])}else{Err("No individual original supplies the exact coherent duration".into())};}
 let upper=requested.min(fps*15).min(available);if upper<fps*5{return Err("No individual original supplies five seconds".into())}
 let mut out=vec![upper];
 for &c in capacities{let n=c.min(upper);if n>=fps*5{out.push(n)}}
 for sec in [15,12,10,8,7,6,5]{let n=sec*fps;if n<=upper{out.push(n)}}
 out.sort_unstable_by(|a,b|b.cmp(a));out.dedup();Ok(out)
}
#[cfg(test)]mod coherent_ladder_tests{
 use super::*;
 #[test]fn exact_never_pools_or_shortens(){
  assert_eq!(coherent_duration_ladder(450,30,&[565,322],false).unwrap(),vec![450]);assert!(coherent_duration_ladder(600,30,&[565,322],false).is_err());assert_eq!(coherent_duration_ladder(1800,30,&[1800],false).unwrap(),vec![1800]);
 }
 #[test]fn concise_prefers_longer_and_includes_individual_capacity(){
  assert_eq!(coherent_duration_ladder(450,30,&[565,322],true).unwrap(),vec![450,360,322,300,240,210,180,150]);assert_eq!(coherent_duration_ladder(1800,30,&[565,322],true).unwrap(),vec![450,360,322,300,240,210,180,150]);assert_eq!(coherent_duration_ladder(335,24,&[300,240],true).unwrap(),vec![300,288,240,192,168,144,120]);
  for fps in [24,25,30,60]{let v=coherent_duration_ladder(fps*60,fps,&[fps*50,fps*11+1,fps*5+1],true).unwrap();assert!(v.len()<=10&&v.windows(2).all(|w|w[0]>w[1])&&v.iter().all(|&n|n>=fps*5&&n<=fps*15));}
 }
 #[test]fn invalid_or_insufficient_scope_rejected(){
  for caps in [&[][..],&[0][..],&[149,149][..],&[3601][..],&[150,150,150,150][..]]{assert!(coherent_duration_ladder(450,30,caps,true).is_err());}
  assert!(coherent_duration_ladder(149,30,&[500],true).is_err());assert!(coherent_duration_ladder(450,27,&[500],true).is_err());
 }
}


#[cfg(test)]
mod context_detail_project_tests {
    use super::*;
    use crate::effects::ContextDetail;

    fn setup()->(Project,Clip,Clip) {
        let mut p=Project::default();
        p.duration=8.;
        let mut scene=Clip::new("Scenes",0.,8.,"Scene");
        scene.presentation=ScenePresentation::Cinema;
        let id="11111111111111111111111111111111".to_string();
        let asset=Asset{id:id.clone(),name:"Original".into(),kind:"video".into(),
            url:format!("/media/{id}.webm"),duration:20.,
            source:Some(crate::sources::Provenance{source_id:"commons-video:123".into(),
                title:"Original".into(),author:"Creator".into(),page:"https://example.invalid".into(),
                license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),
            voiceover:None,efhub_capture:None};
        p.assets.push(asset);p.clips.push(scene.clone());
        let mut media=Clip::new("Media",0.,8.,"");
        media.asset_id=id;media.style="media".into();media.motion="none".into();
        media.effects.fit="contain".into();media.effects.ambient=true;media.effects.frame=false;
        media.effects.context_detail=Some(ContextDetail{anchor_offset_frames:120,anchor_frames:120,
            source_aspect:16./9.,focus_x:0.5});
        (p,scene,media)
    }
    fn detail(p:&Project,id:&str)->bool{p.clips.iter().find(|c|c.id==id).is_some_and(|c|c.effects.context_detail.is_some())}

    #[test]
    fn worker_add_validates_exact_geometry_and_public_guard_refuses_new_evidence(){
        let (base,_,media)=setup();
        let add=Command::Add{clip:media.clone()};
        assert!(base.validate_context_detail_edit(&add).is_err());
        let p=base.apply(add).unwrap();
        assert!(detail(&p,&media.id));assert!(p.validate().is_ok());
        let unchanged=Command::Update{clip:media.clone()};assert!(p.validate_context_detail_edit(&unchanged).is_ok());
        let mut invented=media.clone();invented.effects.context_detail.as_mut().unwrap().focus_x=0.51;
        assert!(p.validate_context_detail_edit(&Command::Update{clip:invented.clone()}).is_err());
        assert!(p.apply(Command::Update{clip:invented}).is_err());
        assert!(p.validate_context_detail_edit(&Command::Add{clip:media.clone()}).is_err());
        let mut no_provenance=base.clone();no_provenance.assets[0].source=None;
        assert!(no_provenance.apply(Command::Add{clip:media.clone()}).is_err());
        let mut wrong=base.clone();wrong.assets[0].source.as_mut().unwrap().source_id="commons-video:01".into();
        assert!(wrong.apply(Command::Add{clip:media.clone()}).is_err());
        let mut landscape=base.clone();(landscape.width,landscape.height)=(1920,1080);
        assert!(landscape.apply(Command::Add{clip:media.clone()}).is_err());
        let mut legacy=base.clone();legacy.clips[0].presentation=ScenePresentation::Legacy;
        assert!(legacy.apply(Command::Add{clip:media.clone()}).is_err());
        for (offset,frames) in [(89,151),(120,121),(210,30),(59,181),(u32::MAX,120)]{
            let mut bad=media.clone();let d=bad.effects.context_detail.as_mut().unwrap();d.anchor_offset_frames=offset;d.anchor_frames=frames;
            assert!(base.apply(Command::Add{clip:bad}).is_err());
        }
        let mut bad=media.clone();bad.source_in=0.01;
        assert!(base.apply(Command::Add{clip:bad}).is_err());
        let mut bad=media.clone();bad.scale=1.01;
        assert!(base.apply(Command::Add{clip:bad}).is_err());
        let mut bad=media.clone();bad.opacity=0.99;
        assert!(base.apply(Command::Add{clip:bad}).is_err());
        let mut bad=media.clone();
        bad.keyframes=vec![Keyframe::new(Property::X,0,0.,keyframes::LINEAR)];
        assert!(base.apply(Command::Add{clip:bad}).is_err());
    }

    #[test]
    fn existing_evidence_clears_on_timing_source_fit_split_trim_or_scene_changes() {
        let (base,scene,media)=setup();
        let p=base.apply(Command::Add{clip:media.clone()}).unwrap();
        let mut changed=media.clone();changed.source_in=1.;
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.duration=7.;
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.x=10.;
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.effects.fit="cover".into();changed.effects.ambient=false;
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.effects.blur=1.;
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.effects.saturation=0.8;
        assert!(detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let mut changed=media.clone();changed.effects.context_detail=None;
        assert!(p.validate_context_detail_edit(&Command::Update{clip:changed.clone()}).is_ok());
        assert!(!detail(&p.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let split=p.apply(Command::Split{id:media.id.clone(),at:4.}).unwrap();
        assert!(split.clips.iter().all(|c|c.effects.context_detail.is_none()));
        let trim=p.apply(Command::Trim{id:media.id.clone(),start:0.,end:7.}).unwrap();
        assert!(!detail(&trim,&media.id));
        let mut replacement=p.assets[0].clone();replacement.id="22222222222222222222222222222222".into();
        replacement.url=format!("/media/{}.webm",replacement.id);
        replacement.source.as_mut().unwrap().source_id="commons-video:124".into();
        let mut changed=media.clone();changed.asset_id=replacement.id.clone();
        let with_asset=p.apply(Command::AddAsset{asset:replacement}).unwrap();
        assert!(!detail(&with_asset.apply(Command::Update{clip:changed}).unwrap(),&media.id));
        let another=Clip::new("Media",0.,1.,"Overlay");
        assert!(!detail(&p.apply(Command::Add{clip:another}).unwrap(),&media.id));
        let mut changed_scene=scene.clone();changed_scene.presentation=ScenePresentation::Legacy;
        assert!(!detail(&p.apply(Command::Update{clip:changed_scene}).unwrap(),&media.id));
        let split_scene=p.apply(Command::Split{id:scene.id.clone(),at:4.}).unwrap();
        assert!(!detail(&split_scene,&media.id));
        let removed=p.apply(Command::Remove{id:scene.id}).unwrap();assert!(!detail(&removed,&media.id));
    }
}
