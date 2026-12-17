//! The bundled JetBrains Mono Nerd Font and its installer.

use std::{io, path::PathBuf, process::Command};

const FILES: [(&str, &[u8]); 4] = [
    ("JetBrainsMonoNerdFontMono-Regular.ttf", include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")),
    ("JetBrainsMonoNerdFontMono-Bold.ttf", include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Bold.ttf")),
    ("JetBrainsMonoNerdFontMono-Italic.ttf", include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Italic.ttf")),
    ("OFL.txt", include_bytes!("../assets/fonts/OFL.txt")),
];

pub const FAMILY: &str = "JetBrainsMono Nerd Font Mono";

fn font_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Fonts/tuidesk"));
    }
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    Some(data.join("fonts/tuidesk"))
}

/// Copy the fonts into the user's font folder and refresh the font cache.
pub fn install() -> io::Result<()> {
    let dir = font_dir().ok_or_else(|| io::Error::other("HOME is not set"))?;
    std::fs::create_dir_all(&dir)?;
    for (name, bytes) in FILES {
        std::fs::write(dir.join(name), bytes)?;
    }
    println!("Installed {FAMILY} to {}", dir.display());
    if Command::new("fc-cache").arg("-f").arg(&dir).status().is_ok_and(|s| s.success()) {
        println!("Font cache refreshed.");
    }
    println!(
        "\nNext:\n  1. Set your terminal's font to \"{FAMILY}\".\n  2. In tuidesk, press Alt+Space and pick \"Round button ends\"\n     (or start it with TUIDESK_NERD_FONT=1)."
    );
    Ok(())
}
