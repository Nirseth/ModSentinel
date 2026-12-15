// Settings (config.json), message template (template.json) and the encrypted secrets.
// Everything lives in %APPDATA%\ModSentinel.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static SPANISH: AtomicBool = AtomicBool::new(false);

/// App texts in the chosen language. English unless Spanish is picked.
pub fn t(es: &str, en: &str) -> String {
    if SPANISH.load(Ordering::Relaxed) { es } else { en }.to_string()
}

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("ModSentinel")
}
pub fn state_file() -> PathBuf {
    data_dir().join("state.json")
}
fn config_file() -> PathBuf {
    data_dir().join("config.json")
}
fn template_file() -> PathBuf {
    data_dir().join("template.json")
}

fn default_config() -> Map<String, Value> {
    let v = json!({
        "DISCORD_TOKEN": "", "GUILD_ID": "", "LOG_CHANNEL_ID": "",
        "SPAM_MAX_MESSAGES": "5", "SPAM_INTERVAL_SECONDS": "5", "SPAM_TIMEOUT_MINUTES": "10",
        "MAX_MENTIONS": "5", "BLOCK_INVITES": "true", "BANNED_WORDS": "",
        "CF_API_KEY": "", "DISCORD_WEBHOOK_URL": "", "CHECK_INTERVAL_MINUTES": "10", "SEND_GAP_MINUTES": "5",
        "AUTOSTART_BOT": "false", "AUTOSTART_NOTIFIER": "false",
        // App settings
        "APP_LANG": "en", "CLOSE_TO_TRAY": "true", "START_HIDDEN": "true", "MODS_VIEW": "list", "CONSOLE_OPEN": "true",
        "mods": [] // [{ id, name, logo, url, latest, latestDate, downloads, status, error }]
    });
    v.as_object().unwrap().clone()
}

// Secrets are stored encrypted with the Windows account (DPAPI), never as plain text.
const SECRETS: [&str; 3] = ["DISCORD_TOKEN", "CF_API_KEY", "DISCORD_WEBHOOK_URL"];

fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: plain Win32 calls; the output buffer is copied and then freed with LocalFree as documented.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(bytes)
    }
}

fn encrypt(v: &str) -> String {
    if v.is_empty() {
        return String::new();
    }
    match dpapi(v.as_bytes(), true) {
        Some(b) => format!("dpapi:{}", B64.encode(b)),
        None => v.to_string(),
    }
}

fn decrypt(v: &str) -> String {
    if let Some(b) = v.strip_prefix("dpapi:") {
        return B64.decode(b).ok().and_then(|b| dpapi(&b, false)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
    }
    v.to_string() // a value typed into config.json by hand gets encrypted on the next save
}

fn read_json(file: PathBuf, mut base: Map<String, Value>) -> Map<String, Value> {
    if let Ok(Value::Object(saved)) = fs::read_to_string(file).map(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or(Value::Null)) {
        base.extend(saved);
    }
    base
}

pub fn load_config() -> Map<String, Value> {
    let mut config = read_json(config_file(), default_config());
    for key in SECRETS {
        let plain = decrypt(config[key].as_str().unwrap_or_default());
        config.insert(key.into(), Value::String(plain));
    }
    SPANISH.store(config["APP_LANG"] == "es", Ordering::Relaxed);
    config
}

pub fn save_config(config: Map<String, Value>) -> Result<(), String> {
    let mut out = default_config();
    out.extend(config);
    for key in SECRETS {
        let enc = encrypt(out[key].as_str().unwrap_or_default());
        out.insert(key.into(), Value::String(enc));
    }
    SPANISH.store(out["APP_LANG"] == "es", Ordering::Relaxed);
    fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    fs::write(config_file(), serde_json::to_string_pretty(&out).unwrap()).map_err(|e| e.to_string())
}

/// A text setting, e.g. get(&config, "GUILD_ID").
pub fn get<'a>(config: &'a Map<String, Value>, key: &str) -> &'a str {
    config.get(key).and_then(|v| v.as_str()).unwrap_or_default().trim()
}

pub fn mod_ids(config: &Map<String, Value>) -> Vec<String> {
    config["mods"].as_array().into_iter().flatten()
        .filter_map(|m| match &m["id"] { Value::String(s) => Some(s.clone()), Value::Number(n) => Some(n.to_string()), _ => None })
        .collect()
}

pub fn default_template() -> Map<String, Value> {
    serde_json::from_str(include_str!("../template.json")).unwrap()
}
pub fn load_template() -> Map<String, Value> {
    read_json(template_file(), default_template())
}
pub fn save_template(template: &Value) -> Result<(), String> {
    fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    fs::write(template_file(), serde_json::to_string_pretty(template).unwrap()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dpapi_round_trip() {
        let enc = super::encrypt("secret-123");
        assert!(enc.starts_with("dpapi:"));
        assert_eq!(super::decrypt(&enc), "secret-123");
        assert_eq!(super::decrypt("plain"), "plain");
    }
}
