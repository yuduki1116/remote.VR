use crate::state::exe_dir;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub note: String,
}

fn defaults() -> Vec<AppEntry> {
    let e = |name: &str, target: &str, note: &str| AppEntry {
        name: name.into(),
        target: target.into(),
        args: vec![],
        note: note.into(),
    };
    vec![
        e("SteamVR", "steam://rungameid/250820", "SteamVRを起動します"),
        e("Minecraft (Vivecraft)", "", "apps.json の target にVivecraftランチャーのパスを入れてください"),
        e("エクスプローラー", "explorer.exe", ""),
        e("メモ帳", "notepad.exe", ""),
    ]
}

pub fn load() -> Vec<AppEntry> {
    let path = exe_dir().join("apps.json");
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<AppEntry>>(&s) {
            return v;
        }
        eprintln!("[apps] apps.json を読めませんでした。初期値を使います。");
    } else if let Ok(s) = serde_json::to_string_pretty(&defaults()) {
        let _ = std::fs::write(&path, s);
    }
    defaults()
}

pub fn launch(app: &AppEntry) -> Result<(), String> {
    if app.target.trim().is_empty() {
        return Err("起動パスが未設定です。apps.json を編集してください。".into());
    }
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", &app.target]).args(&app.args);
        c.creation_flags(0x0800_0000);
        c.spawn()
    };
    #[cfg(not(windows))]
    let r = Command::new("xdg-open").arg(&app.target).spawn();
    r.map(|_| ()).map_err(|e| format!("起動できませんでした: {e}"))
}
