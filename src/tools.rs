//! Bundled micro (editor) and fzf (fuzzy finder). `build.rs` embeds their
//! release archives; the first run unpacks them into tuidesk's data folder.
//! Apps started from tuidesk get that folder on their PATH, an editor, and
//! micro and fzf colours that follow the Catppuccin flavour.

use std::{
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::theme::{Rgb, lerp, th};

#[cfg(bundled_tools)]
const ARCHIVES: &[(&str, &[u8])] = &[
    ("micro", include_bytes!(env!("TUIDESK_MICRO_ARCHIVE"))),
    ("fzf", include_bytes!(env!("TUIDESK_FZF_ARCHIVE"))),
];
#[cfg(not(bundled_tools))]
const ARCHIVES: &[(&str, &[u8])] = &[];

pub const VERSIONS: &str = "micro 2.0.15, fzf 0.76.0";

/// `~/.local/share/tuidesk` (macOS: `~/Library/Application Support/tuidesk`).
pub fn data_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Application Support/tuidesk"));
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Some(data.join("tuidesk"))
}

fn bin_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("bin"))
}

/// Unpack the bundled tools if this version is not there yet.
fn unpack(dir: &Path) -> io::Result<()> {
    use std::io::Read;
    let stamp = dir.join(".bundle");
    let want = format!(
        "{VERSIONS} {}",
        ARCHIVES
            .iter()
            .map(|(_, a)| a.len().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let present = ARCHIVES.iter().all(|(name, _)| dir.join(name).is_file());
    if present && std::fs::read_to_string(&stamp).is_ok_and(|s| s == want) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    for (name, archive) in ARCHIVES {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(*archive));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let path = entry.path()?.into_owned();
            if path.file_name().is_some_and(|f| f == *name) && entry.header().entry_type().is_file()
            {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                // write next to it and rename, so a running copy is never half-written
                let tmp = dir.join(format!(".{name}.new"));
                std::fs::write(&tmp, &bytes)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
                }
                std::fs::rename(&tmp, dir.join(name))?;
            }
        }
    }
    std::fs::write(stamp, want)
}

/// Unpack the tools (once per version) and write the micro colour scheme.
/// Errors only cost the bundled tools, so they are returned, not fatal.
pub fn setup() -> io::Result<()> {
    if !ARCHIVES.is_empty()
        && let Some(dir) = bin_dir()
    {
        unpack(&dir)?;
    }
    write_micro_theme()
}

/// Where a program is: the bundled copy first, then PATH.
pub fn find(name: &str) -> Option<PathBuf> {
    let bundled = bin_dir()
        .map(|d| d.join(name))
        .filter(|p| ARCHIVES.iter().any(|(n, _)| *n == name) && p.is_file());
    bundled.or_else(|| {
        std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(name))
                .find(|p| p.is_file())
        })
    })
}

fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// micro reads our config folder only when the user has none of their own.
fn micro_config() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        if std::env::var_os("MICRO_CONFIG_HOME").is_some() {
            return None;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        let xdg = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        if xdg.join("micro").exists() {
            return None;
        }
        data_dir().map(|d| d.join("micro"))
    })
    .clone()
}

/// A micro colour scheme from the active flavour. The background is left to
/// the terminal, so micro sits on tuidesk's glass.
pub fn write_micro_theme() -> io::Result<()> {
    let Some(dir) = micro_config() else {
        return Ok(());
    };
    let t = th();
    let h = hex;
    let scheme = [
        ("default", h(t.text)),
        ("comment", format!("italic {}", h(t.overlay2))),
        ("identifier", h(t.blue)),
        ("identifier.class", h(t.yellow)),
        ("identifier.var", h(t.text)),
        ("constant", h(t.peach)),
        ("constant.number", h(t.peach)),
        ("constant.bool", h(t.peach)),
        ("constant.string", h(t.green)),
        ("constant.string.char", h(t.green)),
        ("constant.specialChar", h(t.pink)),
        ("statement", h(t.mauve)),
        ("symbol", h(t.sky)),
        ("symbol.operator", h(t.sky)),
        ("symbol.brackets", h(t.overlay2)),
        ("symbol.tag", h(t.blue)),
        ("preproc", h(t.pink)),
        ("type", h(t.yellow)),
        ("type.keyword", h(t.mauve)),
        ("special", h(t.pink)),
        ("underlined", format!("underline {}", h(t.rosewater))),
        ("error", format!("bold {}", h(t.red))),
        ("todo", format!("bold {}", h(t.yellow))),
        ("hlsearch", format!("{},{}", h(t.base), h(t.yellow))),
        ("statusline", format!("{},{}", h(t.text), h(t.surface0))),
        (
            "statusline.inactive",
            format!("{},{}", h(t.overlay1), h(t.mantle)),
        ),
        ("tabbar", format!("{},{}", h(t.subtext0), h(t.mantle))),
        ("tabbar.active", format!("{},{}", h(t.base), h(t.mauve))),
        ("indent-char", h(t.surface1)),
        ("line-number", h(t.surface2)),
        ("current-line-number", h(t.lavender)),
        ("cursor-line", h(lerp(t.base, t.surface0, 0.6))), // a single colour is the background here
        ("color-column", h(t.surface0)),
        (
            "selection",
            format!("{},{}", h(t.text), h(lerp(t.surface0, t.mauve, 0.28))),
        ),
        ("diff-added", h(t.green)),
        ("diff-modified", h(t.yellow)),
        ("diff-deleted", h(t.red)),
        ("gutter-error", h(t.red)),
        ("gutter-warning", h(t.yellow)),
        ("scrollbar", h(t.surface2)),
        ("divider", h(t.surface1)),
        ("match-brace", format!("{},{}", h(t.base), h(t.mauve))),
        ("tab-error", h(t.red)),
        ("trailingws", h(t.red)),
        ("message", h(t.text)),
        ("error-message", format!("bold {}", h(t.red))),
    ];
    let body: String = scheme
        .iter()
        .map(|(k, v)| format!("color-link {k} \"{v}\"\n"))
        .collect();
    std::fs::create_dir_all(dir.join("colorschemes"))?;
    std::fs::write(dir.join("colorschemes/tuidesk.micro"), body)?;
    let settings = dir.join("settings.json");
    if !settings.exists() {
        std::fs::write(
            settings,
            "{\n    \"colorscheme\": \"tuidesk\",\n    \"diffgutter\": true,\n    \"scrollbar\": true,\n    \"mkparents\": true\n}\n",
        )?;
    }
    Ok(())
}

/// fzf colours from the active flavour, background left to the terminal.
fn fzf_opts() -> String {
    let t = th();
    let h = hex;
    format!(
        "--layout=reverse --info=inline-right --prompt='❯ ' --pointer='▌' --marker='+' \
         --color=bg:-1,bg+:{},fg:{},fg+:{},hl:{},hl+:{},info:{},prompt:{},pointer:{},marker:{},spinner:{},header:{},border:{},label:{},query:{},gutter:-1",
        h(t.surface0),
        h(t.subtext1),
        h(t.text),
        h(t.mauve),
        h(t.mauve),
        h(t.overlay1),
        h(t.mauve),
        h(t.rosewater),
        h(t.lavender),
        h(t.rosewater),
        h(t.red),
        h(t.surface2),
        h(t.text),
        h(t.text),
    )
}

/// Environment for apps started from tuidesk. User settings win: EDITOR,
/// FZF_DEFAULT_OPTS and micro's config are only filled in when unset.
pub fn env() -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(dir) = bin_dir().filter(|d| d.is_dir() && !ARCHIVES.is_empty()) {
        let path = std::env::var("PATH").unwrap_or_default();
        out.push(("PATH".into(), format!("{}:{path}", dir.display())));
    }
    if let Ok(exe) = std::env::current_exe() {
        out.push(("TUIDESK_EXE".into(), exe.display().to_string()));
    }
    let unset = |k: &str| std::env::var_os(k).is_none_or(|v| v.is_empty());
    if find("micro").is_some() {
        for k in ["EDITOR", "VISUAL"] {
            if unset(k) {
                out.push((k.into(), "micro".into()));
            }
        }
        out.push(("MICRO_TRUECOLOR".into(), "1".into()));
        if let Some(dir) = micro_config() {
            out.push(("MICRO_CONFIG_HOME".into(), dir.display().to_string()));
        }
    }
    if unset("FZF_DEFAULT_OPTS") {
        out.push(("FZF_DEFAULT_OPTS".into(), fzf_opts()));
    }
    out
}

/// Shell command for the "Find file" app: fzf with coloured previews, then
/// the pick opens in the editor.
pub fn find_file_command() -> Vec<String> {
    let script = r#"f=$(fzf --scheme=path --preview '"$TUIDESK_EXE" view --print --lines 400 {}' --preview-window='right,55%,border-left') && exec ${EDITOR:-micro} "$f""#;
    vec!["sh".into(), "-c".into(), script.into()]
}
