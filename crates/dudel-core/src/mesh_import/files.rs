//! The files a model names: its materials, its data and its pictures. They
//! are only ever looked for in the model's own folder and below it.
use crate::mesh::Texture;
use std::{
    collections::HashMap,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Largest picture file, and largest text file of materials.
pub(super) const MAX_PICTURE: u64 = 128 << 20;
/// Bytes read from all other files together.
const MAX_READ: u64 = 1 << 30;
/// Texture pixels in one model, 2 GB of them.
const MAX_TEXELS: u64 = 1 << 29;
const MAX_NOTES: usize = 6;

pub(crate) struct Files<'a> {
    folder: Option<&'a Path>,
    /// What could not be read, for the person who opened the model.
    pub notes: Vec<String>,
    pictures: HashMap<String, Option<Arc<Texture>>>,
    left: u64,
    texels: u64,
}

impl<'a> Files<'a> {
    pub fn new(folder: Option<&'a Path>) -> Self {
        Self {
            folder,
            notes: Vec::new(),
            pictures: HashMap::new(),
            left: MAX_READ,
            texels: MAX_TEXELS,
        }
    }
    pub fn note(&mut self, text: String) {
        if self.notes.len() < MAX_NOTES && !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }
    /// The file at exactly this relative path.
    pub fn read(&mut self, name: &str, most: u64) -> Option<Vec<u8>> {
        let bytes = beside(self.folder, name, most.min(self.left))?;
        self.left -= bytes.len() as u64;
        Some(bytes)
    }
    /// The file at this path or, as exporters write paths from the computer
    /// they ran on, the file of that name with the model.
    pub fn find(&mut self, name: &str, most: u64) -> Option<Vec<u8>> {
        let last = base(name);
        self.read(name, most)
            .or_else(|| self.read(last, most))
            .or_else(|| self.read(&format!("textures/{last}"), most))
    }
    /// Decode a picture kept in the model itself.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Arc<Texture>, String> {
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_dimensions()
            .map_err(|e| e.to_string())?;
        let size = u64::from(width) * u64::from(height);
        if size > self.texels {
            return Err("its textures are too large together".into());
        }
        let texture = crate::mesh::decode_texture(bytes)?;
        self.texels -= size;
        Ok(texture)
    }
    /// A picture in another file, each read once. Without it the model
    /// still opens, with a note.
    pub fn picture(&mut self, name: &str, exact: bool) -> Option<Arc<Texture>> {
        if let Some(known) = self.pictures.get(name) {
            return known.clone();
        }
        let bytes = if exact {
            self.read(name, MAX_PICTURE)
        } else {
            self.find(name, MAX_PICTURE)
        };
        let shown = super::short(base(name));
        let picture = match bytes.map(|bytes| self.decode(&bytes)) {
            Some(Ok(picture)) => Some(picture),
            Some(Err(_)) => {
                self.note(format!("The texture {shown} could not be read"));
                None
            }
            None => {
                self.note(format!("The texture {shown} is not with the model"));
                None
            }
        };
        self.pictures.insert(name.into(), picture.clone());
        picture
    }
}

/// The last part of a path written on any system.
pub(super) fn base(name: &str) -> &str {
    name.trim().rsplit(['/', '\\']).next().unwrap_or("")
}

/// A file named by a model, next to it or below; never anywhere else.
fn beside(folder: Option<&Path>, name: &str, most: u64) -> Option<Vec<u8>> {
    let folder = folder?;
    // A model opened by its bare name is in the current folder.
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let name = name.trim().replace('\\', "/");
    // Drives, URL schemes and hidden streams all have a colon.
    if name.contains(':') {
        return None;
    }
    let relative = PathBuf::from(name);
    let mut parts = relative
        .components()
        .filter(|c| *c != Component::CurDir)
        .peekable();
    parts.peek()?;
    if !parts.all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let path = folder.join(relative);
    // Links must not lead out either.
    if let (Ok(folder), Ok(path)) = (folder.canonicalize(), path.canonicalize())
        && !path.starts_with(folder)
    {
        return None;
    }
    let file = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
    if file.len() > most {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(most)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// `%20` and the like, as they stand in web addresses.
pub(super) fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let digit = |at: usize| (*bytes.get(at)? as char).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (digit(at + 1), digit(at + 2))
        {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    out
}

/// What a `data:` address holds, or None when it is not one.
pub(super) fn data_address(address: &str) -> Option<Result<Vec<u8>, String>> {
    let scheme = address.get(..5)?;
    if !scheme.eq_ignore_ascii_case("data:") {
        return None;
    }
    let damaged = || "its data is damaged".to_string();
    let Some((kind, data)) = address[5..].split_once(',') else {
        return Some(Err(damaged()));
    };
    if !kind.to_ascii_lowercase().ends_with(";base64") {
        return Some(Ok(percent_decoded(data)));
    }
    Some(base64(data.as_bytes()).ok_or_else(damaged))
}

fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut held, mut bits) = (0u32, 0);
    for &b in text {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b if b.is_ascii_whitespace() => continue,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_only_looked_for_beside_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("sub");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(dir.path().join("paint.mtl"), "x").unwrap();
        std::fs::write(inner.join("in it.mtl"), "yy").unwrap();
        let whole = dir.path().join("paint.mtl").display().to_string();
        for outside in [
            "../paint.mtl",
            "..\\paint.mtl",
            "./../paint.mtl",
            "/paint.mtl",
            "file:///paint.mtl",
            "https://example.com/paint.mtl",
            &whole,
            ".",
            "",
        ] {
            assert!(beside(Some(&inner), outside, 100).is_none(), "{outside}");
        }
        assert!(beside(Some(dir.path()), "paint.mtl", 100).is_some());
        for inside in ["sub/in it.mtl", "sub\\in it.mtl", "./sub/in it.mtl"] {
            assert_eq!(beside(Some(dir.path()), inside, 100).unwrap(), b"yy");
        }
        assert!(beside(Some(dir.path()), "sub/in it.mtl", 1).is_none());
        assert!(beside(Some(dir.path()), "sub", 100).is_none());
        assert!(beside(None, "paint.mtl", 100).is_none());
        // A path from another computer finds the file of that name.
        let mut files = Files::new(Some(&inner));
        assert_eq!(files.find("C:\\Users\\me\\in it.mtl", 100).unwrap(), b"yy");
        assert!(files.find("../paint.mtl", 100).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn links_do_not_lead_out_of_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("sub");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(dir.path().join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret"), inner.join("link")).unwrap();
        assert!(beside(Some(&inner), "link", 100).is_none());
    }

    #[test]
    fn addresses_are_decoded() {
        assert_eq!(percent_decoded("a%20b%C3%A9%2"), "a b\u{e9}%2".as_bytes());
        let data = |a: &str| data_address(a).unwrap();
        assert_eq!(data("data:;base64,SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(data("data:text/plain,a%20b").unwrap(), b"a b");
        assert!(data("data:;base64,S*").is_err());
        assert!(data("data:nothing").is_err());
        assert!(data_address("scene.bin").is_none());
        assert!(data_address("d\u{e9}\u{e9}").is_none());
    }
}
