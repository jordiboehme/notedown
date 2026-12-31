//! The host that the Supernote uses for this server (`GET /account`, `host`).

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use notedown_cloud::Config;
use notedown_cloud::auth::{Accounts, Device, Devices, expected_login_hash, md5_hex};
use notedown_cloud::server::{AppState, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const EMAIL: &str = "me@example.org";
const SERIAL: &str = "SN078C10000001";
const HOST: &str = "192.168.1.20:19072";

struct Server {
    dir: tempfile::TempDir,
    state: Arc<AppState>,
}

impl Server {
    fn new(config: Config) -> Server {
        let dir = tempfile::tempdir().unwrap();
        Accounts::new(dir.path())
            .create("jordi", EMAIL, "secret")
            .unwrap();
        let state = AppState::open(config, dir.path()).unwrap();
        Server { dir, state }
    }

    fn data(&self) -> &Path {
        self.dir.path()
    }

    async fn post(&self, path: &str, headers: &[(&str, &str)], body: Value) -> Value {
        let mut request = Request::post(path).header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let app = router(self.state.clone());
        let answer = app.oneshot(request).await.unwrap();
        let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
        serde_json::from_slice(&bytes.unwrap()).unwrap()
    }

    /// The device logs in; the token of it.
    async fn login(&self, password: &str) -> Option<String> {
        let ask = json!({"account": EMAIL, "countryCode": null});
        let code = self
            .post("/api/official/user/query/random/code", &[], ask)
            .await;
        let hash = expected_login_hash(&md5_hex(password), code["randomCode"].as_str().unwrap());
        let login = json!({"account": EMAIL, "password": hash, "equipmentNo": SERIAL});
        let answer = self
            .post(
                "/api/official/user/account/login/equipment",
                &[("host", "192.168.1.99:19072")],
                login,
            )
            .await;
        answer["token"].as_str().map(str::to_owned)
    }

    /// A request of the device with `token` to `host`.
    async fn query(&self, token: &str, host: &str) -> Value {
        let headers = [("x-access-token", token), ("host", host)];
        self.post("/api/user/query", &headers, json!({})).await
    }

    fn device(&self) -> Option<Device> {
        Devices::new(self.data()).get("jordi", SERIAL).unwrap()
    }

    fn host(&self) -> Option<String> {
        self.device().and_then(|d| d.last_host)
    }
}

#[tokio::test]
async fn the_host_of_the_last_request_of_the_device_stays() {
    let s = Server::new(Config::default());
    let token = s.login("secret").await.unwrap();
    let file = || {
        let file = format!("accounts/jordi/devices/{SERIAL}.json");
        std::fs::read_to_string(s.data().join(file)).unwrap()
    };
    assert!(!file().contains("last_host"), "as in older versions");
    assert_eq!(s.query(&token, HOST).await["success"], true);
    assert_eq!(s.host().as_deref(), Some(HOST));
    s.query(&token, "Mac.Home.Example:19072").await;
    assert_eq!(s.host().as_deref(), Some("mac.home.example:19072"));
    // Also after a restart: this is when a machine often gets another address.
    assert!(file().contains("mac.home.example:19072"));
    // The rest of the record is as it was.
    let device = s.device().unwrap();
    assert_eq!(device.token_generation, 1);
    assert!(device.last_login_ms > 0);
}

#[tokio::test]
async fn nobody_without_a_good_token_changes_the_host() {
    let s = Server::new(Config::default());
    assert!(s.login("wrong").await.is_none());
    assert!(s.device().is_none(), "a login that failed leaves nothing");
    let token = s.login("secret").await.unwrap();
    s.query(&token, HOST).await;

    // A browser, a client with a made-up token, and one with the token of the REST API.
    let evil = "evil.example:19072";
    s.post("/api/user/query", &[("host", evil)], json!({}))
        .await;
    s.query("eyJhbGciOiJIUzI1NiJ9.e30.garbage", evil).await;
    let changed = format!("{}x", &token[..token.len() - 1]);
    s.query(&changed, evil).await;
    assert!(s.login("wrong").await.is_none());
    assert_eq!(s.host().as_deref(), Some(HOST));

    // A token of before another login.
    let newer = s.login("secret").await.unwrap();
    s.query(&token, evil).await;
    assert_eq!(s.host().as_deref(), Some(HOST));
    s.query(&newer, "192.168.1.35:19072").await;
    assert_eq!(s.host().as_deref(), Some("192.168.1.35:19072"));
}

#[tokio::test]
async fn an_odd_host_changes_nothing() {
    let s = Server::new(Config::default());
    let token = s.login("secret").await.unwrap();
    s.query(&token, HOST).await;
    let long = "a".repeat(5000);
    for odd in [
        "",
        "<b>",
        "a b",
        "localhost",
        "127.0.0.1:19072",
        long.as_str(),
    ] {
        assert_eq!(s.query(&token, odd).await["success"], true, "{odd}");
        assert_eq!(s.host().as_deref(), Some(HOST), "{odd}");
    }
    // Two hosts in one request are none.
    let two = [
        ("x-access-token", token.as_str()),
        ("host", "192.168.1.66"),
        ("host", "192.168.1.67"),
    ];
    s.post("/api/user/query", &two, json!({})).await;
    assert_eq!(s.host().as_deref(), Some(HOST));
}

#[tokio::test]
async fn behind_a_reverse_proxy_the_host_is_not_the_one_of_this_machine() {
    let named = Config {
        external_base_url: Some("https://notes.example.org".into()),
        ..Config::default()
    };
    let trusted = Config {
        trusted_proxies: vec!["192.168.1.2".parse().unwrap()],
        ..Config::default()
    };
    for config in [named, trusted] {
        let s = Server::new(config);
        let token = s.login("secret").await.unwrap();
        // From the time before the proxy.
        Devices::new(s.data())
            .update("jordi", SERIAL, |d| d.last_host = Some(HOST.into()))
            .unwrap();
        s.query(&token, "192.168.1.2").await;
        assert_eq!(s.host(), None);
    }
}

#[tokio::test]
async fn the_same_host_writes_nothing() {
    let s = Server::new(Config::default());
    let token = s.login("secret").await.unwrap();
    s.query(&token, HOST).await;
    assert_eq!(s.host().as_deref(), Some(HOST));
    let file = s
        .data()
        .join(format!("accounts/jordi/devices/{SERIAL}.json"));
    // Each write is a new file.
    let number = |p: &Path| {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(p).unwrap();
        (meta.ino(), meta.mtime_nsec())
    };
    let before = number(&file);
    for _ in 0..3 {
        s.query(&token, HOST).await;
    }
    assert_eq!(number(&file), before);
}
