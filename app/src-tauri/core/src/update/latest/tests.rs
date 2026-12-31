//! Against a made-up server on this Mac. Nothing here asks GitHub.

use std::sync::mpsc;
use std::time::Instant;

use super::*;
use crate::rest::test_http::{Act, Routed, Scripted, answer, answer_with, file_answer};
use crate::test_procs::HANG_GUARD;

const FILE: &str = "/latest.json";
const URL: &str = "https://example.com/Notedown.app.tar.gz";

fn file(version: &str) -> String {
    format!(
        r##"{{"version":"{version}","notes":"# Notedown {version}\n\nFaster sync.",
            "pub_date":"2026-12-30T10:00:00Z",
            "platforms":{{"darwin-aarch64":{{"url":"{URL}","signature":"c2ln"}},
                          "darwin-x86_64":{{"url":"https://example.com/intel","signature":"b3Ro"}}}}}}"##
    )
}

/// What a check says when the server answers with this.
fn checked(answer: String) -> Checked<Download> {
    let server = Scripted::start(vec![answer]);
    ask(server.port, HANG_GUARD)
}

fn ask(port: u16, limit: Duration) -> Checked<Download> {
    check(&format!("http://127.0.0.1:{port}{FILE}"), "0.3.1", limit)
}

#[test]
fn a_newer_version_comes_with_its_notes_and_its_download() {
    let server = Scripted::start(vec![answer("200 OK", &file("0.4.0"))]);
    let (info, download) = ask(server.port, HANG_GUARD).unwrap().unwrap();
    assert_eq!(info.version, "0.4.0");
    let notes = info.notes.as_deref();
    assert_eq!(notes, Some("# Notedown 0.4.0\n\nFaster sync."));
    assert_eq!(download.url, URL);
    assert_eq!(download.signature, "c2ln");
    let asked = server.next();
    assert_eq!(
        (asked.method.as_str(), asked.target.as_str()),
        ("GET", FILE)
    );
    // It names the program and nothing about the user.
    assert_eq!(asked.header("user-agent"), Some("Notedown"));
    assert_eq!(asked.header("cookie"), None);
}

#[test]
fn only_a_higher_version_is_newer() {
    for (version, is_newer) in [
        ("0.3.1", false),
        ("v0.3.1", false),
        ("0.3.0", false),
        ("0.3.1-beta.1", false),
        ("0.3.2", true),
        ("v0.3.2", true),
        ("0.10.0", true),
        ("1.0.0-beta.1", true),
    ] {
        let found = checked(answer("200 OK", &file(version))).unwrap();
        assert_eq!(found.is_some(), is_newer, "{version}");
        if let Some((info, _)) = found {
            assert_eq!(info.version, version.trim_start_matches('v'));
        }
    }
}

#[test]
fn an_update_without_a_download_for_this_mac_matters_only_when_it_is_newer() {
    let without = |version: &str| {
        let text = format!(r#"{{"version":"{version}","platforms":{{}}}}"#);
        checked(answer("200 OK", &text))
    };
    assert_eq!(without("0.3.1"), Ok(None));
    assert_eq!(without("0.4.0"), Err(NO_DOWNLOAD.to_owned()));
}

#[test]
fn empty_notes_are_none() {
    for notes in [r#""""#, r#""  \n""#, "null"] {
        let text = format!(
            r#"{{"version":"0.4.0","notes":{notes},
                "platforms":{{"darwin-aarch64":{{"url":"{URL}","signature":"c2ln"}}}}}}"#
        );
        let (info, _) = checked(answer("200 OK", &text)).unwrap().unwrap();
        assert_eq!(info.notes, None, "{notes}");
    }
}

#[test]
fn an_answer_that_is_no_release_says_so() {
    for text in [
        "",
        "<html>",
        "[]",
        "{}",
        r#"{"version":"soon"}"#,
        r#"{"version":4}"#,
    ] {
        let found = checked(answer("200 OK", text));
        assert_eq!(found, Err(NOT_READ.to_owned()), "{text}");
    }
}

#[test]
fn an_answer_that_is_too_long_is_not_read() {
    // All of it would be a release.
    let long = file("0.4.0") + &" ".repeat(MOST);
    let found = checked(answer("200 OK", &long));
    assert_eq!(found, Err(NOT_READ.to_owned()));
}

#[test]
fn a_server_that_refuses_is_named_with_its_number() {
    let found = checked(answer("503 Service Unavailable", "later"));
    assert_eq!(found, Err("the server answered with 503".to_owned()));
}

/// GitHub sends the reader from the newest release to the file of that release.
#[test]
fn it_goes_where_the_server_sends_it() {
    let sent = |to: &str| answer_with("302 Found", &[("location", to)], "");
    let server = Routed::start_with(
        vec![
            (format!("GET {FILE}"), Act::Answer(sent("/v0.4.0.json"))),
            (
                "GET /v0.4.0.json".to_owned(),
                Act::Answer(answer("200 OK", &file("0.4.0"))),
            ),
        ],
        |_| {},
    );
    assert!(ask(server.port, HANG_GUARD).unwrap().is_some());
}

#[test]
fn a_server_that_sends_it_in_a_circle_ends() {
    let circle = || {
        let sent = answer_with("302 Found", &[("location", FILE)], "");
        (format!("GET {FILE}"), Act::Answer(sent))
    };
    let server = Routed::start_with((0..50).map(|_| circle()).collect(), |_| {});
    assert_eq!(ask(server.port, HANG_GUARD), Err(NO_ANSWER.to_owned()));
}

#[test]
fn no_server_says_so_and_names_no_address() {
    // Nobody listens there any more.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let why = ask(port, HANG_GUARD).unwrap_err();
    assert_eq!(why, NO_ANSWER);
    assert!(!why.contains("127.0.0.1"), "{why}");
}

/// The limit is for all of it: a server that sends a letter now and then does not hold it.
#[test]
fn a_slow_server_is_left_at_the_limit() {
    let reply = file_answer("200 OK", &[], file("0.4.0").as_bytes());
    let (reached, arrived) = mpsc::channel();
    let (go, release) = mpsc::channel();
    let (closed, left) = mpsc::channel();
    let act = Act::Trickle {
        after: reply.len() - 10,
        reply,
        reached,
        release,
        closed,
    };
    let server = Routed::start_with(vec![(format!("GET {FILE}"), act)], |_| {});
    let started = Instant::now();
    let found = ask(server.port, Duration::from_millis(300));
    assert_eq!(found, Err(TOO_SLOW.to_owned()));
    assert!(started.elapsed() < HANG_GUARD);
    arrived.recv_timeout(HANG_GUARD).unwrap();
    go.send(()).unwrap();
    assert!(left.recv_timeout(HANG_GUARD).unwrap(), "it stayed");
}

#[test]
fn the_real_address_is_the_one_of_the_released_app() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(folder.join("../tauri.conf.json")).unwrap();
    let released: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        released["plugins"]["updater"]["endpoints"],
        serde_json::json!([LATEST])
    );
    assert_eq!(LIMIT, Duration::from_secs(30));
}
