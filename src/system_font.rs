use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};

use gpui_kit::Global;
use nmrs::raw::zbus;
use nmrs::raw::zvariant::OwnedValue;

const NAMESPACE: &str = "org.gnome.desktop.interface";

/// Pango's style words, lowercase and without hyphens.
const STYLES: &[&str] = &[
    "thin",
    "ultralight",
    "extralight",
    "light",
    "semilight",
    "demilight",
    "book",
    "regular",
    "normal",
    "roman",
    "medium",
    "semibold",
    "demibold",
    "bold",
    "ultrabold",
    "extrabold",
    "heavy",
    "ultraheavy",
    "extraheavy",
    "black",
    "ultrablack",
    "extrablack",
    "italic",
    "oblique",
    "smallcaps",
    "allsmallcaps",
    "petitecaps",
    "allpetitecaps",
    "unicase",
    "titlecaps",
    "ultracondensed",
    "extracondensed",
    "condensed",
    "semicondensed",
    "semiexpanded",
    "expanded",
    "extraexpanded",
    "ultraexpanded",
];

// GPUI looks families up by name, so fontconfig aliases don't resolve.
const GENERIC: &[&str] = &["sans", "sans-serif", "serif", "monospace", "system-ui"];

pub type Stamp = Vec<Option<(PathBuf, SystemTime)>>;

#[derive(Clone, Debug, PartialEq)]
pub struct SystemFont {
    pub family: Option<String>,
    /// In pixels, with text scaling applied.
    pub size: f32,
}

/// The last font read from the desktop, kept while the window is closed.
pub struct Current(pub Option<SystemFont>);

impl Global for Current {}

/// Only some portal backends serve these keys (`xdg-desktop-portal-gtk` does,
/// `xdg-desktop-portal-wlr` doesn't), so reading them has to work without one.
pub async fn read() -> Option<SystemFont> {
    match portal().await {
        Some(font) => Some(font),
        None => local(),
    }
}

/// The files a user's font change lands in. The resolved path is part of the
/// stamp since Nix store files all have the same mtime.
pub fn stamp() -> Stamp {
    let Some(config) = dirs::config_dir() else {
        return Vec::new();
    };
    ["dconf/user", "gtk-4.0/settings.ini", "gtk-3.0/settings.ini"]
        .iter()
        .map(|file| {
            let path = std::fs::canonicalize(config.join(file)).ok()?;
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some((path, modified))
        })
        .collect()
}

async fn portal_settings() -> zbus::Result<HashMap<String, HashMap<String, OwnedValue>>> {
    let connection = zbus::connection::Builder::session()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadAll",
            &(&[NAMESPACE][..],),
        )
        .await?;
    reply.body().deserialize()
}

async fn portal() -> Option<SystemFont> {
    let mut namespaces = portal_settings()
        .await
        .inspect_err(|e| log::debug!("settings portal: {e}"))
        .ok()?;
    let mut keys = namespaces.remove(NAMESPACE)?;
    let scale = keys
        .get("text-scaling-factor")
        .and_then(|v| f64::try_from(v).ok())
        .unwrap_or(1.0);
    let name = String::try_from(keys.remove("font-name")?).ok()?;
    parse(&name, scale)
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .inspect_err(|e| log::debug!("{program}: {e}"))
        .ok()
        .filter(|o| o.status.success())?;
    let value = String::from_utf8(output.stdout).ok()?;
    // Strings are printed in GVariant's quoted form.
    let value = value.trim().trim_matches(['\'', '"']);
    Some(value.to_string()).filter(|v| !v.is_empty())
}

fn local() -> Option<SystemFont> {
    let gsettings = |key| run("gsettings", &["get", NAMESPACE, key]);
    let ini = settings_ini();
    // `gsettings get` answers with the schema default for a key no one set,
    // which would hide settings.ini; `dconf read` only returns set keys.
    let name = run("dconf", &["read", "/org/gnome/desktop/interface/font-name"])
        .or_else(|| ini.name.clone())
        .or_else(|| gsettings("font-name"))?;
    let scale = gsettings("text-scaling-factor")
        .and_then(|s| s.parse().ok())
        .filter(|scale| *scale != 1.0)
        .or(ini.scale)
        .unwrap_or(1.0);
    parse(&name, scale)
}

#[derive(Debug, Default, PartialEq)]
struct Ini {
    name: Option<String>,
    scale: Option<f64>,
}

/// Only the user's files are read, since a distro-wide one would hide a font
/// set through GSettings when `dconf` isn't installed.
fn settings_ini() -> Ini {
    let Some(config) = dirs::config_dir() else {
        return Ini::default();
    };
    ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"]
        .iter()
        .filter_map(|file| std::fs::read_to_string(config.join(file)).ok())
        .map(|text| parse_ini(&text))
        .find(|ini| ini.name.is_some())
        .unwrap_or_default()
}

fn parse_ini(text: &str) -> Ini {
    let get = |key: &str| {
        text.lines()
            .filter_map(|line| line.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim())
    };
    Ini {
        name: get("gtk-font-name").map(String::from),
        // In 1024ths of a DPI, where 96 is unscaled.
        scale: get("gtk-xft-dpi")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|dpi| *dpi > 0.0)
            .map(|dpi| dpi / 1024.0 / 96.0),
    }
}

/// Splits a Pango description like `Noto Sans Medium 10.5`.
fn parse(name: &str, scale: f64) -> Option<SystemFont> {
    let mut name = name.trim();
    // Variations (`@wght=500`) and features (`#tnum=1`) follow the size.
    while let Some((rest, last)) = name.rsplit_once(' ')
        && last.starts_with(['@', '#'])
    {
        name = rest.trim_end();
    }
    let (description, size) = name.rsplit_once([' ', ','])?;
    let size = match size.strip_suffix("px") {
        Some(px) => px.parse::<f64>().ok()?,
        None => size.parse::<f64>().ok()? * 96.0 / 72.0 * scale,
    };
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    Some(SystemFont {
        family: family(description),
        size: size as f32,
    })
}

fn family(description: &str) -> Option<String> {
    let family = match description.split_once(',') {
        Some((first, _)) => first.trim().to_string(),
        None => {
            let mut words: Vec<&str> = description.split_whitespace().collect();
            while words
                .last()
                .is_some_and(|w| STYLES.contains(&w.to_lowercase().replace('-', "").as_str()))
            {
                words.pop();
            }
            words.join(" ")
        }
    };
    Some(family).filter(|f| !f.is_empty() && !GENERIC.contains(&f.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(family: Option<&str>, size: f32) -> Option<SystemFont> {
        Some(SystemFont {
            family: family.map(String::from),
            size,
        })
    }

    #[test]
    fn points_become_scaled_pixels() {
        assert_eq!(
            parse("Adwaita Sans 12", 1.0),
            font(Some("Adwaita Sans"), 16.0)
        );
        assert_eq!(
            parse("Adwaita Sans 12", 1.5),
            font(Some("Adwaita Sans"), 24.0)
        );
        assert_eq!(parse("Inter 15px", 1.5), font(Some("Inter"), 15.0));
    }

    #[test]
    fn styles_and_lists_are_stripped_from_the_family() {
        assert_eq!(
            parse("Noto Sans Semi-Bold Italic 12", 1.0),
            font(Some("Noto Sans"), 16.0)
        );
        assert_eq!(parse("Noto Sans,  12", 1.0), font(Some("Noto Sans"), 16.0));
        assert_eq!(
            parse("Arial Black, 12", 1.0),
            font(Some("Arial Black"), 16.0)
        );
        assert_eq!(parse("Sans 12", 1.0), font(None, 16.0));
    }

    #[test]
    fn descriptions_without_a_size_are_ignored() {
        assert_eq!(parse("Cantarell", 1.0), None);
        assert_eq!(parse("Noto Sans Bold", 1.0), None);
        assert_eq!(parse("Sans 0", 1.0), None);
    }

    #[test]
    fn variations_and_features_are_ignored() {
        assert_eq!(parse("Inter 12 @wght=500", 1.0), font(Some("Inter"), 16.0));
        assert_eq!(
            parse("Inter SemiBold 12 @wght=500 #tnum=1", 1.0),
            font(Some("Inter"), 16.0)
        );
    }

    #[test]
    fn settings_ini_reads_font_and_dpi() {
        let ini = parse_ini("[Settings]\ngtk-font-name=Inter 12\ngtk-xft-dpi=147456\n");
        assert_eq!(ini.name.as_deref(), Some("Inter 12"));
        assert_eq!(ini.scale, Some(1.5));
        assert_eq!(
            parse_ini("[Settings]\ngtk-theme-name=Adwaita\n"),
            Ini::default()
        );
    }
}
