// Checks the listed CurseForge projects (any game) every X minutes. New versions go to a queue and are
// posted to Discord (via webhook) one mod per message, with a gap of Y minutes between messages.

use crate::cf::{self, FileInfo, Mod};
use crate::config::{self, t};
use crate::Log;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Settings {
    pub key: String,
    pub webhook: String,
    pub mods: Vec<String>,
    pub check_minutes: u64,
    pub gap_minutes: u64,
    pub template: Map<String, Value>,
}

impl Settings {
    pub fn from_config(c: &Map<String, Value>) -> Self {
        Settings {
            key: config::get(c, "CF_API_KEY").into(),
            webhook: config::get(c, "DISCORD_WEBHOOK_URL").into(),
            mods: config::mod_ids(c),
            check_minutes: config::get(c, "CHECK_INTERVAL_MINUTES").parse::<u64>().unwrap_or(10).max(1),
            // Minimum 1 minute between alerts.
            gap_minutes: config::get(c, "SEND_GAP_MINUTES").parse::<u64>().unwrap_or(5).max(1),
            template: config::load_template(),
        }
    }
    fn tpl(&self, key: &str) -> String {
        self.template.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string()
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Queued {
    #[serde(rename = "modId")]
    mod_id: String,
    files: Vec<FileInfo>,
}

// state.json: the ID of the last file seen for each mod, "posted" (IDs already announced, test posts included,
// so the same version is never posted twice), "queue" (updates waiting their turn) and "lastSent" (ms).
#[derive(Serialize, Deserialize, Default)]
struct State {
    #[serde(default)]
    posted: Vec<u64>,
    #[serde(default)]
    queue: Vec<Queued>,
    #[serde(default, rename = "lastSent")]
    last_sent: u64,
    #[serde(flatten)]
    seen: HashMap<String, Value>,
}
const POSTED_MAX: usize = 1000; // past this only the oldest are dropped, never the whole list

// The test and the running notifier share state.json: only one of them uses it at a time.
static STATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn load_state() -> State {
    std::fs::read_to_string(config::state_file()).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
}
fn save_state(state: &mut State) {
    let extra = state.posted.len().saturating_sub(POSTED_MAX);
    state.posted.drain(..extra);
    let _ = std::fs::write(config::state_file(), serde_json::to_string_pretty(state).unwrap());
}
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

const LOADERS: [&str; 7] = ["forge", "neoforge", "fabric", "quilt", "liteloader", "rift", "cauldron"];

/// CurseForge mixes game versions, loaders and Client/Server (Minecraft) in "gameVersions": split them.
/// Anything that doesn't exist (other games) stays empty.
fn split_game_versions(files: &[FileInfo]) -> (String, String, String) {
    let mut all: Vec<&String> = Vec::new();
    for v in files.iter().flat_map(|f| &f.game_versions) {
        if !all.contains(&v) {
            all.push(v);
        }
    }
    let is_env = |v: &str| v.eq_ignore_ascii_case("client") || v.eq_ignore_ascii_case("server");
    let is_loader = |v: &str| LOADERS.contains(&v.to_lowercase().as_str());
    let versions: Vec<&str> = all.iter().map(|s| s.as_str()).filter(|v| !is_env(v) && !is_loader(v)).collect();
    let loaders: Vec<&str> = all.iter().map(|s| s.as_str()).filter(|v| is_loader(v)).collect();
    let client = all.iter().any(|v| v.eq_ignore_ascii_case("client"));
    let server = all.iter().any(|v| v.eq_ignore_ascii_case("server"));
    let env = match (client, server) {
        (true, true) => "Client & Server",
        (true, false) => "Client only",
        (false, true) => "Server only",
        _ => "",
    };
    (versions.join(", "), loaders.join(", "), env.into())
}

/// CurseForge changelogs come as HTML; convert them to Discord-formatted text.
fn html_to_discord(html: &str) -> String {
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"(?i)<br\s*/?>", "\n"),
            (r"(?i)</(p|div|h[1-6]|ul|ol)>", "\n"),
            (r"(?i)<li[^>]*>", "• "),
            (r"(?i)</li>", "\n"),
            (r"(?is)<strong>(.*?)</strong>", "**$1**"),
            (r"(?is)<b>(.*?)</b>", "**$1**"),
            (r"(?is)<em>(.*?)</em>", "*$1*"),
            (r"(?is)<i>(.*?)</i>", "*$1*"),
            (r#"(?is)<a [^>]*href="([^"]+)"[^>]*>(.*?)</a>"#, "[$2]($1)"),
            (r"<[^>]+>", ""),
        ]
        .into_iter()
        .map(|(re, to)| (Regex::new(re).unwrap(), to))
        .collect()
    });
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+\n").unwrap());
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    let mut s = html.to_string();
    for (re, to) in RULES.iter() {
        s = re.replace_all(&s, *to).into_owned();
    }
    s = s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">")
        .replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    s = SPACES.replace_all(&s, "\n").into_owned();
    BLANKS.replace_all(&s, "\n\n").trim().to_string()
}

static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(\w+)\}").unwrap());

fn fill(text: &str, vars: &HashMap<&str, String>) -> String {
    VAR.replace_all(text, |c: &regex::Captures| vars.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string())).into_owned()
}

/// Drops lines whose variable is empty (e.g. "Loader:" for a game without loaders).
fn fill_lines(text: &str, vars: &HashMap<&str, String>) -> String {
    text.split('\n')
        .filter(|line| {
            !VAR.is_match(line)
                || VAR.captures_iter(line).any(|c| vars.get(&c[1]).is_none_or(|v| !v.is_empty()))
                || line.contains("{changelog}")
        })
        .map(|line| fill(line, vars))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Posts one message (one embed) about a mod's new files.
async fn announce(s: &Settings, m: &Mod, files: &[FileInfo], log: &Log) -> Result<(), String> {
    let newest = files.last().ok_or("no files")?;
    let raw = cf::get(&s.key, &format!("/mods/{}/files/{}/changelog", m.id, newest.id)).await?;
    let mut changelog = html_to_discord(raw.as_str().unwrap_or_default());
    if changelog.is_empty() {
        changelog = "No changelog.".into();
    }
    let (game_versions, loaders, environment) = split_game_versions(files);
    let (game, game_icon, project_type) = cf::project_info(&s.key, m).await;
    let release = match newest.release_type { 1 => "Release", 2 => "Beta", 3 => "Alpha", _ => "" };
    let url = m.links.website_url.clone().unwrap_or_default();
    let mut vars: HashMap<&str, String> = HashMap::from([
        ("mod", m.name.clone()), ("version", newest.display_name.clone()),
        ("gameVersions", game_versions), ("loaders", loaders), ("environment", environment),
        ("game", game), ("gameIcon", game_icon), ("projectType", project_type),
        ("type", release.into()), ("url", url.clone()), ("changelog", String::new()),
    ]);

    // A description allows 4096 characters: trim the changelog if needed.
    let description = s.tpl("description");
    let room = 4000usize.saturating_sub(fill_lines(&description, &vars).chars().count()).max(50);
    if changelog.chars().count() > room {
        changelog = changelog.chars().take(room - 1).collect::<String>() + "…";
    }
    vars.insert("changelog", changelog);

    let color = u32::from_str_radix(s.tpl("color").trim_start_matches('#'), 16).unwrap_or(0xf16436);
    let opt = |v: String| if v.is_empty() { Value::Null } else { Value::String(v) };
    let body = json!({
        "username": opt(s.tpl("username")),
        "avatar_url": opt(s.tpl("avatar_url")),
        "content": opt(fill(&s.tpl("content"), &vars)),
        "embeds": [{
            "title": fill(&s.tpl("title"), &vars).chars().take(256).collect::<String>(),
            "url": url,
            "description": fill_lines(&description, &vars),
            "color": color,
            "thumbnail": m.logo.as_ref().and_then(|l| l.thumbnail_url.clone()).map(|u| json!({ "url": u })),
            "footer": opt(s.tpl("footer")).as_str().map(|f| json!({ "text": f })),
            "timestamp": opt(newest.file_date.clone()),
        }],
    });

    let res = reqwest::Client::new()
        .post(format!("{}?wait=true", s.webhook))
        .json(&body)
        .send()
        .await
        .map_err(|e| t(&format!("Sin conexión con Discord ({e})."), &format!("Can't reach Discord ({e}).")))?;
    let status = res.status().as_u16();
    if status == 401 || status == 404 {
        return Err(t("La URL del webhook de Discord no es válida o el webhook fue borrado.", "The Discord webhook URL is not valid or the webhook was deleted."));
    }
    if !(200..300).contains(&status) {
        let text = res.text().await.unwrap_or_default();
        return Err(t(&format!("Discord respondió {status}: {text}"), &format!("Discord answered {status}: {text}")));
    }
    log(t("📢 Anunciado: ", "📢 Posted: ") + &format!("{} — {}", m.name, newest.display_name));
    Ok(())
}

/// Puts a mod's new files in the queue. Several files of one mod (e.g. Forge + Fabric) make a single announcement.
async fn check_mod(s: &Settings, state: &mut State, id: &str, log: &Log) -> Result<(), String> {
    let m = cf::get_mod(&s.key, id).await?;
    let mut files = m.latest_files.clone();
    files.sort_by_key(|f| f.id);
    let Some(latest) = files.last() else { return Ok(()) };
    let latest_id = latest.id;

    match state.seen.get(id).and_then(|v| v.as_u64()) {
        None => {
            // First time we see this mod: just remember it, don't announce old versions.
            log(t(&format!("👀 Vigilando {} (última versión: {})", m.name, latest.display_name), &format!("👀 Watching {} (latest: {})", m.name, latest.display_name)));
            state.seen.insert(id.into(), json!(latest_id));
        }
        Some(last_seen) => {
            // The same version is never queued twice.
            let queued: Vec<u64> = state.queue.iter().flat_map(|q| q.files.iter().map(|f| f.id)).collect();
            let fresh: Vec<FileInfo> = files.iter()
                .filter(|f| f.id > last_seen && !state.posted.contains(&f.id) && !queued.contains(&f.id))
                .cloned()
                .collect();
            if !fresh.is_empty() {
                match state.queue.iter_mut().find(|q| q.mod_id == id) {
                    Some(q) => q.files.extend(fresh),
                    None => state.queue.push(Queued { mod_id: id.into(), files: fresh }),
                }
            }
            // Never go back: CurseForge sometimes answers with an older cached list for a while.
            state.seen.insert(id.into(), json!(last_seen.max(latest_id)));
        }
    }
    Ok(())
}

/// Posts the first mod of the queue if the gap has passed since the last post.
async fn send_queue(s: &Settings, state: &mut State, log: &Log) -> Result<(), String> {
    let posted = state.posted.clone();
    state.queue.retain_mut(|q| {
        q.files.retain(|f| !posted.contains(&f.id));
        s.mods.contains(&q.mod_id) && !q.files.is_empty() // mods removed from the list are not announced
    });
    let gap_ms = s.gap_minutes * 60_000;
    let Some(next) = state.queue.first().cloned() else { return Ok(()) };
    if now_ms().saturating_sub(state.last_sent) < gap_ms {
        return Ok(());
    }
    let m = cf::get_mod(&s.key, &next.mod_id).await?;
    announce(s, &m, &next.files, log).await?;
    state.posted.extend(next.files.iter().map(|f| f.id));
    state.last_sent = now_ms();
    state.queue.remove(0);
    if !state.queue.is_empty() {
        log(t(&format!("⏳ {} en cola, uno cada {} min.", state.queue.len(), s.gap_minutes), &format!("⏳ {} queued, one every {} min.", state.queue.len(), s.gap_minutes)));
    }
    Ok(())
}

/// Runs until stopped (the task is aborted).
pub async fn run(s: Settings, log: Log) {
    log(t(&format!("⏱️ Revisando cada {} min, un aviso cada {} min.", s.check_minutes, s.gap_minutes), &format!("⏱️ Checking every {} min, one alert every {} min.", s.check_minutes, s.gap_minutes)));
    let mut next_check = tokio::time::Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(20));
    loop {
        tick.tick().await;
        let _lock = STATE_LOCK.lock().await;
        let mut state = load_state();
        if tokio::time::Instant::now() >= next_check {
            next_check = tokio::time::Instant::now() + Duration::from_secs(s.check_minutes * 60);
            for id in &s.mods {
                if let Err(e) = check_mod(&s, &mut state, id, &log).await {
                    log(format!("❌ Mod {id}: {e}"));
                }
            }
            // One line per check, so it is clear the alerts are working even when nothing is new.
            let (n, q) = (s.mods.len(), state.queue.len());
            log(t(&format!("🔎 {n} mods revisados, {q} en cola."), &format!("🔎 {n} mods checked, {q} queued.")));
        }
        if let Err(e) = send_queue(&s, &mut state, &log).await {
            log(format!("❌ {e}"));
        }
        save_state(&mut state);
    }
}

/// Posts the latest version of each mod right away (the "Test" button).
pub async fn test(s: Settings, log: Log) -> bool {
    let _lock = STATE_LOCK.lock().await;
    let mut state = load_state();
    let mut ok = true;
    for id in &s.mods {
        let result = async {
            let m = cf::get_mod(&s.key, id).await?;
            let Some(latest) = m.latest_files.iter().max_by_key(|f| f.id).cloned() else { return Ok(()) };
            announce(&s, &m, std::slice::from_ref(&latest), &log).await?;
            state.posted.push(latest.id);
            Ok::<(), String>(())
        }
        .await;
        if let Err(e) = result {
            log(format!("❌ Mod {id}: {e}"));
            ok = false;
        }
    }
    save_state(&mut state);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_and_template() {
        assert_eq!(html_to_discord("<p><strong>Fix</strong> &amp; <a href=\"https://x\">link</a></p><ul><li>a</li></ul>"), "**Fix** & [link](https://x)\n• a");
        let vars = HashMap::from([("mod", "M".to_string()), ("loaders", String::new())]);
        assert_eq!(fill_lines("Mod: {mod}\nLoader: {loaders}\n{unknown}", &vars), "Mod: M\n{unknown}");
        let f = |v: &[&str]| FileInfo { id: 1, display_name: String::new(), game_versions: v.iter().map(|s| s.to_string()).collect(), release_type: 1, file_date: String::new() };
        assert_eq!(split_game_versions(&[f(&["1.20.1", "Forge", "Client"]), f(&["1.20.1", "Fabric", "Server"])]),
            ("1.20.1".into(), "Forge, Fabric".into(), "Client & Server".into()));
    }

    #[test]
    fn state_format() {
        let s: State = serde_json::from_str(r#"{"123": 5, "posted": [5], "queue": [{"modId": "9", "files": [{"id": 7, "displayName": "v", "gameVersions": [], "releaseType": 1, "fileDate": ""}]}]}"#).unwrap();
        assert_eq!(s.seen["123"], 5);
        assert_eq!(s.queue[0].files[0].id, 7);
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(back["123"], 5);
        assert_eq!(back["queue"][0]["modId"], "9");
    }
}
