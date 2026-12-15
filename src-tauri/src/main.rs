// ModSentinel: control panel for a Discord moderation bot and CurseForge update alerts.
// The window is the page in ../ui; the bot and the notifier run here as background tasks.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bot;
mod cf;
mod config;
mod notifier;

use config::t;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_opener::OpenerExt;

/// Sends a line to the app's console (one console per app: "bot" or "notifier").
pub type Log = Arc<dyn Fn(String) + Send + Sync>;

const APPS: [&str; 2] = ["bot", "notifier"];
static QUITTING: AtomicBool = AtomicBool::new(false);
static AUTOSTARTED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Tasks(Mutex<HashMap<String, tokio::task::JoinHandle<()>>>);

fn logger(app: &AppHandle, name: &str) -> Log {
    let (app, name) = (app.clone(), name.to_string());
    Arc::new(move |text: String| _ = app.emit("log", (&name, text + "\n")))
}

fn is_running(app: &AppHandle, name: &str) -> bool {
    app.state::<Tasks>().0.lock().unwrap().get(name).is_some_and(|h| !h.is_finished())
}

/// What is missing to start an app, in the chosen language.
fn missing(name: &str, c: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut out = vec![];
    let mut need = |key: &str, es: &str, en: &str| {
        if config::get(c, key).is_empty() {
            out.push(t(es, en));
        }
    };
    if name == "bot" {
        need("DISCORD_TOKEN", "Token del bot", "Bot token");
        need("GUILD_ID", "ID del servidor", "Server ID");
    } else {
        need("CF_API_KEY", "API key de CurseForge", "CurseForge API key");
        need("DISCORD_WEBHOOK_URL", "URL del webhook", "Webhook URL");
        if config::mod_ids(c).is_empty() {
            out.push(t("IDs de los mods", "Mod IDs"));
        }
    }
    out
}

fn start_app(app: &AppHandle, name: &str) {
    if !APPS.contains(&name) {
        return;
    }
    if is_running(app, name) {
        _ = app.emit("status", (name, true)); // the page may have missed it: show it as on
        return;
    }
    let log = logger(app, name);
    let c = config::load_config();
    let miss = missing(name, &c);
    if !miss.is_empty() {
        return log(t("❌ Falta rellenar: ", "❌ Missing: ") + &miss.join(", "));
    }
    let task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> = if name == "bot" {
        match bot::Settings::from_config(&c) {
            Ok(s) => Box::pin(bot::run(s, log.clone())),
            Err(e) => return log(format!("❌ {e}")),
        }
    } else {
        Box::pin(notifier::run(notifier::Settings::from_config(&c), log.clone()))
    };
    log(t("▶️ Iniciando...", "▶️ Starting..."));
    let (app2, name2) = (app.clone(), name.to_string());
    // Runs the app; when it ends by itself (e.g. bad token) the screen shows it as stopped.
    let handle = tauri::async_runtime::handle().inner().spawn(async move {
        task.await;
        _ = app2.emit("status", (&name2, false));
        logger(&app2, &name2)(t("⛔ Se detuvo.", "⛔ Stopped."));
    });
    app.state::<Tasks>().0.lock().unwrap().insert(name.into(), handle);
    _ = app.emit("status", (name, true));
}

fn stop_app(app: &AppHandle, name: &str) {
    if let Some(h) = app.state::<Tasks>().0.lock().unwrap().remove(name) {
        if !h.is_finished() {
            h.abort();
            _ = app.emit("status", (name, false));
            logger(app, name)(t("⏹️ Detenido.", "⏹️ Stopped."));
        }
    }
}

// ---------- Commands called by the page (window.api in ui/api.js) ----------

#[tauri::command]
fn load(app: AppHandle) -> Value {
    // Apps set to start with the app start here, before answering, so the page already shows them as on.
    if !AUTOSTARTED.swap(true, Ordering::Relaxed) {
        let c = config::load_config();
        for name in APPS {
            let key = format!("AUTOSTART_{}", name.to_uppercase());
            if config::get(&c, &key) == "true" {
                start_app(&app, name);
            }
        }
    }
    json!({
        "openAtLogin": app.autolaunch().is_enabled().unwrap_or(false),
        "version": app.package_info().version.to_string(),
        "config": config::load_config(),
        "template": config::load_template(),
        "running": { "bot": is_running(&app, "bot"), "notifier": is_running(&app, "notifier") },
    })
}

#[tauri::command]
fn save(app: AppHandle, data: Value) -> Result<(), String> {
    if let Value::Object(c) = &data["config"] {
        config::save_config(c.clone())?;
    }
    if data["template"].is_object() {
        config::save_template(&data["template"])?;
    }
    refresh_tray(&app); // the language may have changed
    Ok(())
}

#[tauri::command]
fn set_open_at_login(app: AppHandle, on: bool) -> Result<(), String> {
    let al = app.autolaunch();
    if on { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
    refresh_tray(&app);
    Ok(())
}

#[tauri::command]
fn default_template() -> Value {
    Value::Object(config::default_template())
}

#[tauri::command]
fn start(app: AppHandle, name: String) {
    start_app(&app, &name);
}

#[tauri::command]
fn stop(app: AppHandle, name: String) {
    stop_app(&app, &name);
}

#[tauri::command]
async fn restart(app: AppHandle, name: String) {
    stop_app(&app, &name);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    start_app(&app, &name);
}

#[tauri::command]
async fn test(app: AppHandle) {
    let log = logger(&app, "notifier");
    let c = config::load_config();
    let miss = missing("notifier", &c);
    if !miss.is_empty() {
        return log(t("❌ Falta rellenar: ", "❌ Missing: ") + &miss.join(", "));
    }
    log(t("🧪 Enviando mensaje de prueba...", "🧪 Sending test message..."));
    let ok = notifier::test(notifier::Settings::from_config(&c), log.clone()).await;
    log(if ok { t("✅ Prueba terminada, revisa tu canal.", "✅ Test done, check your channel.") } else { t("❌ La prueba falló.", "❌ The test failed.") });
}

/// Looks up a CurseForge project by ID to show it in the list (name, icon, link, latest version).
#[tauri::command]
async fn lookup_mod(id: String, api_key: String) -> Value {
    if api_key.trim().is_empty() {
        return json!({ "error": t("Primero pega tu API key de CurseForge.", "Paste your CurseForge API key first.") });
    }
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return json!({ "error": t("La ID debe ser solo números.", "The ID must be numbers only.") });
    }
    let m = match cf::get_mod(api_key.trim(), &id).await {
        Ok(m) => m,
        Err(e) => return json!({ "error": e }),
    };
    let latest = m.latest_files.iter().max_by_key(|f| f.id);
    let (game, game_icon, project_type) = cf::project_info(api_key.trim(), &m).await;
    json!({
        "name": m.name, "game": game, "gameIcon": game_icon, "projectType": project_type,
        "logo": m.logo.as_ref().and_then(|l| l.thumbnail_url.clone()).unwrap_or_default(),
        "url": m.links.website_url.clone().unwrap_or_default(),
        "downloads": m.download_count,
        "latest": latest.map(|f| f.display_name.clone()).unwrap_or_default(),
        "latestDate": latest.map(|f| f.file_date.clone()).unwrap_or_default(),
    })
}

#[tauri::command]
fn open(app: AppHandle, url: String) {
    if url.starts_with("https://") {
        _ = app.opener().open_url(url, None::<&str>);
    }
}

// ---------- Window and tray ----------

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        _ = w.unminimize();
        _ = w.show();
        _ = w.set_focus();
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let on = app.autolaunch().is_enabled().unwrap_or(false);
    Menu::with_items(app, &[
        &MenuItem::with_id(app, "open", t("Abrir ModSentinel", "Open ModSentinel"), true, None::<&str>)?,
        &CheckMenuItem::with_id(app, "login", t("Iniciar con Windows", "Start with Windows"), true, on, None::<&str>)?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "quit", t("Salir", "Quit"), true, None::<&str>)?,
    ])
}

fn refresh_tray(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("tray"), tray_menu(app)) {
        _ = tray.set_menu(Some(menu));
    }
}

fn main() {
    tauri::Builder::default()
        // Single instance: opening it again (shortcut) shows the copy already in the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(tauri_plugin_opener::init())
        .manage(Tasks::default())
        .invoke_handler(tauri::generate_handler![load, save, set_open_at_login, default_template, start, stop, restart, test, lookup_mod, open])
        .setup(|app| {
            let handle = app.handle().clone();
            let c = config::load_config();
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("ModSentinel")
                .menu(&tray_menu(&handle)?)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "open" => show_window(app),
                    "login" => {
                        let al = app.autolaunch();
                        let on = !al.is_enabled().unwrap_or(false);
                        _ = if on { al.enable() } else { al.disable() };
                        _ = app.emit("openAtLogin", (on,));
                        refresh_tray(app);
                    }
                    "quit" => {
                        QUITTING.store(true, Ordering::Relaxed);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show_window(tray.app_handle());
                    }
                })
                .build(app)?;
            // When started with Windows it stays in the tray only (if set up that way).
            let hidden = std::env::args().any(|a| a == "--hidden") && config::get(&c, "START_HIDDEN") == "true";
            if !hidden {
                show_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // The X hides the window in the tray (if set up that way); to really quit: tray icon → Quit.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if !QUITTING.load(Ordering::Relaxed) && config::get(&config::load_config(), "CLOSE_TO_TRAY") == "true" {
                    api.prevent_close();
                    _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running ModSentinel");
}
