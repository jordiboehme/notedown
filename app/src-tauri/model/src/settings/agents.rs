//! The page Agents: what each agent has read, and how a new one gets the notes.

use notedown_app_core::status::{AgentStatus, Status};

use super::{Row, Tone};
use crate::text::{NAME, one_line};
use crate::time::Times;

pub const COPY: &str = "Copy MCP config";

/// The most letters of the name of an agent, which comes from outside.
const NAME_OF_AGENT: usize = 60;

#[derive(Debug, Default)]
pub struct Agents {
    pub(super) copied: bool,
}

impl Agents {
    /// What the row of the config says.
    pub fn note(&self) -> (&'static str, Tone) {
        let copy = "Gives an agent the notes over MCP. Copy it into the MCP settings of the agent.";
        let paste = "Copied. Paste it into the MCP settings of the agent.";
        match self.copied {
            true => (paste, Tone::Fine),
            false => (copy, Tone::Plain),
        }
    }
}

pub(super) fn rows(status: Option<&Status>, times: &mut Times<'_>) -> Vec<Row> {
    let agents = status.map_or(&[][..], |status| &status.agents);
    if agents.is_empty() {
        let note = "An agent shows here once it reads the notes over MCP.";
        return vec![Row::new("No agent yet").note(note)];
    }
    agents.iter().map(|agent| row(agent, times)).collect()
}

fn row(agent: &AgentStatus, times: &mut Times<'_>) -> Row {
    let mut when = |at: Option<u64>, what: &str, never: &str| match at {
        Some(at) => format!("{what} {}.", times.ago(at)),
        None => never.to_owned(),
    };
    let read = when(agent.read_at_ms, "Read", "Not read yet.");
    let confirmed = when(agent.acked_at_ms, "Confirmed", "Not confirmed yet.");
    Row::new(&one_line(&agent.name, NAME_OF_AGENT))
        .note(&format!("{read} {confirmed}"))
        .value(&one_line(&agent.behind, NAME))
}

/// The entry for the MCP settings of an agent: it starts `program` with the notes in `folder`.
pub fn mcp_config(program: &str, folder: &str) -> String {
    // By hand, because the order of the lines is what people know from other programs.
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let (program, folder) = (quoted(program), quoted(folder));
    format!(
        r#"{{
  "mcpServers": {{
    "notedown": {{
      "command": {program},
      "args": [
        "mcp",
        "--data",
        {folder}
      ]
    }}
  }}
}}"#
    )
}

/// What to do before the config is copied, when the path of the program will be another one.
pub fn path_warning(program: &str) -> Option<&'static str> {
    // macOS starts a new app from such a place until somebody moves it.
    let is_temporary = program.starts_with("/private/var/folders/")
        || program.starts_with("/var/folders/")
        || program.contains("/AppTranslocation/");
    if is_temporary {
        return Some(
            "Notedown runs from a temporary place, so this path will not work for long. Move \
             Notedown to Applications, open it from there and copy the config again.",
        );
    }
    (!program.starts_with("/Applications/"))
        .then_some("Notedown is not in Applications. If you move it, copy the config again.")
}
