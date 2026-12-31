use notedown_app_core::status::AgentStatus;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::agents::{mcp_config, path_warning};
use notedown_app_model::settings::{Tone, Words};

use super::common::{HOUR, MINUTE, Utc, status};
use super::*;

fn agent(name: &str, read: Option<u64>, acked: Option<u64>, behind: &str) -> AgentStatus {
    AgentStatus {
        name: name.to_owned(),
        seq: 1,
        read_at_ms: read,
        acked_at_ms: acked,
        notes_behind: 0,
        more: false,
        behind: behind.to_owned(),
    }
}

#[test]
fn each_agent_says_when_it_read_and_how_far_it_is() {
    let mut status = status();
    let (read, acked) = (Some(NOW - 5 * MINUTE), Some(NOW - 2 * HOUR));
    status.agents = vec![
        agent("Claude", read, acked, "Up to date"),
        agent("Codex", None, None, "40+ notes behind"),
    ];
    let words = Words::new(Some(&status), &local(), NOW, &Utc);
    let rows = words.agents.iter().map(|row| {
        let note = row.note.as_deref().unwrap();
        (row.title.as_str(), note, row.value.as_deref().unwrap())
    });
    let times = "Read 5\u{a0}min ago. Confirmed 2\u{a0}h ago.";
    let never = "Not read yet. Not confirmed yet.";
    assert_eq!(
        rows.collect::<Vec<_>>(),
        [
            ("Claude", times, "Up to date"),
            ("Codex", never, "40+ notes behind"),
        ]
    );
    assert_eq!(words.next_change_ms, Some(NOW + MINUTE));
}

#[test]
fn without_an_agent_it_says_how_one_comes() {
    let mut nobody = status();
    nobody.agents.clear();
    for status in [None, Some(&nobody)] {
        let words = Words::new(status, &local(), NOW, &Utc);
        let [row] = &words.agents[..] else { panic!() };
        assert_eq!(row.title, "No agent yet");
        let note = "An agent shows here once it reads the notes over MCP.";
        assert_eq!(row.note.as_deref(), Some(note));
        assert_eq!(row.value, None);
    }
}

#[test]
fn a_name_from_outside_stays_in_one_line() {
    let mut status = status();
    let name = format!("a\n\u{202e}{}", "b".repeat(500));
    status.agents = vec![agent(&name, None, None, "x")];
    let words = Words::new(Some(&status), &local(), NOW, &Utc);
    let name = &words.agents[0].title;
    assert!(name.starts_with("a bbb"), "{name}");
    assert!(name.chars().count() < 100, "{name}");
}

#[test]
fn the_config_names_the_program_and_the_data_folder() {
    let text = mcp_config(PROGRAM, "/Users/mia/notedown-data");
    let wanted = r#"{
  "mcpServers": {
    "notedown": {
      "command": "/Applications/Notedown.app/Contents/MacOS/notedown",
      "args": [
        "mcp",
        "--data",
        "/Users/mia/notedown-data"
      ]
    }
  }
}"#;
    assert_eq!(text, wanted);
}

#[test]
fn quotes_and_spaces_in_a_path_stay_as_they_are() {
    let folder = "/Users/mia/My \"best\" notes \\ here";
    let text = mcp_config("/Applications/My \"Apps\"/notedown", folder);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let server = &json["mcpServers"]["notedown"];
    assert_eq!(server["args"][2], folder);
    assert_eq!(server["command"], "/Applications/My \"Apps\"/notedown");
}

#[test]
fn a_path_that_will_not_last_warns() {
    let temporary = "Notedown runs from a temporary place, so this path will not work for long. \
                     Move Notedown to Applications, open it from there and copy the config again.";
    let elsewhere = "Notedown is not in Applications. If you move it, copy the config again.";
    let app = "Notedown.app/Contents/MacOS/notedown";
    let moved = "/private/var/folders/xy/T/AppTranslocation/1/d/";
    for (folder, warning) in [
        (moved, Some(temporary)),
        ("/private/var/folders/xy/", Some(temporary)),
        ("/var/folders/xy/T/", Some(temporary)),
        ("/Volumes/x/AppTranslocation/1/d/", Some(temporary)),
        ("/Users/mia/Downloads/", Some(elsewhere)),
        ("/Users/mia/Applications/", Some(elsewhere)),
        ("/Applications/", None),
        ("/Applications/Tools/", None),
    ] {
        assert_eq!(path_warning(&format!("{folder}{app}")), warning, "{folder}");
    }
}

#[test]
fn the_row_says_that_it_was_copied_until_the_page_goes() {
    let mut settings = open(local(), SettingsPage::Agents);
    let before = "Gives an agent the notes over MCP. Copy it into the MCP settings of the agent.";
    assert_eq!(settings.agents.note(), (before, Tone::Plain));
    let text = settings.copy_mcp();
    assert!(text.contains("/Users/mia/notedown-data") && text.contains(PROGRAM));
    let after = "Copied. Paste it into the MCP settings of the agent.";
    assert_eq!(settings.agents.note(), (after, Tone::Fine));
    settings.open(SettingsPage::About);
    settings.open(SettingsPage::Agents);
    assert_eq!(settings.agents.note(), (before, Tone::Plain));
}

/// To show the config is not to copy it.
#[test]
fn the_page_shows_what_the_button_copies() {
    let mut settings = open(local(), SettingsPage::Agents);
    let shown = settings.mcp_config();
    assert_eq!(settings.agents.note().1, Tone::Plain);
    assert_eq!(settings.copy_mcp(), shown);
}
