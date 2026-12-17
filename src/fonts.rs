//! The bundled JetBrains Mono Nerd Font and its installer.

use std::{io, path::PathBuf, process::Command};

const FILES: [(&str, &[u8]); 4] = [
    (
        "JetBrainsMonoNerdFontMono-Regular.ttf",
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf"),
    ),
    (
        "JetBrainsMonoNerdFontMono-Bold.ttf",
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Bold.ttf"),
    ),
    (
        "JetBrainsMonoNerdFontMono-Italic.ttf",
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Italic.ttf"),
    ),
    ("OFL.txt", include_bytes!("../assets/fonts/OFL.txt")),
];

pub const FAMILY: &str = "JetBrainsMono Nerd Font Mono";

fn font_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Fonts/tuidesk"));
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Some(data.join("fonts/tuidesk"))
}

/// Write the fonts into the user's font folder and refresh the font cache.
/// Returns false when they were already there.
fn copy_fonts(dir: &std::path::Path) -> io::Result<bool> {
    let fresh = FILES.iter().all(|(name, bytes)| {
        std::fs::metadata(dir.join(name)).is_ok_and(|m| m.len() == bytes.len() as u64)
    });
    if fresh {
        return Ok(false);
    }
    std::fs::create_dir_all(dir)?;
    for (name, bytes) in FILES {
        std::fs::write(dir.join(name), bytes)?;
    }
    let _ = Command::new("fc-cache").arg("-f").arg(dir).output();
    Ok(true)
}

/// `tuidesk --install-font`: install the fonts and a menu entry.
pub fn install() -> io::Result<()> {
    let dir = font_dir().ok_or_else(|| io::Error::other("HOME is not set"))?;
    copy_fonts(&dir)?;
    println!("Installed {FAMILY} to {}", dir.display());
    if let Some(entry) = desktop_entry()? {
        println!("Added \"tuidesk\" to your app menu ({}).", entry.display());
    }
    println!(
        "\nNext, either:\n  - run `tuidesk --window`, which opens tuidesk in its own window with the font set\n    (kitty, WezTerm, Alacritty, Ghostty, foot or xterm), or\n  - set your terminal's font to \"{FAMILY}\" and turn on Nerd Font mode\n    from the launcher (Alt+Space), or start tuidesk with TUIDESK_NERD_FONT=1."
    );
    Ok(())
}

/// A desktop entry that starts `tuidesk --window` (Linux and BSD only).
fn desktop_entry() -> io::Result<Option<PathBuf>> {
    if cfg!(target_os = "macos") {
        return Ok(None);
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Ok(None);
    };
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let dir = data.join("applications");
    std::fs::create_dir_all(&dir)?;
    let exe = std::env::current_exe()?;
    let path = dir.join("tuidesk.desktop");
    std::fs::write(
        &path,
        format!(
            "[Desktop Entry]\nType=Application\nName=tuidesk\nComment=A desktop in your terminal\nExec=\"{}\" --window\nIcon=utilities-terminal\nTerminal=false\nCategories=System;TerminalEmulator;\n",
            exe.display()
        ),
    )?;
    Ok(Some(path))
}

/// The terminals `--window` knows how to start with a given font, best first.
const TERMINALS: [&str; 6] = ["kitty", "wezterm", "alacritty", "ghostty", "foot", "xterm"];

/// Command line that runs `run` (a program and its arguments) in `term` using
/// the bundled font.
pub fn terminal_command(term: &str, run: &[String]) -> Option<Vec<String>> {
    let size = std::env::var("TUIDESK_FONT_SIZE")
        .ok()
        .filter(|s| s.parse::<f32>().is_ok())
        .unwrap_or_else(|| "12".into());
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let with = |mut a: Vec<String>| {
        a.extend(run.iter().cloned());
        a
    };
    Some(match term {
        "kitty" => with(v(&[
            "kitty",
            "--title",
            "tuidesk",
            "-o",
            &format!("font_family={FAMILY}"),
            "-o",
            &format!("font_size={size}"),
        ])),
        "wezterm" => with(v(&[
            "wezterm",
            "--config",
            &format!("font=wezterm.font(\"{FAMILY}\")"),
            "--config",
            &format!("font_size={size}"),
            "start",
            "--",
        ])),
        "alacritty" => with(v(&[
            "alacritty",
            "--title",
            "tuidesk",
            "-o",
            &format!("font.normal.family=\"{FAMILY}\""),
            "-o",
            &format!("font.size={size}"),
            "-e",
        ])),
        "ghostty" => with(v(&[
            "ghostty",
            "--title=tuidesk",
            &format!("--font-family={FAMILY}"),
            &format!("--font-size={size}"),
            "-e",
        ])),
        "foot" => with(v(&[
            "foot",
            "--title",
            "tuidesk",
            "--font",
            &format!("{FAMILY}:size={size}"),
        ])),
        "xterm" => with(v(&[
            "xterm", "-u8", "-T", "tuidesk", "-fa", FAMILY, "-fs", &size, "-e",
        ])),
        _ => return None,
    })
}

fn on_path(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

/// `tuidesk --window [COMMAND...]`: install the font if needed, then open a
/// new terminal window that uses it, with Nerd Font mode on, running tuidesk
/// or COMMAND (for example `ssh -t host tuidesk`).
pub fn open_window(command: &[String]) -> io::Result<()> {
    if let Some(dir) = font_dir()
        && copy_fonts(&dir)?
    {
        println!("Installed {FAMILY} to {}", dir.display());
    }
    let run = if command.is_empty() {
        vec![std::env::current_exe()?.to_string_lossy().into_owned()]
    } else {
        command.to_vec()
    };
    // $TERMINAL first when it is one we know, then the list in order
    let wanted = std::env::var("TERMINAL")
        .ok()
        .and_then(|t| t.rsplit('/').next().map(str::to_owned));
    let pick = wanted
        .iter()
        .map(String::as_str)
        .chain(TERMINALS)
        .find(|t| TERMINALS.contains(t) && on_path(t));
    let Some(term) = pick else {
        eprintln!(
            "tuidesk --window needs one of: {}.\nOr set your terminal's font to \"{FAMILY}\" and run tuidesk with TUIDESK_NERD_FONT=1.",
            TERMINALS.join(", ")
        );
        std::process::exit(1);
    };
    let argv = terminal_command(term, &run).expect("known terminal");
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).env("TUIDESK_NERD_FONT", "1");
    // tuidesk draws in UTF-8; make sure the new terminal reads it that way
    let utf8 = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .is_some_and(|v| v.to_lowercase().replace('-', "").contains("utf8"));
    if !utf8 {
        cmd.env("LC_CTYPE", "C.UTF-8");
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_terminal_gets_the_font() {
        for t in TERMINALS {
            let run = ["ssh", "-t", "box", "tuidesk"].map(String::from);
            let argv = terminal_command(t, &run).unwrap();
            assert_eq!(argv[0], t);
            assert!(argv.iter().any(|a| a.contains(FAMILY)), "{t}");
            assert_eq!(argv[argv.len() - 4..], run, "{t}");
        }
        assert!(terminal_command("konsole", &[]).is_none());
    }
}
