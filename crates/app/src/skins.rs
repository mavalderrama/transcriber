//! Skins: a theme with changes of its own, and what themes don't cover: layout, icons, a picture behind the words, and
//! the transcript's type. A skin is a folder with a `skin.toml`; docs/skins.md describes it. It's only data: nothing in
//! one is run, and nothing is fetched for one.
use crate::i18n::{fill, tr};
use crate::themes::{self, COLOURS, Problem, Theme, is_theme_file, parse_colour};
use crate::ui::assets::{SKINS, has_icon};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::{App, Global, Hsla};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use transcriber_engine::files;

pub const MANIFEST: &str = "skin.toml";
/// What a skin may weigh, once unpacked.
const MOST_BYTES: u64 = 50_000_000;
const MOST_FILES: usize = 500;
const MOST_PIXELS: u64 = 8192 * 8192;
/// Beyond this, a picture gets in the way of the words.
pub const MOST_OPACITY: f32 = 0.3;

// ---- the file

/// A Transcriber skin: https://github.com/topics/transcriber-skin
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct Manifest {
    /// Tells it from any other, such as `ana.papel`: lowercase letters, digits, dots, dashes and underscores.
    pub id: String,
    pub name: String,
    pub version: String,
    /// The oldest version of Transcriber it works with.
    pub min_transcriber_version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub theme: ThemePart,
    #[serde(default)]
    pub transcript: TranscriptPart,
    #[serde(default)]
    pub ui: Ui,
}

/// The themes it starts from, and what it changes in them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct ThemePart {
    /// The theme for the light appearance, by name: one of the skin's own, one built in, or one the user has.
    pub light_name: Option<String>,
    /// The theme for the dark appearance. With only one of the two, that appearance is always used.
    pub dark_name: Option<String>,
    /// Values changed in the theme, by their name in gpui-kit's themes. Those in `light` and `dark` are for just one
    /// appearance.
    #[serde(default)]
    #[schemars(schema_with = "custom_schema")]
    pub custom: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct TranscriptPart {
    /// The type of the transcript's words: a font of this Mac, or of the skin's `fonts` folder.
    pub font_family: Option<String>,
    /// The colours speakers are told apart by.
    pub speakers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Ui {
    /// How tight everything is.
    pub density: Density,
    /// The details go on the other side.
    pub sidebar_position: Side,
    pub player_position: Place,
    /// How the start screen shows what can be transcribed.
    pub home: Home,
    pub wave: Wave,
    /// How a speaker's name is shown over their words.
    pub speaker_label: Label,
    /// A picture behind the transcript: a PNG or JPEG in the skin's folder.
    pub background_image: Option<String>,
    /// How much of it shows, from 0 to 0.3.
    #[schemars(range(min = 0.0, max = 0.3))]
    pub background_opacity: Option<f32>,
}

macro_rules! choices {
    ($($(#[$doc:meta])* $name:ident { $first:ident $(, $other:ident)* })*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $first $(, $other)* }
        impl $name {
            /// As it's written in the file.
            pub fn key(self) -> String {
                format!("{self:?}").to_lowercase()
            }
        }
    )*};
}

choices! {
    Density { Comfortable, Compact, Spacious }
    Side { Left, Right }
    Place { Bottom, Top }
    Home { Cards, List }
    Wave { Bars, Line, Solid }
    Label { Name, Pill, Bar }
}

/// What can be changed in a theme, besides its colours.
pub const THEME_VALUES: [&str; 5] = ["font.family", "font.size", "radius", "radius.lg", "shadow"];

fn custom_schema(_: &mut SchemaGenerator) -> Schema {
    let mut values = Map::new();
    for key in COLOURS.iter() {
        values.insert(key.clone(), json!({ "type": "string" }));
    }
    for (key, kind) in THEME_VALUES.iter().zip(["string", "number", "integer", "integer", "boolean"]) {
        values.insert((*key).into(), json!({ "type": kind }));
    }
    let one = json!({ "type": "object", "properties": values.clone(), "additionalProperties": false });
    values.insert("light".into(), one.clone());
    values.insert("dark".into(), one);
    let all = json!({ "type": "object", "properties": values, "additionalProperties": false });
    Schema::try_from(all).expect("an object")
}

/// The JSON Schema of `skin.toml`, for editors to help with.
pub fn schema() -> String {
    serde_json::to_string_pretty(&schemars::schema_for!(Manifest)).unwrap_or_default() + "\n"
}

// ---- a skin

/// The files of a skin, by their path in its folder.
pub type Files = BTreeMap<String, Vec<u8>>;

#[derive(Debug, Clone)]
pub struct Skin {
    pub manifest: Manifest,
    /// Where it is; none for those built in.
    pub folder: Option<PathBuf>,
    pub files: Arc<Files>,
    /// Its own themes.
    pub themes: Vec<Theme>,
    /// What it changes, for the light and the dark appearance.
    pub custom: [Map<String, Value>; 2],
    pub speakers: Vec<Hsla>,
    /// The families of type in its `fonts` folder.
    pub families: Vec<String>,
    pub warnings: Vec<Problem>,
    /// Changes when any of its files does.
    pub stamp: u64,
}

/// The line each key is on, by its dotted path.
fn lines(text: &str) -> HashMap<String, usize> {
    fn walk(item: &toml_edit::Item, path: &str, text: &str, out: &mut HashMap<String, usize>) {
        let Some(table) = item.as_table_like() else { return };
        for (name, value) in table.iter() {
            let path = if path.is_empty() { name.to_owned() } else { format!("{path}.{name}") };
            let span = table.key(name).and_then(|k| k.span()).or_else(|| value.span());
            if let Some(span) = span {
                out.insert(path.clone(), line_at(text, span.start));
            }
            walk(value, &path, text, out);
        }
    }
    let mut out = HashMap::new();
    if let Ok(doc) = toml_edit::Document::parse(text) {
        walk(doc.as_item(), "", text, &mut out);
    }
    out
}

fn line_at(text: &str, byte: usize) -> usize {
    text.as_bytes()[..byte.min(text.len())].iter().filter(|b| **b == b'\n').count() + 1
}

/// `primary.background = …` without quotes is a table in TOML: it means the same here.
fn flat(values: &Map<String, Value>, path: &str, out: &mut Map<String, Value>) {
    for (key, value) in values {
        let key = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
        match value {
            Value::Object(inner) => flat(inner, &key, out),
            _ => {
                out.insert(key, value.clone());
            }
        }
    }
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|p| p.parse().ok());
    Some([parts.next()??, parts.next().unwrap_or(Some(0))?, parts.next().unwrap_or(Some(0))?])
}

pub fn is_id(id: &str) -> bool {
    let fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
    !id.is_empty() && id.len() <= 64 && id.bytes().all(fine) && !id.starts_with('.')
}

/// Files that can be part of a skin. The others are left out.
fn belongs(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
    let known = ["toml", "json", "yaml", "yml", "svg", "ttf", "otf", "png", "jpg", "jpeg", "txt", "md"];
    let licence = ["LICENSE", "LICENCE", "COPYING", "OFL"].iter().any(|l| name.starts_with(l));
    !path.split('/').any(|p| p.starts_with('.')) && (known.contains(&extension.as_str()) || licence)
}

fn is_font(path: &str) -> bool {
    path.starts_with("fonts/") && [".ttf", ".otf"].iter().any(|e| path.to_lowercase().ends_with(e))
}

/// An icon is drawn by a reader that can open other files, so it can't refer to any.
fn check_icon(bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= 256_000, "{}", tr("pesa demasiado", "it's too big"));
    let doc = roxmltree::Document::parse(std::str::from_utf8(bytes)?)?;
    ensure!(doc.root_element().has_tag_name("svg") || doc.root_element().tag_name().name() == "svg", "SVG?");
    for node in doc.descendants().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        ensure!(!["image", "script", "foreignObject", "style", "feImage"].contains(&name), "<{name}>");
        for a in node.attributes() {
            let outside = match a.name() {
                "href" => !a.value().starts_with('#'),
                _ => a
                    .value()
                    .match_indices("url(")
                    .any(|(i, _)| !a.value()[i + 4..].trim_start_matches([' ', '"', '\'']).starts_with('#')),
            };
            ensure!(
                !outside,
                "{}",
                fill(tr("se refiere a otro archivo: {}", "it refers to another file: {}"), a.value())
            );
        }
    }
    Ok(())
}

fn check_picture(bytes: &[u8]) -> Result<()> {
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    ensure!(matches!(reader.format(), Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)), "PNG? JPEG?");
    let (w, h) = reader.into_dimensions()?;
    ensure!(u64::from(w) * u64::from(h) <= MOST_PIXELS, "{w} × {h}");
    Ok(())
}

impl Skin {
    /// Reads a skin. What's wrong but can be done without is left out, with a warning.
    pub fn read(all: Files, folder: Option<PathBuf>) -> Result<Self, Problem> {
        let path = folder.clone().unwrap_or_default().join(MANIFEST);
        let problem = |line, text: String| Problem::new(&path, line, text);
        let bytes = all.get(MANIFEST).ok_or_else(|| problem(None, tr("no está", "it isn't there").into()))?;
        let text = std::str::from_utf8(bytes).map_err(|e| problem(None, e.to_string()))?;
        let mut manifest: Manifest = toml_edit::de::from_str(text).map_err(|e| {
            let line = e.span().map(|s| line_at(text, s.start));
            problem(line, e.message().replace('\n', " "))
        })?;
        let lines = lines(text);
        let at = |key: &str| lines.get(key).copied();
        if !is_id(&manifest.id) {
            let why = tr(
                "el id solo puede tener minúsculas sin tilde, números, puntos y guiones",
                "the id can only have lowercase letters, digits, dots and dashes",
            );
            return Err(problem(at("id"), why.into()));
        }
        if manifest.name.trim().is_empty() {
            return Err(problem(at("name"), tr("falta el nombre", "it has no name").into()));
        }
        if let Some(least) = &manifest.min_transcriber_version {
            let why = || fill(tr("necesita Transcriber {} o posterior", "it needs Transcriber {} or later"), least);
            match (version(least), version(env!("CARGO_PKG_VERSION"))) {
                (Some(least), Some(this)) if least <= this => {}
                _ => return Err(problem(at("min_transcriber_version"), why())),
            }
        }
        let mut warnings = vec![];
        let mut warn = |key: &str, text: String| warnings.push(problem(at(key), text));

        // keys that mean nothing here, which are mistakes more often than not
        let known = schemars::schema_for!(Manifest).to_value();
        let has = |part: &str, key: &str| known["$defs"][part]["properties"].get(key).is_some();
        for key in lines.keys() {
            let fine = match key.split_once('.') {
                None => known["properties"].get(key).is_some(),
                Some(("theme", rest)) => rest.starts_with("custom") || has("ThemePart", rest),
                Some(("transcript", rest)) => has("TranscriptPart", rest),
                Some(("ui", rest)) => has("Ui", rest),
                Some((first, _)) => known["properties"].get(first).is_none(), // said once, for the table
            };
            if !fine {
                warn(key, fill(tr("«{}» no significa nada aquí", "“{}” means nothing here"), key));
            }
        }

        let mut values = manifest.theme.custom.clone();
        let mut part = |key: &str| match values.remove(key) {
            Some(Value::Object(part)) => part,
            _ => Map::new(),
        };
        let parts = [part("light"), part("dark")];
        let mut usable = |from: &Map<String, Value>, under: &str| {
            let mut all = Map::new();
            flat(from, "", &mut all);
            all.retain(|key, value| {
                let path = format!("theme.custom.{under}{key}");
                match check_value(key, value) {
                    Ok(None) => true,
                    Ok(Some(why)) => {
                        warn(&path, why);
                        true
                    }
                    Err(why) => {
                        warn(&path, why);
                        false
                    }
                }
            });
            all
        };
        let shared = usable(&values, "");
        let custom = [("light.", &parts[0]), ("dark.", &parts[1])].map(|(under, part)| {
            let mut all = shared.clone();
            all.extend(usable(part, under));
            all
        });

        let mut speakers = vec![];
        for text in manifest.transcript.speakers.iter().flatten().take(16) {
            match parse_colour(text) {
                Some(c) => speakers.push(c),
                None => warn("transcript.speakers", fill(tr("«{}» no es un color", "“{}” isn't a colour"), text)),
            }
        }
        if let Some(opacity) = &mut manifest.ui.background_opacity {
            let fine = if opacity.is_finite() { opacity.clamp(0.0, MOST_OPACITY) } else { 0.0 };
            if fine != *opacity {
                warn("ui.background_opacity", fill(tr("se usa {}", "{} is used"), fine));
                *opacity = fine;
            }
        }
        if let Some(name) = manifest.ui.background_image.clone() {
            let found = all.get(&name).context(tr("no está en la carpeta de la skin", "isn't in the skin's folder"));
            if let Err(e) = found.and_then(|b| check_picture(b)) {
                warn("ui.background_image", format!("{name}: {e:#}"));
                manifest.ui.background_image = None;
            }
        }

        let mut themes = vec![];
        let mut families = vec![];
        let mut kept = Files::new();
        let mut hash = DefaultHasher::new();
        let place = folder.clone().unwrap_or_default();
        for (name, bytes) in all {
            let file = place.join(&name);
            if name.starts_with("themes/") && is_theme_file(Path::new(&name)) {
                match themes::read(&file, &bytes) {
                    Ok(found) => themes.extend(found),
                    Err(e) => warnings.push(e),
                }
            }
            if is_font(&name) {
                let found = crate::fonts::in_file(&bytes);
                if found.is_empty() {
                    let why = tr("no es una letra, o está dañada", "isn't a font, or it's damaged");
                    warnings.push(Problem::new(&file, None, why));
                    continue;
                }
                families.extend(found);
            }
            if let Some(icon) = name.strip_prefix("icons/") {
                let known = icon.strip_suffix(".svg").is_some_and(has_icon);
                let why = match check_icon(&bytes) {
                    _ if !known => {
                        Some(tr("no hay ningún icono con ese nombre", "there's no icon by that name").into())
                    }
                    Err(e) => Some(format!("{e:#}")),
                    Ok(()) => None,
                };
                if let Some(why) = why {
                    warnings.push(Problem::new(&file, None, why));
                    if known {
                        continue; // not to be drawn
                    }
                }
            }
            (&name, &bytes).hash(&mut hash);
            kept.insert(name, bytes);
        }
        let stamp = hash.finish();
        warnings.sort_by_key(|w| w.line);
        Ok(Self { manifest, folder, files: Arc::new(kept), themes, custom, speakers, families, warnings, stamp })
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn icons(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().filter_map(|(f, b)| {
            let name = f.strip_prefix("icons/")?.strip_suffix(".svg")?;
            has_icon(name).then_some((name, b.as_slice()))
        })
    }

    pub fn fonts(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.files.iter().filter(|(f, _)| is_font(f)).map(|(_, b)| b)
    }

    pub fn picture(&self) -> Option<&Vec<u8>> {
        self.files.get(self.manifest.ui.background_image.as_ref()?)
    }
}

/// Whether a value can be given to a theme: an error if it can't, or a remark.
fn check_value(key: &str, value: &Value) -> Result<Option<String>, String> {
    let wrong = || Err(fill(tr("el valor de «{}» no vale", "the value of “{}” won't do"), key));
    if COLOURS.contains(key) {
        let fine = value.as_str().is_some_and(|c| gpui_kit::component::try_parse_background(c).is_ok());
        return if fine { Ok(None) } else { wrong() };
    }
    let fine = match key {
        "font.family" => value.is_string(),
        "shadow" => value.is_boolean(),
        "radius" | "radius.lg" => value.is_u64(),
        "font.size" => value.is_number(),
        _ => return Err(fill(tr("no hay ningún valor «{}» en un tema", "themes have no value “{}”"), key)),
    };
    let (least, most) = limits(key);
    match value.as_f64() {
        _ if !fine => wrong(),
        Some(n) if n < least || n > most => {
            Ok(Some(format!("{key}: {}", fill(tr("se usa {}", "{} is used"), n.clamp(least, most)))))
        }
        _ => Ok(None),
    }
}

/// How far the numbers of a theme are followed.
pub fn limits(key: &str) -> (f64, f64) {
    match key {
        "font.size" => (12.0, 18.0),
        "radius" => (0.0, 16.0),
        _ => (0.0, 24.0),
    }
}

// ---- those there are

pub fn themes_folder() -> PathBuf {
    files::folder().join("themes")
}

pub fn skins_folder() -> PathBuf {
    files::folder().join("skins")
}

#[derive(Default)]
pub struct Library {
    /// The user's themes; those built in are always there.
    pub themes: Vec<Theme>,
    pub skins: Vec<Skin>,
    pub problems: Vec<Problem>,
}

impl Global for Library {}

fn in_folder(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).collect();
    all.retain(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')));
    all.sort();
    all
}

/// The files of a skin's folder. Links aren't followed.
fn read_folder(folder: &Path) -> Result<Files> {
    fn walk(root: &Path, folder: &Path, left: &mut u64, out: &mut Files) -> Result<()> {
        for path in in_folder(folder) {
            let about = fs::symlink_metadata(&path)?;
            let name = path.strip_prefix(root)?.to_string_lossy().into_owned();
            // named with `/`, as inside a zip; on other systems a `\` is part of a name, and is refused
            let name = if cfg!(windows) { name.replace('\\', "/") } else { name };
            if about.is_dir() {
                walk(root, &path, left, out)?;
            } else if about.is_file() && belongs(&name) {
                *left = left.checked_sub(about.len()).context(tr("pesa demasiado", "it's too big"))?;
                ensure!(out.len() < MOST_FILES, "{}", tr("tiene demasiados archivos", "it has too many files"));
                out.insert(name, fs::read(&path)?);
            }
        }
        Ok(())
    }
    let mut out = Files::new();
    walk(folder, folder, &mut MOST_BYTES.clone(), &mut out)?;
    Ok(out)
}

fn skins_built_in() -> Vec<Skin> {
    let mut all: BTreeMap<&str, Files> = BTreeMap::new();
    for (path, bytes) in SKINS {
        if let Some((id, name)) = path.strip_prefix("skins/").and_then(|p| p.split_once('/')) {
            all.entry(id).or_default().insert(name.into(), bytes.to_vec());
        }
    }
    all.into_values().map(|f| Skin::read(f, None).expect("checked by a test")).collect()
}

impl Library {
    /// What is on disk now. A file that has been broken since `before` stays as it was, with the problem said.
    pub fn load(before: &Self) -> Self {
        let mut out = Self { skins: skins_built_in(), ..Self::default() };
        for path in in_folder(&themes_folder()).into_iter().filter(|p| is_theme_file(p)) {
            let read = fs::read(&path).map_err(|e| Problem::new(&path, None, e.to_string()));
            match read.and_then(|b| themes::read(&path, &b)) {
                Ok(found) => out.themes.extend(found.into_iter().map(|t| Theme { path: Some(path.clone()), ..t })),
                Err(problem) => {
                    out.themes.extend(before.themes.iter().filter(|t| t.path.as_ref() == Some(&path)).cloned());
                    out.problems.push(problem);
                }
            }
        }
        for folder in in_folder(&skins_folder()).into_iter().filter(|p| p.is_dir()) {
            let read = read_folder(&folder).map_err(|e| Problem::new(&folder, None, format!("{e:#}")));
            match read.and_then(|f| Skin::read(f, Some(folder.clone()))) {
                Ok(skin) if out.skins.iter().any(|s| s.id() == skin.id()) => {
                    let why =
                        fill(tr("ya hay otra skin con el id «{}»", "there's another skin with the id “{}”"), skin.id());
                    out.problems.push(Problem::new(&folder.join(MANIFEST), None, why));
                }
                Ok(skin) => {
                    out.problems.extend(skin.warnings.iter().cloned());
                    out.skins.push(skin);
                }
                Err(problem) => {
                    out.skins.extend(before.skins.iter().filter(|s| s.folder.as_ref() == Some(&folder)).cloned());
                    out.problems.push(problem);
                }
            }
        }
        out
    }

    pub fn skin(&self, id: &str) -> Option<&Skin> {
        self.skins.iter().find(|s| s.id() == id)
    }

    /// A theme by its name: the skin's own first, then the user's.
    pub fn theme<'a>(&'a self, name: &str, skin: Option<&'a Skin>) -> Option<&'a Theme> {
        let own = skin.and_then(|s| s.themes.iter().find(|t| t.name == name));
        let mine = || self.themes.iter().rev().find(|t| t.name == name);
        own.or_else(mine).or_else(|| themes::built_in().iter().find(|t| t.name == name))
    }
}

pub fn library(cx: &App) -> &Library {
    cx.global::<Library>()
}

/// Reads everything again and shows it.
pub fn reload(cx: &mut App) {
    let now = Library::load(library(cx));
    cx.set_global(now);
    crate::ui::theme::apply(None, cx);
}

/// Follows the folders, so that a file that is saved is seen at once.
pub fn watch(cx: &mut App) {
    use notify::Watcher;
    let (changed, seen) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let told = changed.clone();
    let watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        if e.is_ok_and(|e| !e.kind.is_access()) {
            told.store(true, Relaxed);
        }
    });
    let watcher = watcher.and_then(|mut w| {
        for folder in [themes_folder(), skins_folder()] {
            fs::create_dir_all(&folder)?;
            w.watch(&folder, notify::RecursiveMode::Recursive)?;
        }
        Ok(w)
    });
    let watcher = match watcher {
        Ok(watcher) => watcher,
        Err(e) => return eprintln!("the skins' folder can't be followed: {e}"),
    };
    cx.spawn(async move |cx| {
        let _watcher = watcher;
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            // once it has been still for a moment: editors save in more than one step
            let now = changed.swap(false, Relaxed);
            if seen.swap(now, Relaxed) && !now {
                cx.update(reload);
            }
        }
    })
    .detach();
}

// ---- making, changing, giving and taking them

/// The manifest with one value changed, or taken out, and all the rest as it was written.
pub fn changed(text: &str, path: &[&str], value: Option<toml_edit::Value>) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    let (last, tables) = path.split_last().context("no key")?;
    let mut at = doc.as_item_mut();
    for name in tables {
        let table = at.as_table_like_mut().context("not a table")?;
        if table.get(name).is_none() {
            if value.is_none() {
                return Ok(text.into()); // nothing to take out
            }
            table.insert(name, toml_edit::table());
        }
        at = table.get_mut(name).context("not a table")?;
    }
    let table = at.as_table_like_mut().context("not a table")?;
    match value {
        // the comment beside it stays
        Some(new) => match table.get_mut(last).and_then(|i| i.as_value_mut()) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = new;
                *old.decor_mut() = decor;
            }
            None => {
                table.insert(last, toml_edit::Item::Value(new));
            }
        },
        None => {
            table.remove(last);
        }
    }
    Ok(doc.to_string())
}

fn slug(name: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'ä' => 'a',
        'é' | 'è' => 'e',
        'í' => 'i',
        'ó' | 'ö' => 'o',
        'ú' | 'ü' => 'u',
        'ñ' => 'n',
        c if c.is_ascii_alphanumeric() => c,
        _ => '-',
    };
    let text: String = name.to_lowercase().chars().map(plain).take(40).collect();
    let text = text.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if text.is_empty() { "skin".into() } else { text }
}

/// A name and id like those asked for that nobody has.
fn free(library: &Library, name: &str, id: Option<&str>) -> (String, String) {
    let id = id.map_or_else(|| slug(name), Into::into);
    (1..)
        .map(|n| if n == 1 { (name.into(), id.clone()) } else { (format!("{name} {n}"), format!("{id}-{n}")) })
        .find(|(name, id): &(String, String)| {
            library.skin(id).is_none()
                && !library.skins.iter().any(|s| s.manifest.name == *name)
                && !skins_folder().join(id).exists()
        })
        .expect("some number is free")
}

/// Puts a skin's files in the folder, all or none, instead of what was there.
fn put(id: &str, all: &Files) -> Result<PathBuf> {
    ensure!(is_id(id), "{id}?");
    let (to, partial, old) =
        (skins_folder().join(id), skins_folder().join(format!(".{id}.new")), skins_folder().join(format!(".{id}.old")));
    let clear = |p: &Path| if p.exists() { fs::remove_dir_all(p) } else { Ok(()) };
    clear(&partial)?;
    clear(&old)?;
    for (name, bytes) in all {
        ensure!(is_inside(name), "{name}?");
        files::write(&partial.join(name), bytes)?;
    }
    if to.exists() {
        fs::rename(&to, &old)?;
    }
    fs::rename(&partial, &to)?;
    clear(&old)?;
    Ok(to)
}

/// A path that stays in its folder.
fn is_inside(name: &str) -> bool {
    !name.is_empty() && !name.contains('\\') && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

fn renamed(all: &Files, name: &str, id: &str) -> Result<Files> {
    let mut all = all.clone();
    let text = String::from_utf8(all.remove(MANIFEST).context(MANIFEST)?)?;
    let text = changed(&text, &["id"], Some(id.into()))?;
    all.insert(MANIFEST.into(), changed(&text, &["name"], Some(name.into()))?.into_bytes());
    Ok(all)
}

/// A new skin of the user's: a copy of one, or one that just uses those themes. Returns its id.
pub fn create(library: &Library, from: Option<&Skin>, themes: [&str; 2]) -> Result<String> {
    let (name, id, all) = match from {
        Some(skin) => {
            let name = fill(tr("{} (copia)", "{} (copy)"), &skin.manifest.name);
            let (name, id) = free(library, &name, None);
            (name.clone(), id.clone(), renamed(&skin.files, &name, &id)?)
        }
        None => {
            let (name, id) = free(library, tr("Mi estilo", "My style"), None);
            let schema = "#:schema ../../skin.schema.json";
            let about = tr(
                "# Todos los valores están en docs/skins.md. Los cambios se ven al guardar.",
                "# Every value is in docs/skins.md. Changes show when you save.",
            );
            let version = env!("CARGO_PKG_VERSION");
            let text = format!(
                "{schema}\n{about}\nid = {}\nname = {}\nversion = \"1.0.0\"\nmin_transcriber_version = \"{version}\"\n\n\
                 [theme]\nlight_name = {}\ndark_name = {}\n\n[theme.custom]\n\n[ui]\n",
                json!(id),
                json!(name),
                json!(themes[0]),
                json!(themes[1]),
            );
            (name, id, Files::from([(MANIFEST.to_owned(), text.into_bytes())]))
        }
    };
    files::write(&files::folder().join("skin.schema.json"), schema().as_bytes())?;
    Skin::read(all.clone(), None).map_err(|p| anyhow!("{name}: {}", p.shown()))?;
    put(&id, &all)?;
    Ok(id)
}

/// Changes one of the user's skins.
pub fn change(skin: &Skin, path: &[&str], value: Option<toml_edit::Value>) -> Result<()> {
    let file = skin.folder.as_ref().context("built in")?.join(MANIFEST);
    let text = fs::read_to_string(&file)?; // not `skin.files`: it may have been changed by hand since
    files::write(&file, changed(&text, path, value)?.as_bytes())
}

/// One file with the whole skin.
pub fn pack(skin: &Skin) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, bytes) in skin.files.iter() {
        zip.start_file(format!("{}/{name}", skin.id()), zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// The skin in a zip: at `folder` in it, or wherever there's one.
fn unpack(bytes: &[u8], folder: Option<&str>) -> Result<Files> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut names = vec![];
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        let name = f.name()?.trim_end_matches('/').to_owned();
        ensure!(
            is_inside(&name),
            "{}",
            fill(tr("una ruta sale de la carpeta: {}", "a path leaves the folder: {}"), &name)
        );
        ensure!(!f.is_symlink(), "{}", fill(tr("lleva un enlace a otro sitio: {}", "there's a link in it: {}"), &name));
        if f.is_file() {
            names.push((i, name));
        }
    }
    let root_of = |n: &str| n.strip_suffix(MANIFEST).filter(|r| r.is_empty() || r.ends_with('/')).map(str::to_owned);
    let mut roots: Vec<String> = names.iter().filter_map(|(_, n)| root_of(n)).collect();
    if let Some(folder) = folder {
        // what GitHub gives is inside a folder named after the repository
        roots.retain(|r| r.split_once('/').is_some_and(|(_, rest)| rest.trim_end_matches('/') == folder));
    } else {
        let least = roots.iter().map(|r| r.matches('/').count()).min();
        roots.retain(|r| Some(r.matches('/').count()) == least);
    }
    let root = match roots.as_slice() {
        [] => bail!("{}", tr("no hay ninguna skin (skin.toml) ahí", "there's no skin (skin.toml) there")),
        [one] => one.clone(),
        many => {
            let many: Vec<&str> =
                many.iter().map(|r| r.split_once('/').map_or("", |r| r.1).trim_end_matches('/')).collect();
            let text = tr("hay varias; di cuál al final: {}", "there are several; say which at the end: {}");
            bail!("{}", fill(text, many.join(", ")))
        }
    };
    let mut left = MOST_BYTES;
    let mut out = Files::new();
    for (i, name) in names {
        let Some(name) = name.strip_prefix(&root).filter(|n| belongs(n)) else { continue };
        ensure!(out.len() < MOST_FILES, "{}", tr("tiene demasiados archivos", "it has too many files"));
        let mut data = vec![];
        // what the zip says of sizes isn't to be trusted
        zip.by_index(i)?.take(left + 1).read_to_end(&mut data)?;
        left = left.checked_sub(data.len() as u64).context(tr("pesa demasiado", "it's too big"))?;
        out.insert(name.to_owned(), data);
    }
    Ok(out)
}

/// A packed skin, or the folder of one.
pub fn is_skin(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("transcriberskin")) || path.join(MANIFEST).is_file()
}

/// Something to add, read and checked, but not yet kept.
pub enum Incoming {
    Skin(Box<Skin>),
    /// A file of themes, with its name.
    Themes(String, Vec<u8>, Vec<Theme>),
}

impl Incoming {
    /// `folder`: where in a zip the skin is, if it was said.
    pub fn read(name: &str, bytes: Vec<u8>, folder: Option<&str>) -> Result<Self> {
        let told = |p: Problem| anyhow!("{}", p.shown());
        if bytes.starts_with(b"PK") {
            return Ok(Self::Skin(Box::new(Skin::read(unpack(&bytes, folder)?, None).map_err(told)?)));
        }
        ensure!(is_theme_file(Path::new(name)), "{}", tr("no es una skin ni un tema", "it isn't a skin or a theme"));
        let found = themes::read(Path::new(name), &bytes).map_err(told)?;
        Ok(Self::Themes(name.into(), bytes, found))
    }

    /// From the user's disk: a packed skin, its folder, or a theme.
    pub fn open(path: &Path) -> Result<Self> {
        if path.is_dir() {
            let skin = Skin::read(read_folder(path)?, None).map_err(|p| anyhow!("{}", p.shown()))?;
            return Ok(Self::Skin(Box::new(skin)));
        }
        ensure!(fs::metadata(path)?.len() <= MOST_BYTES, "{}", tr("pesa demasiado", "it's too big"));
        Self::read(&path.file_name().unwrap_or_default().to_string_lossy(), fs::read(path)?, None)
    }

    /// What it would take the place of.
    pub fn in_the_way(&self, library: &Library) -> bool {
        match self {
            Self::Skin(s) => library.skin(s.id()).is_some() || skins_folder().join(s.id()).exists(),
            Self::Themes(name, ..) => themes_folder().join(name).exists(),
        }
    }

    /// One that can't be replaced, because it comes with the app.
    pub fn is_built_in(&self, library: &Library) -> bool {
        matches!(self, Self::Skin(s) if library.skin(s.id()).is_some_and(|s| s.folder.is_none()))
    }

    /// Keeps it, instead of the one in the way or beside it. Returns the skin's id, or the names of the themes.
    pub fn keep(self, replace: bool, library: &Library) -> Result<Added> {
        match self {
            Self::Skin(skin) if !self_in_the_way(&skin, library) || replace => {
                put(skin.id(), &skin.files)?;
                Ok(Added::Skin(skin.id().into()))
            }
            Self::Skin(skin) => {
                let (name, id) = free(library, &skin.manifest.name, Some(skin.id()));
                put(&id, &renamed(&skin.files, &name, &id)?)?;
                Ok(Added::Skin(id))
            }
            Self::Themes(name, bytes, themes) => {
                ensure!(is_inside(&name) && !name.contains('/') && !name.starts_with('.'), "{name}?");
                let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, "json"));
                let mut to = themes_folder().join(&name);
                for n in 2.. {
                    if replace || !to.exists() {
                        break;
                    }
                    to = themes_folder().join(format!("{stem} {n}.{extension}"));
                }
                files::write(&to, &bytes)?;
                Ok(Added::Themes(themes))
            }
        }
    }
}

fn self_in_the_way(skin: &Skin, library: &Library) -> bool {
    library.skin(skin.id()).is_some() || skins_folder().join(skin.id()).exists()
}

pub enum Added {
    Skin(String),
    Themes(Vec<Theme>),
}

/// Puts one of the user's in the Trash, so that it can be had back.
pub fn discard(path: &Path) -> Result<()> {
    crate::platform::trash(path)
}

// ---- from an address

/// Where something to add is, worked out from what the user wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub url: String,
    /// As it's shown before downloading.
    pub site: String,
    pub name: String,
    folder: Option<String>,
}

impl Address {
    /// `user/repository[/folder]` on GitHub, an address there, or one of a file anywhere.
    pub fn read(text: &str) -> Result<Self> {
        let text = text.trim().trim_end_matches('/');
        let full = if text.contains("://") { text.to_owned() } else { format!("https://github.com/{text}") };
        let url = url::Url::parse(&full).context(tr("no es una dirección", "isn't an address"))?;
        ensure!(
            url.scheme() == "https",
            "{}",
            tr("la dirección tiene que empezar por https", "the address has to be https")
        );
        ensure!(url.username().is_empty() && url.password().is_none(), "user@?");
        let host = url.host_str().context("host?")?.to_owned();
        let parts: Vec<&str> = url.path().split('/').filter(|p| !p.is_empty()).collect();
        if host != "github.com" {
            let name = parts.last().copied().unwrap_or_default().to_owned();
            return Ok(Self { url: url.into(), site: host, name, folder: None });
        }
        let word = |w: &str| w.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !w.starts_with('.');
        let [user, repository, rest @ ..] = parts.as_slice() else {
            bail!("{}", tr("falta el repositorio: usuario/repositorio", "the repository is missing: user/repository"));
        };
        ensure!(word(user) && word(repository), "{user}/{repository}?");
        let site = format!("github.com/{user}/{repository}");
        if let ["blob" | "raw", branch, file @ ..] = rest
            && let Some(name) = file.last()
        {
            let url = format!("https://raw.githubusercontent.com/{user}/{repository}/{branch}/{}", file.join("/"));
            return Ok(Self { url, site, name: (*name).into(), folder: None });
        }
        if rest.first() == Some(&"releases") {
            let name = rest.last().copied().unwrap_or_default().to_owned();
            return Ok(Self { url: url.into(), site, name, folder: None });
        }
        let (branch, folder) = match rest {
            ["tree", branch, folder @ ..] => (*branch, folder),
            folder => ("HEAD", folder),
        };
        Ok(Self {
            url: format!("https://codeload.github.com/{user}/{repository}/zip/{branch}"),
            site,
            name: format!("{repository}.zip"),
            folder: (!folder.is_empty()).then(|| folder.join("/")),
        })
    }

    /// Downloads and checks it, without keeping anything.
    pub fn fetch(&self) -> Result<Incoming> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_global(Some(std::time::Duration::from_secs(90)))
            .user_agent("Transcriber")
            .build()
            .into();
        let couldnt = || fill(tr("no se pudo descargar de {}", "couldn't download from {}"), &self.site);
        let mut answer = agent.get(&self.url).call().with_context(couldnt)?;
        let bytes = answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec().with_context(couldnt)?;
        Incoming::read(&self.name, bytes, self.folder.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Address, Files, Incoming, Library, MANIFEST, Skin, changed, check_icon, pack, renamed, schema, unpack,
    };
    use serde_json::json;
    use std::io::{Cursor, Write};

    const HEAD: &str = "id = \"ana.x\"\nname = \"X\"\nversion = \"1\"\n";

    fn skin(text: &str) -> Files {
        Files::from([(MANIFEST.to_owned(), (HEAD.to_owned() + text).into_bytes())])
    }

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn those_built_in_have_nothing_wrong() {
        let all = Library { skins: super::skins_built_in(), ..Default::default() };
        assert_eq!(all.skins.len(), 3);
        for s in &all.skins {
            assert_eq!(s.warnings, []);
            for name in [&s.manifest.theme.light_name, &s.manifest.theme.dark_name].into_iter().flatten() {
                assert!(all.theme(name, Some(s)).is_some(), "{name}");
            }
        }
    }

    #[test]
    fn changes_go_from_the_general_to_the_particular() {
        let s = Skin::read(
            skin(
                "[theme.custom]\n\"background\" = \"#111111\"\nprimary.background = \"#222222\"\nradius = 3\n\
                 [theme.custom.dark]\n\"background\" = \"#333333\"\n",
            ),
            None,
        )
        .unwrap();
        assert_eq!(s.warnings, []);
        let [light, dark] = &s.custom;
        assert_eq!((&light["background"], &dark["background"]), (&json!("#111111"), &json!("#333333")));
        assert_eq!((&dark["primary.background"], &dark["radius"]), (&json!("#222222"), &json!(3)));
    }

    #[test]
    fn mistakes_are_told_with_their_line() {
        let s = Skin::read(
            skin(
                "[theme.custom]\nbackground = \"azul\"\nfondo = \"#fff\"\nradius = 90\n[ui]\nsidebar = 1\n\
                 background_opacity = 0.9\nbackground_image = \"../x.png\"\n[extra]\na = 1\n",
            ),
            None,
        )
        .unwrap();
        let lines: Vec<_> = s.warnings.iter().map(|w| w.line.unwrap()).collect();
        assert_eq!(lines, [5, 6, 7, 9, 10, 11, 12], "{:?}", s.warnings);
        assert_eq!((s.custom[0].len(), s.manifest.ui.background_opacity), (1, Some(0.3)));
        assert_eq!(s.manifest.ui.background_image, None);

        let broken = |text: &str| Skin::read(skin(text), None).unwrap_err();
        assert_eq!(broken("[ui]\ndensity = \"enorme\"\n").line, Some(5));
        assert_eq!(broken("[ui\n").line, Some(4));
        assert_eq!(broken("min_transcriber_version = \"99.0\"\n").line, Some(4));
        let id = |id: &str| {
            Skin::read(
                Files::from([(MANIFEST.into(), format!("id = {id:?}\nname = \"X\"\nversion = \"1\"").into())]),
                None,
            )
        };
        for bad in ["", "../x", ".x", "a/b", "Ñu", "A"] {
            assert!(id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_change_leaves_the_rest_as_it_was_written() {
        let text = "# mía\nid = \"a\" # fijo\n\n[ui]\nwave = \"line\"  # me gusta\n";
        let new = changed(text, &["ui", "wave"], Some("solid".into())).unwrap();
        assert_eq!(new, text.replace("line", "solid"));
        let new = changed(&new, &["theme", "custom", "dark", "primary.background"], Some("#123456".into())).unwrap();
        let read =
            Skin::read(Files::from([(MANIFEST.into(), format!("name=\"b\"\nversion=\"1\"\n{new}").into())]), None);
        assert_eq!(read.unwrap().custom[1]["primary.background"], "#123456");
        assert!(new.starts_with("# mía\nid = \"a\" # fijo\n"), "{new}");
        let back = changed(&new, &["ui", "wave"], None).unwrap();
        assert!(!back.contains("solid") && back.contains("[ui]"));
        assert_eq!(changed(text, &["theme", "custom", "x"], None).unwrap(), text);
    }

    #[test]
    fn what_is_packed_comes_out_the_same() {
        for s in super::skins_built_in() {
            let again = unpack(&pack(&s).unwrap(), None).unwrap();
            assert_eq!((&again, Skin::read(again.clone(), None).unwrap().stamp), (&*s.files, s.stamp));
            let copy = Skin::read(renamed(&s.files, "Otra", "otra").unwrap(), None).unwrap();
            assert_eq!((copy.id(), copy.manifest.name.as_str(), &copy.manifest.ui), ("otra", "Otra", &s.manifest.ui));
        }
    }

    #[test]
    fn a_hostile_file_is_refused() {
        let manifest = HEAD.as_bytes();
        for bad in ["../evil.toml", "/etc/x.toml", "a/../../x.svg", "a\\..\\x"] {
            assert!(unpack(&zip(&[(MANIFEST, manifest), (bad, b"x")]), None).is_err(), "{bad}");
        }
        let mut link = zip::ZipWriter::new(Cursor::new(vec![]));
        link.start_file(MANIFEST, zip::write::SimpleFileOptions::default()).unwrap();
        link.write_all(manifest).unwrap();
        link.add_symlink("images", "/etc", zip::write::SimpleFileOptions::default()).unwrap();
        assert!(unpack(&link.finish().unwrap().into_inner(), None).is_err());
        // 60 MB of nothing, in a few KB
        let bomb = zip(&[(MANIFEST, manifest), ("a.txt", &vec![0; 60_000_000])]);
        assert!(bomb.len() < 100_000 && unpack(&bomb, None).is_err());
        let names: Vec<String> = (0..600).map(|i| format!("{i}.txt")).collect();
        let mut many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
        many.push((MANIFEST, manifest));
        assert!(unpack(&zip(&many), None).is_err());
        // what isn't part of a skin isn't taken
        let files = unpack(
            &zip(&[("r/skin.toml", manifest), ("r/run.sh", b"x"), ("r/.git/a.txt", b"x"), ("b.txt", b"x")]),
            None,
        );
        assert_eq!(files.unwrap().into_keys().collect::<Vec<_>>(), [MANIFEST]);
        assert!(Incoming::read("x.zip", b"PK nothing".to_vec(), None).is_err());
        assert!(Incoming::read("x.exe", b"MZ".to_vec(), None).is_err());
    }

    #[test]
    fn an_icon_cant_reach_outside() {
        let svg =
            |inside: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{inside}</svg>"#);
        check_icon(svg(r##"<defs><path id="a" d="M0 0h9"/></defs><use href="#a"/><g fill="url(#a)"/>"##).as_bytes())
            .unwrap();
        for bad in [
            r#"<image href="/etc/passwd"/>"#,
            r#"<use href="other.svg#a"/>"#,
            r#"<path fill="url(http://x/y)"/>"#,
            r#"<style>@import "x"</style>"#,
            r#"<script/>"#,
        ] {
            assert!(check_icon(svg(bad).as_bytes()).is_err(), "{bad}");
        }
        let entity = format!("<!DOCTYPE svg [<!ENTITY x SYSTEM \"file:///etc/passwd\">]>{}", svg("&x;"));
        assert!(check_icon(entity.as_bytes()).is_err());
        for (_, icon) in crate::ui::assets::ICONS {
            check_icon(icon).unwrap();
        }
        // and the skin goes on without it
        let mut files = skin("");
        files.insert("icons/mic.svg".into(), svg(r#"<image href="/x"/>"#).into_bytes());
        files.insert("icons/play.svg".into(), svg("").into_bytes());
        files.insert("fonts/x.ttf".into(), b"nothing".to_vec());
        let s = Skin::read(files, None).unwrap();
        assert_eq!((s.icons().map(|i| i.0).collect::<Vec<_>>(), s.warnings.len()), (vec!["play"], 2));
    }

    #[test]
    fn addresses_are_understood() {
        let read = |t: &str| Address::read(t).unwrap();
        let a = read("ana/skins/papel");
        assert_eq!(
            (a.url.as_str(), a.folder.as_deref()),
            ("https://codeload.github.com/ana/skins/zip/HEAD", Some("papel"))
        );
        assert_eq!(read("https://github.com/ana/skins/tree/main/a/b").folder.as_deref(), Some("a/b"));
        let a = read("https://github.com/ana/skins/blob/main/themes/x.json");
        assert_eq!(
            (a.url.as_str(), a.name.as_str()),
            ("https://raw.githubusercontent.com/ana/skins/main/themes/x.json", "x.json")
        );
        assert_eq!(read("https://example.com/a/Papel.transcriberskin").site, "example.com");
        for bad in ["", "ana", "http://example.com/x.json", "file:///etc/passwd", "https://u:p@example.com/x", "a b/c"]
        {
            assert!(Address::read(bad).is_err(), "{bad}");
        }
        // a repository with several: the one asked for
        let repo = zip(&[
            ("skins-1/a/skin.toml", HEAD.as_bytes()),
            ("skins-1/b/skin.toml", b"id = \"b\"\nname = \"B\"\nversion = \"1\""),
        ]);
        assert!(unpack(&repo, None).unwrap_err().to_string().contains("a, b"));
        let Ok(Incoming::Skin(s)) = Incoming::read("x.zip", repo, Some("b")) else { panic!() };
        assert_eq!(s.id(), "b");
    }

    #[test]
    fn the_example_in_the_guide_works() {
        let guide = include_str!("../../../docs/skins.md");
        let example = guide.split("```toml\n").nth(1).unwrap().split("```").next().unwrap();
        let s = Skin::read(Files::from([(MANIFEST.into(), example.into())]), None).unwrap();
        assert_eq!(s.warnings, []);
        let all = Library::default();
        for name in [s.manifest.theme.light_name, s.manifest.theme.dark_name] {
            assert!(all.theme(&name.unwrap(), None).is_some());
        }
    }

    /// With `TRANSCRIBER_ONLINE=1`, from GitHub itself.
    #[test]
    fn themes_are_fetched_from_where_they_are_published() {
        if std::env::var_os("TRANSCRIBER_ONLINE").is_none() {
            return;
        }
        for (address, name) in [
            ("https://github.com/longbridge/gpui-kit/blob/main/themes/ayu.json", "Ayu Light"),
            ("https://github.com/tinted-theming/schemes/blob/spec-0.11/base16/nord.yaml", "Nord"),
        ] {
            let Ok(Incoming::Themes(_, _, all)) = Address::read(address).unwrap().fetch() else { panic!("{address}") };
            assert_eq!(all[0].name, name);
        }
        // a whole repository, which has none
        let why = Address::read("tinted-theming/home").unwrap().fetch().err().unwrap();
        assert!(why.to_string().contains("skin.toml"), "{why:#}");
        assert!(Address::read("https://example.com/no.json").unwrap().fetch().is_err());
    }

    /// `TRANSCRIBER_WRITE=1 cargo test -p transcriber schema` brings it up to date.
    #[test]
    fn the_schema_published_is_the_one_used() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/skin.schema.json");
        if std::env::var_os("TRANSCRIBER_WRITE").is_some() {
            std::fs::write(path, schema()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(path).unwrap_or_default(), schema());
    }
}
