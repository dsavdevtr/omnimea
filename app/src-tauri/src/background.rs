//! Android: connections keep running while another app is in front (ConnectionService.kt, a
//! foreground service with a notification, while there are any), and the vault locks itself after
//! the set time in the background when none is open. Kotlin side: BackgroundPlugin.kt.

use super::{AutoLock, Core, due, guard, with_app};
use sb_app::Counts;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::{PluginHandle, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Wry};

struct Plugin(PluginHandle<Wry>);

/// What the notification is made of: the connections there are (none: no service), and what is
/// open as the user counts it (`shown`).
enum Told {
    Counts(Counts),
    Shown { chats: u32, terminals: u32, files: u32 },
}
struct Notice(tokio::sync::mpsc::UnboundedSender<Told>);

pub fn shown(app: &AppHandle, chats: u32, terminals: u32, files: u32) {
    if let Some(n) = app.try_state::<Notice>() {
        let _ = n.0.send(Told::Shown { chats, terminals, files });
    }
}

pub fn init() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("background")
        .setup(|app, api| {
            app.manage(Plugin(api.register_android_plugin("app.omnimea", "BackgroundPlugin")?));
            Ok(())
        })
        .build()
}

/// Once the app's state is set up: counts go to the service, events come from Kotlin.
pub fn start(app: &AppHandle) {
    let plugin = app.state::<Plugin>().0.clone();
    // One task sends them in order: the service follows the last count.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Told>();
    app.manage(Notice(tx.clone()));
    app.state::<Core>().rt.on_change(move |c| {
        let _ = tx.send(Told::Counts(c));
    });
    let p = plugin.clone();
    tauri::async_runtime::spawn(async move {
        let mut now = json!({ "connections": 0, "tunnels": 0, "chats": 0, "terminals": 0, "files": 0 });
        let mut told = now.clone();
        while let Some(t) = rx.recv().await {
            match t {
                Told::Counts(c) => {
                    now["connections"] = json!(c.sessions + c.tunnels);
                    now["tunnels"] = json!(c.tunnels);
                }
                Told::Shown { chats, terminals, files } => {
                    now["chats"] = json!(chats);
                    now["terminals"] = json!(terminals);
                    now["files"] = json!(files);
                }
            }
            // Several changes at once make one; the service is not started for nothing.
            if !rx.is_empty() || now == told || (now["connections"] == 0 && told["connections"] == 0) {
                continue;
            }
            told = now.clone();
            let _ = p.run_mobile_plugin_async::<Value>("connections", now.clone()).await;
        }
    });
    let handle = app.clone();
    let events = Channel::<Value>::new(move |body| {
        if let InvokeResponseBody::Json(s) = body {
            let v: Value = serde_json::from_str(&s).unwrap_or_default();
            if let Some(e) = v["event"].as_str() {
                on_event(handle.clone(), e);
            }
        }
        Ok(())
    });
    tauri::async_runtime::spawn(async move {
        let _ = plugin.run_mobile_plugin_async::<Value>("watch", json!({ "events": events })).await;
    });
}

fn on_event(app: AppHandle, event: &str) {
    match event {
        "background" => {
            sb_core::pace::set(sb_core::pace::Pace::Hidden);
            let minutes = {
                let auto = app.state::<AutoLock>();
                if auto.picking.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                *guard(&auto.hidden_since) = Some(SystemTime::now());
                *guard(&auto.minutes)
            };
            if let Some(m) = minutes {
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(60 * u64::from(m))).await;
                    maybe_lock(&app).await;
                });
            }
        }
        // Also covers a phone that slept: the timer above may not have run, the clock did.
        "foreground" => {
            sb_core::pace::set(sb_core::pace::Pace::Active);
            tauri::async_runtime::spawn(async move {
                maybe_lock(&app).await;
                *guard(&app.state::<AutoLock>().hidden_since) = None;
            });
        }
        // A file handed over while the app runs ("Open with", "Share"): the window takes it.
        "received" => {
            let _ = app.emit("received", ());
        }
        // "Disconnect all" in the notification: the window then closes its tabs (the vault stays open).
        "disconnect" => {
            tauri::async_runtime::spawn(async move {
                app.state::<Core>().rt.close_all().await;
                let _ = app.emit("disconnected", ());
            });
        }
        _ => {}
    }
}

/// Lock when the app has been in the background for the set time with no connection open.
async fn maybe_lock(app: &AppHandle) {
    let auto = app.state::<AutoLock>();
    let (since, minutes) = (*guard(&auto.hidden_since), *guard(&auto.minutes));
    if !due(since, minutes, SystemTime::now()) {
        return;
    }
    let core = app.state::<Core>();
    let c = core.rt.counts().await;
    if c.sessions + c.tunnels > 0 {
        return;
    }
    let was_open = with_app(&core, |a| {
        let open = a.is_open();
        a.lock();
        open
    });
    if was_open {
        core.rt.close_all().await;
        let _ = app.emit("locked", ());
    }
}

/// Post a local high-priority Android notification when an AI agent transitions to blocked/done/error.
pub async fn notify_agent(app: &AppHandle, host_id: &str, pane_id: &str, title: &str, body: &str, level: &str) {
    // The handle is managed wrapped in `Plugin`: asking for a bare PluginHandle found nothing,
    // so no agent notification was ever posted.
    let Some(plugin) = app.try_state::<Plugin>() else { return };
    let _ = plugin
        .0
        .run_mobile_plugin_async::<Value>(
            "notifyAgent",
            json!({
                "hostId": host_id,
                "paneId": pane_id,
                "title": title,
                "body": body,
                "level": level,
            }),
        )
        .await;
}

/// FLAG_SECURE on the window while the recovery words are on screen.
pub async fn secure_screen(app: &AppHandle, on: bool) {
    let Some(plugin) = app.try_state::<Plugin>() else { return };
    let _ = plugin.0.run_mobile_plugin_async::<Value>("secureScreen", json!({ "on": on })).await;
}
