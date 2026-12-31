//! Keys of the tests. The crate that signs a release signs with them too (`sign-update`).

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign::KeyPair;

/// The same number gives the same key for as long as the tests run. None of them is ever on the disk.
pub struct TestKey(Arc<KeyPair>);

static KEYS: LazyLock<Mutex<HashMap<u8, Arc<KeyPair>>>> = LazyLock::new(Mutex::default);

impl TestKey {
    pub fn new(number: u8) -> Self {
        let mut keys = KEYS.lock().unwrap();
        let make = || Arc::new(KeyPair::generate_unencrypted_keypair().unwrap());
        Self(keys.entry(number).or_insert_with(make).clone())
    }

    /// As the key stands in the app.
    pub fn public(&self) -> String {
        STANDARD.encode(self.0.pk.to_box().unwrap().into_string())
    }

    /// The signature as it stands in `latest.json`.
    pub fn sign(&self, file: &[u8]) -> String {
        let comment = Some("timestamp:1\tfile:Notedown.app.tar.gz");
        let signature = minisign::sign(None, &self.0.sk, Cursor::new(file), comment, None);
        STANDARD.encode(signature.unwrap().into_string())
    }
}
