use std::net::TcpListener;
use std::path::Path;

use zuujis_desktop::login;
use zuujis_desktop::placement::{Area, Placement};
use zuujis_desktop::reach::reachable;

const SCREEN: Area = Area {
    x: 0.0,
    y: 0.0,
    width: 1920.0,
    height: 1080.0,
};

fn at(x: f64, y: f64, width: f64, height: f64) -> Placement {
    Placement {
        area: Area {
            x,
            y,
            width,
            height,
        },
        maximized: false,
    }
}

#[test]
fn a_window_on_a_screen_is_restored() {
    assert!(at(100.0, 50.0, 1280.0, 800.0).fits(&[SCREEN]));
    assert!(at(-1000.0, 0.0, 1280.0, 800.0).fits(&[SCREEN]));
}

#[test]
fn a_window_that_cannot_be_reached_is_not() {
    assert!(!at(2500.0, 50.0, 1280.0, 800.0).fits(&[SCREEN]));
    assert!(!at(100.0, -200.0, 1280.0, 800.0).fits(&[SCREEN]));
    assert!(!at(100.0, 1079.0, 1280.0, 800.0).fits(&[SCREEN]));
    assert!(!at(100.0, 50.0, 10.0, 10.0).fits(&[SCREEN]));
    assert!(!at(100.0, 50.0, 1280.0, 800.0).fits(&[]));
}

#[test]
fn a_placement_survives_saving() {
    let placement = Placement {
        maximized: true,
        ..at(-12.5, 40.0, 1280.0, 800.0)
    };
    assert_eq!(Placement::from_json(&placement.to_json()), Some(placement));
    assert_eq!(Placement::from_json("{}"), None);
    assert_eq!(Placement::from_json("not json"), None);
}

#[test]
fn only_a_bundled_app_can_open_at_login() {
    assert_eq!(
        login::bundle_of(Path::new("/Applications/Zuujis.app/Contents/MacOS/zuujis-desktop")),
        Some(Path::new("/Applications/Zuujis.app"))
    );
    assert_eq!(login::bundle_of(Path::new("/tmp/target/debug/zuujis-desktop")), None);
}

#[test]
fn the_apps_path_is_escaped() {
    let agent = login::agent(Path::new("/A & <B>/Zuujis.app")).expect("agent");
    assert!(agent.contains("<string>/A &amp; &lt;B&gt;/Zuujis.app</string>"));
    assert_eq!(login::agent(Path::new("/a\n/Zuujis.app")), None);
}

#[test]
fn open_at_login_turns_on_and_off() {
    let home = std::env::temp_dir().join(format!("zuujis-login-{}", std::process::id()));
    let bundle = Path::new("/Applications/Zuujis.app");
    login::set(&home, bundle, true).expect("on");
    assert!(login::agent_file(&home).exists());
    login::set(&home, bundle, false).expect("off");
    login::set(&home, bundle, false).expect("off again");
    assert!(!login::agent_file(&home).exists());
    std::fs::remove_dir_all(home).expect("clean up");
}

#[test]
fn a_listening_address_is_reachable() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let address = listener.local_addr().expect("address").to_string();
    assert!(reachable(&address));
    drop(listener);
    assert!(!reachable(&address));
}
