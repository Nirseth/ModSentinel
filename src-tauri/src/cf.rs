// CurseForge API: projects, their files, and the game/project type of each one.

use crate::config::t;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub id: u64,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub release_type: u8,
    #[serde(default)]
    pub file_date: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Links {
    pub website_url: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Logo {
    pub thumbnail_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mod {
    pub id: u64,
    pub name: String,
    pub game_id: u64,
    pub class_id: Option<u64>,
    #[serde(default)]
    pub links: Links,
    pub logo: Option<Logo>,
    #[serde(default)]
    pub latest_files: Vec<FileInfo>,
    #[serde(default)]
    pub download_count: f64,
}

pub async fn get(key: &str, path: &str) -> Result<Value, String> {
    let res = reqwest::Client::new()
        .get(format!("https://api.curseforge.com/v1{path}"))
        .header("x-api-key", key)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| t(&format!("Sin conexión con CurseForge ({e})."), &format!("Can't reach CurseForge ({e}).")))?;
    match res.status().as_u16() {
        403 => return Err(t("La API key de CurseForge no es válida.", "The CurseForge API key is not valid.")),
        404 => return Err(t("No existe un mod con ese ID en CurseForge.", "No CurseForge project exists with that ID.")),
        s if !(200..300).contains(&s) => return Err(t(&format!("CurseForge respondió {s} en {path}"), &format!("CurseForge answered {s} on {path}"))),
        _ => {}
    }
    let body: Value = res.json().await.map_err(|e| e.to_string())?;
    Ok(body["data"].clone())
}

pub async fn get_mod(key: &str, id: &str) -> Result<Mod, String> {
    serde_json::from_value(get(key, &format!("/mods/{id}")).await?).map_err(|e| e.to_string())
}

#[derive(Clone)]
struct Game {
    name: String,
    icon: String,
    classes: HashMap<u64, String>,
}
// The API is asked once per game and the answer is kept in memory.
static GAMES: Mutex<Option<HashMap<u64, Game>>> = Mutex::new(None);

async fn load_game(key: &str, game_id: u64) -> Result<Game, String> {
    if let Some(g) = GAMES.lock().unwrap().as_ref().and_then(|m| m.get(&game_id).cloned()) {
        return Ok(g);
    }
    let game = get(key, &format!("/games/{game_id}")).await?;
    let classes = get(key, &format!("/categories?gameId={game_id}&classesOnly=true")).await?;
    let g = Game {
        name: game["name"].as_str().unwrap_or_default().to_string(),
        icon: game["assets"]["iconUrl"].as_str().unwrap_or_default().to_string(),
        // CurseForge names them in plural ("Resource Packs"); the message uses singular.
        classes: classes.as_array().into_iter().flatten()
            .filter_map(|c| Some((c["id"].as_u64()?, singular(c["name"].as_str()?))))
            .collect(),
    };
    GAMES.lock().unwrap().get_or_insert_with(HashMap::new).insert(game_id, g.clone());
    Ok(g)
}

fn singular(name: &str) -> String {
    match name.strip_suffix('s') {
        Some(rest) if !rest.ends_with('s') => rest.to_string(),
        _ => name.to_string(),
    }
}

/// (game, gameIcon, projectType), e.g. ("Minecraft", "https://…", "Mod"). If the API fails, generic values.
pub async fn project_info(key: &str, m: &Mod) -> (String, String, String) {
    match load_game(key, m.game_id).await {
        Ok(g) => {
            let kind = m.class_id.and_then(|c| g.classes.get(&c).cloned()).unwrap_or_else(|| "Project".into());
            (g.name, g.icon, kind)
        }
        Err(_) => (String::new(), String::new(), "Project".into()),
    }
}
