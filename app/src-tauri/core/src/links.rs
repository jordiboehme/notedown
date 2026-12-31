//! The links the app opens in the browser or in System Settings; nothing else opens.

/// The two links of the About page; nothing else opens.
pub const ABOUT_LINKS: [&str; 2] = [
    "https://ko-fi.com/V7V31T6CL9",
    "https://github.com/jordiboehme/notedown",
];

/// Where a new version can be downloaded by hand.
pub const DOWNLOAD_PAGE: &str = "https://github.com/jordiboehme/notedown/releases/latest";

/// The setup's links to the instructions on GitHub: getting started, the server on another
/// machine and the pipeline on a Mac.
pub const SETUP_LINKS: [&str; 3] = [
    "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md",
    "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md#the-server-on-another-machine",
    "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md#a-pipeline-on-a-mac",
];

/// The website of FlatCraft, which writes with an exported handwriting model.
pub const FLATCRAFT: &str = "https://flatcraft.diy/";

/// The Notifications pane of System Settings, where a denied permission is allowed again.
pub const NOTIFICATIONS_PANE: &str =
    "x-apple.systempreferences:com.apple.Notifications-Settings.extension";

/// The Wi-Fi pane of System Settings, with the private address of each network. This is the bundle id
/// of the pane, which allows this kind of link in its Info.plist
/// (`allowsXAppleSystemPreferencesURLScheme`).
pub const WIFI_PANE: &str = "x-apple.systempreferences:com.apple.wifi-settings-extension";

/// Whether `open_link` opens `url`: an About or setup link, the download page, FlatCraft's website,
/// the Notifications pane, the Wi-Fi pane, or one of `model_pages`, the pages of the models the
/// licences named (only when it is a model page on Hugging Face).
pub fn allowed_link(url: &str, model_pages: &[String]) -> bool {
    ABOUT_LINKS.contains(&url)
        || SETUP_LINKS.contains(&url)
        || url == DOWNLOAD_PAGE
        || url == FLATCRAFT
        || url == NOTIFICATIONS_PANE
        || url == WIFI_PANE
        || (model_page(url) && model_pages.iter().any(|page| page == url))
}

/// A model's page on Hugging Face: https://huggingface.co/<owner>/<model>, plain names only.
pub fn model_page(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://huggingface.co/") else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && *part != "."
                && *part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_about_and_setup_links_open() {
        assert!(allowed_link("https://ko-fi.com/V7V31T6CL9", &[]));
        assert!(allowed_link("https://github.com/jordiboehme/notedown", &[]));
        for link in SETUP_LINKS {
            assert!(allowed_link(link, &[]), "{link}");
        }
        // A found update opens the page of the newest release, no other one.
        let releases = "https://github.com/jordiboehme/notedown/releases";
        assert!(allowed_link(&format!("{releases}/latest"), &[]));
        assert!(!allowed_link(&format!("{releases}/tag/v0.1.0"), &[]));
        assert!(!allowed_link(
            "https://github.com/jordiboehme/notedown/blob/main/docs/other.md",
            &[]
        ));
        // The Handwriting page opens the website of FlatCraft, no other page of it.
        assert!(allowed_link("https://flatcraft.diy/", &[]));
        assert!(!allowed_link("https://flatcraft.diy/other", &[]));
        assert!(!allowed_link("https://example.org", &[]));
        assert!(!allowed_link("file:///etc/passwd", &[]));
        // The Notifications page opens the Notifications pane of System Settings, no other.
        assert!(allowed_link(
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension",
            &[]
        ));
        assert!(!allowed_link(
            "x-apple.systempreferences:com.apple.preference.security",
            &[]
        ));
    }

    #[test]
    fn only_the_model_pages_the_licences_named_open() {
        let pages: Vec<String> = [
            "https://huggingface.co/Qwen/Qwen3.5-4B",
            "https://huggingface.co/PaddlePaddle/PP-DocLayoutV3",
            "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det",
        ]
        .map(str::to_owned)
        .to_vec();
        for page in &pages {
            assert!(allowed_link(page, &pages), "{page}");
            // Before the licences were read, no model page opens.
            assert!(!allowed_link(page, &[]), "{page}");
        }
        // Another page on Hugging Face is no model page of ours.
        assert!(!allowed_link(
            "https://huggingface.co/settings/tokens",
            &pages
        ));
        // An answer of the notedown program never opens another site or a strange path.
        for other in [
            "https://huggingface.co/",
            "http://huggingface.co/Qwen/Qwen3.5-4B",
            "https://huggingface.co.example.org/Qwen/x",
            "https://huggingface.co@example.org/Qwen/x",
            "https://huggingface.co/Qwen/../../etc",
            "https://huggingface.co/Qwen/x?y=1",
            "https://huggingface.co/Qwen/x y",
            "https://huggingface.co/a/b/c",
            "-a https://huggingface.co/Qwen/x",
        ] {
            let named = vec![other.to_owned()];
            assert!(!allowed_link(other, &named), "{other}");
        }
    }
}
