//! The parts of the shell that need no window: what is started, where the windows go, one app at a
//! time, the start at login and what the windows remember.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use notedown_app_model::memory::Frame;
use notedown_gui::shell::autostart::AtLogin;
use notedown_gui::shell::panel_place::{Area, Screen, Why, spot};
use notedown_gui::shell::single::{First, Guard, Place, is_taken, start_as_one};
use notedown_gui::shell::start::{Build, Places, Start, fake_folder, what_to_start};
use notedown_gui::shell::windows::Wanted;

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

// What is started

#[test]
fn a_fake_build_never_starts_the_real_app() {
    for in_bundle in [true, false] {
        for wrong in [
            &[][..],
            &["--fake"],
            &["--real-data"],
            &["--fake", "/tmp/x", "--real-data"],
            &["--real-data", "--fake", "/tmp/x"],
            &["--fake", ""],
            &["/tmp/x"],
        ] {
            let start = what_to_start(&args(wrong), Build::Fake, in_bundle);
            assert!(start.is_err(), "{wrong:?} {start:?}");
        }
        assert_eq!(
            what_to_start(&args(&["--fake", "/tmp/x"]), Build::Fake, in_bundle),
            Ok(Start::Fake {
                folder: "/tmp/x".into(),
                script: false
            })
        );
        assert_eq!(
            what_to_start(
                &args(&["--fake", "/tmp/x", "--script"]),
                Build::Fake,
                in_bundle
            ),
            Ok(Start::Fake {
                folder: "/tmp/x".into(),
                script: true
            })
        );
    }
}

#[test]
fn a_real_build_knows_no_fake_and_never_starts_by_accident() {
    for in_bundle in [true, false] {
        for wrong in [
            &["--fake"][..],
            &["--fake", "/tmp/x"],
            &["--real-data", "--fake"],
        ] {
            let start = what_to_start(&args(wrong), Build::Real, in_bundle);
            assert!(start.is_err(), "{wrong:?} {start:?}");
        }
        assert_eq!(
            what_to_start(&args(&["--real-data"]), Build::Real, in_bundle),
            Ok(Start::Real)
        );
    }
    // `cargo run` and a finished program in target/ are no way to somebody's notes.
    assert!(what_to_start(&[], Build::Real, false).is_err());
    assert_eq!(what_to_start(&[], Build::Real, true), Ok(Start::Real));
    // The Finder gives an old app words of its own.
    let finder = args(&["-psn_0_12345"]);
    assert_eq!(what_to_start(&finder, Build::Real, true), Ok(Start::Real));
}

#[test]
fn the_fake_folder_is_a_new_one_or_its_own_from_before() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let new = root.join("run");
    let folder = fake_folder(&new, std::slice::from_ref(&root)).unwrap();
    assert_eq!(folder, new);
    // Again: it knows its own folder.
    std::fs::write(folder.join("windows.json"), "{}").unwrap();
    assert_eq!(fake_folder(&new, std::slice::from_ref(&root)), Ok(new));
    // One with something of somebody else.
    let other = root.join("notes");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("config.json"), "{}").unwrap();
    assert!(fake_folder(&other, std::slice::from_ref(&root)).is_err());
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
}

#[test]
fn the_fake_folder_is_a_temporary_one() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let inside = root.join("inside");
    std::fs::create_dir(&inside).unwrap();
    let outside = root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    // A link and a way up lead out of the place that is allowed.
    std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
    for wrong in [
        outside.join("run"),
        inside.join("link/run"),
        inside.join("../outside/run"),
        inside.join("run/../../outside/run"),
        PathBuf::from("run"),
        inside.clone(),
    ] {
        let made = fake_folder(&wrong, std::slice::from_ref(&inside));
        assert!(made.is_err(), "{}", wrong.display());
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn everything_of_a_fake_start_is_in_its_folder() {
    let folder = Path::new("/private/tmp/some/run");
    let Places {
        config,
        data,
        cache,
        downloads,
        socket,
        agents,
        home,
    } = Places::within(folder);
    for place in [&config, &data, &cache, &downloads, &socket, &agents, &home] {
        assert!(place.starts_with(folder), "{}", place.display());
    }
}

/// The names that lead to the real app stand in one file, and this file is not in a fake build.
#[test]
fn only_one_file_knows_the_real_places() {
    const NAMES: [&str; 14] = [
        "AppCore::start",
        "KeychainStore",
        "MacDeliver",
        "identifier()",
        "LaunchAgents",
        "Command::new",
        "/tmp/io_github",
        "io.github.jordiboehme",
        "home_dir",
        "\"HOME\"",
        "Application Support",
        "sidecar_path",
        // The clipboard and the share menu are those of the user too.
        "page_image::copy(",
        "page_image::share(",
    ];
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut folders = vec![source.clone()];
    let mut in_real = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // Not what stands in the tests of a file.
            let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            let names = NAMES.iter().filter(|name| text.contains(**name));
            if path.ends_with("shell/real.rs") {
                in_real = names.count();
            } else {
                found.extend(names.map(|name| format!("{}: {name}", path.display())));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    // The names are the ones that are really used.
    assert!(in_real >= 10, "{in_real}");
    let shell = std::fs::read_to_string(source.join("shell/mod.rs")).unwrap();
    assert!(shell.contains("#[cfg(not(feature = \"fake\"))]\nmod real;"));
}

// Where the small window goes. macOS counts from the lower left corner of the first screen, in points.

const W: f64 = 340.0;

fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

/// A notebook with a high menu bar and a Dock, a screen on its left that is higher up, and one above.
fn screens() -> Vec<Screen> {
    vec![
        Screen {
            frame: area(0.0, 0.0, 1512.0, 982.0),
            visible: area(0.0, 70.0, 1512.0, 875.0),
        },
        Screen {
            frame: area(-2560.0, 200.0, 2560.0, 1440.0),
            visible: area(-2560.0, 200.0, 2560.0, 1416.0),
        },
        Screen {
            frame: area(300.0, 982.0, 1080.0, 1920.0),
            visible: area(300.0, 982.0, 1080.0, 1896.0),
        },
    ]
}

/// An icon in the menu bar of `screen`, `part` of the way from its left to its right edge.
fn icon_on(screen: &Screen, part: f64) -> Area {
    let bar = screen.frame.top() - screen.visible.top();
    let x = screen.frame.x + (screen.frame.width - 30.0) * part;
    area(x, screen.visible.top(), 30.0, bar)
}

fn middle(icon: Area) -> (f64, f64) {
    (icon.x + icon.width / 2.0, icon.y + icon.height / 2.0)
}

#[test]
fn the_small_window_stands_under_its_icon_on_every_screen() {
    for (at, screen) in screens().iter().enumerate() {
        for part in [0.0, 0.3, 0.5, 0.9, 1.0] {
            for wanted in [60.0_f64, 300.0, 5000.0] {
                let icon = icon_on(screen, part);
                let spot = spot(&screens(), Some(icon), Why::Click(middle(icon))).unwrap();
                assert_eq!(spot.screen, at);
                let window = spot.window(W, |room| wanted.min(room));
                let inside = screen.visible;
                assert!(inside.contains(window), "{at} {part}: {window:?}");
                assert_eq!(window.top(), inside.top() - 6.0);
                assert_eq!(window.width, W);
                if (0.2..0.8).contains(&part) {
                    assert_eq!(window.x + W / 2.0, middle(icon).0.round());
                }
                if wanted > 4000.0 {
                    assert_eq!(window.y, inside.y + 6.0);
                }
            }
        }
    }
}

/// The place of the icon can be the one on another screen, or one of before.
#[test]
fn the_mouse_counts_when_the_icon_is_elsewhere() {
    let all = screens();
    let mouse = middle(icon_on(&all[1], 0.5));
    for wrong in [
        Some(icon_on(&all[0], 0.5)),
        Some(icon_on(&all[1], 0.9)),
        // Three points beside the mouse: the icon next to ours.
        Some(area(mouse.0 + 3.0, all[1].visible.top(), 30.0, 24.0)),
        Some(area(0.0, 0.0, 0.0, 0.0)),
        Some(area(f64::NAN, f64::INFINITY, 30.0, 24.0)),
        None,
    ] {
        let spot = spot(&all, wrong, Why::Click(mouse)).unwrap();
        assert_eq!(spot.screen, 1, "{wrong:?}");
        let window = spot.window(W, |_| 200.0);
        assert_eq!(window.x + W / 2.0, mouse.0.round());
        assert_eq!(window.top(), all[1].visible.top() - 6.0);
    }
    // The last pixel of a screen belongs to it.
    let corner = (1512.0, 982.0);
    assert_eq!(spot(&all, None, Why::Click(corner)).unwrap().screen, 0);
}

#[test]
fn without_a_click_the_icon_shows_the_place() {
    let all = screens();
    let mouse = (700.0, 400.0);
    for (at, screen) in all.iter().enumerate() {
        let icon = icon_on(screen, 0.6);
        let spot = spot(&all, Some(icon), Why::Asked(mouse)).unwrap();
        assert_eq!(spot.screen, at);
        let window = spot.window(W, |_| 200.0);
        assert_eq!(window.x + W / 2.0, middle(icon).0.round());
    }
}

/// macOS puts an icon that has no room far away, or it has no window at all.
#[test]
fn without_an_icon_it_stands_at_the_right_of_the_screen_in_use() {
    let all = screens();
    let hidden = [
        None,
        Some(area(-4000.0, -4000.0, 30.0, 24.0)),
        // Below the menu bar.
        Some(area(600.0, 300.0, 30.0, 24.0)),
        Some(area(600.0, 945.0, 0.0, 0.0)),
    ];
    for (at, mouse) in [(0, (700.0, 400.0)), (1, (-100.0, 1000.0))] {
        for icon in hidden {
            let spot = spot(&all, icon, Why::Asked(mouse)).unwrap();
            assert_eq!(spot.screen, at, "{icon:?}");
            let window = spot.window(W, |_| 200.0);
            let inside = all[at].visible;
            assert_eq!(window.right(), inside.right() - 8.0);
            assert_eq!(window.top(), inside.top() - 6.0);
        }
    }
    // The mouse can be nowhere for a moment while a screen goes.
    let nowhere = (90_000.0, 0.0);
    assert_eq!(spot(&all, None, Why::Asked(nowhere)).unwrap().screen, 0);
    assert!(spot(&[], None, Why::Asked(nowhere)).is_none());
}

/// A menu bar that hides itself leaves its room to the windows, and shows over them for the click.
#[test]
fn it_stands_below_a_menu_bar_that_hides_itself() {
    let screen = area(0.0, 0.0, 1512.0, 982.0);
    let all = [Screen {
        frame: screen,
        visible: screen,
    }];
    let icon = area(700.0, 945.0, 30.0, 37.0);
    let spot = spot(&all, Some(icon), Why::Click(middle(icon))).unwrap();
    assert_eq!(spot.window(W, |_| 200.0).top(), 939.0);
}

/// The bar beside a camera is higher than its icons.
#[test]
fn it_does_not_reach_into_a_menu_bar_that_is_higher_than_the_icon() {
    let all = screens();
    let bar = all[0].visible.top();
    let icon = area(700.0, bar + 6.0, 30.0, 24.0);
    for why in [Why::Click(middle(icon)), Why::Asked((1.0, 1.0))] {
        let spot = spot(&all, Some(icon), why).unwrap();
        assert_eq!(spot.window(W, |_| 200.0).top(), bar - 6.0, "{why:?}");
    }
}

#[test]
fn it_stays_whole_on_a_screen_that_is_too_small() {
    let small = area(0.0, 0.0, 300.0, 100.0);
    let all = [Screen {
        frame: small,
        visible: small,
    }];
    let spot = spot(&all, None, Why::Asked((1.0, 1.0))).unwrap();
    let window = spot.window(W, |room| room);
    assert_eq!((window.x, window.width), (0.0, 300.0));
    assert!(small.contains(window), "{window:?}");
    // Even when somebody wants more than there is.
    assert!(small.contains(spot.window(W, |_| 500.0)));
}

// Where the library and the settings go. Their file counts from the upper left corner.

const FIRST: egui::Vec2 = egui::vec2(1180.0, 760.0);
const LEAST: egui::Vec2 = egui::vec2(880.0, 560.0);

fn frame(x: f32, y: f32, width: f32, height: f32) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

fn wanted(saved: Option<Frame>) -> Wanted {
    Wanted {
        saved,
        first: FIRST,
        least: LEAST,
    }
}

/// The part of the screen for windows, as the file counts.
fn seen(at: usize) -> egui::Rect {
    let all = screens();
    let Area {
        x, width, height, ..
    } = all[at].visible;
    let top = all[0].frame.top() - all[at].visible.top();
    egui::Rect::from_min_size(
        egui::pos2(x as f32, top as f32),
        egui::vec2(width as f32, height as f32),
    )
}

fn rect(frame: Frame) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(frame.x, frame.y),
        egui::vec2(frame.width, frame.height),
    )
}

#[test]
fn a_window_comes_back_where_it_was() {
    for saved in [
        frame(100.0, 60.0, 1000.0, 700.0),
        // On the left one, and on the one above.
        frame(-2000.0, -600.0, 1400.0, 900.0),
        frame(300.0, -1000.0, 900.0, 600.0),
    ] {
        assert_eq!(wanted(Some(saved)).place(&screens(), 0), Some(saved));
    }
}

#[test]
fn a_window_of_a_screen_that_is_gone_comes_to_one_that_is_there() {
    let only = &screens()[..1];
    for saved in [
        frame(-2000.0, -600.0, 1400.0, 900.0),
        frame(9000.0, 9000.0, 900.0, 600.0),
        frame(300.0, -1000.0, 900.0, 600.0),
    ] {
        let place = wanted(Some(saved)).place(only, 0).unwrap();
        assert!(seen(0).contains_rect(rect(place)), "{place:?}");
        assert_eq!(place.width, saved.width.min(1512.0));
        assert_eq!(rect(place).center().x, seen(0).center().x.round());
    }
}

#[test]
fn a_window_that_hangs_over_an_edge_comes_in_whole() {
    let place = wanted(Some(frame(1000.0, 500.0, 1000.0, 700.0)))
        .place(&screens(), 0)
        .unwrap();
    assert_eq!(place, frame(512.0, 212.0, 1000.0, 700.0));
    // Most of it is on the left screen.
    let place = wanted(Some(frame(-700.0, 0.0, 1000.0, 700.0)))
        .place(&screens(), 0)
        .unwrap();
    assert_eq!(place, frame(-1000.0, 0.0, 1000.0, 700.0));
}

#[test]
fn a_new_window_stands_in_the_middle_of_the_screen_in_use() {
    for here in 0..3 {
        let place = wanted(None).place(&screens(), here).unwrap();
        assert!(seen(here).contains_rect(rect(place)), "{here}: {place:?}");
        let off = rect(place).center() - seen(here).center();
        assert!(off.x.abs() <= 1.0 && off.y.abs() <= 1.0, "{here}: {off:?}");
    }
    assert_eq!(wanted(None).place(&screens(), 0).unwrap().width, 1180.0);
    // Not wider than a screen that stands upright.
    assert_eq!(wanted(None).place(&screens(), 2).unwrap().width, 1080.0);
    assert_eq!(
        wanted(None).place(&screens(), 7),
        wanted(None).place(&screens(), 0)
    );
    assert_eq!(wanted(None).place(&[], 0), None);
}

#[test]
fn a_window_is_never_too_small_nor_larger_than_its_screen() {
    let place = wanted(Some(frame(10.0, 50.0, 20.0, 20.0)))
        .place(&screens(), 0)
        .unwrap();
    assert_eq!((place.width, place.height), (880.0, 560.0));
    let place = wanted(Some(frame(0.0, 0.0, 9000.0, 9000.0)))
        .place(&screens()[..1], 0)
        .unwrap();
    assert_eq!(rect(place), seen(0));
}

// One app at a time. Every socket here is in a folder of the test.

/// What the program of 0.3.1 does at its start, word for word: true when it hands over and ends.
fn old_app_hands_over(socket: &Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket) else {
        return false;
    };
    stream.write_all(b"/Applications\0\0").unwrap();
    stream.write_all(b"/A/Notedown.app\0--one").unwrap();
    true
}

struct Alone {
    guard: Option<Guard>,
    asked: Receiver<()>,
}

/// Starts an app that finds no other one.
fn starts_alone(place: &Place) -> Alone {
    let First::Alone(first) = start_as_one(place, SHORT) else {
        panic!("somebody else runs");
    };
    let (tell, asked) = channel();
    let guard = first.listen(move || {
        let _ = tell.send(());
    });
    Alone {
        guard: Some(guard),
        asked,
    }
}

const SHORT: Duration = Duration::from_millis(200);
const LONG: Duration = Duration::from_secs(20);

fn place(folder: &Path) -> Place {
    Place {
        socket: folder.join("s"),
        lock: folder.join("run/app.lock"),
    }
}

#[test]
fn a_second_start_hands_over_and_touches_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let first = starts_alone(&place);
    let before = std::fs::metadata(&place.socket).unwrap().ino();
    for _ in 0..3 {
        // `Handed` has nothing in it: such a start has no way on to the core and its children.
        assert!(matches!(start_as_one(&place, SHORT), First::Handed));
        first.asked.recv_timeout(LONG).unwrap();
    }
    assert_eq!(std::fs::metadata(&place.socket).unwrap().ino(), before);
    assert!(first.asked.try_recv().is_err());
}

/// The app that was replaced waits until the new one has the place. The look disturbs nobody: the small window
/// of the new one does not open for it.
#[test]
fn somebody_can_see_whether_an_app_has_the_place() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    assert!(!is_taken(&place), "nobody was ever there");
    let mut first = starts_alone(&place);
    assert!(is_taken(&place));
    assert!(first.asked.recv_timeout(SHORT).is_err());
    // It quits, and has the place until its end.
    first.guard.as_mut().unwrap().quits();
    assert!(is_taken(&place));
    drop(first);
    assert!(!is_taken(&place));
    // What a crash leaves is nobody.
    drop(UnixListener::bind(&place.socket).unwrap());
    assert!(place.lock.exists() && place.socket.exists());
    assert!(!is_taken(&place));
}

/// Where no file can be locked, the socket has to do.
#[test]
fn without_a_lock_the_socket_says_whether_an_app_is_there() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("file"), "").unwrap();
    let place = Place {
        socket: folder.path().join("s"),
        lock: folder.path().join("file/app.lock"),
    };
    assert!(!is_taken(&place));
    let first = starts_alone(&place);
    assert!(is_taken(&place));
    drop(first);
    assert!(!is_taken(&place));
}

#[test]
fn an_old_app_hands_over_to_the_new_one() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let first = starts_alone(&place);
    assert!(old_app_hands_over(&place.socket));
    first.asked.recv_timeout(LONG).unwrap();
}

#[test]
fn the_new_app_hands_over_to_an_old_one_in_its_words() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let old = UnixListener::bind(&place.socket).unwrap();
    assert!(matches!(start_as_one(&place, SHORT), First::Handed));
    let mut words = Vec::new();
    old.accept().unwrap().0.read_to_end(&mut words).unwrap();
    let text = String::from_utf8(words).unwrap();
    let (folder_of_now, arguments) = text.split_once("\0\0").unwrap();
    assert_eq!(
        folder_of_now,
        std::env::current_dir().unwrap().to_str().unwrap()
    );
    let own: Vec<_> = std::env::args().collect();
    assert_eq!(arguments, own.join("\0"));
}

#[test]
fn what_a_crash_leaves_locks_nobody_out() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    // The file of a socket stays when its app is killed.
    drop(UnixListener::bind(&place.socket).unwrap());
    assert!(place.socket.exists());
    std::fs::create_dir_all(place.lock.parent().unwrap()).unwrap();
    std::fs::write(&place.lock, "").unwrap();
    let first = starts_alone(&place);
    assert!(old_app_hands_over(&place.socket));
    first.asked.recv_timeout(LONG).unwrap();
}

/// macOS cleans the folder of the socket now and then. The app that runs still counts.
#[test]
fn an_app_without_its_socket_is_still_the_only_one() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let first = starts_alone(&place);
    std::fs::remove_file(&place.socket).unwrap();
    assert!(matches!(start_as_one(&place, SHORT), First::Runs));
    drop(first);
    drop(starts_alone(&place));
}

/// While the app quits it still stops the server and the OCR. A new start must not hand over to it.
#[test]
fn a_start_while_the_app_quits_waits_for_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let mut first = starts_alone(&place);
    first.guard.as_mut().unwrap().quits();
    std::thread::scope(|scope| {
        let next = scope.spawn(|| start_as_one(&place, LONG));
        std::thread::sleep(SHORT);
        assert!(!next.is_finished(), "it did not wait");
        assert!(first.asked.try_recv().is_err());
        first.guard.take();
        let First::Alone(own) = next.join().unwrap() else {
            panic!("no app runs now");
        };
        // The end of the first one took nothing away from it.
        let _guard = own.listen(|| {});
        assert!(old_app_hands_over(&place.socket));
    });
}

/// An app of 0.3.1 knows no lock. It can come between the first look and the lock.
#[test]
fn an_old_app_that_comes_while_this_one_starts_is_found() {
    let folder = tempfile::tempdir().unwrap();
    let place = Place {
        socket: folder.path().join("s"),
        lock: folder.path().join("lock"),
    };
    // Whoever opens this file to write waits until somebody reads it.
    let made = std::process::Command::new("/usr/bin/mkfifo")
        .arg(&place.lock)
        .status()
        .unwrap();
    assert!(made.success());
    std::thread::scope(|scope| {
        let start = scope.spawn(|| start_as_one(&place, SHORT));
        // Now it has looked for the socket.
        std::thread::sleep(SHORT);
        let _old = UnixListener::bind(&place.socket).unwrap();
        let _reader = std::fs::File::open(&place.lock).unwrap();
        assert!(matches!(start.join().unwrap(), First::Handed));
    });
}

#[test]
fn a_socket_that_answers_with_another_error_is_left_alone() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let _other = UnixListener::bind(&place.socket).unwrap();
    let before = std::fs::metadata(&place.socket).unwrap().ino();
    let nobody = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(&place.socket, nobody).unwrap();
    let refused = UnixStream::connect(&place.socket).unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
    drop(starts_alone(&place));
    assert_eq!(std::fs::metadata(&place.socket).unwrap().ino(), before);
}

#[test]
fn two_starts_at_the_same_time_give_one_app() {
    for _ in 0..20 {
        let folder = tempfile::tempdir().unwrap();
        let place = place(folder.path());
        let barrier = std::sync::Barrier::new(4);
        let alone = std::thread::scope(|scope| {
            let starts: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        match start_as_one(&place, LONG) {
                            First::Alone(first) => Some(first.listen(|| {})),
                            First::Handed => None,
                            First::Runs => panic!("the first one never listened"),
                        }
                    })
                })
                .collect();
            // Each guard stays until all of them are through.
            let guards: Vec<_> = starts
                .into_iter()
                .map(|start| start.join().unwrap())
                .collect();
            guards.iter().flatten().count()
        });
        assert_eq!(alone, 1);
    }
}

#[test]
fn a_connection_that_says_nothing_holds_nobody_up() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let first = starts_alone(&place);
    let _silent = UnixStream::connect(&place.socket).unwrap();
    assert!(old_app_hands_over(&place.socket));
    // The one that hands over is heard, whatever comes of the silent one.
    first.asked.recv_timeout(LONG).unwrap();
}

#[test]
fn the_end_takes_the_socket_away_but_not_the_one_of_another_app() {
    let folder = tempfile::tempdir().unwrap();
    let place = place(folder.path());
    let mut first = starts_alone(&place);
    first.guard.take();
    assert!(!place.socket.exists());
    let mut first = starts_alone(&place);
    // An old app that started meanwhile deletes the file and makes its own.
    std::fs::remove_file(&place.socket).unwrap();
    let _old = UnixListener::bind(&place.socket).unwrap();
    first.guard.take();
    assert!(place.socket.exists());
}

/// A folder that cannot be written must not keep the app from starting. 0.3.1 starts then too.
#[test]
fn without_a_place_for_the_socket_the_app_starts_all_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let place = Place {
        socket: folder.path().join("no/such/folder/s"),
        lock: folder.path().join("lock"),
    };
    let first = starts_alone(&place);
    assert!(matches!(start_as_one(&place, SHORT), First::Runs));
    drop(first);
}

// Start at login. Every file here is in a folder of the test.

fn program(folder: &Path, name: &str) -> PathBuf {
    let program = folder.join(name).join("Contents/MacOS/notedown-app");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    program
}

const NAMES: [&str; 3] = ["Notedown.app", "My <Notes> & \"more\".app", "Büro.app"];

/// Writes the files of the crate that the released app uses. It asks for the home folder itself, so
/// this runs only in a process of its own, with a home folder of the test.
#[test]
#[ignore = "the test below runs it with a home folder of its own"]
fn write_with_the_crate_of_the_released_app() {
    let home = PathBuf::from(std::env::var_os("NOTEDOWN_TEST_HOME").unwrap());
    assert!(home.join("this-is-a-test").is_file());
    assert_eq!(std::env::var_os("HOME").unwrap(), home.as_os_str());
    for name in NAMES {
        let program = program(&home, name);
        let program = program.canonicalize().unwrap();
        auto_launch::AutoLaunch::new(
            "Notedown",
            program.to_str().unwrap(),
            auto_launch::MacOSLaunchMode::LaunchAgent,
            &[] as &[&str],
            &[] as &[&str],
            "",
        )
        .enable()
        .unwrap();
        let file = home.join("Library/LaunchAgents/Notedown.plist");
        std::fs::rename(file, home.join(format!("{name}.plist"))).unwrap();
    }
}

#[test]
fn the_file_for_the_login_is_the_one_of_the_released_app() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    std::fs::write(home.join("this-is-a-test"), "").unwrap();
    std::fs::create_dir(home.join("Library")).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "write_with_the_crate_of_the_released_app",
            "--ignored",
        ])
        .env("HOME", &home)
        .env("NOTEDOWN_TEST_HOME", &home)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    for name in NAMES {
        let agents = home.join("agents").join(name);
        let login = AtLogin::new(&agents, program(&home, name));
        assert!(!login.is_on());
        login.set(true).unwrap();
        assert!(login.is_on());
        let own = std::fs::read(agents.join("Notedown.plist")).unwrap();
        let old = std::fs::read(home.join(format!("{name}.plist"))).unwrap();
        assert_eq!(String::from_utf8(own), String::from_utf8(old), "{name}");
        login.set(false).unwrap();
        assert!(!login.is_on());
        assert_eq!(std::fs::read_dir(&agents).unwrap().count(), 0);
        // Off already.
        login.set(false).unwrap();
    }
}

/// Two copies of the app: the one that the user chose for the login stays.
#[test]
fn a_second_copy_never_takes_over_the_login() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let agents = home.join("agents");
    for name in NAMES {
        let first = AtLogin::new(&agents, program(&home, name));
        first.set(true).unwrap();
        let before = std::fs::read(agents.join("Notedown.plist")).unwrap();
        let second = AtLogin::new(&agents, program(&home, "Second.app"));
        assert_eq!(second.repair(), Ok(false), "{name}");
        let after = std::fs::read(agents.join("Notedown.plist")).unwrap();
        assert_eq!(after, before, "{name}");
    }
    // A file without a program is somebody else's work.
    std::fs::write(agents.join("Notedown.plist"), "<plist/>").unwrap();
    let second = AtLogin::new(&agents, program(&home, "Second.app"));
    assert_eq!(second.repair(), Ok(false));
}

#[test]
fn a_wrong_path_in_the_file_is_written_again() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let agents = home.join("agents");
    let old = AtLogin::new(&agents, program(&home, "Old.app"));
    let new = AtLogin::new(&agents, program(&home, "New.app"));
    // Off stays off.
    assert_eq!(new.repair(), Ok(false));
    assert!(!new.is_on());
    old.set(true).unwrap();
    // The app was moved.
    std::fs::rename(home.join("Old.app"), home.join("Gone.app")).unwrap();
    assert_eq!(new.repair(), Ok(true));
    let text = std::fs::read_to_string(agents.join("Notedown.plist")).unwrap();
    assert!(
        text.contains("New.app") && !text.contains("Old.app"),
        "{text}"
    );
    // The path is right: what else somebody changed there stays.
    let own = text.replace("<true/>", "<false/>");
    std::fs::write(agents.join("Notedown.plist"), &own).unwrap();
    assert_eq!(new.repair(), Ok(false));
    let text = std::fs::read_to_string(agents.join("Notedown.plist")).unwrap();
    assert_eq!(text, own);
}

/// The app can be on a disk that is not there or in a folder that nobody may read. Then it is not gone.
/// The page General shows it, so it is a sentence and no error of the system.
#[test]
fn a_file_for_the_login_that_cannot_be_written_or_removed_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let program = folder
        .path()
        .join("Notedown.app/Contents/MacOS/notedown-app");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    // A file stands where the folder should be.
    std::fs::write(folder.path().join("agents"), "").unwrap();
    let at_login = AtLogin::new(&folder.path().join("agents"), program.clone());
    let why = "macOS did not let Notedown change the start at login.";
    assert_eq!(at_login.set(true), Err(why.to_owned()));
    // A folder has the name of the file.
    let agents = folder.path().join("other");
    std::fs::create_dir_all(agents.join("Notedown.plist")).unwrap();
    assert_eq!(
        AtLogin::new(&agents, program).set(false),
        Err(why.to_owned())
    );
}

#[test]
fn a_program_that_macos_cannot_look_for_stays_in_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let agents = home.join("agents");
    let locked = home.join("locked");
    AtLogin::new(&agents, program(&locked, "Old.app"))
        .set(true)
        .unwrap();
    let before = std::fs::read(agents.join("Notedown.plist")).unwrap();
    let may = |mode| std::fs::set_permissions(&locked, PermissionsExt::from_mode(mode)).unwrap();
    may(0o000);
    let new = AtLogin::new(&agents, program(&home, "New.app"));
    let repaired = new.repair();
    may(0o700);
    assert_eq!(repaired, Ok(false));
    let after = std::fs::read(agents.join("Notedown.plist")).unwrap();
    assert_eq!(after, before);
}

/// A program outside of an app, on a disk image, or in the place where macOS runs a new app from
/// before it is moved: none of them is there at the next login.
#[test]
fn only_an_app_that_stays_is_started_at_login() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let agents = home.join("agents");
    let moved = "private/AppTranslocation/1-2/d/Notedown.app";
    std::fs::create_dir_all(home.join("target")).unwrap();
    std::fs::write(home.join("target/notedown-gui"), "").unwrap();
    for wrong in [
        program(&home, moved),
        home.join("target/notedown-gui"),
        home.join("Gone.app/Contents/MacOS/notedown-app"),
        PathBuf::from("/Volumes/Notedown/Notedown.app/Contents/MacOS/notedown-app"),
    ] {
        let login = AtLogin::new(&agents, wrong.clone());
        assert!(login.set(true).is_err(), "{}", wrong.display());
        assert!(!login.is_on());
    }
    // Nor does one of them write its path over a good one.
    let good = AtLogin::new(&agents, program(&home, "Notedown.app"));
    good.set(true).unwrap();
    let before = std::fs::read(agents.join("Notedown.plist")).unwrap();
    assert_eq!(
        AtLogin::new(&agents, program(&home, moved)).repair(),
        Ok(false)
    );
    assert_eq!(
        std::fs::read(agents.join("Notedown.plist")).unwrap(),
        before
    );
}
