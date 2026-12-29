//! Quick unlock on Android: the OS keyring sb-core uses is QuickUnlockPlugin.kt (gen/android),
//! which keeps the vault key encrypted under an Android Keystore key that only a fingerprint
//! unlocks. Every read or write shows the system's fingerprint prompt and waits for it, so the
//! calls come from command threads, never the main one.

use base64ct::{Base64, Encoding};
use keyring_core::api::{Credential, CredentialApi, CredentialStoreApi};
use keyring_core::{Entry, Error, Result};
use serde::Deserialize;
use serde_json::json;
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::Wry;
use tauri::plugin::{PluginHandle, TauriPlugin};
use zeroize::Zeroizing;

pub fn init() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("quick-unlock")
        .setup(|_, api| {
            let plugin = api.register_android_plugin("app.omnimea", "QuickUnlockPlugin")?;
            keyring_core::set_default_store(Arc::new(Store(plugin)));
            Ok(())
        })
        .build()
}

#[derive(Debug)]
struct Store(PluginHandle<Wry>);

impl CredentialStoreApi for Store {
    fn vendor(&self) -> String {
        "Omnimea: Android Keystore and fingerprint".into()
    }

    fn id(&self) -> String {
        "android-fingerprint".into()
    }

    fn build(&self, service: &str, user: &str, _: Option<&HashMap<&str, &str>>) -> Result<Entry> {
        Ok(Entry::new_with_credential(Arc::new(Cred { plugin: self.0.clone(), name: format!("{service}:{user}") })))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Debug)]
struct Cred {
    plugin: PluginHandle<Wry>,
    name: String,
}

#[derive(Deserialize)]
struct Has {
    on: bool,
}

#[derive(Deserialize)]
struct Secret {
    secret: String,
}

impl Cred {
    fn call<T: serde::de::DeserializeOwned>(&self, command: &str, args: serde_json::Value) -> Result<T> {
        self.plugin.run_mobile_plugin(command, args).map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) if r.code.as_deref() == Some("missing") => {
                Error::NoEntry
            }
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => {
                Error::NoStorageAccess(r.message.unwrap_or_else(|| "fingerprint unlock failed".into()).into())
            }
            e => Error::PlatformFailure(e.to_string().into()),
        })
    }
}

impl CredentialApi for Cred {
    fn set_secret(&self, secret: &[u8]) -> Result<()> {
        let secret = Zeroizing::new(Base64::encode_string(secret));
        self.call::<serde_json::Value>("store", json!({ "name": self.name, "secret": secret.as_str() })).map(drop)
    }

    fn get_secret(&self) -> Result<Vec<u8>> {
        let s = Zeroizing::new(self.call::<Secret>("load", json!({ "name": self.name }))?.secret);
        Base64::decode_vec(&s).map_err(|_| Error::BadEncoding(vec![]))
    }

    /// Whether it is on, without asking for the fingerprint.
    fn get_credential(&self) -> Result<Option<Arc<Credential>>> {
        let h: Has = self.call("has", json!({ "name": self.name }))?;
        if h.on { Ok(None) } else { Err(Error::NoEntry) }
    }

    fn delete_credential(&self) -> Result<()> {
        let had: serde_json::Value = self.call("delete", json!({ "name": self.name }))?;
        if had["had"] == true { Ok(()) } else { Err(Error::NoEntry) }
    }

    fn get_specifiers(&self) -> Option<(String, String)> {
        self.name.split_once(':').map(|(s, u)| (s.to_string(), u.to_string()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
