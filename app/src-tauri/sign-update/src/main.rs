//! Signs the update file of the app in a release, in the form that Tauri's signer gave the
//! released apps: a minisign signature with base64 around it.
//!
//! The key and its password come only from the environment, under the names that Tauri uses. No
//! message shows them or an error that could quote them. They are overwritten in memory after use
//! where this program holds them; `minisign` 0.10 and the environment itself keep copies until the
//! program ends.

use std::env;
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign::{KeyPair, SecretKey, SecretKeyBox};
use minisign_verify::{Error as VerifyError, PublicKey, Signature};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const KEY: &str = "TAURI_SIGNING_PRIVATE_KEY";
const PASSWORD: &str = "TAURI_SIGNING_PRIVATE_KEY_PASSWORD";

const USAGE: &str = "usage:
  sign-update throwaway <key file> <public key file>
      make a key pair for a try, never for a release
  sign-update sign <file> <public key file>
      write <file>.sig for this version of Notedown, and check it with the public key
  sign-update verify <file> <signature file> <public key file> <version>
      check that the updater of the released apps takes the file when latest.json has this
      signature and this version. The public key file is byte for byte the pubkey of the updater

sign reads the key from TAURI_SIGNING_PRIVATE_KEY and its password from
TAURI_SIGNING_PRIVATE_KEY_PASSWORD. throwaway takes the password from there too, without one it is
empty.";

/// What a person reads when it fails. Never made from an error of the key.
type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let paths: Vec<&Path> = args.iter().skip(1).map(Path::new).collect();
    let done = match (args.first().and_then(|c| c.to_str()), paths.as_slice()) {
        (Some("throwaway"), [key, public]) => throwaway(key, public),
        (Some("sign"), [file, public]) => sign(file, public),
        (Some("verify"), [file, sig, public, version]) => {
            verify(file, sig, public, &version.to_string_lossy())
                .map(|comment| format!("{} is signed: {comment}", file.display()))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(text) => {
            eprintln!("error: {text}");
            ExitCode::FAILURE
        }
    }
}

fn throwaway(key: &Path, public: &Path) -> Result<String> {
    let password = if env::var_os(PASSWORD).is_some() {
        secret(PASSWORD)?
    } else {
        Zeroizing::default()
    };
    let failed = |_| "could not make a key".to_owned();
    let pair = KeyPair::generate_encrypted_keypair(Some(password.to_string())).map_err(failed)?;
    let secret_text = Zeroizing::new(pair.sk.to_box(None).map_err(failed)?.into_string());
    let public_text = pair.pk.to_box().map_err(failed)?.into_string();

    let key_file = unnamed(key, &Zeroizing::new(STANDARD.encode(&*secret_text)), 0o600)?;
    let public_file = unnamed(public, &STANDARD.encode(public_text), 0o644)?;
    // Never over a file: it could be the real key.
    let there = |path: &Path| format!("{} is there already or cannot be written", path.display());
    public_file
        .persist_noclobber(public)
        .map_err(|_| there(public))?;
    if key_file.persist_noclobber(key).is_err() {
        // The public key is the one from the line above.
        let _ = fs::remove_file(public);
        return Err(there(key));
    }
    Ok(format!(
        "made the throwaway key {} and {}",
        key.display(),
        public.display()
    ))
}

fn sign(file: &Path, public: &Path) -> Result<String> {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.contains(char::is_control))
        .ok_or("the name of the file does not fit into a signature")?;
    let data = read(file)?;
    let key = signing_key()?;
    let time = UNIX_EPOCH
        .elapsed()
        .map_err(|_| "the clock of this Mac is wrong")?
        .as_secs();
    // The updater compares the version with the one in latest.json. All versions of the
    // repository are the same (scripts/ci/version-pins.sh).
    let comment = format!(
        "timestamp:{time}\tfile:{name}\tversion:{}",
        env!("CARGO_PKG_VERSION")
    );
    let signature = minisign::sign(
        None,
        &key,
        Cursor::new(&data),
        Some(&comment),
        Some("signature from tauri secret key"),
    )
    .map_err(|_| "could not sign the file")?;

    let mut target = file.as_os_str().to_owned();
    target.push(".sig");
    let target = PathBuf::from(target);
    let made = unnamed(&target, &STANDARD.encode(signature.into_string()), 0o644)?;
    // What is on the disk now, with the key that the apps have.
    verify(file, made.path(), public, env!("CARGO_PKG_VERSION"))?;
    made.persist(&target)
        .map_err(|e| format!("could not write {}: {}", target.display(), e.error))?;
    Ok(format!("made {}: {comment}", target.display()))
}

/// Says yes only when `verify_signature` of tauri-plugin-updater 2.14.1 would, the updater of 0.3.1.
/// Gives back the comment, which is signed too.
///
/// Stricter than the updater in three things that every release fulfills: it takes no old kind of
/// signature, the comment must name a version, and that version must be written like the expected
/// one (the updater takes `v1.2.3` for `1.2.3`).
fn verify(file: &Path, sig: &Path, public: &Path, version: &str) -> Result<String> {
    let key = updater_text(&read(public)?)
        .and_then(|text| PublicKey::decode(&text).ok())
        .ok_or_else(|| {
            format!(
                "{} is not a public key as the updater wants it: one line of base64, without a \
                 line end",
                public.display()
            )
        })?;
    let signature = updater_text(&read(sig)?)
        .and_then(|text| Signature::decode(&text).ok())
        .ok_or_else(|| {
            format!(
                "{} is not a signature as the updater wants it: one line of base64, without a \
                 line end",
                sig.display()
            )
        })?;
    match key.verify(&read(file)?, &signature, false) {
        Ok(()) => {}
        Err(VerifyError::UnexpectedKeyId) => {
            return Err(format!(
                "the signature is from another key than {}, so no app could install the update",
                public.display()
            ));
        }
        Err(VerifyError::UnexpectedAlgorithm) => {
            return Err("the signature is of the old kind, no release has one".to_owned());
        }
        Err(_) => return Err(format!("the signature does not fit {}", file.display())),
    }
    // Only now: until here anybody could have written the comment.
    let comment = signature.trusted_comment();
    match comment
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
    {
        Some(signed) if signed == version => Ok(comment.to_owned()),
        Some(signed) => Err(format!(
            "the signature is for version {signed}, not for {version}"
        )),
        None => Err("the signature names no version".to_owned()),
    }
}

/// The text in the base64, read like the updater does it: no blank and no line end is forgiven.
fn updater_text(bytes: &[u8]) -> Option<String> {
    String::from_utf8(STANDARD.decode(bytes).ok()?).ok()
}

fn signing_key() -> Result<SecretKey> {
    let text = secret(KEY)?;
    let password = secret(PASSWORD)?;
    if text.trim().is_empty() {
        return Err(format!("{KEY} is empty"));
    }
    let text = key_text(&text).ok_or_else(|| format!("{KEY} cannot be read"))?;
    // A password that is Some never asks on the terminal.
    SecretKeyBox::from(text.to_string())
        .into_secret_key(Some(password.to_string()))
        .map_err(|e| match e.kind() {
            minisign::ErrorKind::Verify => format!("wrong password for {KEY}"),
            _ => format!("{KEY} cannot be read"),
        })
}

/// The value of a variable. Not `env::var`: its error shows a value that is not text.
fn secret(name: &str) -> Result<Zeroizing<String>> {
    let value = env::var_os(name).ok_or_else(|| format!("{name} is not set"))?;
    match value.into_string() {
        Ok(value) => Ok(Zeroizing::new(value)),
        Err(value) => {
            drop(Zeroizing::new(value.into_encoded_bytes()));
            Err(format!("{name} is not text"))
        }
    }
}

/// The lines of a private key. The secret of a release can be these lines or Tauri's base64 around
/// them.
fn key_text(text: &str) -> Option<Zeroizing<String>> {
    let text = text.trim();
    if text.starts_with("untrusted comment:") {
        return Some(Zeroizing::new(text.to_owned()));
    }
    let inner = Zeroizing::new(STANDARD.decode(text).ok()?);
    Some(Zeroizing::new(std::str::from_utf8(&inner).ok()?.to_owned()))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

/// A complete file beside `target`, without its name yet. It goes away when it does not get one.
fn unnamed(target: &Path, text: &str, mode: u32) -> Result<NamedTempFile> {
    let folder = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let failed = |e: std::io::Error| format!("could not write in {}: {e}", folder.display());
    let mut file = NamedTempFile::new_in(folder).map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(failed)?;
    // tempfile makes it for the user alone, so a key is never open to others.
    file.as_file()
        .set_permissions(Permissions::from_mode(mode))
        .map_err(failed)?;
    file.as_file().sync_all().map_err(failed)?;
    Ok(file)
}
