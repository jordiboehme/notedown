//! The base model: the hand that every own hand starts from.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use gargot::Model;
use notedown_ocr::error::OcrError;
use notedown_ocr::model::{ModelFile, cache_dir, download_from};
use sha2::{Digest, Sha256};

use crate::Error;

/// The base model of Gargot. It comes from Ductus and has other terms than the code.
pub const BASE: ModelFile = ModelFile {
    file_name: "ductus-base-1.fchw",
    size: 14_739_181,
    sha256: "8809b1fd281e7d27ce2fc771a75adbcb2a80c820534e70a6ad7c8cc655a4ffb7",
};

/// Where [`pull_base`] takes it from.
pub const BASE_URL: &str = "https://github.com/jordiboehme/gargot/releases/download/model-ductus-base-1/ductus-base-1.fchw";

/// The place of the base model: with the OCR models, not with the private data.
pub fn base_path() -> Result<PathBuf, Error> {
    let dir = cache_dir().map_err(|_| Error::NoModelFolder)?;
    Ok(dir.join(BASE.file_name))
}

/// Read the base model. Its size and SHA-256 are checked each time.
pub fn load_base() -> Result<Model, Error> {
    load(&base_path()?, &BASE)
}

/// Download the base model, unless the right one is there. `progress` gets the bytes done and
/// all bytes. A download that was cut off goes on where it ended.
pub fn pull_base(progress: &mut dyn FnMut(u64, u64)) -> Result<(), Error> {
    pull(BASE_URL, &BASE, &base_path()?, progress)
}

fn load(path: &Path, file: &ModelFile) -> Result<Model, Error> {
    let bytes = std::fs::read(path).map_err(|source| match source.kind() {
        ErrorKind::NotFound => Error::BaseMissing,
        _ => io_err(path, source),
    })?;
    let right =
        bytes.len() as u64 == file.size && const_hex::encode(Sha256::digest(&bytes)) == file.sha256;
    if !right {
        return Err(Error::BaseDamaged);
    }
    Model::from_bytes(&bytes).map_err(|_| Error::BaseDamaged)
}

fn io_err(path: &Path, source: std::io::Error) -> Error {
    let path = path.to_path_buf();
    Error::Io { path, source }
}

fn pull(
    url: &str,
    file: &ModelFile,
    path: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Error> {
    if load(path, file).is_ok() {
        progress(file.size, file.size);
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    }
    download_from(url, file, path, &mut |_, done, all| progress(done, all)).map_err(|e| match e {
        OcrError::Io(source) => io_err(path, source),
        OcrError::Checksum { .. } => Error::BaseDamaged,
        e => Error::Download(e),
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::learn::tests::TINY;

    const TINY_FILE: ModelFile = ModelFile {
        file_name: "tiny.fchw",
        size: TINY.len() as u64,
        sha256: "af20b85c41781be331db74e57a3eaf17d53a0d586ad535554c8bdfd08493413f",
    };

    /// Answers one request with `status` and `body`, and gives its URL.
    fn serve(status: &'static str, body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/tiny.fchw", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let length = body.len();
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        });
        url
    }

    #[test]
    fn the_base_model_is_with_the_other_models() {
        let path = base_path().unwrap();
        assert_eq!(path, cache_dir().unwrap().join("ductus-base-1.fchw"));
    }

    #[test]
    fn only_the_right_file_is_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiny.fchw");
        let missing = load(&path, &TINY_FILE).unwrap_err();
        assert!(matches!(missing, Error::BaseMissing));
        assert_eq!(
            missing.to_string(),
            "The base model is missing. Download it first."
        );

        std::fs::write(&path, TINY).unwrap();
        assert_eq!(load(&path, &TINY_FILE).unwrap().name(), "tiny");

        let mut changed = TINY.to_vec();
        changed[TINY.len() / 2] ^= 1;
        for wrong in [&TINY[1..], &changed, b""] {
            std::fs::write(&path, wrong).unwrap();
            let e = load(&path, &TINY_FILE).unwrap_err();
            assert!(matches!(e, Error::BaseDamaged));
            assert_eq!(
                e.to_string(),
                "The base model is damaged. Download it again."
            );
        }
        // A good model, but not the pinned one.
        std::fs::write(&path, TINY).unwrap();
        assert!(matches!(load(&path, &BASE), Err(Error::BaseDamaged)));
    }

    #[test]
    fn a_download_replaces_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models/tiny.fchw");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"damaged").unwrap();
        let mut seen = Vec::new();
        let url = serve("200 OK", TINY);
        pull(&url, &TINY_FILE, &path, &mut |done, all| {
            seen.push((done, all));
        })
        .unwrap();
        assert!(load(&path, &TINY_FILE).is_ok());
        assert_eq!(seen.last(), Some(&(TINY_FILE.size, TINY_FILE.size)));
        assert!(seen.is_sorted());

        // Now it is there: the server is gone and nothing asks for it.
        seen.clear();
        pull(&url, &TINY_FILE, &path, &mut |done, all| {
            seen.push((done, all));
        })
        .unwrap();
        assert_eq!(seen, [(TINY_FILE.size, TINY_FILE.size)]);
    }

    #[test]
    fn a_failed_download_says_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        // The folder is not there yet.
        let path = dir.path().join("models/tiny.fchw");
        let pull = |url: String| pull(&url, &TINY_FILE, &path, &mut |_, _| {}).unwrap_err();
        let e = pull(serve("404 Not Found", b""));
        assert!(matches!(e, Error::Download(_)));
        assert_eq!(
            e.to_string(),
            "The base model could not be downloaded. Check the internet connection and try again."
        );
        // The right size, but another content.
        static OTHER: [u8; TINY.len()] = [7; TINY.len()];
        assert!(matches!(pull(serve("200 OK", &OTHER)), Error::BaseDamaged));
        assert!(!path.exists());
    }
}
