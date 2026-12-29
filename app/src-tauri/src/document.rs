//! Android: the vault file of another app (DocumentPlugin.kt) as a remote copy for sb-core, and
//! files handed over with "Open with" or "Share".

use base64ct::{Base64, Encoding};
use sb_app::{DocumentInput, Error};
use sb_core::remote::Remote;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

pub struct Docs(PluginHandle<Wry>);

pub fn init() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("document")
        .setup(|app, api| {
            app.manage(Docs(api.register_android_plugin("app.omnimea", "DocumentPlugin")?));
            Ok(())
        })
        .build()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Data {
    data: Option<String>,
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn decode(data: &str) -> Result<Vec<u8>, sbvault::Error> {
    Base64::decode_vec(data).map_err(|_| sbvault::Error::Invalid("the phone gave a damaged file".into()))
}

fn failed(e: PluginInvokeError) -> sbvault::Error {
    let m = match e {
        PluginInvokeError::InvokeRejected(r) => r.message.unwrap_or_default(),
        e => e.to_string(),
    };
    sbvault::Error::Io(std::io::Error::other(format!("the file of the other app: {m}")))
}

/// The file the picker gave. Document providers have no conditional write, so `put` compares the
/// content first; a write racing in between is caught by sync's read after the write (as rclone's).
pub struct Document {
    plugin: PluginHandle<Wry>,
    uri: String,
}

pub fn document(app: &AppHandle, uri: String) -> Document {
    Document { plugin: app.state::<Docs>().0.clone(), uri }
}

impl Remote for Document {
    fn get(&self) -> Result<Option<(Vec<u8>, String)>, sbvault::Error> {
        match self.plugin.run_mobile_plugin::<Data>("read", json!({ "uri": self.uri })) {
            Ok(d) => {
                let bytes = decode(&d.data.unwrap_or_default())?;
                let tag = hash(&bytes);
                Ok(Some((bytes, tag)))
            }
            Err(PluginInvokeError::InvokeRejected(r)) if r.code.as_deref() == Some("missing") => Ok(None),
            Err(e) => Err(failed(e)),
        }
    }

    fn put(&self, bytes: &[u8], tag: Option<&str>) -> Result<Option<String>, sbvault::Error> {
        if self.get()?.map(|(_, t)| t).as_deref() != tag {
            return Ok(None);
        }
        let data = Base64::encode_string(bytes);
        self.plugin.run_mobile_plugin::<Value>("write", json!({ "uri": self.uri, "data": data })).map_err(failed)?;
        Ok(Some(hash(bytes)))
    }
}

/// The system's file picker; None when the user backed out.
pub async fn pick(app: &AppHandle) -> Result<Option<DocumentInput>, Error> {
    let plugin = app.state::<Docs>().0.clone();
    let v: Value = plugin.run_mobile_plugin_async("pick", ()).await.map_err(|e| Error::Vault(failed(e)))?;
    Ok(serde_json::from_value::<DocumentInput>(v).ok().filter(|d| !d.uri.is_empty()))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Granted {
    granted: bool,
}

/// Whether the app may read and write the phone's shared storage; `ask`: ask the user first
/// (Android 11+ opens the system's switch, answered when the user comes back).
pub async fn storage(app: &AppHandle, ask: bool) -> Result<bool, Error> {
    let plugin = app.state::<Docs>().0.clone();
    let g: Granted = plugin
        .run_mobile_plugin_async(if ask { "askStorage" } else { "storage" }, ())
        .await
        .map_err(|e| Error::Vault(failed(e)))?;
    Ok(g.granted)
}

/// The bytes of a file handed over to the app, once.
pub async fn received(app: &AppHandle) -> Result<Option<Vec<u8>>, Error> {
    let plugin = app.state::<Docs>().0.clone();
    let d: Data = plugin.run_mobile_plugin_async("received", ()).await.map_err(|e| Error::Vault(failed(e)))?;
    Ok(d.data.as_deref().map(decode).transpose()?)
}

/// Open a local cached/downloaded file with an Android system viewer via FileProvider.
pub async fn open_file(app: &AppHandle, path: &std::path::Path, choose: bool) -> Result<(), Error> {
    let plugin = app.state::<Docs>().0.clone();
    plugin
        .run_mobile_plugin_async::<Value>("openFile", json!({ "path": path.display().to_string(), "choose": choose }))
        .await
        .map_err(|e| Error::Vault(failed(e)))?;
    Ok(())
}

/// Share a local file (e.g. encrypted `.omnimea` vault backup) via Android's native Share sheet.
pub async fn share_file(app: &AppHandle, path: &std::path::Path) -> Result<(), Error> {
    let plugin = app.state::<Docs>().0.clone();
    plugin
        .run_mobile_plugin_async::<Value>("shareFile", json!({ "path": path.display().to_string(), "choose": true }))
        .await
        .map_err(|e| Error::Vault(failed(e)))?;
    Ok(())
}

/// Open an external `http://` or `https://` URL in Android's system browser.
pub async fn open_url(app: &AppHandle, url: &str) -> Result<(), Error> {
    let plugin = app.state::<Docs>().0.clone();
    plugin
        .run_mobile_plugin_async::<Value>("openUrl", json!({ "url": url }))
        .await
        .map_err(|e| Error::Vault(failed(e)))?;
    Ok(())
}
