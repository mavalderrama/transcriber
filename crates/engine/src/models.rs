//! The models: the ones offered and the ones added, and keeping them in a folder of the user's choice.
use crate::files;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;
use transcribe_cpp::{Feature, Model as Engine, ModelOptions, Role, TimestampKind};

/// Where a download comes from: one revision of a Hugging Face repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    pub repo: String,
    pub revision: String,
    pub path: String,
    pub sha256: String,
}

/// How finely a model says when things were said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Times {
    /// Each word.
    Word,
    /// Pieces of words, which words are put together from.
    Token,
    /// Sentences: words are placed by their length.
    Segment,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// What it's for, in Spanish and English.
    pub about: Option<(String, String)>,
    pub file: String,
    pub bytes: u64,
    pub origin: Option<Origin>,
    pub license: Option<String>,
    pub languages: Vec<String>,
    /// It can tell the language by itself.
    pub detects: bool,
    pub times: Times,
    /// It can leave out fillers and repetitions.
    pub clean: bool,
    /// Wrong words in Spanish (FLEURS), in percent.
    pub error_es: Option<f32>,
    /// Times real time, on an M4 Max's GPU.
    pub speed: Option<f32>,
}

impl Model {
    /// Smaller and a little less accurate than the usual file of the same model.
    pub fn is_small(&self) -> bool {
        self.id.ends_with("/Q4_K_M")
    }

    /// Put there by the user, rather than offered.
    pub fn is_added(&self) -> bool {
        self.id.starts_with("added/")
    }
}

pub const DEFAULT: &str = "cohere-transcribe-2.0-nano/Q8_0";
pub const VOICE: &str = "voice";

#[derive(Deserialize)]
struct Offered {
    id: String,
    name: String,
    about: About,
    repo: String,
    revision: String,
    license: String,
    languages: Vec<String>,
    detects: bool,
    times: Times,
    clean: bool,
    error_es: Option<f32>,
    speed: Option<f32>,
    files: Vec<OfferedFile>,
}

#[derive(Deserialize)]
struct About {
    es: String,
    en: String,
}

#[derive(Deserialize)]
struct OfferedFile {
    quant: String,
    file: String,
    bytes: u64,
    sha256: String,
}

/// The speech models offered, the usual file of each before its small one.
pub static CATALOG: LazyLock<Vec<Model>> = LazyLock::new(|| {
    let offered: Vec<Offered> =
        serde_json::from_str(include_str!("../assets/catalog.json")).expect("checked by a test");
    offered
        .into_iter()
        .flat_map(|m| {
            let model = move |f: OfferedFile| Model {
                id: format!("{}/{}", m.id, f.quant),
                name: if f.quant == "Q8_0" { m.name.clone() } else { format!("{} (Q4)", m.name) },
                about: Some((m.about.es.clone(), m.about.en.clone())),
                file: f.file.clone(),
                bytes: f.bytes,
                origin: Some(Origin {
                    repo: m.repo.clone(),
                    revision: m.revision.clone(),
                    path: f.file,
                    sha256: f.sha256,
                }),
                license: Some(m.license.clone()),
                languages: m.languages.clone(),
                detects: m.detects,
                times: m.times,
                clean: m.clean,
                error_es: m.error_es,
                speed: m.speed,
            };
            m.files.into_iter().map(model).collect::<Vec<_>>()
        })
        .collect()
});

/// Tells speakers apart; not a speech model.
static VOICE_MODEL: LazyLock<Model> = LazyLock::new(|| Model {
    id: VOICE.into(),
    name: "WeSpeaker".into(),
    about: Some(("Distingue a los hablantes".into(), "Tells speakers apart".into())),
    file: "voxceleb_resnet34_LM.onnx".into(),
    bytes: 26_530_309,
    origin: Some(Origin {
        repo: "Wespeaker/wespeaker-voxceleb-resnet34-LM".into(),
        revision: "f0c48c298fd835726c27956a5d617bad7115627e".into(),
        path: "voxceleb_resnet34_LM.onnx".into(),
        sha256: "7bb2f06e9df17cdf1ef14ee8a15ab08ed28e8d0ef5054ee135741560df2ec068".into(),
    }),
    license: Some("CC-BY-4.0".into()),
    languages: vec![],
    detects: false,
    times: Times::None,
    clean: false,
    error_es: None,
    speed: None,
});

/// The id used now for one saved by an earlier version.
pub fn current_id(id: &str) -> String {
    match id {
        "NanoQ8" => DEFAULT,
        "NanoQ4" => "cohere-transcribe-2.0-nano/Q4_K_M",
        "LargeQ8" => "cohere-transcribe-2.0/Q8_0",
        "LargeQ4" => "cohere-transcribe-2.0/Q4_K_M",
        "Voice" => VOICE,
        other => other,
    }
    .into()
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// `None` for the usual one, in the app's own folder.
    folder: Option<PathBuf>,
    added: Vec<Model>,
}

/// The models on this Mac.
pub struct Store {
    home: PathBuf,
    kept: Mutex<Kept>,
}

static STORE: LazyLock<Store> = LazyLock::new(|| Store::open(files::folder()));

pub fn store() -> &'static Store {
    &STORE
}

const INDEX: &str = "models.json";

/// Progress of something slow: bytes done and in all. Returning false cancels it.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

impl Store {
    pub fn open(home: PathBuf) -> Self {
        let kept = fs::read(home.join(INDEX)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { home, kept: Mutex::new(kept) }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, kept: &Kept) -> Result<()> {
        files::write(&self.home.join(INDEX), &serde_json::to_vec_pretty(kept)?)
    }

    pub fn usual_folder(&self) -> PathBuf {
        self.home.join("models")
    }

    pub fn folder(&self) -> PathBuf {
        self.kept().folder.clone().unwrap_or_else(|| self.usual_folder())
    }

    /// False if the folder chosen isn't there, as when its disk isn't connected.
    pub fn is_available(&self) -> bool {
        self.kept().folder.as_ref().is_none_or(|f| f.is_dir())
    }

    /// Every speech model, offered or added.
    pub fn speech(&self) -> Vec<Model> {
        CATALOG.iter().cloned().chain(self.kept().added.iter().cloned()).collect()
    }

    pub fn find(&self, id: &str) -> Option<Model> {
        if id == VOICE {
            return Some(VOICE_MODEL.clone());
        }
        CATALOG.iter().find(|m| m.id == id).cloned().or_else(|| self.kept().added.iter().find(|m| m.id == id).cloned())
    }

    pub fn path(&self, model: &Model) -> PathBuf {
        self.folder().join(&model.file)
    }

    /// Files only get their final name once verified, so the size is enough to check here.
    pub fn is_stored(&self, model: &Model) -> bool {
        fs::metadata(self.path(model)).is_ok_and(|m| m.len() == model.bytes)
    }

    fn ready_folder(&self) -> Result<PathBuf> {
        ensure!(self.is_available(), "the models' folder isn't there: {}", self.folder().display());
        let folder = self.folder();
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// Deletes a model's file, and forgets the model if it was added.
    pub fn delete(&self, model: &Model) -> Result<()> {
        ensure!(self.is_available(), "the models' folder isn't there: {}", self.folder().display());
        for path in [self.path(model), partial(&self.path(model))] {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let mut kept = self.kept();
        kept.added.retain(|m| m.id != model.id);
        self.save(&kept)
    }

    /// Downloads a model, carrying on from an interrupted attempt. What was downloaded is kept if cancelled.
    pub fn download(&self, model: &Model, progress: Progress) -> Result<()> {
        let origin = model.origin.as_ref().context("this model has nowhere to be downloaded from")?;
        let folder = self.ready_folder()?;
        let free = free_space(&folder);
        ensure!(free.is_none_or(|f| f > model.bytes), "there isn't enough space in {}", folder.display());
        let url = format!("https://huggingface.co/{}/resolve/{}/{}", origin.repo, origin.revision, origin.path);
        let path = self.path(model);
        fetch(&url, model.bytes, &origin.sha256, &partial(&path), &path, &mut |n| progress(n, model.bytes))
    }

    /// Downloads a file found on Hugging Face, and adds it if it's a speech model the engine knows.
    pub fn add_from_hub(&self, found: &HubFile, progress: Progress) -> Result<Model> {
        let offered = CATALOG.iter().find(|m| m.origin.as_ref().is_some_and(|o| o.sha256 == found.origin.sha256));
        if let Some(model) = offered {
            self.download(model, progress)?;
            return Ok(model.clone());
        }
        let folder = self.ready_folder()?;
        let name = free_name(&folder, base_name(&found.origin.path));
        let unknown = Model { bytes: found.bytes, origin: Some(found.origin.clone()), ..unknown(&name) };
        self.download(&unknown, progress)?;
        self.admit(unknown).inspect_err(|_| drop(fs::remove_file(folder.join(&name))))
    }

    /// Copies a file into the folder and adds it, if it's a speech model the engine knows. The original stays.
    pub fn import(&self, from: &Path, progress: Progress) -> Result<Model> {
        let details = inspect(from)?;
        let folder = self.ready_folder()?;
        let bytes = fs::metadata(from)?.len();
        let name = base_name(from.to_str().context("the file's name isn't valid text")?);
        let known = self.speech().into_iter().find(|m| m.file == name && m.bytes == bytes);
        if let Some(model) = known.filter(|m| self.is_stored(m)) {
            return Ok(model);
        }
        if from.parent() != Some(folder.as_path()) {
            ensure!(free_space(&folder).is_none_or(|f| f > bytes), "there isn't enough space in {}", folder.display());
        }
        let name = free_name(&folder, name);
        copy(from, &folder.join(&name), &mut |n| progress(n, bytes))?;
        self.add(Model { bytes, ..unknown(&name) }, details)
    }

    fn admit(&self, model: Model) -> Result<Model> {
        let details = inspect(&self.path(&model))?;
        self.add(model, details)
    }

    fn add(&self, model: Model, d: Details) -> Result<Model> {
        let model = Model { languages: d.languages, detects: d.detects, times: d.times, clean: d.clean, ..model };
        let mut kept = self.kept();
        kept.added.retain(|m| m.id != model.id);
        kept.added.push(model.clone());
        self.save(&kept)?;
        Ok(model)
    }

    /// Adds the speech models in the folder that aren't known yet. Returns how many.
    pub fn scan(&self) -> usize {
        let folder = self.folder();
        let known: Vec<String> = self.speech().into_iter().map(|m| m.file).collect();
        let files = fs::read_dir(&folder).into_iter().flatten().flatten().map(|f| f.path());
        files
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf")))
            .filter_map(|p| {
                let name = p.file_name()?.to_str().filter(|n| !known.iter().any(|k| k == n))?.to_owned();
                let bytes = fs::metadata(&p).ok()?.len();
                self.admit(Model { bytes, ..unknown(&name) }).ok()
            })
            .count()
    }

    /// Uses another folder (`None`: the usual one), moving the models there if asked. Nothing is deleted from the old
    /// one until everything is in the new one and checked; cancelling leaves things as they were.
    pub fn change_folder(&self, to: Option<PathBuf>, bring: bool, progress: Progress) -> Result<()> {
        let (from, new) = (self.folder(), to.clone().unwrap_or_else(|| self.usual_folder()));
        if to.is_none() {
            fs::create_dir_all(&new)?;
        }
        ensure!(new.is_dir(), "that folder isn't there: {}", new.display());
        let probe = new.join(".transcriber-probe");
        fs::write(&probe, b"").with_context(|| format!("can't write in {}", new.display()))?;
        fs::remove_file(&probe)?;
        if fs::canonicalize(&from).ok() == fs::canonicalize(&new).ok() {
            return self.use_folder(to);
        }
        let mut moved = vec![];
        if bring && from.is_dir() {
            self.scan(); // one put there by hand comes too
            let all = self.speech().into_iter().chain([VOICE_MODEL.clone()]).filter(|m| self.is_stored(m));
            let all: Vec<Model> = all.filter(|m| !new.join(&m.file).exists()).collect();
            let total: u64 = all.iter().map(|m| m.bytes).sum();
            let elsewhere = !same_disk(&new, &from)?;
            ensure!(
                !elsewhere || free_space(&new).is_none_or(|f| f > total),
                "there isn't enough space in {}",
                new.display()
            );
            let mut done = 0;
            for m in &all {
                let (old, path) = (from.join(&m.file), new.join(&m.file));
                // on the same disk, a second name for the same file is instant and can't go wrong
                let result = match fs::hard_link(&old, &path) {
                    Ok(()) => Ok(()),
                    Err(_) => copy(&old, &path, &mut |n| progress(done + n, total)),
                };
                if let Err(e) = result {
                    moved.iter().for_each(|(_, new): &(PathBuf, PathBuf)| drop(fs::remove_file(new)));
                    return Err(e);
                }
                moved.push((old, path));
                done += m.bytes;
            }
        }
        self.use_folder(to)?;
        for (old, _) in moved {
            let _ = fs::remove_file(old);
        }
        self.scan();
        Ok(())
    }

    fn use_folder(&self, to: Option<PathBuf>) -> Result<()> {
        let mut kept = self.kept();
        kept.folder = to;
        self.save(&kept)
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn partial(path: &Path) -> PathBuf {
    path.with_extension("partial")
}

/// A name not taken in the folder: "x.gguf", "x 2.gguf"…
fn free_name(folder: &Path, name: &str) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "gguf"));
    (1..)
        .map(|n| if n == 1 { name.to_owned() } else { format!("{stem} {n}.{extension}") })
        .find(|n| !folder.join(n).exists())
        .expect("there are numbers enough")
}

fn unknown(file: &str) -> Model {
    Model {
        id: format!("added/{file}"),
        name: file.trim_end_matches(".gguf").into(),
        about: None,
        file: file.into(),
        bytes: 0,
        origin: None,
        license: None,
        languages: vec![],
        detects: false,
        times: Times::None,
        clean: false,
        error_es: None,
        speed: None,
    }
}

/// What the engine says of a file.
#[derive(Debug)]
struct Details {
    languages: Vec<String>,
    detects: bool,
    times: Times,
    clean: bool,
}

pub(crate) fn times_of(kind: TimestampKind) -> Times {
    match kind {
        TimestampKind::Word => Times::Word,
        TimestampKind::Token => Times::Token,
        TimestampKind::Segment => Times::Segment,
        _ => Times::None,
    }
}

/// Reads a model's header, without loading it.
fn inspect(path: &Path) -> Result<Details> {
    let mut magic = [0; 4];
    File::open(path).with_context(|| format!("can't open {}", path.display()))?.read_exact(&mut magic).ok();
    ensure!(&magic == b"GGUF", "this isn't a GGUF file");
    crate::device::devices(); // which has the engine ready
    let options = ModelOptions { metadata_only: true, ..Default::default() };
    let model = Engine::load_with(path, &options).context("transcribe.cpp doesn't know this kind of model")?;
    ensure!(model.roles().contains(Role::Asr), "this model doesn't transcribe");
    let caps = model.capabilities()?;
    Ok(Details {
        languages: caps.languages,
        detects: caps.supports_language_detect,
        times: times_of(caps.max_timestamp_kind),
        clean: model.supports(Feature::TranscriptStyle),
    })
}

/// Whether two folders are on the same disk, so that moving between them takes no space.
#[cfg(unix)]
fn same_disk(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::metadata(a)?.dev() == fs::metadata(b)?.dev())
}

/// Whether two folders are on the same disk, so that moving between them takes no space.
#[cfg(windows)]
fn same_disk(a: &Path, b: &Path) -> std::io::Result<bool> {
    let disk =
        |p: &Path| fs::canonicalize(p).map(|p| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase()));
    Ok(disk(a)? == disk(b)?)
}

/// The space left where a folder is.
#[cfg(windows)]
pub fn free_space(folder: &Path) -> Option<u64> {
    let path = windows::core::HSTRING::from(folder);
    let mut free = 0u64;
    // SAFETY: the call reads the path and writes the one number asked for.
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&path, Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The space left where a folder is.
#[cfg(unix)]
pub fn free_space(folder: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(folder.to_str()?).ok()?;
    // SAFETY: an all-zero statfs is valid; the call reads the path and writes the struct.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        (libc::statfs(path.as_ptr(), &mut s) == 0).then(|| s.f_bavail * u64::from(s.f_bsize))
    }
}

fn hex(hash: impl AsRef<[u8]>) -> String {
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Copies a file and reads it back to check it. The copy gets its name only once it's right.
fn copy(from: &Path, to: &Path, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    let partial = partial(to);
    let result = copy_to(from, &partial, progress).and_then(|()| Ok(fs::rename(&partial, to)?));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn copy_to(from: &Path, to: &Path, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    let (mut input, mut out) = (File::open(from)?, File::create(to)?);
    let (mut hash, mut buffer, mut done) = (Sha256::new(), vec![0; 1 << 20], 0);
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).context("couldn't write the copy")?;
        done += n as u64;
        ensure!(progress(done), "cancelled");
    }
    out.sync_all()?;
    let mut back = Sha256::new();
    std::io::copy(&mut File::open(to)?, &mut back)?;
    ensure!(hash.finalize() == back.finalize(), "the copy came out damaged");
    Ok(())
}

fn fetch(
    url: &str,
    bytes: u64,
    sha256: &str,
    partial: &Path,
    path: &Path,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut have = 0;
    if let Ok(mut f) = File::open(partial) {
        have = std::io::copy(&mut f, &mut hash)?;
        if have > bytes {
            (have, hash) = (0, Sha256::new());
        }
    }
    if have < bytes {
        let mut request = agent().get(url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let response = request.call().with_context(|| format!("couldn't download from {url}"))?;
        let resumed = response.status() == 206;
        if !resumed {
            (have, hash) = (0, Sha256::new());
        }
        let mut out = OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(partial)?;
        let mut body = response.into_body().into_reader();
        let mut buffer = vec![0; 1 << 18];
        loop {
            let n = body.read(&mut buffer).context("the download was interrupted")?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).context("couldn't save the download")?;
            hash.update(&buffer[..n]);
            have += n as u64;
            if !progress(have) {
                bail!("cancelled");
            }
        }
        out.sync_all()?;
    }
    if have < bytes {
        bail!("the download was interrupted");
    }
    if hex(hash.finalize()) != sha256 {
        fs::remove_file(partial)?;
        bail!("the downloaded file is damaged; try again");
    }
    fs::rename(partial, path)?;
    Ok(())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .into()
}

// ---- Hugging Face

/// A model file in a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct HubFile {
    pub origin: Origin,
    pub bytes: u64,
}

impl HubFile {
    pub fn name(&self) -> &str {
        base_name(&self.origin.path)
    }
}

/// The repository, revision and file that an address names: a page's address, a file's, or just "owner/name".
fn read_address(address: &str) -> Option<(String, Option<String>, Option<String>)> {
    let address = address.trim().split(['?', '#']).next()?;
    let rest = ["https://huggingface.co/", "http://huggingface.co/", "https://hf.co/", "huggingface.co/"]
        .iter()
        .find_map(|p| address.strip_prefix(p))
        .or_else(|| (!address.contains("://")).then_some(address))?;
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    let fine = |s: &&str| s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !s.starts_with('.');
    let (owner, name) = (parts.first().filter(|s| fine(s))?, parts.get(1).filter(|s| fine(s))?);
    if ["datasets", "spaces"].contains(owner) {
        return None;
    }
    let repo = format!("{owner}/{name}");
    match parts.get(2..) {
        Some(["blob" | "resolve", revision, file @ ..]) if !file.is_empty() => {
            Some((repo, Some(revision.to_string()), Some(file.join("/"))))
        }
        Some(["tree", revision, ..]) => Some((repo, Some(revision.to_string()), None)),
        _ => Some((repo, None, None)),
    }
}

#[derive(Deserialize)]
struct Repository {
    sha: String,
    #[serde(default)]
    siblings: Vec<Sibling>,
}

#[derive(Deserialize)]
struct Sibling {
    rfilename: String,
    size: Option<u64>,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    sha256: String,
}

/// The GGUF files that an address leads to, the smallest first.
pub fn look_up(address: &str) -> Result<Vec<HubFile>> {
    let (repo, revision, file) = read_address(address).context("that isn't the address of a Hugging Face model")?;
    let revision = revision.map(|r| format!("/revision/{r}")).unwrap_or_default();
    let url = format!("https://huggingface.co/api/models/{repo}{revision}?blobs=true");
    let found = match agent().get(&url).call() {
        Err(ureq::Error::StatusCode(401 | 403 | 404)) => bail!("{repo} isn't there, or isn't public"),
        other => other?.into_body().with_config().limit(16 << 20).read_to_string()?,
    };
    gguf_files(&repo, &found, file.as_deref())
}

fn gguf_files(repo: &str, json: &str, file: Option<&str>) -> Result<Vec<HubFile>> {
    let found: Repository = serde_json::from_str(json)?;
    let mut all: Vec<HubFile> = found
        .siblings
        .into_iter()
        .filter(|s| file.map_or(s.rfilename.to_lowercase().ends_with(".gguf"), |f| s.rfilename == f))
        .filter_map(|s| {
            let sha256 = s.lfs?.sha256;
            let origin = Origin { repo: repo.into(), revision: found.sha.clone(), path: s.rfilename, sha256 };
            Some(HubFile { origin, bytes: s.size? })
        })
        .collect();
    ensure!(!all.is_empty(), "{repo} has no GGUF files");
    all.sort_by_key(|f| f.bytes);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// Serves `body` with range support, for as many requests as given; returns the address.
    fn serve(body: Vec<u8>, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let mut stream = stream.unwrap();
                let mut from = 0;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(r) = line.strip_prefix("range: bytes=") {
                        from = r.trim_end_matches('-').parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let rest = &body[from..];
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(rest));
            }
        });
        url
    }

    fn sha(body: &[u8]) -> String {
        hex(Sha256::digest(body))
    }

    #[test]
    fn a_cancelled_download_carries_on_and_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let (partial, path) = (dir.path().join("m.partial"), dir.path().join("m"));
        let body: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let url = serve(body.clone(), 2);
        let get = |p: &mut dyn FnMut(u64) -> bool| fetch(&url, body.len() as u64, &sha(&body), &partial, &path, p);
        assert!(get(&mut |n| n < 1_000_000).is_err());
        assert!(!path.exists());
        let kept = fs::metadata(&partial).unwrap().len();
        let mut first = 0;
        get(&mut |n| {
            first = if first == 0 { n } else { first };
            true
        })
        .unwrap();
        assert!(first > kept);
        assert_eq!(fs::read(&path).unwrap(), body);
    }

    #[test]
    fn a_damaged_file_is_thrown_away() {
        let dir = tempfile::tempdir().unwrap();
        let (partial, path) = (dir.path().join("m.partial"), dir.path().join("m"));
        let url = serve(vec![1; 1000], 1);
        let e = fetch(&url, 1000, &sha(b"other"), &partial, &path, &mut |_| true).unwrap_err();
        assert!(e.to_string().contains("damaged"));
        assert!(!path.exists() && !partial.exists());
    }

    #[test]
    fn the_catalog_is_sound() {
        assert!(CATALOG.len() > 20);
        assert!(CATALOG.iter().any(|m| m.id == DEFAULT && m.times == Times::Word && m.clean));
        for (i, m) in CATALOG.iter().enumerate() {
            let o = m.origin.as_ref().unwrap();
            assert!(
                o.sha256.len() == 64 && o.revision.len() == 40 && m.bytes > 1 << 20 && !m.file.contains('/'),
                "{m:?}"
            );
            assert!(!m.languages.is_empty() && CATALOG[..i].iter().all(|n| n.id != m.id && n.file != m.file), "{m:?}");
            assert!(m.languages.iter().all(|l| transcriber_core::language::name(l).is_some()), "{:?}", m.languages);
        }
        for old in ["NanoQ8", "NanoQ4", "LargeQ8", "LargeQ4"] {
            assert!(CATALOG.iter().any(|m| m.id == current_id(old)));
        }
    }

    /// A store with two "models" of a few bytes in it.
    fn store() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path().join("home"));
        let folder = store.ready_folder().unwrap();
        for (name, n) in [("a.gguf", 3 << 20), ("b.gguf", 1000)] {
            fs::write(folder.join(name), vec![7; n]).unwrap();
            store.kept().added.push(Model { bytes: n as u64, ..unknown(name) });
        }
        (home, store)
    }

    fn stored(s: &Store) -> Vec<String> {
        s.speech().into_iter().filter(|m| s.is_stored(m)).map(|m| m.file).collect()
    }

    #[test]
    fn models_move_to_another_folder_and_stay_known() {
        let (home, s) = store();
        let (old, new) = (s.folder(), home.path().join("new"));
        assert!(s.change_folder(Some(new.clone()), true, &mut |_, _| true).is_err()); // not there
        fs::create_dir(&new).unwrap();
        s.change_folder(Some(new.clone()), true, &mut |_, _| true).unwrap();
        assert_eq!((s.folder(), stored(&s)), (new.clone(), vec!["a.gguf".into(), "b.gguf".into()]));
        assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
        // and a new start finds them
        let again = Store::open(home.path().join("home"));
        assert_eq!(stored(&again).len(), 2);
        // the disk goes: nothing is stored, nothing is made in its place
        fs::rename(&new, home.path().join("gone")).unwrap();
        assert!(!again.is_available() && stored(&again).is_empty());
        let m = again.find("added/a.gguf").unwrap();
        assert!(again.delete(&m).is_err() && again.ready_folder().is_err() && !new.exists());
    }

    #[test]
    fn models_can_stay_behind() {
        let (home, s) = store();
        let (old, new) = (s.folder(), home.path().join("new"));
        fs::create_dir(&new).unwrap();
        s.change_folder(Some(new), false, &mut |_, _| true).unwrap();
        assert!(stored(&s).is_empty());
        assert_eq!(fs::read_dir(old).unwrap().count(), 2);
        s.change_folder(None, true, &mut |_, _| true).unwrap();
        assert_eq!(stored(&s).len(), 2);
    }

    #[test]
    fn a_cancelled_copy_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.gguf"), dir.path().join("c.gguf"));
        fs::write(&from, vec![7; 3 << 20]).unwrap();
        assert!(copy(&from, &to, &mut |n| n < 2 << 20).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        copy(&from, &to, &mut |_| true).unwrap();
        assert_eq!(fs::read(&to).unwrap(), fs::read(&from).unwrap());
    }

    #[test]
    fn what_is_not_a_model_is_refused() {
        let (home, s) = store();
        let text = home.path().join("notes.gguf");
        fs::write(&text, b"hello").unwrap();
        assert!(s.import(&text, &mut |_, _| true).unwrap_err().to_string().contains("GGUF"));
        fs::write(&text, b"GGUF\x03\0\0\0 and then rubbish that goes on for a while").unwrap();
        assert!(s.import(&text, &mut |_, _| true).is_err());
        assert_eq!((s.speech().len(), s.scan()), (CATALOG.len() + 2, 0));
    }

    #[test]
    fn names_do_not_clash() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.gguf"), b"").unwrap();
        assert_eq!(free_name(dir.path(), "a.gguf"), "a 2.gguf");
        assert_eq!(free_name(dir.path(), "b.gguf"), "b.gguf");
    }

    #[test]
    fn reads_hugging_face_addresses() {
        let some = |r: &str, v: Option<&str>, f: Option<&str>| Some((r.into(), v.map(Into::into), f.map(Into::into)));
        assert_eq!(read_address("https://huggingface.co/a/b-gguf"), some("a/b-gguf", None, None));
        assert_eq!(read_address(" a/b "), some("a/b", None, None));
        assert_eq!(read_address("https://huggingface.co/a/b/tree/main"), some("a/b", Some("main"), None));
        let file = "https://huggingface.co/a/b/blob/main/x/y.gguf?download=true";
        assert_eq!(read_address(file), some("a/b", Some("main"), Some("x/y.gguf")));
        for odd in ["https://example.com/a/b", "https://huggingface.co/datasets/a/b", "a", "../b", ""] {
            assert_eq!(read_address(odd), None, "{odd}");
        }
    }

    #[test]
    fn lists_gguf_files_with_their_hash() {
        let json = r#"{"sha":"abc","siblings":[{"rfilename":"README.md","size":5},
            {"rfilename":"big.gguf","size":20,"lfs":{"sha256":"22"}},{"rfilename":"small.gguf","size":10,"lfs":{"sha256":"11"}}]}"#;
        let all = gguf_files("a/b", json, None).unwrap();
        assert_eq!(all.iter().map(HubFile::name).collect::<Vec<_>>(), ["small.gguf", "big.gguf"]);
        assert_eq!(gguf_files("a/b", json, Some("big.gguf")).unwrap()[0].origin.sha256, "22");
        assert!(gguf_files("a/b", r#"{"sha":"abc"}"#, None).is_err());
    }
}
