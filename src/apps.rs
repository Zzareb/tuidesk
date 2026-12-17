//! Which programs show up on the desktop and in the launcher.

use std::path::PathBuf;

#[derive(Clone)]
pub struct AppEntry {
    pub name: String,
    pub glyph: String,    // works in any font
    pub nerd: String,     // Nerd Font icon, used in Nerd Font mode (may be empty)
    pub cmd: Vec<String>, // empty = user's shell
}

impl AppEntry {
    pub fn terminal() -> Self {
        AppEntry {
            name: "Terminal".into(),
            glyph: ">_".into(),
            nerd: "\u{f120}".into(),
            cmd: vec![],
        }
    }

    /// fzf over your files, with coloured previews; Enter edits the pick.
    pub fn find_file() -> Self {
        AppEntry {
            name: "Find file".into(),
            glyph: "»".into(),
            nerd: "\u{f002}".into(),
            cmd: crate::tools::find_file_command(),
        }
    }

    pub fn icon(&self) -> &str {
        crate::theme::icon(&self.glyph, &self.nerd)
    }
}

fn in_path(prog: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
        .unwrap_or(false)
}

pub fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("tuidesk"))
}

/// `Name | glyph | command args`, one per line, `#` for comments.
pub fn load_apps() -> Vec<AppEntry> {
    if let Some(text) = config_dir().and_then(|p| std::fs::read_to_string(p.join("apps.conf")).ok())
    {
        let apps: Vec<AppEntry> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| {
                let mut parts = l.splitn(3, '|').map(str::trim);
                let name = parts.next()?.to_string();
                let glyph = parts.next().unwrap_or("▣").to_string();
                let cmd = parts
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(String::from)
                    .collect();
                Some(AppEntry {
                    name,
                    nerd: glyph.clone(),
                    glyph,
                    cmd,
                })
            })
            .collect();
        if !apps.is_empty() {
            let mut apps = apps;
            if crate::tools::find("fzf").is_some() && !apps.iter().any(|a| a.name == "Find file") {
                apps.push(AppEntry::find_file());
            }
            return apps;
        }
    }

    // name, plain glyph, Nerd Font icon, command
    let candidates: &[(&str, &str, &str, &str)] = &[
        ("Terminal", ">_", "\u{f120}", ""),
        ("Monitor", "≈", "\u{f080}", "btop"),
        ("Monitor", "≈", "\u{f080}", "htop"),
        ("Monitor", "≈", "\u{f080}", "top"),
        ("Files", "◫", "\u{f07b}", "yazi"),
        ("Files", "◫", "\u{f07b}", "mc"),
        ("Files", "◫", "\u{f07b}", "ranger"),
        ("Editor", "≡", "\u{f044}", "micro"),
        ("Editor", "≡", "\u{f044}", "nvim"),
        ("Editor", "≡", "\u{f044}", "vim"),
        ("Editor", "≡", "\u{f044}", "nano"),
        ("Python", "λ", "\u{e73c}", "python3"),
        ("Calculator", "±", "\u{f1ec}", "bc -q"),
    ];
    let mut apps: Vec<AppEntry> = Vec::new();
    for (name, glyph, nerd, cmd) in candidates {
        let prog = cmd.split_whitespace().next();
        // micro and fzf may be bundled rather than on PATH
        let found = |p: &str| in_path(p) || crate::tools::find(p).is_some();
        if apps.iter().any(|a| a.name == *name) || prog.is_some_and(|p| !found(p)) {
            continue;
        }
        apps.push(AppEntry {
            name: name.to_string(),
            glyph: glyph.to_string(),
            nerd: nerd.to_string(),
            cmd: cmd.split_whitespace().map(String::from).collect(),
        });
    }
    if crate::tools::find("fzf").is_some() {
        let at = apps
            .iter()
            .position(|a| a.name == "Editor")
            .map_or(apps.len(), |i| i + 1);
        apps.insert(at, AppEntry::find_file());
    }
    apps
}

/// A starting apps.conf listing the current apps.
pub fn template(apps: &[AppEntry]) -> String {
    let mut out = String::from(
        "# tuidesk apps, one per line:  Name | icon | command\n\
         # An empty command opens your shell. \"Find file\" is added when fzf is available.\n\
         # Delete this file to go back to the defaults.\n\n",
    );
    for a in apps.iter().filter(|a| a.name != "Find file") {
        out.push_str(&format!("{} | {} | {}\n", a.name, a.glyph, a.cmd.join(" ")));
    }
    out
}
