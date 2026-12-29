//! Where the server runs and who is logged in there: a change of the place, log in and log out,
//! each with its token in the Keychain and the library that binds to it.

use std::path::PathBuf;

use crate::config::{AppConfig, Mode};
use crate::library::Library;
use crate::login::{self, LoginError, LoginGate, Password};
use crate::poller::rest_base;
use crate::serve_info::ServeInfo;
use crate::state::{ConfigAnswer, ConfigState};
use crate::token::{Token, TokenStore, token_key};

/// Log out: deletes the token of the account in the config, then forgets the account and
/// the e-mail. The answer is the config without them. It takes the login lock: a log out
/// during a login waits for it and then removes the token it left, so none stays behind.
/// The library binds again: its jobs end and it is logged out. Then the server the token
/// belongs to (`serve_info` finds the app's own) is asked to revoke it, best effort, on a
/// thread of its own and within [`login::LOGOUT_TIMEOUT`]: the answer does not wait for it,
/// and a server that is off or too old still leaves this Mac logged out.
pub fn log_out_of(
    gate: &LoginGate,
    store: &dyn TokenStore,
    state: &ConfigState,
    library: &Library,
    serve_info: &ServeInfo,
) -> Result<AppConfig, String> {
    log_out_with(
        gate,
        store,
        state,
        library,
        serve_info,
        login::LOGOUT_TIMEOUT,
    )
}

/// [`log_out_of`] with the revoke bounded by `revoke_bound`: a test makes it longer than it
/// looks, so the revoke cannot give up while the test checks that the log out did not wait.
pub(crate) fn log_out_with(
    gate: &LoginGate,
    store: &dyn TokenStore,
    state: &ConfigState,
    library: &Library,
    serve_info: &ServeInfo,
    revoke_bound: std::time::Duration,
) -> Result<AppConfig, String> {
    let (forgotten, revoking) = {
        let _no_login = gate.hold();
        let before = state.current();
        let mut revoking = None;
        if let Some(key) = token_key(&before) {
            // A token the Keychain cannot read is not revoked; the delete still runs.
            let token = store.get(&key).ok().flatten();
            store.delete(&key).map_err(|e| e.to_string())?;
            revoking = token.zip(rest_base(&before, serve_info));
        }
        (state.forget_login(), revoking)
    };
    // The token is gone also when the config was not saved. After the login lock, as after a
    // login: the binding reads the Keychain.
    library.relogin();
    // On a thread of its own: this Mac is logged out already, and a silent server must not
    // hold the answer up. The call itself ends within the bound.
    if revoking.is_some() {
        std::thread::spawn(move || revoke_quietly(revoking, revoke_bound));
    }
    forgotten
}

/// Revokes a token that this Mac let go of, within `bound`; the outcome is not shown and
/// never logged.
fn revoke_quietly(revoking: Option<(Token, String)>, bound: std::time::Duration) {
    if let Some((token, base)) = revoking {
        let _ = login::revoke_within(&base, token, bound);
    }
}

/// Log in ([`login::log_in`]), then bind the library to the new login.
pub fn log_in_to(
    gate: &LoginGate,
    state: &ConfigState,
    serve_info: &ServeInfo,
    store: &dyn TokenStore,
    library: &Library,
    email: &str,
    password: &Password,
) -> Result<ConfigAnswer, LoginError> {
    let answer = login::log_in(gate, state, serve_info, store, email, password)?;
    library.relogin();
    Ok(answer)
}

/// Saves the new place of the server ([`change_place`]); when the mode, the folder or the address
/// changed, runs `restart` after it. A refused change restarts nothing. `serve_info` is the app's
/// own server as it runs now: the old place, whose token a new server revokes before the restart
/// stops it. `autostart` turns Start at login on; it runs once, after the first change to Local
/// mode. Blocks for all of it, so it never runs on the main thread.
#[allow(clippy::too_many_arguments)]
pub fn set_place(
    state: &ConfigState,
    gate: &LoginGate,
    store: &dyn TokenStore,
    library: &Library,
    mode: Mode,
    data_dir: Option<PathBuf>,
    server_url: Option<String>,
    restart: impl FnOnce(),
    serve_info: &ServeInfo,
    autostart: impl FnOnce(),
) -> Result<ConfigAnswer, String> {
    let (before, answer) = change_place(
        gate, store, state, library, mode, data_dir, server_url, serve_info,
    )?;
    let config = &answer.config;
    let changed = (before.mode, &before.data_dir, &before.server_url)
        != (config.mode, &config.data_dir, &config.server_url);
    if changed {
        restart();
    }
    // This change was the first to this Mac: Start at login goes on, once.
    if !before.setup.autostart_offered && config.setup.autostart_offered {
        autostart();
    }
    Ok(answer)
}

/// Saves the new place. When that forgets the account (another server), its token goes too,
/// so no write token stays where Log out cannot reach it. It takes the login lock, so it never
/// meets a running login half way. Answers the config it replaced and the new one. The library
/// binds again when its server or its account changed. The old server (`serve_info` finds the
/// app's own) is asked to revoke the token, best effort, as by Log out. Unlike Log out it
/// waits for the revoke (at most [`login::LOGOUT_TIMEOUT`]): the restart that follows stops
/// the app's own server, which must hear of it first.
#[allow(clippy::too_many_arguments)]
pub fn change_place(
    gate: &LoginGate,
    store: &dyn TokenStore,
    state: &ConfigState,
    library: &Library,
    mode: Mode,
    data_dir: Option<PathBuf>,
    server_url: Option<String>,
    serve_info: &ServeInfo,
) -> Result<(AppConfig, ConfigAnswer), String> {
    let (replaced, config, keychain, revoking) = {
        let _no_login = gate.hold();
        let (replaced, config) = state.set_mode_replacing(mode, data_dir, server_url)?;
        let mut keychain = None;
        let mut revoking = None;
        if replaced.account.is_some()
            && config.account.is_none()
            && let Some(key) = token_key(&replaced)
        {
            let token = store.get(&key).ok().flatten();
            revoking = token.zip(rest_base(&replaced, serve_info));
            if let Err(e) = store.delete(&key) {
                keychain = Some(login::old_login_kept(&e.0));
            }
        }
        (replaced, config, keychain, revoking)
    };
    // After the login lock, as after a login: the binding reads the Keychain.
    library.refresh();
    revoke_quietly(revoking, login::LOGOUT_TIMEOUT);
    Ok((replaced, ConfigAnswer { config, keychain }))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::config;

    #[test]
    fn a_new_place_restarts_the_children_off_the_calling_thread() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let caller = std::thread::current().id();
        let runs: Arc<Mutex<Vec<(std::thread::ThreadId, AppConfig)>>> = Arc::default();
        let restart = |state: &ConfigState| {
            let runs = runs.clone();
            let reader = state.reader();
            move || {
                runs.lock()
                    .unwrap()
                    .push((std::thread::current().id(), reader.current()))
            }
        };
        let set = |mode, dir: &str| {
            // On a thread of its own, as the command does: set_place blocks for the restart.
            std::thread::scope(|scope| {
                let placing = scope.spawn(|| {
                    set_place(
                        &state,
                        &LoginGate::default(),
                        &crate::token::MemoryStore::new(),
                        &crate::library::idle(),
                        mode,
                        Some(dir.into()),
                        None,
                        restart(&state),
                        &ServeInfo::default(),
                        || {},
                    )
                });
                placing.join().unwrap()
            })
            .unwrap()
            .config
        };
        set(Mode::Local, "/data/a");
        // The same place again restarts nothing.
        set(Mode::Local, "/data/a");
        set(Mode::Local, "/data/b");
        let runs = runs.lock().unwrap();
        assert_eq!(runs.len(), 2);
        for (thread, _) in runs.iter() {
            assert_ne!(*thread, caller);
        }
        // The restart reads the config as it is then.
        assert_eq!(runs[1].1.data_dir, PathBuf::from("/data/b"));
        // A refused change restarts nothing.
        drop(runs);
        assert!(
            set_place(
                &state,
                &LoginGate::default(),
                &crate::token::MemoryStore::new(),
                &crate::library::idle(),
                Mode::Remote,
                None,
                None,
                restart(&state),
                &ServeInfo::default(),
                || {},
            )
            .is_err()
        );
    }

    #[test]
    fn log_out_deletes_the_token_and_forgets_the_account() {
        use crate::token::{MemoryStore, Token, TokenStore};
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig {
            mode: Mode::Local,
            account: Some("jordi".into()),
            email: Some("me@example.org".into()),
            data_dir: dir.path().join("data"),
            ..AppConfig::default()
        };
        config::save(dir.path(), &config).unwrap();
        let state = ConfigState::load(dir.path().to_path_buf());
        let store = MemoryStore::new();
        store.set("local|jordi", &Token::new("secret")).unwrap();
        store.set("local|other", &Token::new("other")).unwrap();
        let gate = LoginGate::default();
        // No server answers there: the revoke fails and the log out still happens.
        let serve_info = ServeInfo {
            // Port 1: no test binds it (macOS would allow it), so the connection is refused.
            listen: vec!["127.0.0.1:1".parse().unwrap()],
            ..ServeInfo::default()
        };
        let after =
            log_out_of(&gate, &store, &state, &crate::library::idle(), &serve_info).unwrap();
        assert_eq!(store.get("local|jordi").unwrap(), None);
        assert!(store.get("local|other").unwrap().is_some());
        assert_eq!(after.account, None);
        assert_eq!(after.email, None);
        assert_eq!(after.mode, Mode::Local);
        assert_eq!(state.current(), after);
        assert_eq!(config::load(dir.path()), after);
        // Without an account there is nothing to delete.
        log_out_of(&gate, &store, &state, &crate::library::idle(), &serve_info).unwrap();
    }

    #[test]
    fn the_first_local_mode_turns_autostart_on_once() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let turned_on = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let set = |mode, url: Option<&str>| {
            let turned_on = turned_on.clone();
            set_place(
                &state,
                &LoginGate::default(),
                &crate::token::MemoryStore::new(),
                &crate::library::idle(),
                mode,
                Some("/data/a".into()),
                url.map(str::to_owned),
                || {},
                &ServeInfo::default(),
                move || {
                    turned_on.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap()
            .config
        };
        let count = || turned_on.load(Ordering::SeqCst);
        // Another machine is no reason to start at login.
        let config = set(Mode::Remote, Some("https://n.example.org"));
        assert!(!config.setup.autostart_offered);
        assert_eq!(count(), 0);
        let config = set(Mode::Local, None);
        assert!(config.setup.autostart_offered);
        assert!(config::load(dir.path()).setup.autostart_offered);
        assert_eq!(count(), 1);
        // Never again, also when General turned it off and the mode changes back and forth.
        set(Mode::Remote, Some("https://n.example.org"));
        set(Mode::Local, None);
        assert_eq!(count(), 1);
    }
}
