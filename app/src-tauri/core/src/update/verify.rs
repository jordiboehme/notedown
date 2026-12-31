//! What proves that a download is ours and that the app in it is the promised one.

use std::ffi::{CStr, OsString};
use std::fs::File;
use std::io::{Read, Seek};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSString, NSURL};
use semver::Version;

use super::codesign::{Codesign, No};

const NOT_SIGNED: &str = "the signature of the download is not the one of Notedown";
const NOT_SEALED: &str = "macOS does not accept the signature of the new app";
const NO_ABOUT: &str = "the new app does not say what it is";
const NOT_WHOLE: &str = "a program is missing in the new app";
const NOT_KNOWN: &str = "macOS does not know who signed this Notedown";
const TOO_LONG: &str =
    "macOS took too long to check the signature, try again later or restart your Mac";
const OTHER_MAC: &str = "the download is for another kind of Mac";

/// Runs beside the app's own program.
const SIDECAR: &str = "notedown";

/// The kinds of processor in a program file.
const HERE: u32 = if cfg!(target_arch = "aarch64") {
    0x0100_000c
} else {
    0x0100_0007
};
const ONE_KIND: u32 = 0xfeed_facf;
const MANY_KINDS: u32 = 0xcafe_babe;
/// The most kinds that a file for many of them has. A Java class starts with the same number, and has more.
const MOST_KINDS: u32 = 16;

/// Whether `signature`, as it stands in `latest.json`, is the one of `key` over all of `file`. Nothing may
/// be read out of the file before.
pub fn is_signed(file: &mut File, signature: &str, key: &str) -> Result<(), String> {
    let refused = |why: &dyn std::fmt::Display| {
        eprintln!("notedown: the signature of the update was refused: {why}");
        NOT_SIGNED.to_owned()
    };
    let text = |coded: &str| {
        let bytes = STANDARD.decode(coded).map_err(|why| refused(&why))?;
        String::from_utf8(bytes).map_err(|why| refused(&why))
    };
    let key = PublicKey::decode(&text(key)?).map_err(|why| refused(&why))?;
    let signature = Signature::decode(&text(signature)?).map_err(|why| refused(&why))?;
    // It takes only signatures over a hash of the file, which all releases have.
    let verifier = key.verify_stream(&signature);
    let mut verifier = verifier.map_err(|why| refused(&why))?;
    file.rewind().map_err(|why| refused(&why))?;
    let mut piece = vec![0; 64 * 1024];
    loop {
        match file.read(&mut piece).map_err(|why| refused(&why))? {
            0 => break,
            n => verifier.update(&piece[..n]),
        }
    }
    verifier.finalize().map_err(|why| refused(&why))
}

/// What an app says of itself in its `Info.plist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub id: String,
    pub version: Version,
    /// The name of its own program.
    pub program: String,
    /// The first macOS that it runs on.
    pub needs: Option<String>,
}

pub fn about(app: &Path) -> Result<About, String> {
    let list = app.join("Contents/Info.plist");
    let read = autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(list.to_str()?));
        // SAFETY: the kinds of the values are looked at below.
        let list: Retained<NSDictionary<NSString, AnyObject>> =
            unsafe { NSDictionary::dictionaryWithContentsOfURL_error(&url) }.ok()?;
        let text = |name: &str| {
            let value = list.objectForKey(&NSString::from_str(name))?;
            Some(value.downcast_ref::<NSString>()?.to_string())
        };
        Some(About {
            id: text("CFBundleIdentifier")?,
            version: Version::parse(&text("CFBundleShortVersionString")?).ok()?,
            program: text("CFBundleExecutable").filter(|name| is_name(name))?,
            needs: text("LSMinimumSystemVersion"),
        })
    });
    read.ok_or_else(|| NO_ABOUT.to_owned())
}

/// Whether it is the name of a file, and no path.
fn is_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(one)), None) if one == name)
}

/// The team that signed `app`, `None` for one without a certificate, as a build on this Mac has it.
pub fn team(app: &Path, codesign: &Codesign<'_>) -> Result<Option<String>, String> {
    let arguments = [
        "--display".as_ref(),
        "--verbose=2".as_ref(),
        app.as_os_str(),
    ];
    let said = codesign
        .says(&arguments)
        .map_err(|no| words(no, NOT_KNOWN))?;
    team_in(&said).ok_or_else(|| NOT_KNOWN.to_owned())
}

fn words(no: No, said: &str) -> String {
    match no {
        No::TooLong => TOO_LONG,
        No::Said | No::Stopped => said,
    }
    .to_owned()
}

/// The team in the words of codesign. The outer `None` stands for words that are not known.
fn team_in(said: &str) -> Option<Option<String>> {
    let mut lines = said.lines();
    let team = lines.find_map(|line| line.strip_prefix("TeamIdentifier="))?;
    if team == "not set" {
        return Some(None);
    }
    let is_team = !team.is_empty() && team.bytes().all(|one| one.is_ascii_alphanumeric());
    is_team.then(|| Some(team.to_owned()))
}

/// What codesign asks of the certificate: Apple gave it, and to this team.
fn rule(team: &str) -> String {
    format!("=anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
}

/// Whether nothing in `app` changed since it was signed, and with a `team`, whether a certificate of Apple
/// for this team signed it. The name of a team alone proves nothing: everybody can write it there.
pub fn seal(app: &Path, team: Option<&str>, codesign: &Codesign<'_>) -> Result<(), String> {
    let mut arguments: Vec<OsString> = ["--verify", "--deep", "--strict"].map(Into::into).into();
    if let Some(team) = team {
        arguments.extend(["-R".into(), rule(team).into()]);
    }
    arguments.push(app.into());
    let said = codesign.says(&arguments);
    said.map(|_| ()).map_err(|no| words(no, NOT_SEALED))
}

/// Whether the two programs of `app` are there and run on this Mac.
pub fn runs_here(app: &Path, about: &About) -> Result<(), String> {
    for name in [about.program.as_str(), SIDECAR] {
        let program = app.join("Contents/MacOS").join(name);
        let rights = std::fs::symlink_metadata(&program).ok();
        let can_run =
            |one: &std::fs::Metadata| one.is_file() && one.permissions().mode() & 0o111 == 0o111;
        if !rights.is_some_and(|one| can_run(&one)) {
            return Err(NOT_WHOLE.to_owned());
        }
        let kinds = File::open(&program).and_then(|file| kinds(&mut std::io::BufReader::new(file)));
        if !kinds.is_ok_and(|kinds| kinds.contains(&HERE)) {
            return Err(OTHER_MAC.to_owned());
        }
    }
    match (&about.needs, system_version()) {
        (Some(needs), Some(has)) if !is_enough(needs, &has) => {
            Err(format!("the new version needs macOS {needs}"))
        }
        _ => Ok(()),
    }
}

/// The kinds of processor that a program is for.
fn kinds(program: &mut impl Read) -> std::io::Result<Vec<u32>> {
    let mut next = || {
        let mut word = [0; 4];
        program.read_exact(&mut word).map(|()| word)
    };
    let first = next()?;
    if u32::from_le_bytes(first) == ONE_KIND {
        return Ok(vec![u32::from_le_bytes(next()?)]);
    }
    let mut all = Vec::new();
    if u32::from_be_bytes(first) == MANY_KINDS {
        for _ in 0..u32::from_be_bytes(next()?).min(MOST_KINDS) {
            // The kind, and four words about where its part is.
            all.push(u32::from_be_bytes(next()?));
            for _ in 0..4 {
                next()?;
            }
        }
    }
    Ok(all)
}

fn system_version() -> Option<String> {
    let mut text = [0u8; 32];
    let mut length = text.len();
    // SAFETY: the name ends with a zero byte, and `length` says how much room there is.
    let done = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            text.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    let text = CStr::from_bytes_until_nul(&text)
        .ok()
        .filter(|_| done == 0)?;
    text.to_str().ok().map(str::to_owned)
}

fn is_enough(needs: &str, has: &str) -> bool {
    let numbers = |text: &str| -> Option<[u32; 3]> {
        let mut out = [0; 3];
        for (n, part) in text.split('.').enumerate() {
            *out.get_mut(n)? = part.parse().ok()?;
        }
        Some(out)
    };
    matches!((numbers(needs), numbers(has)), (Some(needs), Some(has)) if needs <= has)
}

#[cfg(test)]
mod tests;
