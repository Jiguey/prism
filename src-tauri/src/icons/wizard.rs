//! Icon replacement wizard: a separate window opened from the Apps page.
//!
//! The icon comes from a file on disk or is designed by Claude. Designing
//! uses a *theme profile* — a written description of what the icons in the
//! theme in use have in common and how to make another one like them — which
//! Claude produces by reading the theme's icons the first time it is needed
//! and which is then kept (and editable) per theme.

use super::overrides::{override_application_icon, prism_theme_dir};
use super::studio::{ask_claude, base_theme_dir, list_theme_icons};
use super::themes::current_base_theme;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "icon-wizard";
/// How many of the theme's app icons Claude is asked to study.
const SAMPLE: usize = 48;

#[derive(Debug, Clone, Serialize)]
pub struct ThemeProfile {
    pub theme: String,
    pub text: String,
    pub exists: bool,
    pub icon_count: usize,
}

fn theme_name() -> Result<String, String> {
    current_base_theme(&prism_theme_dir().ok_or("no Prism theme folder")?).ok_or_else(|| "could not tell which icon theme is in use".into())
}

fn profile_path(theme: &str) -> Result<PathBuf, String> {
    if theme.is_empty() || theme.contains('/') || theme.starts_with('.') {
        return Err("invalid theme name".into());
    }
    Ok(dirs::config_dir().ok_or("no config dir")?.join("prism").join("theme-profiles").join(format!("{theme}.md")))
}

fn app_icons() -> Vec<String> {
    list_theme_icons().into_iter().filter(|i| i.kind == "apps").map(|i| i.path).collect()
}

/// Evenly spread picks, so the sample covers the whole theme rather than one letter.
fn sample(paths: &[String], n: usize) -> Vec<String> {
    if paths.len() <= n {
        return paths.to_vec();
    }
    (0..n).map(|i| paths[i * paths.len() / n].clone()).collect()
}

pub fn get_profile() -> Result<ThemeProfile, String> {
    let theme = theme_name()?;
    let path = profile_path(&theme)?;
    let text = fs::read_to_string(&path).unwrap_or_default();
    Ok(ThemeProfile { theme, exists: !text.trim().is_empty(), text, icon_count: app_icons().len() })
}

pub fn save_profile(text: &str) -> Result<(), String> {
    let path = profile_path(&theme_name()?)?;
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

fn profile_prompt(theme: &str, dir: Option<&Path>, files: &[String], total: usize) -> String {
    let mut p = format!(
        "You are building a style guide for the icon theme \"{theme}\" so that new application icons can be drawn to match it.\n\n\\
         The theme has {total} application icons. Read each of these {} (SVG files are text, PNG files are images; read every one):\n",
        files.len()
    );
    for f in files {
        p.push_str(&format!("- {f}\n"));
    }
    if let Some(d) = dir {
        p.push_str(&format!("\nThe theme folder is {}.\n", d.display()));
    }
    p.push_str(
        "\nWrite the guide in Markdown with exactly these sections:\n\\
         ## What the icons have in common\n\\
         A profile of the similarities across all of them: canvas and grid, background plate or no plate and its shape and corner radius, \\
         silhouette and how much of the canvas the glyph fills, colour palette (give real hex values and how colours are chosen), \\
         gradients, outlines and stroke widths, shadows, highlights and depth, level of detail, how text or letters are handled, \\
         and anything that varies between icons.\n\\
         ## How to make a new app icon in this style\n\\
         A deep, concrete description someone could follow step by step to draw a new app icon that sits naturally beside these: \\
         what to draw first, proportions, which colours and gradients, how to build the glyph, how to finish it.\n\\
         ## Do and don't\n\\
         Short bullet lists.\n\\
         ## SVG notes\n\\
         How the SVGs are built (viewBox, structure, use of defs and gradients, anything that keeps them small and crisp at 16 to 64 px).\n\n\\
         Be specific and measurable; avoid vague words. Reply with the Markdown only.",
    );
    p
}

pub async fn generate_profile() -> Result<ThemeProfile, String> {
    let theme = theme_name()?;
    let all = app_icons();
    if all.is_empty() {
        return Err("this theme has no application icons to learn from".into());
    }
    let prompt = profile_prompt(&theme, base_theme_dir().as_deref(), &sample(&all, SAMPLE), all.len());
    let text = ask_claude(&prompt, 900).await?;
    let text = text.trim().to_string();
    if !text.contains("##") {
        return Err("claude didn't return a style guide".into());
    }
    save_profile(&text)?;
    get_profile()
}

fn safe_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' }).collect();
    let s = s.trim_matches(|c| c == '.' || c == '-').to_string();
    if s.is_empty() { "icon".into() } else { s }
}

/// The wizard's finished icon: either the SVG Claude made or a file the user chose.
pub enum Source<'a> {
    Svg(&'a str),
    File(&'a Path),
}

fn bytes_of(src: &Source) -> Result<(Vec<u8>, &'static str), String> {
    match src {
        Source::Svg(s) => {
            if !s.contains("<svg") {
                return Err("that isn't an SVG".into());
            }
            Ok((s.as_bytes().to_vec(), "svg"))
        }
        Source::File(p) => {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            let ext = match ext.as_str() {
                "svg" => "svg",
                "png" => "png",
                _ => return Err("icons must be SVG or PNG".into()),
            };
            Ok((fs::read(p).map_err(|e| e.to_string())?, ext))
        }
    }
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Save to the Desktop (never overwriting) when `dest` is `None`, else to the chosen path.
pub fn save_copy(name: &str, src: &Source, dest: Option<&Path>) -> Result<String, String> {
    let (bytes, ext) = bytes_of(src)?;
    let path = match dest {
        Some(d) => d.to_path_buf(),
        None => {
            let desk = dirs::desktop_dir().or_else(|| dirs::home_dir().map(|h| h.join("Desktop"))).ok_or("no Desktop folder")?;
            fs::create_dir_all(&desk).map_err(|e| e.to_string())?;
            unique(&desk, &safe_stem(name), ext)
        }
    };
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// Replace the icon in use: `mode` "app" changes the theme icon everywhere,
/// "dock" changes only the dock. Returns whether the dock updated live.
pub fn replace(mode: &str, app_id: &str, icon_ref: &str, src: &Source) -> Result<bool, String> {
    let (bytes, ext) = bytes_of(src)?;
    let dir = dirs::data_dir().ok_or("no data dir")?.join("prism").join("wizard");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("{}.{ext}", safe_stem(app_id)));
    fs::write(&file, bytes).map_err(|e| e.to_string())?;
    match mode {
        "dock" => super::dock_override::override_dock_icon(app_id, &file),
        "app" => override_application_icon(app_id, icon_ref, &file).map(|_| true),
        _ => Err(format!("unknown mode '{mode}'")),
    }
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn open(app: &AppHandle, mode: &str, app_id: &str, name: &str, icon_ref: &str, path: &str) -> Result<(), String> {
    if !matches!(mode, "app" | "dock") {
        return Err(format!("unknown mode '{mode}'"));
    }
    let url = format!(
        "/icon-wizard?mode={}&id={}&name={}&ref={}&path={}",
        enc(mode),
        enc(app_id),
        enc(name),
        enc(icon_ref),
        enc(path)
    );
    if let Some(w) = app.get_webview_window(LABEL) {
        w.eval(&format!("window.location.assign({url:?})")).map_err(|e| e.to_string())?;
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .title("Replace icon")
        .inner_size(1080.0, 720.0)
        .min_inner_size(860.0, 560.0)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_spreads_over_the_whole_list() {
        let all: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        let s = sample(&all, 10);
        assert_eq!(s.len(), 10);
        assert_eq!(s[0], "0");
        assert!(s[9].parse::<usize>().unwrap() >= 90);
        assert_eq!(sample(&all[..5], 10).len(), 5);
    }

    #[test]
    fn profile_prompt_lists_every_file_and_asks_for_the_sections() {
        let files = vec!["/a/one.svg".to_string(), "/a/two.png".to_string()];
        let p = profile_prompt("Demo", None, &files, 321);
        assert!(p.contains("/a/one.svg") && p.contains("/a/two.png") && p.contains("321"));
        for h in ["What the icons have in common", "How to make a new app icon", "Do and don't", "SVG notes"] {
            assert!(p.contains(h), "{h}");
        }
    }

    #[test]
    fn profile_paths_are_per_theme_and_safe() {
        assert!(profile_path("../x").is_err());
        assert!(profile_path("").is_err());
        assert!(profile_path("nxe5-icons").unwrap().ends_with("theme-profiles/nxe5-icons.md"));
    }

    #[test]
    fn saves_to_a_chosen_path_and_rejects_non_icons() {
        let dir = std::env::temp_dir().join(format!("prism-wizard-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("x.svg");
        save_copy("x", &Source::Svg("<svg/>"), Some(&out)).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap(), "<svg/>");
        assert!(save_copy("x", &Source::Svg("nope"), Some(&out)).is_err());
        assert!(save_copy("x", &Source::File(&dir.join("a.txt")), Some(&out)).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktop_copies_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("prism-wizard-uniq-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("app.svg"), "x").unwrap();
        assert_eq!(unique(&dir, "app", "svg"), dir.join("app-2.svg"));
        assert_eq!(safe_stem("org.kde/dolphin"), "org.kde-dolphin");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// Dev check, needs the claude CLI and takes minutes:
    /// `cargo test --lib live_profile -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_profile() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let p = rt.block_on(generate_profile()).unwrap();
        println!("theme {} icons {} chars {}\n{}", p.theme, p.icon_count, p.text.len(), &p.text[..p.text.len().min(1500)]);
        assert!(p.exists);
    }
}
