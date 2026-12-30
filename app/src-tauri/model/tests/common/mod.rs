//! A setup where everything runs, as a base for the tests to change, and a clock in UTC.

#![allow(
    dead_code,
    reason = "each test file is its own program and uses a part of this"
)]

use notedown_app_core::config::{ExistingSetup, Mode};
use notedown_app_core::notes::{NoteSummary, ReadNew};
use notedown_app_core::status::{
    AgentStatus, Attention, Connection, DeviceStatus, LastError, OcrStatus, PipelineStatus,
    ServerStatus, Setup, Status,
};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::time::LocalTime;

pub const MINUTE: u64 = 60_000;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

/// 14:06 on the day number 20,800.
pub const NOW: u64 = 20_800 * DAY + 14 * HOUR + 6 * MINUTE;

pub struct Utc;

impl LocalTime for Utc {
    fn clock(&self, ms: u64) -> String {
        format!("{:02}:{:02}", ms / HOUR % 24, ms / MINUTE % 60)
    }

    fn date(&self, ms: u64) -> String {
        format!("day {}", ms / DAY)
    }

    fn midnight(&self, ms: u64, days: i32) -> u64 {
        (ms / DAY).saturating_add_signed(days.into()) * DAY
    }
}

pub fn running() -> ChildState {
    ChildState::Running {
        pid: 7,
        since_ms: 1,
    }
}

pub fn backoff() -> ChildState {
    ChildState::Backoff {
        until_ms: NOW + 4_000,
        last_error: "boom".to_owned(),
    }
}

pub const BACKOFF: &str = "Stopped with an error: boom. It starts again soon.";
pub const OUTSIDE: &str = "Notedown runs outside the app. Stop it there, then press Start.";

pub fn outside() -> ChildState {
    ChildState::Outside {
        what: "server".to_owned(),
    }
}

/// All is well, and the last sync was four minutes ago.
pub fn status() -> Status {
    Status {
        setup: Setup {
            mode: Mode::Local,
            ready: true,
            line: None,
            note: None,
        },
        server: ServerStatus {
            line: "Runs on this Mac".to_owned(),
            state: Some(running()),
            device_urls: Vec::new(),
        },
        pipeline: PipelineStatus {
            line: "Runs".to_owned(),
            state: running(),
        },
        device: DeviceStatus {
            line: None,
            name: Some("Nomad".to_owned()),
            last_sync_ms: Some(NOW - 4 * MINUTE),
            syncing: false,
            online: true,
            files_changed: None,
        },
        ocr: OcrStatus {
            line: "Caught up".to_owned(),
            in_work: None,
            last_error: None,
            queued: 0,
            pending: 0,
            waiting: 0,
            last_run_ms: Some(NOW - 5 * MINUTE),
            facts: true,
            token_refused: false,
            paused: false,
        },
        agents: Vec::new(),
        attention: Vec::new(),
        existing: ExistingSetup::default(),
        account: None,
        connection: Connection::Reached,
        first_sync_error: None,
    }
}

pub fn not_set_up() -> Status {
    let mut s = status();
    s.setup = Setup {
        mode: Mode::NotSet,
        ready: false,
        line: Some("Notedown is not set up yet".to_owned()),
        note: None,
    };
    s.server.state = None;
    s.server.line = "Not set up yet".to_owned();
    s.pipeline.state = ChildState::Stopped;
    s.device.line = Some("Not set up yet".to_owned());
    s.device.last_sync_ms = None;
    s.ocr.line = "Not set up yet".to_owned();
    s.ocr.facts = false;
    s.connection = Connection::Unknown;
    s
}

/// The Supernote says `line`, and nothing is known of a sync.
pub fn device(s: &mut Status, line: &str) {
    s.device.line = Some(line.to_owned());
    s.device.last_sync_ms = None;
}

pub fn token_refused(s: &mut Status) {
    device(s, "The server refused the login");
    s.connection = Connection::Refused;
    s.attention.push(Attention::TokenRefused);
}

pub fn server_backoff(s: &mut Status) {
    s.server.line = BACKOFF.to_owned();
    s.server.state = Some(backoff());
    device(s, "Waiting for the server");
    s.attention.push(Attention::ServerBackoff);
}

pub fn unreachable(s: &mut Status) {
    s.server.line = "Runs on this Mac but does not answer".to_owned();
    device(s, "The server does not answer");
    s.connection = Connection::Unreachable;
    s.attention.push(Attention::ServerUnreachable);
}

pub fn pipeline_backoff(s: &mut Status) {
    s.pipeline.line = BACKOFF.to_owned();
    s.pipeline.state = backoff();
    s.attention.push(Attention::PipelineBackoff);
}

pub fn ocr_error(s: &mut Status) {
    s.ocr.line = "The last OCR pass failed: no model".to_owned();
    s.ocr.last_error = Some(LastError {
        text: "no model".to_owned(),
        at_ms: NOW - 3 * MINUTE,
        code: None,
    });
    s.attention.push(Attention::OcrError);
}

pub fn old_sync(s: &mut Status) {
    s.device.last_sync_ms = Some(NOW - 9 * DAY - HOUR);
    s.attention.push(Attention::OldSync);
}

pub fn paused(s: &mut Status, line: &str) {
    s.pipeline.line = line.to_owned();
    s.pipeline.state = ChildState::Stopped;
    s.ocr.line = line.to_owned();
    s.ocr.paused = true;
}

pub fn agent(name: &str, behind: u64) -> AgentStatus {
    AgentStatus {
        name: name.to_owned(),
        seq: 40,
        read_at_ms: None,
        acked_at_ms: None,
        notes_behind: behind,
        more: false,
        behind: match behind {
            0 => "Up to date".to_owned(),
            1 => "1 note behind".to_owned(),
            n => format!("{n} notes behind"),
        },
    }
}

/// The answer of a read that worked.
pub fn all_read(notes: &[NoteSummary]) -> ReadNew {
    ReadNew {
        notes: notes.to_vec(),
        not_read: None,
    }
}

pub fn note(title: &str, path: &str, changed_ms: u64) -> NoteSummary {
    NoteSummary {
        key: format!("key of {title}"),
        path: path.to_owned(),
        title: title.to_owned(),
        pages: 3,
        pages_with_text: 2,
        changed_ms: changed_ms as i64,
    }
}
