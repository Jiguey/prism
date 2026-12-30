//! File type icon overrides — the icon theme's "mimetypes" category
//! (spec: "every file type like .zip .html and the icon we have for
//! them"). Same theme-wide category-browser shape as `folders.rs`
//! (reusing its `overrides::override_theme_slot`/`reset_theme_slot`
//! helpers directly), just a different fixed slot list and subdirectory.
//!
//! `shared-mime-info` (the freedesktop.org spec KDE follows) registers
//! well over a thousand MIME types — far too many for a useful grid, and
//! most are obscure. `MIME_ICON_SLOTS` is a curated set of the file types
//! users actually care to theme, grounded in real resolution rather than
//! guessed: every single name below was confirmed live via
//! `kiconfinder6 <name>` against this system's active theme chain
//! (Prism → YAMIS → Breeze/hicolor fallback) before being added.
//! Standard freedesktop icon-naming convention: `<media>/<subtype>`
//! becomes `<media>-<subtype>`, with `+`/`.` kept literally (e.g.
//! `application-epub+zip`) and legacy/non-registered types prefixed `x-`
//! (e.g. `application-x-rar`).
//!
//! Each slot also carries its common file extension(s) — added 2026-08-27
//! after a live report that searching by extension (`.zip`, `.md`, `.txt`)
//! missed entries whose display label doesn't happen to contain that
//! substring (`"Markdown"` doesn't contain `"md"`, `"Plain Text"` doesn't
//! contain `"txt"`) even though the slot itself was already present.

use super::overrides::{override_theme_slot, prism_theme_dir, reset_theme_slot};
use serde::Serialize;
use std::path::Path;

const SUBDIR: &str = "mimetypes";

/// (icon-theme name, display label, common extensions), grouped for the
/// UI (order matches how they're shown — grouping is visual only, not a
/// separate field).
const MIME_ICON_SLOTS: &[(&str, &str, &[&str])] = &[
    // Archives
    ("application-zip", "ZIP Archive", &["zip"]),
    ("application-x-tar", "TAR Archive", &["tar"]),
    ("application-x-7z-compressed", "7-Zip Archive", &["7z"]),
    ("application-x-rar", "RAR Archive", &["rar"]),
    ("application-x-bzip-compressed-tar", "TAR.BZ2 Archive", &["tar.bz2", "tbz2"]),
    ("application-x-xz-compressed-tar", "TAR.XZ Archive", &["tar.xz", "txz"]),
    ("application-gzip", "GZIP Archive", &["gz", "gzip"]),
    // Documents
    ("application-pdf", "PDF Document", &["pdf"]),
    ("application-msword", "Word Document", &["doc"]),
    (
        "application-vnd.openxmlformats-officedocument.wordprocessingml.document",
        "Word Document (docx)",
        &["docx"],
    ),
    ("application-vnd.oasis.opendocument.text", "OpenDocument Text", &["odt"]),
    ("text-plain", "Plain Text", &["txt"]),
    ("text-markdown", "Markdown", &["md", "markdown"]),
    ("application-epub+zip", "EPUB E-Book", &["epub"]),
    ("application-rtf", "RTF Document", &["rtf"]),
    // Spreadsheets & presentations
    ("application-vnd.ms-excel", "Excel Spreadsheet", &["xls"]),
    (
        "application-vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "Excel Spreadsheet (xlsx)",
        &["xlsx"],
    ),
    ("application-vnd.oasis.opendocument.spreadsheet", "OpenDocument Spreadsheet", &["ods"]),
    ("text-csv", "CSV", &["csv"]),
    ("application-vnd.ms-powerpoint", "PowerPoint Presentation", &["ppt"]),
    ("application-vnd.oasis.opendocument.presentation", "OpenDocument Presentation", &["odp"]),
    // Web & code
    ("text-html", "HTML", &["html", "htm"]),
    ("text-css", "CSS", &["css"]),
    ("application-javascript", "JavaScript", &["js"]),
    ("application-json", "JSON", &["json"]),
    ("application-xml", "XML", &["xml"]),
    ("text-x-python", "Python Source", &["py"]),
    ("text-x-csrc", "C Source", &["c"]),
    ("text-x-c++src", "C++ Source", &["cpp", "cc"]),
    ("text-x-rust", "Rust Source", &["rs"]),
    ("text-x-java", "Java Source", &["java"]),
    ("text-x-php", "PHP Source", &["php"]),
    ("text-x-go", "Go Source", &["go"]),
    ("text-x-ruby", "Ruby Source", &["rb"]),
    ("text-x-lua", "Lua Source", &["lua"]),
    ("text-x-sql", "SQL", &["sql"]),
    ("application-x-shellscript", "Shell Script", &["sh"]),
    ("text-x-log", "Log File", &["log"]),
    // Images
    ("image-jpeg", "JPEG Image", &["jpg", "jpeg"]),
    ("image-png", "PNG Image", &["png"]),
    ("image-svg+xml", "SVG Image", &["svg"]),
    ("image-gif", "GIF Image", &["gif"]),
    ("image-webp", "WebP Image", &["webp"]),
    ("image-bmp", "Bitmap Image", &["bmp"]),
    ("image-tiff", "TIFF Image", &["tiff", "tif"]),
    ("image-x-ico", "Icon Image", &["ico"]),
    ("image-x-generic", "Image (generic)", &[]),
    // Audio
    ("audio-mpeg", "MP3 Audio", &["mp3"]),
    ("audio-x-wav", "WAV Audio", &["wav"]),
    ("audio-flac", "FLAC Audio", &["flac"]),
    ("audio-ogg", "OGG Audio", &["ogg"]),
    ("audio-mp4", "M4A Audio", &["m4a"]),
    ("audio-x-generic", "Audio (generic)", &[]),
    // Video
    ("video-mp4", "MP4 Video", &["mp4"]),
    ("video-x-matroska", "Matroska Video", &["mkv"]),
    ("video-x-msvideo", "AVI Video", &["avi"]),
    ("video-quicktime", "QuickTime Video", &["mov"]),
    ("video-webm", "WebM Video", &["webm"]),
    ("video-x-flv", "Flash Video", &["flv"]),
    ("video-x-generic", "Video (generic)", &[]),
    // Packages & binaries
    ("application-x-deb", "Debian Package", &["deb"]),
    ("application-vnd.android.package-archive", "Android Package", &["apk"]),
    ("application-x-java-archive", "Java Archive", &["jar"]),
    ("package-x-generic", "Package (generic)", &["rpm"]),
    ("application-x-apple-diskimage", "Disk Image", &["dmg"]),
    ("application-x-cd-image", "Disc Image", &["iso"]),
    ("application-x-executable", "Executable", &["exe"]),
    ("application-octet-stream", "Binary (generic)", &["bin"]),
    // Certificates & keys
    ("application-x-x509-ca-cert", "Certificate", &["crt", "cer"]),
    ("application-x-pem-key", "PEM Certificate/Key", &["pem"]),
    // Fonts
    ("font-ttf", "TrueType Font", &["ttf"]),
    ("font-otf", "OpenType Font", &["otf"]),
    // Other
    ("application-x-generic", "File (generic)", &[]),
    ("text-x-generic", "Text (generic)", &[]),
];

#[derive(Debug, Clone, Serialize)]
pub struct MimeIcon {
    pub name: String,
    pub label: String,
    pub extensions: Vec<String>,
    pub resolved_path: Option<String>,
    pub overridden: bool,
}

pub fn discover_mime_icons() -> Vec<MimeIcon> {
    let names: Vec<&str> = MIME_ICON_SLOTS.iter().map(|(n, _, _)| *n).collect();
    let resolved = super::discovery::resolve_theme_icons_parallel(&names);
    let prism_dir = prism_theme_dir();

    MIME_ICON_SLOTS
        .iter()
        .map(|(name, label, extensions)| {
            let resolved_path = resolved.get(*name).cloned();
            let overridden = match (&resolved_path, &prism_dir) {
                (Some(path), Some(dir)) => Path::new(path).starts_with(dir),
                _ => false,
            };
            MimeIcon {
                name: name.to_string(),
                label: label.to_string(),
                extensions: extensions.iter().map(|e| e.to_string()).collect(),
                resolved_path,
                overridden,
            }
        })
        .collect()
}

pub fn override_mime_icon(name: &str, source: &Path) -> Result<(), String> {
    if !MIME_ICON_SLOTS.iter().any(|(n, _, _)| *n == name) {
        return Err(format!("unknown file type icon slot: {name}"));
    }
    override_theme_slot(SUBDIR, name, source)
}

pub fn reset_mime_icon(name: &str) -> Result<(), String> {
    reset_theme_slot(SUBDIR, name);
    Ok(())
}
