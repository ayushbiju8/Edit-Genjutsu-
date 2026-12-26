//! Durable local workspace. One atomic JSON transaction stores the active
//! project and its bounded undo/redo stacks; no database or media duplication.
use crate::model::Project;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const HISTORY_LIMIT: usize = 64;
const FIRST: &str = "00000000000000000000000000000001";

#[derive(Clone, Debug, Deserialize)]
pub struct Saved {
    pub label: String,
    pub project: Project,
    #[serde(default)]
    pub history: Vec<Project>,
    #[serde(default)]
    pub redo: Vec<Project>,
}
#[derive(Serialize)]
struct SaveRef<'a> {
    label: &'a str,
    project: &'a Project,
    history: &'a [Project],
    redo: &'a [Project],
}
#[derive(Serialize, Deserialize)]
struct Active {
    id: String,
}
#[derive(Serialize)]
pub struct Summary {
    pub id: String,
    pub label: String,
    pub title: String,
    pub duration: f64,
}
#[derive(Deserialize)]
struct SummaryRead {
    label: String,
    project: ProjectSummaryRead,
}
#[derive(Deserialize)]
struct ProjectSummaryRead {
    title: String,
    duration: f64,
}
fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn path(root: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Invalid project ID".into());
    }
    Ok(root.join("projects").join(format!("{id}.json")))
}
fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_reader(std::io::BufReader::new(f))
        .map_err(|e| format!("{}: {e}", path.display()))
}
/// File contents are synchronized before rename, then the directory entry
/// is synchronized. A failure before rename leaves the last complete save
/// untouched. Unique temp names avoid accidentally overwriting a stale file.
fn atomic_write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid save path")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".save-{}.tmp", Uuid::new_v4().simple()));
    let result = (|| -> Result<(), String> {
        let f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let mut w = BufWriter::new(f);
        serde_json::to_writer(&mut w, value).map_err(|e| e.to_string())?;
        w.flush().map_err(|e| e.to_string())?;
        w.get_ref().sync_all().map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        // The rename is already visible. Do not report failure after rename
        // (which would leave callers' in-memory state behind committed disk).
        if let Err(e) = File::open(parent).and_then(|d| d.sync_all()) {
            eprintln!("Project saved, directory sync unavailable: {e}");
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn label(input: &str) -> Result<String, String> {
    let value = input.trim();
    if value.is_empty() || value.chars().count() > 80 || value.chars().any(char::is_control) {
        return Err("Choose a project name of 1–80 characters".into());
    }
    Ok(value.into())
}
pub fn save(
    root: &Path,
    id: &str,
    label: &str,
    project: &Project,
    history: &[Project],
    redo: &[Project],
) -> Result<(), String> {
    atomic_write(
        &path(root, id)?,
        &SaveRef {
            label,
            project,
            history,
            redo,
        },
    )
}
pub fn load(root: &Path, id: &str) -> Result<Saved, String> {
    let mut s: Saved = read(&path(root, id)?)?;
    label(&s.label)?;
    s.project.validate()?;
    for p in s.history.iter().chain(s.redo.iter()) {
        p.validate()?;
    }
    bound(&mut s.history);
    bound(&mut s.redo);
    Ok(s)
}
pub fn set_active(root: &Path, id: &str) -> Result<(), String> {
    path(root, id)?;
    atomic_write(&root.join("active.json"), &Active { id: id.into() })
}
pub fn open(root: &Path) -> Result<(String, Saved), String> {
    fs::create_dir_all(root.join("projects")).map_err(|e| e.to_string())?;
    let manifest = root.join("active.json");
    if manifest.exists() {
        let active: Active = read(&manifest)?;
        return Ok((active.id.clone(), load(root, &active.id)?));
    }
    // Migration is repeatable if startup was interrupted between writing the
    // first document and active.json. Never delete/modify the original file.
    let id = FIRST.to_string();
    if !path(root, &id)?.exists() {
        let legacy = root.join("project.json");
        let p: Project = if legacy.exists() {
            read(&legacy)?
        } else {
            Project::default()
        };
        p.validate()?;
        let name = label(&p.title).unwrap_or_else(|_| "Untitled Reel".into());
        save(root, &id, &name, &p, &[], &[])?;
    }
    let s = load(root, &id)?;
    set_active(root, &id)?;
    Ok((id, s))
}
pub fn create(root: &Path, name: &str, revision: u64) -> Result<(String, Saved), String> {
    let name = label(name)?;
    let id = Uuid::new_v4().simple().to_string();
    let p = Project {
        title: name.clone(),
        revision,
        ..Project::default()
    };
    save(root, &id, &name, &p, &[], &[])?;
    Ok((
        id,
        Saved {
            label: name,
            project: p,
            history: vec![],
            redo: vec![],
        },
    ))
}
pub fn list(root: &Path) -> Result<Vec<Summary>, String> {
    let mut out = vec![];
    for dir in fs::read_dir(root.join("projects")).map_err(|e| e.to_string())? {
        let file = dir.map_err(|e| e.to_string())?.path();
        let Some(id) = file.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        if file.extension().and_then(|s| s.to_str()) != Some("json") || !valid_id(id) {
            continue;
        }
        let s: SummaryRead = read(&file)?;
        out.push(Summary {
            id: id.into(),
            label: s.label,
            title: s.project.title,
            duration: s.project.duration,
        });
    }
    out.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}
pub fn bound(stack: &mut Vec<Project>) {
    let extra = stack.len().saturating_sub(HISTORY_LIMIT);
    if extra > 0 {
        stack.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_caption_boundary_survives_disk_restart() {
        let root =
            std::env::temp_dir().join(format!("eg-frame-boundary-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).unwrap();
        let (id, mut saved) = create(&root, "Frame boundary", 1).unwrap();
        let start = 7.0 / 30.0;
        let mut clip = crate::model::Clip::new("Captions", start, 13.0 / 30.0, "The quick");
        clip.motion = "none".into();
        saved.project.clips.push(clip.clone());
        saved.history.push(saved.project.clone());
        save(
            &root,
            &id,
            &saved.label,
            &saved.project,
            &saved.history,
            &[],
        )
        .unwrap();
        let restored = load(&root, &id).unwrap();
        assert_eq!(
            restored.project.clips[0].start.to_bits(),
            clip.start.to_bits()
        );
        assert_eq!(
            restored.project.clips[0].duration.to_bits(),
            clip.duration.to_bits()
        );
        assert_eq!(
            restored.history[0].clips[0].start.to_bits(),
            clip.start.to_bits()
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn migration_and_isolated_roundtrip() {
        let root =
            std::env::temp_dir().join(format!("eg-project-test-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).unwrap();
        let legacy = Project {
            title: "Migrated".into(),
            revision: 5,
            ..Project::default()
        };
        let bytes = serde_json::to_vec(&legacy).unwrap();
        fs::write(root.join("project.json"), &bytes).unwrap();
        let (first, first_saved) = open(&root).unwrap();
        assert_eq!(first_saved.project, legacy);
        let (second, mut saved) = create(&root, "New reel", 6).unwrap();
        assert_ne!(first, second);
        saved.history.push(saved.project.clone());
        saved.project.title = "Changed".into();
        saved.project.revision += 1;
        save(
            &root,
            &second,
            &saved.label,
            &saved.project,
            &saved.history,
            &saved.redo,
        )
        .unwrap();
        set_active(&root, &second).unwrap();
        let (active, restored) = open(&root).unwrap();
        assert_eq!(active, second);
        assert_eq!(restored.history.len(), 1);
        assert_eq!(restored.project.title, "Changed");
        assert_eq!(load(&root, &first).unwrap().project, legacy);
        assert_eq!(list(&root).unwrap().len(), 2);
        assert!(load(&root, "../active").is_err());
        assert_eq!(fs::read(root.join("project.json")).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }
}
