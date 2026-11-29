//! The languages OCR reads. The model built into LimarePDF reads the languages written in
//! Latin letters, Chinese and Japanese; the others are read with a model published for them,
//! a language file the user downloads and adds (`models/README.md`). LimarePDF downloads
//! nothing itself: a file is checked against the size and SHA-256 built in here when it is
//! added and each time it is loaded.

use crate::Result;
use anyhow::{anyhow, bail, Context};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A language, or the languages of a script, that OCR reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OcrLanguage {
    /// The languages written in Latin letters: English, French, Polish and others (not
    /// Vietnamese: most of its letters with two marks aren't the model's).
    #[default]
    Latin,
    /// Chinese, simplified and traditional, written across.
    Chinese,
    /// Japanese, written across.
    Japanese,
    Korean,
    /// Russian, Ukrainian, Bulgarian, Serbian and the other languages written in Cyrillic.
    Cyrillic,
    /// Modern Greek, written with one accent (monotonic).
    Greek,
    /// Arabic, written right to left.
    Arabic,
}

impl OcrLanguage {
    /// All of them, in the order they are offered.
    pub const ALL: [OcrLanguage; 7] = [
        OcrLanguage::Latin,
        OcrLanguage::Chinese,
        OcrLanguage::Japanese,
        OcrLanguage::Korean,
        OcrLanguage::Cyrillic,
        OcrLanguage::Greek,
        OcrLanguage::Arabic,
    ];

    /// Its name in settings and on the command line: "latin", "korean" and so on.
    pub fn key(self) -> &'static str {
        match self {
            OcrLanguage::Latin => "latin",
            OcrLanguage::Chinese => "chinese",
            OcrLanguage::Japanese => "japanese",
            OcrLanguage::Korean => "korean",
            OcrLanguage::Cyrillic => "cyrillic",
            OcrLanguage::Greek => "greek",
            OcrLanguage::Arabic => "arabic",
        }
    }

    /// The language a [`OcrLanguage::key`] names, in any case.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|l| l.key().eq_ignore_ascii_case(key.trim()))
    }

    /// Its name, for people: "Cyrillic (Russian, Ukrainian and others)".
    pub fn name(self) -> &'static str {
        match self {
            OcrLanguage::Latin => "Latin alphabet",
            OcrLanguage::Chinese => "Chinese",
            OcrLanguage::Japanese => "Japanese",
            OcrLanguage::Korean => "Korean",
            OcrLanguage::Cyrillic => "Cyrillic (Russian, Ukrainian and others)",
            OcrLanguage::Greek => "Greek (modern)",
            OcrLanguage::Arabic => "Arabic",
        }
    }

    /// The language file it is read with, when the model built in doesn't read it.
    pub fn file(self) -> Option<&'static LanguageFile> {
        match self {
            OcrLanguage::Latin | OcrLanguage::Chinese | OcrLanguage::Japanese => None,
            OcrLanguage::Korean => Some(&KOREAN),
            OcrLanguage::Cyrillic => Some(&CYRILLIC),
            OcrLanguage::Greek => Some(&GREEK),
            OcrLanguage::Arabic => Some(&ARABIC),
        }
    }
}

/// A language's model as published, for a language the model built in doesn't read: where
/// to download it, and the size and SHA-256 a file added must have.
#[derive(Debug, PartialEq, Eq)]
pub struct LanguageFile {
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// The model's characters, one a line in the order of its classes (`models/`).
    pub(crate) characters: &'static str,
}

/// PaddleOCR's text recognition models for the languages, by PaddlePaddle (Apache-2.0; see
/// `models/README.md`), at the revisions LimarePDF was tested with.
static KOREAN: LanguageFile = LanguageFile {
    url: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/\
          5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.onnx",
    size: 13_418_787,
    sha256: "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
    characters: include_str!("../models/korean-chars.txt"),
};
static CYRILLIC: LanguageFile = LanguageFile {
    url: "https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx/resolve/\
          2cef88145434beb8afa9dd82d77d799eb1ad7b29/inference.onnx",
    size: 8_048_799,
    sha256: "5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5",
    characters: include_str!("../models/cyrillic-chars.txt"),
};
static GREEK: LanguageFile = LanguageFile {
    url: "https://huggingface.co/PaddlePaddle/el_PP-OCRv5_mobile_rec_onnx/resolve/\
          8152b89d2ee0e1d4c92decab75fe75e5e3d836b6/inference.onnx",
    size: 7_808_735,
    sha256: "2acf17fcaea2bc81b878e311e6263b8885f48bb03796f75f9f30ed3242bbaa6d",
    characters: include_str!("../models/greek-chars.txt"),
};
static ARABIC: LanguageFile = LanguageFile {
    url: "https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx/resolve/\
          14aaedcd75825982689ecf5cd64ab33ee083215a/inference.onnx",
    size: 7_998_947,
    sha256: "799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110",
    characters: include_str!("../models/arabic-chars.txt"),
};

/// The folder of the language files added: one a language, named by its key, `korean.onnx`.
#[derive(Clone, Debug)]
pub struct LanguageFiles {
    dir: PathBuf,
    /// Each language's file as published: [`OcrLanguage::file`], but in tests.
    pins: fn(OcrLanguage) -> Option<&'static LanguageFile>,
}

impl LanguageFiles {
    /// The `ocr-languages` folder in LimarePDF's settings folder; `None` when there is no
    /// settings folder.
    pub fn default_dir() -> Option<PathBuf> {
        crate::settings_dir().map(|d| d.join("ocr-languages"))
    }

    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            pins: OcrLanguage::file,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The language file `language` is read with, when the model built in doesn't read it.
    pub(crate) fn file(&self, language: OcrLanguage) -> Option<&'static LanguageFile> {
        (self.pins)(language)
    }

    /// Where `language`'s file is kept once added.
    fn path(&self, language: OcrLanguage) -> PathBuf {
        self.dir.join(format!("{}.onnx", language.key()))
    }

    /// Whether `language` can be read: the model built in reads it, or its file has been
    /// added (checked again when it is loaded).
    pub fn has(&self, language: OcrLanguage) -> bool {
        self.file(language).is_none() || self.path(language).is_file()
    }

    /// Add the language file at `path`, copied into the folder, in place of the one there for
    /// its language: refused unless it is the file published for one of the languages, by its
    /// size and SHA-256. The language it is for.
    pub fn add(&self, path: &Path) -> Result<OcrLanguage> {
        let not = || {
            anyhow!(
                "{} isn't one of the language files LimarePDF reads: download the file from the \
                 link given for its language",
                path.display()
            )
        };
        let size = (std::fs::metadata(path))
            .with_context(|| format!("reading {}", path.display()))?
            .len();
        let sized: Vec<(OcrLanguage, &LanguageFile)> = (OcrLanguage::ALL.into_iter())
            .filter_map(|l| self.file(l).filter(|f| f.size == size).map(|f| (l, f)))
            .collect();
        if sized.is_empty() {
            return Err(not());
        }
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let sum = sha256(&bytes);
        let Some(&(language, _)) = sized.iter().find(|(_, f)| f.sha256 == sum) else {
            return Err(not());
        };
        crate::write_private(&self.path(language), &bytes)?;
        Ok(language)
    }

    /// Remove `language`'s file; whether there was one.
    pub fn remove(&self, language: OcrLanguage) -> Result<bool> {
        let path = self.path(language);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
        }
    }

    /// The model in `language`'s file, published as `file`, checked again: one changed since
    /// it was added isn't loaded.
    pub(crate) fn model(&self, language: OcrLanguage, file: &LanguageFile) -> Result<Vec<u8>> {
        let path = self.path(language);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
                "{} is read with a language file that hasn't been added: download it from {}, \
                 then add it (`limarepdf-cli ocr-language add FILE`, or Add language file in \
                 the app's Recognise text tool)",
                language.name(),
                file.url
            ),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        if bytes.len() as u64 != file.size || sha256(&bytes) != file.sha256 {
            bail!(
                "{} has changed since it was added: add the language file for {} again \
                 (download it from {})",
                path.display(),
                language.name(),
                file.url
            );
        }
        Ok(bytes)
    }
}

/// The SHA-256 of `bytes`, in lower-case hex.
fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file pinned for Korean in the tests: the 20 bytes "made up, not a model".
    static MADE_UP: LanguageFile = LanguageFile {
        url: "https://example.org/made-up.onnx",
        size: 20,
        sha256: "12e81068afe22ec349826b6c3d8f43059f483f0f773a29df1560cca8cbdc3486",
        characters: "",
    };

    fn made_up(language: OcrLanguage) -> Option<&'static LanguageFile> {
        match language {
            OcrLanguage::Korean => Some(&MADE_UP),
            l => l.file(),
        }
    }

    /// Each language by its key, Latin letters the default, and the languages the model
    /// built in doesn't read with a file to add for each.
    #[test]
    fn languages_are_named_by_their_keys() {
        for l in OcrLanguage::ALL {
            assert_eq!(OcrLanguage::from_key(l.key()), Some(l));
        }
        assert_eq!(OcrLanguage::from_key("Korean"), Some(OcrLanguage::Korean));
        assert_eq!(OcrLanguage::from_key("hebrew"), None);
        assert_eq!(OcrLanguage::default(), OcrLanguage::Latin);
        let files: Vec<&str> = (OcrLanguage::ALL.into_iter())
            .filter(|l| l.file().is_some())
            .map(OcrLanguage::key)
            .collect();
        assert_eq!(files, ["korean", "cyrillic", "greek", "arabic"]);
        for l in OcrLanguage::ALL.into_iter().filter_map(OcrLanguage::file) {
            assert!(l.url.starts_with("https://huggingface.co/PaddlePaddle/"));
            assert!(!l.url.contains(' ') && l.url.ends_with("/inference.onnx"));
            assert_eq!(l.sha256.len(), 64);
        }
    }

    /// The files the language tests (group G7) are given are the ones pinned:
    /// tools/fetch-ocr-languages.sh lists each language's address and SHA-256 as here.
    #[test]
    fn the_language_tests_fetch_the_files_pinned() {
        let script = include_str!("../tools/fetch-ocr-languages.sh").replace("\r\n", "\n");
        let listed: Vec<&str> = (script.lines())
            .filter(|l| l.contains(" https://"))
            .collect();
        let pinned: Vec<String> = (OcrLanguage::ALL.into_iter())
            .filter_map(|l| Some((l.key(), l.file()?)))
            .map(|(key, f)| format!("{key} {} {}", f.url, f.sha256))
            .collect();
        assert_eq!(listed, pinned);
    }

    /// Each language's characters are its model's `character_dict` at the revision pinned,
    /// as copied into `models/`: Greek and Cyrillic letters look like Latin ones, so a list
    /// copied wrong would read well and write the wrong letters.
    #[test]
    fn character_lists_are_the_ones_published() {
        for (language, lines, sum) in [
            (
                OcrLanguage::Korean,
                11_945,
                "a88071c68c01707489baa79ebe0405b7beb5cca229f4fc94cc3ef992328802d7",
            ),
            (
                OcrLanguage::Cyrillic,
                850,
                "db40aa52ceb112055be80c694afdf655d5d2c4f7873704524cc16a447ca913ba",
            ),
            (
                OcrLanguage::Greek,
                354,
                "31defc62c0c3ad3674a82da6192226a2ba98ef4ff014a7045cb88d59f9c3de31",
            ),
            (
                OcrLanguage::Arabic,
                747,
                "7f92f7dbb9b75a4787a83bfb4f6d14a8ab515525130c9d40a9036f61cf6999e9",
            ),
        ] {
            // A list checked out on Windows may end its lines with CR LF.
            let list = language.file().unwrap().characters.replace("\r\n", "\n");
            assert_eq!(list.lines().count(), lines, "{}", language.key());
            assert_eq!(sha256(list.as_bytes()), sum, "{}", language.key());
        }
    }

    /// A language file is added only when it is the one published, and kept checked: a file
    /// of another size or another SHA-256 is refused, as is one changed since it was added,
    /// and a language without its file says where to download it.
    #[test]
    fn language_files_are_checked() {
        let dir =
            std::env::temp_dir().join(format!("limarepdf-ocr-languages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = LanguageFiles {
            dir: dir.join("added"),
            pins: made_up,
        };
        assert!(files.has(OcrLanguage::Latin) && files.has(OcrLanguage::Chinese));
        assert!(!files.has(OcrLanguage::Korean));
        let missing = files.model(OcrLanguage::Korean, &MADE_UP).unwrap_err();
        let missing = format!("{missing:#}");
        assert!(
            missing.starts_with("Korean is read with a language file that hasn't been added")
                && missing.contains(MADE_UP.url),
            "{missing}"
        );
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let unknown = "isn't one of the language files LimarePDF reads: download the file from \
                       the link given for its language";
        for (name, bytes) in [
            ("short.onnx", &b"made up"[..]),
            ("other.onnx", &b"made up, not a mode!"[..]),
        ] {
            let e = format!("{:#}", files.add(&file(name, bytes)).unwrap_err());
            assert!(e.ends_with(unknown), "{e}");
        }
        assert!(!files.has(OcrLanguage::Korean));
        let added = files.add(&file("inference.onnx", b"made up, not a model"));
        assert_eq!(added.unwrap(), OcrLanguage::Korean);
        assert!(files.has(OcrLanguage::Korean) && !files.has(OcrLanguage::Greek));
        let read = files.model(OcrLanguage::Korean, &MADE_UP).unwrap();
        assert_eq!(read, b"made up, not a model");
        std::fs::write(dir.join("added/korean.onnx"), b"made up, not a mode!").unwrap();
        let changed = files.model(OcrLanguage::Korean, &MADE_UP).unwrap_err();
        let changed = format!("{changed:#}");
        let again = "korean.onnx has changed since it was added: add the language file for \
                     Korean again";
        assert!(changed.contains(again), "{changed}");
        assert!(files.remove(OcrLanguage::Korean).unwrap());
        assert!(!files.remove(OcrLanguage::Korean).unwrap());
        assert!(!files.has(OcrLanguage::Korean));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
