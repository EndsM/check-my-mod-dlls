use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

// Predefined relative paths checked under each root drive (C: through Z:).
const PREDEFINED_DRIVE_SUBPATHS: &[&[&str]] =
    &[&["SteamLibrary", "steamapps"], &["Steam", "steamapps"]];

// Additional common Steam install locations on C:.
const COMMON_C_DRIVE_STEAM_DIRS: &[&[&str]] = &[
    &["Program Files (x86)", "Steam"],
    &["Program Files", "Steam"],
    &["Steam"],
];

// Directories to skip during the shallow fallback scan of C:\.
const SKIPPED_C_DIRS: &[&str] = &[
    "windows",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "perflogs",
    "msocache",
    "config.msi",
    "appdata",
    "node_modules",
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopGameContent {
    pub app_id: String,
    pub library_path: String,
    pub workshop_ids: Vec<String>,
}

enum VdfToken {
    Str(String),
    OpenBrace,
    CloseBrace,
}

fn tokenize_vdf(content: &str) -> Vec<VdfToken> {
    let mut tokens = Vec::new();
    let mut chars = content.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            for nc in chars.by_ref() {
                if nc == '\n' {
                    break;
                }
            }
            continue;
        }

        match c {
            '{' => tokens.push(VdfToken::OpenBrace),
            '}' => tokens.push(VdfToken::CloseBrace),
            '"' => {
                let mut value = String::new();
                while let Some(sc) = chars.next() {
                    match sc {
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                match escaped {
                                    '\\' => value.push('\\'),
                                    '"' => value.push('"'),
                                    'n' => value.push('\n'),
                                    't' => value.push('\t'),
                                    other => {
                                        value.push('\\');
                                        value.push(other);
                                    }
                                }
                            }
                        }
                        '"' => break,
                        other => value.push(other),
                    }
                }
                tokens.push(VdfToken::Str(value));
            }
            _ => {}
        }
    }

    tokens
}

fn parse_libraryfolders_vdf(vdf_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = fs::read_to_string(vdf_path) else {
        return Vec::new();
    };

    let tokens = tokenize_vdf(&content);
    let mut libraries = Vec::new();

    for window in tokens.windows(2) {
        if let [VdfToken::Str(key), VdfToken::Str(val)] = window {
            if key.eq_ignore_ascii_case("path") && !val.is_empty() {
                let normalized = val.replace('/', "\\");
                libraries.push(PathBuf::from(normalized).join("steamapps"));
            }
        }
    }

    libraries
}

#[cfg(target_os = "windows")]
fn find_steam_dirs_from_registry() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

    let mut dirs = Vec::new();

    if let Ok(hkcu) =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Software\\Valve\\Steam", KEY_READ)
    {
        if let Ok(path) = hkcu.get_value::<String, _>("SteamPath") {
            dirs.push(PathBuf::from(path.replace('/', "\\")));
        }
    }

    for subkey in [
        "SOFTWARE\\WOW6432Node\\Valve\\Steam",
        "SOFTWARE\\Valve\\Steam",
    ] {
        if let Ok(hklm) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(subkey, KEY_READ)
        {
            if let Ok(path) = hklm.get_value::<String, _>("InstallPath") {
                dirs.push(PathBuf::from(path.replace('/', "\\")));
            }
        }
    }

    dirs
}

#[cfg(not(target_os = "windows"))]
fn find_steam_dirs_from_registry() -> Vec<PathBuf> {
    Vec::new()
}

fn should_skip_c_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.') || SKIPPED_C_DIRS.contains(&lower.as_str())
}

/// Depth-limited, pruned scan on C:\ to catch unregistered Steam libraries
/// (e.g. C:\Games\SteamLibrary\steamapps) without traversing OS or AppData trees.
fn shallow_scan_c_drive(dir: &Path, depth: u8, max_depth: u8, out: &mut Vec<PathBuf>) {
    let candidate_steamapps = dir.join("steamapps");
    if candidate_steamapps.is_dir() {
        out.push(candidate_steamapps);
    }

    if depth >= max_depth {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }

        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if should_skip_c_dir(&name) {
            continue;
        }

        shallow_scan_c_drive(&entry.path(), depth + 1, max_depth, out);
    }
}

fn collect_steamapps_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    // 1. Registry Steam install paths + libraryfolders.vdf (authoritative)
    let mut steam_install_dirs = find_steam_dirs_from_registry();
    for segments in COMMON_C_DRIVE_STEAM_DIRS {
        let mut path = PathBuf::from("C:\\");
        for seg in *segments {
            path.push(seg);
        }
        steam_install_dirs.push(path);
    }

    for steam_dir in steam_install_dirs {
        if !steam_dir.is_dir() {
            continue;
        }
        candidates.push(steam_dir.join("steamapps"));
        candidates.extend(parse_libraryfolders_vdf(
            &steam_dir.join("steamapps").join("libraryfolders.vdf"),
        ));
        candidates.extend(parse_libraryfolders_vdf(
            &steam_dir.join("config").join("libraryfolders.vdf"),
        ));
    }

    // 2. Predefined root drive paths (C: through Z:)
    for drive in 'C'..='Z' {
        for subpath in PREDEFINED_DRIVE_SUBPATHS {
            let mut path = PathBuf::from(format!("{drive}:\\"));
            for segment in *subpath {
                path.push(segment);
            }
            candidates.push(path);
        }
    }

    // 3. Pruned shallow fallback scan on C:\ (depth <= 2)
    let c_root = Path::new("C:\\");
    if c_root.is_dir() {
        shallow_scan_c_drive(c_root, 0, 2, &mut candidates);
    }

    // Deduplicate existing directories while keeping clean display paths
    let mut seen = HashSet::new();
    let mut unique = Vec::new();

    for path in candidates {
        if !path.is_dir() {
            continue;
        }
        let dedup_key = fs::canonicalize(&path).unwrap_or_else(|_| {
            PathBuf::from(
                path.to_string_lossy()
                    .replace('/', "\\")
                    .trim_end_matches('\\')
                    .to_ascii_lowercase(),
            )
        });
        if seen.insert(dedup_key) {
            unique.push(path);
        }
    }

    unique
}

fn is_valid_steam_id(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

fn read_numeric_subdirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut ids = Vec::new();
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            if is_valid_steam_id(name) {
                ids.push(name.to_string());
            }
        }
    }

    ids.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb),
        _ => a.cmp(b),
    });

    ids
}

fn scan_steam_libraries() -> Vec<WorkshopGameContent> {
    let mut results = Vec::new();

    for steamapps_path in collect_steamapps_paths() {
        let workshop_content_dir = steamapps_path.join("workshop").join("content");
        if !workshop_content_dir.is_dir() {
            continue;
        }

        let app_ids = read_numeric_subdirs(&workshop_content_dir);
        for app_id in app_ids {
            let app_workshop_dir = workshop_content_dir.join(&app_id);
            let workshop_ids = read_numeric_subdirs(&app_workshop_dir);
            if workshop_ids.is_empty() {
                continue;
            }

            results.push(WorkshopGameContent {
                app_id,
                library_path: steamapps_path.to_string_lossy().into_owned(),
                workshop_ids,
            });
        }
    }

    results.sort_by(|a, b| {
        a.library_path
            .cmp(&b.library_path)
            .then_with(|| a.app_id.cmp(&b.app_id))
    });

    results
}

#[tauri::command]
pub async fn scan_workshop_contents() -> Result<Vec<WorkshopGameContent>, String> {
    tauri::async_runtime::spawn_blocking(scan_steam_libraries)
        .await
        .map_err(|err| format!("Failed to complete workshop scan task: {err}"))
}
