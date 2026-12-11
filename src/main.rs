#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

const MAX_SCAN_DEPTH: usize = 4;
const TILE_SIZE: egui::Vec2 = egui::vec2(200.0, 68.0);
const TILE_SPACING: f32 = 10.0;

// Accent colours. The chosen name is saved in launcher.json.
// The first two follow the app icon: orange gear, cyan circuit.
const ACCENTS: [(&str, (u8, u8, u8)); 5] = [
    ("Circuit", (242, 122, 26)),
    ("Cyan", (79, 195, 217)),
    ("Violet", (167, 139, 250)),
    ("Emerald", (52, 211, 153)),
    ("Rose", (251, 113, 133)),
];
const DEFAULT_ACCENT: &str = "Circuit";

fn accent_color(name: &str) -> egui::Color32 {
    ACCENTS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, (r, g, b))| egui::Color32::from_rgb(*r, *g, *b))
        .unwrap_or_else(|| egui::Color32::from_rgb(242, 122, 26))
}

// Tile colours follow the mode, and the accent follows the theme.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Palette {
    accent: egui::Color32,
    tile: egui::Color32,
    tile_hover: egui::Color32,
    tile_border: egui::Color32,
    panel: egui::Color32,
    bar: egui::Color32,
    field: egui::Color32,
}

impl Palette {
    fn new(dark: bool, accent: egui::Color32) -> Self {
        if dark {
            Self {
                accent,
                // Deep navy from the icon, with orange and cyan on top.
                panel: egui::Color32::from_rgb(13, 21, 38),
                bar: egui::Color32::from_rgb(9, 15, 29),
                field: egui::Color32::from_rgb(8, 13, 26),
                tile: egui::Color32::from_rgb(20, 31, 52),
                tile_hover: egui::Color32::from_rgb(30, 45, 74),
                tile_border: egui::Color32::from_rgb(44, 62, 96),
            }
        } else {
            Self {
                accent,
                panel: egui::Color32::from_rgb(247, 249, 252),
                bar: egui::Color32::from_rgb(238, 242, 248),
                field: egui::Color32::from_rgb(255, 255, 255),
                tile: egui::Color32::from_rgb(255, 255, 255),
                tile_hover: egui::Color32::from_rgb(238, 243, 250),
                tile_border: egui::Color32::from_rgb(208, 216, 228),
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
enum Category {
    #[default]
    All,
    Favorites,
    RustDev,
    Creative,
    TechDiag,
}

impl Category {
    fn label(&self) -> &'static str {
        match self {
            Category::All => "All Apps",
            Category::Favorites => "★ Favorites",
            Category::RustDev => "Rust & Dev",
            Category::Creative => "Creative & Art",
            Category::TechDiag => "Tech & Diagnostics",
        }
    }
}

// Each entry comes from the drive scan or from apps.json. The extra fields below
// are empty for scanned apps and filled in for handwritten manifest apps.
#[derive(Clone, PartialEq, Debug, Default)]
struct AppEntry {
    name: String,
    exe_path: PathBuf,
    category: Category,
    rel_dir: String,
    /// Extra command-line arguments; {root} is already expanded.
    args: Vec<String>,
    /// Extra environment variables; values already have {root} expanded.
    env: Vec<(String, String)>,
    /// Start folder. None means the folder that holds the exe.
    workdir: Option<PathBuf>,
    /// Exe to take the icon from, when apps.json names a different one.
    icon_path: Option<PathBuf>,
    tags: Vec<String>,
    description: String,
    /// apps.json "link": a page to open in the browser instead of an exe.
    link: Option<String>,
    /// One tile for the terminal tools, which the scan keeps out of the grid.
    terminal_tools: bool,
}

// launcher.json: favorites, removed tiles and edited names. Paths have no drive
// letter, so the file keeps working on D:, E: or F:.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Config {
    #[serde(default)]
    pinned: Vec<String>,
    #[serde(default)]
    hidden: Vec<String>,
    #[serde(default)]
    edits: Vec<EditSpec>,
    #[serde(default)]
    dark: Option<bool>,
    #[serde(default)]
    accent: Option<String>,
    /// Font file. Relative paths are resolved against the drive root.
    #[serde(default)]
    font: Option<String>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct EditSpec {
    path: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    category: Option<String>,
}

// Values of the open "Edit app" window.
struct EditState {
    path: PathBuf,
    name: String,
    description: String,
    category: Category,
}

struct PortableLauncher {
    drive_root: PathBuf,
    config_path: PathBuf,
    apps: Vec<AppEntry>,
    pinned: Vec<PathBuf>,
    hidden: Vec<PathBuf>,
    edits: Vec<EditSpec>,
    editing: Option<EditState>,
    icons: HashMap<String, egui::TextureHandle>,
    donate_icon: Option<egui::TextureHandle>,
    dark: bool,
    accent: String,
    font_path: Option<PathBuf>,
    fonts_dirty: bool,
    settings_open: bool,
    system_fonts: Vec<PathBuf>,
    search: String,
    selected_category: Category,
    status: String,
    focus_search: bool,
    sysinternals_open: bool,
    terminal_open: bool,
    packages_open: bool,
    pkg_tab: PkgTab,
    pkg_job: Option<PkgJob>,
    pkg_log: Vec<String>,
    pkg_apps: Vec<(String, String)>,
    pkg_updates: Vec<(String, String, String)>,
    pkg_search: String,
    // Search hits as (app name, bucket), so Install can show where it comes from.
    pkg_found: Vec<(String, String)>,
    pkg_pending: Option<String>,
    pkg_note: String,
    add_path: String,
    add_name: String,
}

impl PortableLauncher {
    fn new() -> Self {
        let drive_root = detect_drive_root();
        let config_path = config_path(&drive_root);
        let config = load_config(&config_path);
        let apps = scan_portable_apps(&drive_root);
        let mut launcher = Self {
            drive_root: drive_root.clone(),
            config_path,
            apps,
            pinned: config.pinned.iter().map(PathBuf::from).collect(),
            hidden: config.hidden.iter().map(PathBuf::from).collect(),
            edits: config.edits,
            editing: None,
            icons: HashMap::new(),
            donate_icon: None,
            dark: config.dark.unwrap_or(true),
            accent: config
                .accent
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_ACCENT.to_string()),
            font_path: config
                .font
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(|text| resolve_stored(text, &drive_root)),
            fonts_dirty: true,
            settings_open: false,
            system_fonts: system_fonts(),
            search: String::new(),
            selected_category: Category::All,
            status: String::new(),
            focus_search: true,
            sysinternals_open: false,
            terminal_open: false,
            packages_open: false,
            pkg_tab: PkgTab::Installed,
            pkg_job: None,
            pkg_log: Vec::new(),
            pkg_apps: Vec::new(),
            pkg_updates: Vec::new(),
            pkg_search: String::new(),
            pkg_found: Vec::new(),
            pkg_pending: None,
            pkg_note: String::new(),
            add_path: String::new(),
            add_name: String::new(),
        };
        launcher.apply_config();
        launcher.drop_orphan_pins();
        launcher.refresh_pkg_apps();
        launcher.status = format!(
            "Detected {} apps on {}",
            launcher.apps.len(),
            drive_root.display()
        );
        launcher
    }

    fn rescan(&mut self) {
        self.apps = scan_portable_apps(&self.drive_root);
        self.apply_config();
        self.icons.clear();
        self.drop_orphan_pins();
        self.refresh_pkg_apps();
        self.status = format!(
            "Rescanned {}: {} apps found",
            self.drive_root.display(),
            self.apps.len()
        );
        self.focus_search = true;
    }

    fn launch(&mut self, app: &AppEntry) {
        // Link tiles hand a local page to the default browser.
        if let Some(page) = &app.link {
            open_url(page);
            self.status = format!("Opened {}", app.name);
            return;
        }
        // The terminal tile opens a picker, not a console exe from the grid.
        if app.terminal_tools {
            self.terminal_open = true;
            self.status = "Pick a terminal tool".to_string();
            return;
        }
        // Portable apps keep their data next to the exe, so start them from their own folder.
        let work_dir = app
            .workdir
            .clone()
            .or_else(|| app.exe_path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.drive_root.clone());
        let mut cmd = Command::new(&app.exe_path);
        cmd.current_dir(work_dir);
        for arg in &app.args {
            cmd.arg(arg);
        }
        for (key, value) in &app.env {
            cmd.env(key, value);
        }
        match cmd.spawn() {
            Ok(_) => self.status = format!("Launched {}", app.name),
            // Error 740: the exe needs an administrator token. Retry through the UAC prompt.
            Err(e) if e.raw_os_error() == Some(ELEVATION_REQUIRED) => {
                match launch_elevated(app) {
                    Ok(()) => {
                        self.status = format!("Launched {} as administrator", app.name);
                    }
                    Err(message) => {
                        self.status = format!("Failed to launch {}: {}", app.name, message);
                    }
                }
            }
            Err(e) => self.status = format!("Failed to launch {}: {}", app.name, e),
        }
    }

    fn save_state(&mut self) {
        let config = Config {
            dark: Some(self.dark),
            accent: Some(self.accent.clone()),
            font: self
                .font_path
                .as_ref()
                .map(|path| relative_trimmed(path, &self.drive_root)),
            pinned: self
                .pinned
                .iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect(),
            hidden: self
                .hidden
                .iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect(),
            edits: self.edits.clone(),
        };
        if let Err(e) = save_config(&self.config_path, &config) {
            self.status = format!("{} (could not save launcher.json: {})", self.status, e);
        }
    }

            // Removed tiles stay out of the list, and edits win over the scanned name.
    fn apply_config(&mut self) {
        // Console apps never come from the scan. This one tile opens them in a terminal.
        if !self.apps.iter().any(|app| app.terminal_tools) {
            self.apps.push(AppEntry {
                name: "Terminal Tools".to_string(),
                exe_path: self.drive_root.join("Scoop").join("terminal-tools.term"),
                category: Category::TechDiag,
                rel_dir: "Scoop\\shims".to_string(),
                description: "trippy · gping · bottom · dust · dua · fastfetch".to_string(),
                tags: ["terminal", "tui", "trippy", "gping", "bottom", "dust", "dua", "fastfetch"]
                    .iter()
                    .map(|tag| tag.to_string())
                    .collect(),
                terminal_tools: true,
                ..Default::default()
            });
        }
        let hidden: Vec<String> = self
            .hidden
            .iter()
            .map(|path| relative_key(path, &self.drive_root))
            .collect();
        self.apps
            .retain(|app| !hidden.contains(&relative_key(&app.exe_path, &self.drive_root)));

        let edits = self.edits.clone();
        for app in &mut self.apps {
            let key = relative_key(&app.exe_path, &self.drive_root);
            let Some(edit) = edits.iter().find(|e| e.path.to_lowercase() == key) else {
                continue;
            };
            if let Some(name) = edit.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                app.name = name.to_string();
            }
            if let Some(text) = edit.description.as_deref() {
                app.description = text.trim().to_string();
            }
            if let Some(category) = edit.category.as_deref().and_then(category_from_edit) {
                app.category = category;
            }
        }

        self.apps.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.rel_dir.cmp(&b.rel_dir))
        });
    }

    // A pin to an app that Scoop removed is removed too, so the count stays true.
    fn drop_orphan_pins(&mut self) {
        let root = self.drive_root.clone();
        let apps_dir = root.join("Scoop").join("apps");
        let before = self.pinned.len();
        self.pinned.retain(|path| {
            let stored = relative_stored(path, &root).to_string_lossy().to_lowercase();
            let Some(rest) = stored.strip_prefix("scoop\\apps\\") else {
                return true;
            };
            let name = rest.split('\\').next().unwrap_or("");
            name.is_empty() || apps_dir.join(name).is_dir()
        });
        if self.pinned.len() != before {
            self.save_state();
        }
    }

    fn is_hidden(&self, app: &AppEntry) -> bool {
        let key = relative_key(&app.exe_path, &self.drive_root);
        self.hidden
            .iter()
            .any(|path| relative_key(path, &self.drive_root) == key)
    }

    // Remove the tile from the list. The exe on the drive is not touched.
    fn hide_app(&mut self, app: &AppEntry) {
        let key = relative_key(&app.exe_path, &self.drive_root);
        if !self.is_hidden(app) {
            self.hidden
                .push(relative_stored(&app.exe_path, &self.drive_root));
        }
        self.pinned
            .retain(|path| relative_key(path, &self.drive_root) != key);
        self.apps.retain(|other| path_key(&other.exe_path) != path_key(&app.exe_path));
        self.status = format!("Removed {} from the list", app.name);
        self.save_state();
    }

    fn restore_hidden(&mut self) {
        let count = self.hidden.len();
        self.hidden.clear();
        self.apps = scan_portable_apps(&self.drive_root);
        self.apply_config();
        self.status = format!("Restored {count} removed apps");
        self.save_state();
    }

    // Load the donation button picture once, then reuse it.
    fn donate_texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let texture = self.donate_icon.get_or_insert_with(|| {
            let image = egui::ColorImage {
                size: [DONATE_W, DONATE_H],
                pixels: DONATE_RGBA
                    .chunks_exact(4)
                    .map(|px| egui::Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
                    .collect(),
            };
            ctx.load_texture("donate", image, egui::TextureOptions::LINEAR)
        });
        texture.id()
    }

    fn palette(&self) -> Palette {
        Palette::new(self.dark, accent_color(&self.accent))
    }

    // Rebuild the egui fonts: the chosen file first, then the built-in fallbacks.
    fn apply_font(&mut self, ctx: &egui::Context) {
        let Some(path) = self.font_path.clone() else {
            ctx.set_fonts(egui::FontDefinitions::default());
            return;
        };
        match load_font_definitions(&path) {
            Some(fonts) => ctx.set_fonts(fonts),
            None => {
                self.status = format!("Could not read the font {}", path.display());
                self.font_path = None;
                ctx.set_fonts(egui::FontDefinitions::default());
            }
        }
    }

    // A dropped .ttf or .otf is copied onto the drive, then used right away.
    fn take_dropped_font(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        for path in dropped {
            if !is_font_file(&path) {
                continue;
            }
            let dir = self.drive_root.join(FONT_DIR);
            let name = path
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("font.ttf"));
            if std::fs::create_dir_all(&dir).is_err() {
                self.status = format!("Could not create {}", dir.display());
                continue;
            }
            let target = dir.join(&name);
            if let Err(e) = std::fs::copy(&path, &target) {
                self.status = format!("Could not copy the font: {e}");
                continue;
            }
            self.font_path = Some(target.clone());
            self.fonts_dirty = true;
            self.status = format!("Using font {}", name.to_string_lossy());
            self.save_state();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_open;
        let mut changed = false;
        let mut picked: Option<Option<PathBuf>> = None;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("APPEARANCE").strong().small());
                ui.horizontal(|ui| {
                    changed |= ui.radio_value(&mut self.dark, true, "Dark").changed();
                    changed |= ui.radio_value(&mut self.dark, false, "Light").changed();
                });

                ui.add_space(10.0);
                ui.label(egui::RichText::new("THEME").strong().small());
                ui.horizontal(|ui| {
                    for (name, (r, g, b)) in ACCENTS {
                        let color = egui::Color32::from_rgb(r, g, b);
                        let selected = self.accent.eq_ignore_ascii_case(name);
                        let button = egui::Button::new(
                            egui::RichText::new(if selected { "●" } else { "" })
                                .color(egui::Color32::BLACK),
                        )
                        .fill(color)
                        .min_size(egui::vec2(36.0, 24.0));
                        if ui.add(button).on_hover_text(name).clicked() {
                            self.accent = name.to_string();
                            changed = true;
                        }
                    }
                });

                ui.add_space(10.0);
                ui.label(egui::RichText::new("FONT").strong().small());
                let current = self
                    .font_path
                    .as_ref()
                    .and_then(|path| path.file_stem())
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("Default (built in)")
                    .to_string();
                egui::ComboBox::from_id_salt("font_choice")
                    .selected_text(current)
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(self.font_path.is_none(), "Default (built in)")
                            .clicked()
                        {
                            picked = Some(None);
                        }
                        for path in &self.system_fonts {
                            let label = path
                                .file_stem()
                                .and_then(|stem| stem.to_str())
                                .unwrap_or("font")
                                .to_string();
                            let selected = self.font_path.as_deref() == Some(path.as_path());
                            if ui.selectable_label(selected, label).clicked() {
                                picked = Some(Some(path.clone()));
                            }
                        }
                    });
                ui.add_space(4.0);
                ui.weak("Drop a .ttf or .otf file on the window to use that font instead.");
                if let Some(path) = &self.font_path {
                    ui.weak(path.display().to_string());
                }

                ui.add_space(10.0);
                if ui.button("Reset appearance").clicked() {
                    self.dark = true;
                    self.accent = DEFAULT_ACCENT.to_string();
                    picked = Some(None);
                    changed = true;
                }
            });

        self.settings_open = open;
        if let Some(choice) = picked {
            self.font_path = choice;
            self.fonts_dirty = true;
            changed = true;
        }
        if changed {
            self.save_state();
        }
    }

    fn begin_edit(&mut self, app: &AppEntry) {
        self.editing = Some(EditState {
            path: app.exe_path.clone(),
            name: app.name.clone(),
            description: app.description.clone(),
            category: app.category.clone(),
        });
    }

    fn save_edit(&mut self) {
        let Some(state) = self.editing.take() else {
            return;
        };
        let key = relative_key(&state.path, &self.drive_root);
        let spec = EditSpec {
            path: relative_stored(&state.path, &self.drive_root)
                .to_string_lossy()
                .to_string(),
            name: Some(state.name.trim().to_string()),
            description: Some(state.description.trim().to_string()),
            category: Some(category_key(&state.category).to_string()),
        };
        self.edits.retain(|edit| edit.path.to_lowercase() != key);
        self.edits.push(spec);
        self.apply_config();
        self.status = format!("Saved {}", state.name.trim());
        self.save_state();
    }

    fn edit_window(&mut self, ctx: &egui::Context) {
        let Some(state) = self.editing.as_mut() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Edit app")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut state.name).desired_width(300.0));
                });
                ui.add_space(6.0);
                ui.label("Short description");
                ui.add(
                    egui::TextEdit::multiline(&mut state.description)
                        .desired_width(360.0)
                        .desired_rows(2)
                        .hint_text("Shown under the name on the tile"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Category");
                    egui::ComboBox::from_id_salt("edit_category")
                        .selected_text(state.category.label())
                        .show_ui(ui, |ui| {
                            for choice in [Category::RustDev, Category::Creative, Category::TechDiag]
                            {
                                ui.selectable_value(
                                    &mut state.category,
                                    choice.clone(),
                                    choice.label(),
                                );
                            }
                        });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
                ui.add_space(4.0);
                ui.weak(state.path.display().to_string());
            });

        if save {
            self.save_edit();
        } else if cancel || !open {
            self.editing = None;
        }
    }

    fn matches(&self) -> Vec<AppEntry> {
        let query = self.search.trim().to_lowercase();
        self.apps
            .iter()
            .filter(|a| {
                let in_category = match &self.selected_category {
                    Category::All => true,
                    Category::Favorites => self.is_pinned(a),
                    other => a.category == *other,
                };
                in_category
                    && (query.is_empty()
                        || a.name.to_lowercase().contains(&query)
                        || a.rel_dir.to_lowercase().contains(&query)
                        || a.tags.iter().any(|tag| tag.to_lowercase().contains(&query)))
            })
            .cloned()
            .collect()
    }

    fn is_pinned(&self, app: &AppEntry) -> bool {
        let key = relative_key(&app.exe_path, &self.drive_root);
        self.pinned
            .iter()
            .any(|p| relative_key(p, &self.drive_root) == key)
    }

    fn toggle_pin(&mut self, app: &AppEntry) {
        let key = relative_key(&app.exe_path, &self.drive_root);
        if let Some(pos) = self
            .pinned
            .iter()
            .position(|p| relative_key(p, &self.drive_root) == key)
        {
            self.pinned.remove(pos);
            self.status = format!("Unpinned {}", app.name);
        } else {
            // Store the path without the drive letter, so favorites survive a new drive letter.
            self.pinned
                .push(relative_stored(&app.exe_path, &self.drive_root));
            self.status = format!("Pinned {} to favorites", app.name);
        }
        self.save_state();
    }

    // Extract each tile icon once, then reuse the texture.
    fn ensure_icon(&mut self, ctx: &egui::Context, app: &AppEntry) {
        let source = app.icon_path.as_ref().unwrap_or(&app.exe_path);
        let key = path_key(source);
        if self.icons.contains_key(&key) {
            return;
        }
        if let Some(image) = winicon::load_icon(source, 32) {
            let texture = ctx.load_texture(format!("icon:{key}"), image, egui::TextureOptions::LINEAR);
            self.icons.insert(key, texture);
        }
    }

    fn pinned_apps(&self) -> Vec<AppEntry> {
        let mut pinned: Vec<AppEntry> = self
            .pinned
            .iter()
            .filter_map(|path| {
                let key = relative_key(path, &self.drive_root);
                self.apps
                    .iter()
                    .find(|a| relative_key(&a.exe_path, &self.drive_root) == key)
                    .cloned()
            })
            .collect();
        // Pin order is not shown; every list, pinned included, is in name order.
        pinned.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.rel_dir.cmp(&b.rel_dir))
        });
        pinned
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

// Path text with the drive root removed and '\' separators. The real case is kept.
fn relative_trimmed(path: &Path, drive_root: &Path) -> String {
    let slashes = |text: &str| text.replace('/', "\\");
    let full = slashes(&path.to_string_lossy());
    let root = slashes(drive_root.to_string_lossy().trim_end_matches('\\'));
    if !root.is_empty() && full.len() > root.len() {
        if let Some(head) = full.get(..root.len()) {
            if head.eq_ignore_ascii_case(&root) {
                let rest = full[root.len()..].trim_start_matches('\\').to_string();
                if !rest.is_empty() {
                    return rest;
                }
            }
        }
    }
    full
}

// Stored form: no drive letter, so a favorite keeps working on D:, E: or F:.
fn relative_stored(path: &Path, drive_root: &Path) -> PathBuf {
    PathBuf::from(relative_trimmed(path, drive_root))
}

// Compare form: same as the stored form, but Windows ignores letter case.
fn relative_key(path: &Path, drive_root: &Path) -> String {
    relative_trimmed(path, drive_root).to_lowercase()
}

fn detect_drive_root() -> PathBuf {
    let exe = env::current_exe().ok();

    // Walk up from the exe until a folder that holds the app library is found.
    if let Some(exe) = &exe {
        let mut probe = exe.parent().map(Path::to_path_buf);
        while let Some(dir) = probe {
            if dir.join("Scoop").is_dir() || dir.join("_PortableApps").is_dir() {
                return dir;
            }
            probe = dir.parent().map(Path::to_path_buf);
        }
    }

    // Otherwise use the root of the drive that holds the exe.
    if let Some(exe) = &exe {
        if let Some(prefix) = exe.components().next() {
            let root = PathBuf::from(format!("{}\\", prefix.as_os_str().to_string_lossy()));
            if root.is_dir() {
                return root;
            }
        }
    }

    if let Ok(dir) = env::current_dir() {
        if let Some(root) = dir.ancestors().last() {
            return root.to_path_buf();
        }
    }

    PathBuf::from(".")
}

// Favorites live next to the exe, so they travel with the drive.
fn config_path(drive_root: &Path) -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("launcher.json")))
        .unwrap_or_else(|| drive_root.join("launcher.json"))
}

fn load_config(path: &Path) -> Config {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_config(path: &Path, config: &Config) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(config)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(path, format!("{text}\n"))
}

const FONT_DIR: &str = "ui-fonts";

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"))
        .unwrap_or(false)
}

fn resolve_stored(text: &str, root: &Path) -> PathBuf {
    let path = PathBuf::from(text.replace('/', "\\"));
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

// Every .ttf and .otf in the Windows font folder. Read once, then reused.
fn system_fonts() -> Vec<PathBuf> {
    let dir = PathBuf::from(r"C:\Windows\Fonts");
    let mut fonts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_font_file(path))
        .collect();
    fonts.sort_by_key(|path| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    fonts
}

fn load_font_definitions(path: &Path) -> Option<egui::FontDefinitions> {
    let bytes = std::fs::read(path).ok()?;
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("user".to_owned(), egui::FontData::from_owned(bytes));
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "user".to_owned());
    Some(fonts)
}

fn category_key(category: &Category) -> &'static str {
    match category {
        Category::All => "all",
        Category::Favorites => "fav",
        Category::RustDev => "rust",
        Category::Creative => "creative",
        Category::TechDiag => "tech",
    }
}

fn category_from_edit(text: &str) -> Option<Category> {
    match text.trim().to_lowercase().as_str() {
        "all" => Some(Category::All),
        "rust" | "rustdev" | "dev" => Some(Category::RustDev),
        "creative" | "art" => Some(Category::Creative),
        "tech" | "techdiag" | "diag" => Some(Category::TechDiag),
        _ => None,
    }
}

const DONATE_URL: &str = "https://www.buymeacoffee.com/vibellm";
const DONATE_W: usize = 434;
const DONATE_H: usize = 100;
// Rendered from the Buy Me a Coffee button art by tools/donate.html.
const DONATE_RGBA: &[u8] = include_bytes!("../donate_434x100.rgba");

// Hand a URL to the default browser.
#[cfg(windows)]
fn open_url(url: &str) {
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let wide = |text: &str| -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let verb = wide("open");
    let target = wide(url);
    unsafe {
        ShellExecuteW(
            0,
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}

#[cfg(not(windows))]
fn open_url(_url: &str) {}

// Start a console program in its own window and keep the shell open after it ends.
fn open_in_terminal(exe: &Path) -> std::io::Result<()> {
    let work_dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Command::new("cmd")
        .arg("/K")
        .arg(exe)
        .current_dir(work_dir)
        .spawn()
        .map(|_| ())
}

// Windows returns this when an exe asks for an administrator token.
const ELEVATION_REQUIRED: i32 = 740;

// Build the parameter text for ShellExecuteW: quote only the arguments that need it.
fn quote_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains(' ') || arg.contains('"') || arg.is_empty() {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

// Start the exe through the UAC prompt. Windows asks the user for permission.
#[cfg(windows)]
fn launch_elevated(app: &AppEntry) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let wide = |text: &str| -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };

    let verb = wide("runas");
    let file = wide(&app.exe_path.to_string_lossy());
    let params = wide(&quote_args(&app.args));
    let directory = app
        .workdir
        .clone()
        .or_else(|| app.exe_path.parent().map(Path::to_path_buf))
        .map(|dir| wide(&dir.to_string_lossy()))
        .unwrap_or_else(|| wide(""));
    let dir_ptr = if directory.len() > 1 {
        directory.as_ptr()
    } else {
        std::ptr::null()
    };

    let code = unsafe {
        ShellExecuteW(
            0,
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            dir_ptr,
            1, // SW_SHOWNORMAL
        )
    };
    // ShellExecuteW returns a value above 32 on success.
    if code > 32 {
        Ok(())
    } else {
        Err(format!("Windows refused the administrator start (code {code})"))
    }
}

#[cfg(not(windows))]
fn launch_elevated(_app: &AppEntry) -> Result<(), String> {
    Err("administrator start is only handled on Windows".to_string())
}

// ---- apps.json manifest: handwritten tiles that the scanner cannot work out ----

#[derive(serde::Deserialize)]
struct Manifest {
    #[serde(default)]
    apps: Vec<AppSpec>,
}

// One app as written in apps.json. Unknown fields (url, version, ...) are ignored.
#[derive(serde::Deserialize)]
struct AppSpec {
    #[allow(dead_code)]
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    exe: Option<String>,
    /// A local page to open in the browser. Gives a tile without an exe.
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    workdir: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    min_os: Option<String>,
    #[serde(default)]
    arch: Option<String>,
}

// {root} becomes the drive root, so one manifest works on D:, E: or F:.
// "{root}/AI" also gives "D:\AI", not "D:/AI".
fn expand_root(text: &str, root: &Path) -> String {
    let root_text = root.to_string_lossy();
    let bare = root_text.trim_end_matches(['\\', '/']);
    let joined = format!("{bare}\\");
    let expanded = text
        .replace("{root}/", &joined)
        .replace("{root}\\", &joined)
        .replace("{root}", bare);
    // A value inside the drive gets Windows separators, so it is a real path.
    if expanded.starts_with(bare) {
        expanded.replace('/', "\\")
    } else {
        expanded
    }
}

fn resolve_path(text: &str, root: &Path) -> PathBuf {
    let path = PathBuf::from(expand_root(text, root).replace('/', "\\"));
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

// Manifest files: apps.json next to the launcher, plus one file per app in apps\.
fn manifest_files(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(exe_dir) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir);
    }
    if !dirs.iter().any(|dir| dir.as_path() == root) {
        dirs.push(root.to_path_buf());
    }

    let mut files: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let single = dir.join("apps.json");
        if single.is_file() && !files.contains(&single) {
            files.push(single);
        }
        let folder = dir.join("apps");
        if folder.is_dir() {
            for file in sorted_files(&folder) {
                let is_json = file
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.eq_ignore_ascii_case("json"))
                    .unwrap_or(false);
                if is_json && !files.contains(&file) {
                    files.push(file);
                }
            }
        }
    }
    files
}

fn load_manifest_specs(path: &Path) -> Vec<AppSpec> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return Vec::new(),
    };
    if let Ok(manifest) = serde_json::from_str::<Manifest>(&text) {
        if !manifest.apps.is_empty() {
            return manifest.apps;
        }
    }
    // A file in apps\ may also hold one bare app object.
    serde_json::from_str::<AppSpec>(&text)
        .map(|app| vec![app])
        .unwrap_or_default()
}

fn manifest_entry(spec: AppSpec, root: &Path) -> Option<AppEntry> {
    // Skip entries built for another OS or another CPU.
    if let Some(os) = &spec.min_os {
        if !["windows", "win", "win32", "any"]
            .iter()
            .any(|known| os.eq_ignore_ascii_case(known))
        {
            return None;
        }
    }
    if let Some(arch) = &spec.arch {
        let host = if cfg!(target_pointer_width = "64") {
            "x64"
        } else {
            "x86"
        };
        if !["any", "x86_64", host]
            .iter()
            .any(|known| arch.eq_ignore_ascii_case(known))
        {
            return None;
        }
    }

    let link = spec
        .link
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| expand_root(text, root));

    // A manifest tile must point at a real file: no guessing.
    let exe = spec
        .exe
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(|text| resolve_path(text, root))
        .filter(|path| path.is_file());
    let exe_path = match exe {
        Some(path) => path,
        None => {
            // A link tile has no exe, but still needs a stable key for pins and edits.
            let Some(_) = link.as_deref() else {
                return None;
            };
            let slug: String = spec
                .id
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            root.join("links").join(format!("{slug}.link"))
        }
    };

    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string();
    let name = spec.name.unwrap_or_else(|| match &link {
        Some(page) => page.clone(),
        None => prettify_name(&stem),
    });
    let category = spec
        .category
        .as_deref()
        .and_then(category_from_label)
        .unwrap_or_else(|| {
            classify_app(
                &stem.to_lowercase(),
                &exe_path.to_string_lossy().to_lowercase(),
            )
        });
    let rel_dir = if link.is_some() {
        "Opens in browser".to_string()
    } else {
        exe_path
            .parent()
            .and_then(|dir| dir.strip_prefix(root).ok())
            .map(|dir| dir.to_string_lossy().to_string())
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| ".".to_string())
    };

    Some(AppEntry {
        name,
        exe_path,
        category,
        rel_dir,
        args: spec.args.iter().map(|arg| expand_root(arg, root)).collect(),
        env: spec
            .env
            .iter()
            .map(|(key, value)| (key.clone(), expand_root(value, root)))
            .collect(),
        workdir: spec.workdir.as_deref().map(|dir| resolve_path(dir, root)),
        // Icons are pulled from an exe, so only .exe icon paths are used.
        icon_path: spec
            .icon
            .as_deref()
            .map(|icon| resolve_path(icon, root))
            .filter(|path| has_exe_ext(path)),
        tags: spec.tags,
        description: spec.description.unwrap_or_default(),
        link,
        terminal_tools: false,
    })
}

fn category_from_label(label: &str) -> Option<Category> {
    let lower = label.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|key| lower.contains(key));
    if has(&["rust", "dev", "code", "editor"]) {
        Some(Category::RustDev)
    } else if has(&["creative", "art", "design", "photo", "media", "audio", "3d"]) {
        Some(Category::Creative)
    } else if has(&[
        "diag", "tech", "system", "util", "security", "ai", "network",
    ]) {
        Some(Category::TechDiag)
    } else {
        None
    }
}

// Handwritten apps.json tiles win over the same exe found by the scan.
fn merge_manifest(mut apps: Vec<AppEntry>, root: &Path) -> Vec<AppEntry> {
    let mut manual: Vec<AppEntry> = Vec::new();
    for file in manifest_files(root) {
        for spec in load_manifest_specs(&file) {
            if let Some(entry) = manifest_entry(spec, root) {
                manual.push(entry);
            }
        }
    }
    if manual.is_empty() {
        return apps;
    }
    for entry in &manual {
        let key = path_key(&entry.exe_path);
        apps.retain(|app| path_key(&app.exe_path) != key);
    }
    apps.extend(manual);
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.rel_dir.cmp(&b.rel_dir))
    });
    apps
}

fn classify_app(lower_name: &str, lower_path: &str) -> Category {
    if lower_path.contains("rusttools")
        || [
            "zed", "lapce", "rustdesk", "czkawka", "krokiet", "oculante", "git",
        ]
        .iter()
        .any(|k| lower_name.contains(k))
    {
        Category::RustDev
    } else if lower_path.contains("artcreative")
        // The storytold "Craft" suite: PhotoCraft, LightCraft, WordCraft and the rest.
        || lower_name.ends_with("craft")
        || lower_name.contains("craft-anything")
        || lower_name.contains("craft-launcher")
        || [
            "krita",
            "pixelorama",
            "firealpaca",
            "medibang",
            "inkscape",
            "gimp",
            "blender",
            "libresprite",
        ]
        .iter()
        .any(|k| lower_name.contains(k))
    {
        Category::Creative
    } else {
        Category::TechDiag
    }
}

fn should_skip_exe(lower_name: &str, lower_path: &str) -> bool {
    // Command-line companions ("photocraft-cli") are not start-menu items.
    if lower_name.ends_with("-cli") || lower_name.ends_with("-mcp") {
        return true;
    }
    let noise = [
        "unins",
        "setup",
        "install",
        "update",
        "crashpad",
        "helper",
        "elevate",
        "console",
        "shim",
        "alertmail",
        "simpletreemaptestapp",
        "universaluninstaller",
        "7zfm", // keep 7zG / 7zFM if desired, skip CLI helpers
    ];
    if lower_path.contains("\\_downloads\\")
        || lower_path.contains("\\shims\\")
        || lower_path.contains("\\node_modules\\")
        || lower_path.contains("\\.git\\")
        || lower_path.contains("\\altexe\\")
    {
        return true;
    }
    // In Scoop, skip old version folders and only scan 'current'
    if lower_path.contains("\\scoop\\apps\\") && !lower_path.contains("\\current\\") {
        return true;
    }
    noise
        .iter()
        .any(|n| lower_name.starts_with(n) || lower_name.contains("crash"))
}

fn is_ignored_dir(lower_name: &str) -> bool {
    lower_name.starts_with('.')
        || [
            "scoop",
            "_portableapps",
            "$recycle.bin",
            "system volume information",
            "recovery",
            "config.msi",
            "cdiresource",
            "windows",
            "program files",
            "program files (x86)",
            "programdata",
            "users",
            "_downloads",
            "node_modules",
            "target",
            "portable_launcher",
        ]
        .iter()
        .any(|k| lower_name == *k)
}

fn normalize(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn scan_portable_apps(drive_root: &Path) -> Vec<AppEntry> {
    merge_manifest(scan_auto_apps(drive_root), drive_root)
}

fn scan_auto_apps(drive_root: &Path) -> Vec<AppEntry> {
    let mut found: Vec<AppEntry> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let own_exe = env::current_exe().ok();

    // 1. Scoop apps. 'current' is a junction, so links must be followed.
    let scoop_apps = drive_root.join("Scoop").join("apps");
    if scoop_apps.is_dir() {
        for app_dir in sorted_dirs(&scoop_apps) {
            let current = app_dir.join("current");
            let start = if current.is_dir() {
                current
            } else {
                app_dir.clone()
            };
            let label = file_label(&app_dir);
            if label.eq_ignore_ascii_case("scoop") {
                continue; // Scoop's own internals are not launch targets
            }
            collect_apps(&start, drive_root, &label, &own_exe, &mut found, &mut seen);
        }
    }

    // 2. Loose portable apps in _PortableApps\<folder>.
    let portable = drive_root.join("_PortableApps");
    if portable.is_dir() {
        for dir in sorted_dirs(&portable) {
            let label = file_label(&dir);
            if is_ignored_dir(&label.to_lowercase()) {
                continue;
            }
            collect_apps(&dir, drive_root, &label, &own_exe, &mut found, &mut seen);
        }
    }

    // 3. Any other app folder dropped on the drive root, so apps stay fully portable.
    for dir in sorted_dirs(drive_root) {
        let label = file_label(&dir);
        if is_ignored_dir(&label.to_lowercase()) {
            continue;
        }
        collect_apps(&dir, drive_root, &label, &own_exe, &mut found, &mut seen);
    }

    // 4. Single-file portable tools at the drive root.
    if let Ok(entries) = std::fs::read_dir(drive_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || !has_exe_ext(&path) || is_own_exe(&path, &own_exe) {
                continue;
            }
            if let Some(app) = make_entry(&path, drive_root, None) {
                push_unique(app, &mut found, &mut seen);
            }
        }
    }

    found.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.rel_dir.cmp(&b.rel_dir))
    });

    // One tile per app name. Keep the shallowest exe, so "zed.exe" wins over "bin\\zed.exe".
    let mut unique: std::collections::BTreeMap<String, AppEntry> = std::collections::BTreeMap::new();
    for app in found {
        let key = normalize(&app.name);
        let depth = app.exe_path.components().count();
        let replace = match unique.get(&key) {
            Some(existing) => depth < existing.exe_path.components().count(),
            None => true,
        };
        if replace {
            unique.insert(key, app);
        }
    }

    // Drop the 32-bit tool when the matching 64-bit build is there, e.g. Accesschk vs Accesschk64.
    let names: Vec<String> = unique.keys().cloned().collect();
    for key in names {
        if unique.contains_key(&format!("{}64", key)) {
            unique.remove(&key);
        }
    }

    unique.into_values().collect()
}

fn collect_apps(
    start: &Path,
    drive_root: &Path,
    label: &str,
    own_exe: &Option<PathBuf>,
    out: &mut Vec<AppEntry>,
    seen: &mut Vec<String>,
) {
    let mut candidates: Vec<AppEntry> = Vec::new();

    for entry in WalkDir::new(start)
        .max_depth(MAX_SCAN_DEPTH)
        .follow_links(true)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if !path.is_file() || !has_exe_ext(path) || is_own_exe(path, own_exe) {
            continue;
        }
        if let Some(app) = make_entry(path, drive_root, Some(label)) {
            candidates.push(app);
        }
    }

    // Prefer the exe that carries the app name, so support tools stay out of the grid.
    let want = normalize(label);

    let exact: Vec<AppEntry> = candidates
        .iter()
        .filter(|a| !want.is_empty() && normalize(&a.name) == want)
        .cloned()
        .collect();
    if !exact.is_empty() {
        for app in exact {
            push_unique(app, out, seen);
        }
        return;
    }

    let preferred: Vec<AppEntry> = candidates
        .iter()
        .filter(|a| !want.is_empty() && normalize(&a.name).starts_with(&want))
        .cloned()
        .collect();

    let chosen = if preferred.is_empty() {
        candidates
    } else {
        preferred
    };

    for app in chosen {
        push_unique(app, out, seen);
    }
}

fn make_entry(path: &Path, drive_root: &Path, label: Option<&str>) -> Option<AppEntry> {
    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string();
    let lower_name = file_stem.to_lowercase();
    let lower_path = path.to_string_lossy().to_lowercase();

    if should_skip_exe(&lower_name, &lower_path) {
        return None;
    }
    if is_console_exe(path) {
        return None;
    }

    let rel_dir = path
        .parent()
        .and_then(|p| p.strip_prefix(drive_root).ok())
        .map(|p| p.to_string_lossy().to_string())
        .filter(|p| !p.is_empty())
        .or_else(|| label.map(|l| l.to_string()))
        .unwrap_or_else(|| ".".to_string());

    Some(AppEntry {
        name: prettify_name(&file_stem),
        exe_path: path.to_path_buf(),
        category: classify_app(&lower_name, &lower_path),
        rel_dir,
        ..Default::default()
    })
}

fn push_unique(app: AppEntry, out: &mut Vec<AppEntry>, seen: &mut Vec<String>) {
    let key = app.exe_path.to_string_lossy().to_lowercase();
    if seen.contains(&key) {
        return;
    }
    seen.push(key);
    out.push(app);
}

// True when the exe is a console program (PE subsystem 3). It opens no window, so it
// does not belong in a start menu: clicking such a tile looks like nothing happened.
fn is_console_exe(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return false,
    };
    let mut dos = [0u8; 64];
    if file.read_exact(&mut dos).is_err() || &dos[0..2] != b"MZ" {
        return false;
    }
    let pe = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as u64;
    if file.seek(SeekFrom::Start(pe)).is_err() {
        return false;
    }
    let mut header = [0u8; 24];
    if file.read_exact(&mut header).is_err() || &header[0..4] != b"PE\0\0" {
        return false;
    }
    // The optional header follows the 24-byte COFF header; Subsystem sits 68 bytes in.
    let mut optional = [0u8; 70];
    if file.read_exact(&mut optional).is_err() {
        return false;
    }
    u16::from_le_bytes([optional[68], optional[69]]) == 3
}

fn has_exe_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("exe"))
        .unwrap_or(false)
}

fn is_own_exe(path: &Path, own_exe: &Option<PathBuf>) -> bool {
    if let Some(own) = own_exe {
        if own == path {
            return true;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if stem == "portable_launcher" || stem == "portablestart" {
            return true;
        }
    }
    false
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                Some(path)
            } else {
                None
            }
        })
        .collect();
    dirs.sort();
    dirs
}

fn sorted_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_file() {
                Some(path)
            } else {
                None
            }
        })
        .collect();
    files.sort();
    files
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

fn prettify_name(raw: &str) -> String {
    let mut chars = raw.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

// Pull the real Windows icon out of the exe, exactly as the Start Menu does.
#[cfg(windows)]
mod winicon {
    use eframe::egui;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn ExtractIconExW(
            file: *const u16,
            index: i32,
            large: *mut isize,
            small: *mut isize,
            count: u32,
        ) -> u32;
        fn DestroyIcon(icon: isize) -> i32;
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, dc: isize) -> i32;
        fn DrawIconEx(
            dc: isize,
            x: i32,
            y: i32,
            icon: isize,
            width: i32,
            height: i32,
            step: u32,
            brush: isize,
            flags: u32,
        ) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: isize) -> isize;
        fn CreateDIBSection(
            dc: isize,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut u8,
            section: isize,
            offset: u32,
        ) -> isize;
        fn SelectObject(dc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn DeleteDC(dc: isize) -> i32;
    }

    pub fn load_icon(path: &Path, size: u32) -> Option<egui::ColorImage> {
        let wide: Vec<u16> = OsStr::new(path.as_os_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut large: isize = 0;
        let count =
            unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large, std::ptr::null_mut(), 1) };
        if count == 0 || large == 0 {
            return None;
        }
        let image = unsafe { draw_icon(large, size) };
        unsafe { DestroyIcon(large) };
        image
    }

    unsafe fn draw_icon(icon: isize, size: u32) -> Option<egui::ColorImage> {
        let screen = GetDC(0);
        if screen == 0 {
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        let image = if dc == 0 { None } else { draw_into(dc, icon, size) };
        if dc != 0 {
            DeleteDC(dc);
        }
        ReleaseDC(0, screen);
        image
    }

    // Draw the icon into a 32-bit top-down bitmap: DrawIconEx blends it in with alpha.
    unsafe fn draw_into(dc: isize, icon: isize, size: u32) -> Option<egui::ColorImage> {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: size as i32,
                height: -(size as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };

        let mut bits: *mut u8 = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        if bitmap == 0 || bits.is_null() {
            return None;
        }

        let byte_count = (size as usize) * (size as usize) * 4;
        let old = SelectObject(dc, bitmap);
        std::ptr::write_bytes(bits, 0, byte_count);
        DrawIconEx(dc, 0, 0, icon, size as i32, size as i32, 0, 0, 0x0003);

        // Memory order is BGRA. Old icons have no alpha channel: keep drawn pixels opaque.
        let raw = std::slice::from_raw_parts(bits, byte_count);
        let has_alpha = raw.chunks_exact(4).any(|px| px[3] != 0);
        let pixels = raw
            .chunks_exact(4)
            .map(|px| {
                let alpha = if has_alpha {
                    px[3]
                } else if px[0] | px[1] | px[2] != 0 {
                    255
                } else {
                    0
                };
                egui::Color32::from_rgba_premultiplied(px[2], px[1], px[0], alpha)
            })
            .collect();

        SelectObject(dc, old);
        DeleteObject(bitmap);

        Some(egui::ColorImage {
            size: [size as usize, size as usize],
            pixels,
        })
    }
}

#[cfg(not(windows))]
mod winicon {
    use eframe::egui;
    use std::path::Path;

    pub fn load_icon(_path: &Path, _size: u32) -> Option<egui::ColorImage> {
        None
    }
}

// One card look for app tiles and for the Sysinternals group tile.
fn card_background(ui: &mut egui::Ui, palette: Palette) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(TILE_SIZE, egui::Sense::hover());
    let (fill, border) = if ui.rect_contains_pointer(rect) {
        (palette.tile_hover, palette.accent)
    } else {
        (palette.tile, palette.tile_border)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::Rounding::same(10.0), fill);
    painter.rect_stroke(
        rect,
        egui::Rounding::same(10.0),
        egui::Stroke::new(1.0_f32, border),
    );
    rect
}

// Sysinternals ships about 80 tools in one folder. Browsing shows them as one tile.
fn is_sysinternals(app: &AppEntry) -> bool {
    path_key(&app.exe_path).contains("\\sysinternals\\")
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum GridCell<'a> {
    App(&'a AppEntry),
    Sysinternals(usize),
}

// The tools stay in the app list, so a search still finds and launches them.
fn grid_cells<'a>(listed: &[&'a AppEntry], grouped: bool, open: bool) -> Vec<GridCell<'a>> {
    let count = listed.iter().filter(|a| is_sysinternals(a)).count();
    if !grouped || count == 0 {
        return listed.iter().map(|a| GridCell::App(a)).collect();
    }
    let mut cells = Vec::with_capacity(listed.len());
    let mut group_placed = false;
    for app in listed {
        if is_sysinternals(app) {
            if open {
                cells.push(GridCell::App(app));
            } else if !group_placed {
                cells.push(GridCell::Sysinternals(count));
                group_placed = true;
            }
        } else {
            cells.push(GridCell::App(app));
        }
    }
    if open {
        cells.push(GridCell::Sysinternals(count));
    }
    cells
}

fn group_tile(ui: &mut egui::Ui, count: usize, open: bool, palette: Palette) -> bool {
    let rect = card_background(ui, palette);
    let body = rect.shrink2(egui::vec2(10.0, 10.0));
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(body.left(), body.center().y - 16.0),
        egui::vec2(32.0, 32.0),
    );
    {
        let painter = ui.painter();
        painter.rect_filled(
            icon_rect,
            egui::Rounding::same(4.0),
            palette.tile_border,
        );
        painter.text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            "▤",
            egui::FontId::proportional(16.0),
            painter.ctx().style().visuals.text_color(),
        );
        painter.text(
            egui::pos2(icon_rect.right() + 9.0, body.top() + 9.0),
            egui::Align2::LEFT_TOP,
            "Sysinternals",
            egui::FontId::proportional(13.5),
            egui::Color32::from_gray(235),
        );
        painter.text(
            egui::pos2(icon_rect.right() + 9.0, body.top() + 29.0),
            egui::Align2::LEFT_TOP,
            format!("{} tools · {}", count, if open { "collapse" } else { "expand" }),
            egui::FontId::proportional(10.0),
            egui::Color32::from_gray(150),
        );
    }

    let response = ui.interact(
        rect,
        ui.id().with("sysinternals_group"),
        egui::Sense::click(),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hint = if open {
        format!("Hide the {count} Sysinternals tools")
    } else {
        format!("Show the {count} Sysinternals tools")
    };
    response.on_hover_text(hint).clicked()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TileAction {
    None,
    Launch,
    TogglePin,
}

// What the right-click menu of a tile asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum TileMenu {
    Edit,
    Hide,
}

// The launch area and the star button must not overlap, so one click does one thing.
fn tile_rects(rect: egui::Rect) -> (egui::Rect, egui::Rect) {
    let inner = rect.shrink2(egui::vec2(10.0, 10.0));
    let star = egui::Rect::from_center_size(
        egui::pos2(inner.right() - 8.0, inner.top() + 8.0),
        egui::vec2(18.0, 18.0),
    );
    let launch = egui::Rect::from_min_max(
        inner.min,
        egui::pos2(star.left() - 6.0, inner.bottom()),
    );
    (launch, star)
}

fn app_tile(
    ui: &mut egui::Ui,
    app: &AppEntry,
    icon: Option<&egui::TextureHandle>,
    pinned: bool,
    menu: &mut Option<TileMenu>,
    palette: Palette,
) -> TileAction {
    let rect = card_background(ui, palette);
    let (launch_rect, star_rect) = tile_rects(rect);

    // Real exe icon, or a placeholder when the file has none.
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(launch_rect.left(), launch_rect.center().y - 16.0),
        egui::vec2(32.0, 32.0),
    );
    match icon {
        Some(texture) => {
            ui.painter().image(
                texture.id(),
                icon_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => {
            let painter = ui.painter();
            painter.rect_filled(
                icon_rect,
                egui::Rounding::same(4.0),
                egui::Color32::from_rgb(70, 74, 84),
            );
            painter.text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                "▣",
                egui::FontId::proportional(16.0),
                egui::Color32::LIGHT_GRAY,
            );
        }
    }

    let text_rect = egui::Rect::from_min_max(
        egui::pos2(icon_rect.right() + 9.0, launch_rect.top()),
        egui::pos2(launch_rect.right(), launch_rect.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    text_ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
    text_ui.add_space(9.0);
    text_ui.add(
        egui::Label::new(egui::RichText::new(&app.name).strong().size(13.5))
            .truncate()
            .selectable(false),
    );
    let subtitle = if app.description.is_empty() {
        app.rel_dir.as_str()
    } else {
        app.description.as_str()
    };
    text_ui.add(
        egui::Label::new(egui::RichText::new(subtitle).weak().size(10.0))
            .truncate()
            .selectable(false),
    );

    let star = ui.put(
        star_rect,
        egui::Button::new(
            egui::RichText::new(if pinned { "★" } else { "☆" })
                .size(15.0)
                .color(if pinned {
                    egui::Color32::from_rgb(250, 204, 21)
                } else {
                    egui::Color32::from_rgb(130, 135, 145)
                }),
        )
        .frame(false),
    );

    let launch = ui.interact(
        launch_rect,
        ui.id().with(("launch", path_key(&app.exe_path))),
        egui::Sense::click(),
    );
    if launch.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    launch.clone().on_hover_text(match &app.link {
        Some(page) => page.clone(),
        None => app.exe_path.display().to_string(),
    });
    launch.context_menu(|ui| {
        if ui.button("✎  Edit name and description").clicked() {
            *menu = Some(TileMenu::Edit);
            ui.close_menu();
        }
        if ui.button("🗑  Remove from this list").clicked() {
            *menu = Some(TileMenu::Hide);
            ui.close_menu();
        }
    });

    if star.clicked() {
        TileAction::TogglePin
    } else if launch.clicked() {
        TileAction::Launch
    } else {
        TileAction::None
    }
}

// ---- Packages: a thin front end for the Scoop copy on the drive ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum PkgTab {
    Installed,
    Add,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PkgTask {
    Install,
    Uninstall,
    UpdateOne,
    UpdateAll,
    Check,
    Search,
}

impl PkgTask {
    fn label(self) -> &'static str {
        match self {
            PkgTask::Install => "Install",
            PkgTask::Uninstall => "Remove",
            PkgTask::UpdateOne => "Update",
            PkgTask::UpdateAll => "Update all",
            PkgTask::Check => "Check for updates",
            PkgTask::Search => "Search",
        }
    }
}

enum PkgMsg {
    Output(String),
    // Search hits found by reading the bucket manifests directly (name, bucket).
    Found(Vec<(String, String)>),
    Done(i32),
}

struct PkgJob {
    rx: std::sync::mpsc::Receiver<PkgMsg>,
    task: PkgTask,
    subject: String,
    text: String,
    found: Option<Vec<(String, String)>>,
}

fn scoop_cmd(root: &Path) -> PathBuf {
    root.join("Scoop").join("shims").join("scoop.cmd")
}

// App names come from our own lists, but keep them command-line safe anyway.
fn is_scoop_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

// A search term may hold letters, digits, spaces, dots and dashes only.
fn clean_query(text: &str) -> Option<String> {
    let query = text.trim();
    if query.is_empty() {
        return None;
    }
    let ok = query
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if ok {
        Some(query.to_string())
    } else {
        None
    }
}

// 1.10.0 counts as newer than 1.9.9, which plain text order gets wrong.
fn version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let split = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (a, b) = (split(left), split(right));
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).map(String::as_str).unwrap_or("0");
        let y = b.get(i).map(String::as_str).unwrap_or("0");
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(n), Ok(m)) => n.cmp(&m),
            _ => x.cmp(y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

fn scoop_installed(root: &Path) -> Vec<(String, String)> {
    let dir = root.join("Scoop").join("apps");
    let mut out: Vec<(String, String)> = Vec::new();
    for entry in sorted_dirs(&dir) {
        let Some(name) = entry.file_name().and_then(|n| n.to_str()).map(str::to_lowercase) else {
            continue;
        };
        if name == "scoop" {
            continue;
        }
        let mut versions: Vec<String> = sorted_dirs(&entry)
            .into_iter()
            .filter_map(|path| path.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .filter(|name| name != "current")
            .collect();
        versions.sort_by(|a, b| version_cmp(a, b));
        out.push((name, versions.pop().unwrap_or_default()));
    }
    out
}

// Scoop colours its table headers even when the output goes to a pipe.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

// One data row of a Scoop table, as words. Names and versions have no spaces,
// so this keeps a long name apart from its version.
fn scoop_rows(text: &str) -> Vec<Vec<String>> {
    let clean = strip_ansi(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut in_table = false;
    for line in clean.lines() {
        let trimmed = line.trim();
        if !in_table {
            if trimmed.starts_with("Name") {
                in_table = true;
            }
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.starts_with("Name")
            || trimmed.starts_with("WARN")
            || trimmed.starts_with("Results")
        {
            continue;
        }
        let tokens: Vec<String> = trimmed.split_whitespace().map(str::to_string).collect();
        if !tokens.is_empty() {
            rows.push(tokens);
        }
    }
    rows
}

// A version starts with a digit and has no punctuation other than . - _ + ~
fn looks_like_version(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '~'))
}

// Rows of "scoop status": name, installed version, latest version.
fn parse_scoop_updates(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for row in scoop_rows(text) {
        if row.len() < 3 {
            continue;
        }
        let (name, installed, latest) = (&row[0], &row[1], &row[2]);
        if !is_scoop_name(name)
            || !looks_like_version(installed)
            || !looks_like_version(latest)
            || !version_cmp(installed, latest).is_lt()
            || out.iter().any(|(known, _, _)| known == name)
        {
            continue;
        }
        out.push((name.clone(), installed.clone(), latest.clone()));
    }
    out
}

// Rows of "scoop search": name, version, source bucket, binaries.
// PowerShell does not always format the objects as a table when stdout is a
// pipe (pwsh prints "@{Name=firefox; Version=...; Source=extras; ...}"), which
// used to make every search come back empty. Handle both shapes.
fn parse_scoop_search(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let clean = strip_ansi(text);
    for line in clean.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("@{") {
            let mut name = None;
            let mut bucket = String::new();
            for field in rest.split(';') {
                let Some((key, value)) = field.split_once('=') else {
                    continue;
                };
                let value = value.trim().trim_end_matches('}').trim();
                match key.trim() {
                    "Name" => name = Some(value.to_string()),
                    "Source" => bucket = value.to_string(),
                    _ => {}
                }
            }
            if let Some(name) = name {
                push_found(&mut out, name, bucket);
            }
        }
    }
    for row in scoop_rows(&clean) {
        let Some(name) = row.first() else {
            continue;
        };
        // Current Scoop prints Name, Version, Source, Binaries; older builds
        // printed Name, Source. A version column starts with a digit.
        let bucket = match row.get(2) {
            Some(source) if row.get(1).is_some_and(|v| looks_like_version(v)) => {
                source.clone()
            }
            _ => String::new(),
        };
        push_found(&mut out, name.clone(), bucket);
    }
    out
}

fn push_found(out: &mut Vec<(String, String)>, name: String, bucket: String) {
    if !is_scoop_name(&name)
        || name.eq_ignore_ascii_case("name")
        || out.iter().any(|(known, _)| known.eq_ignore_ascii_case(&name))
    {
        return;
    }
    out.push((name, bucket));
}

// Search the bucket manifests on disk, the way `scoop search` itself does:
// an app matches when the query hits its name, or a binary it ships. Reading
// the manifests directly avoids depending on Scoop's PowerShell formatting,
// git, or the network, and the manifests are always in the release package.
//
// Returns None when there is no local bucket to search (the caller then falls
// back to `scoop search`, which can also ask known remote buckets). An empty
// Vec means the buckets were searched and nothing matched.
fn search_scoop_buckets(root: &Path, query: &str) -> Option<Vec<(String, String)>> {
    let buckets_dir = root.join("Scoop").join("buckets");
    let mut buckets = sorted_dirs(&buckets_dir);
    if buckets.is_empty() {
        return None;
    }
    // main/extras first, then the rest alphabetically, like scoop's own order.
    let rank = |path: &PathBuf| {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_lowercase();
        match name.as_str() {
            "main" => 0,
            "extras" => 1,
            _ => 2,
        }
    };
    buckets.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));

    let needle = query.trim().to_lowercase();
    let terms: Vec<String> = needle.split_whitespace().map(str::to_string).collect();
    if terms.is_empty() {
        return Some(Vec::new());
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for bucket_path in &buckets {
        let Some(bucket) = bucket_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Manifests live in <bucket>\bucket; fall back to the bucket root.
        let nested = bucket_path.join("bucket");
        let dir = if nested.is_dir() {
            nested
        } else {
            bucket_path.clone()
        };
        for entry in walkdir::WalkDir::new(&dir)
            .max_depth(2)
            .sort_by_file_name()
            .into_iter()
            .flatten()
        {
            let path = entry.path();
            if !path.is_file()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
                continue;
            };
            if out.iter().any(|(known, _)| known.eq_ignore_ascii_case(name)) {
                continue;
            }
            let lowered = name.to_lowercase();
            let by_name = lowered.contains(&needle)
                || terms.iter().all(|term| lowered.contains(term));
            if by_name || manifest_bin_matches(path, &terms) {
                out.push((name.to_string(), bucket.to_string()));
                if out.len() >= 500 {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

// True when a manifest ships a binary whose name the query hits. Only the
// "bin" section is looked at, so a word in the description does not match.
fn manifest_bin_matches(path: &Path, terms: &[String]) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    use std::io::Read;
    let mut content = String::new();
    if file.take(512 * 1024).read_to_string(&mut content).is_err() {
        return false;
    }
    let lowered = content.to_lowercase();
    let Some(start) = lowered.find("\"bin\"") else {
        return false;
    };
    let section = &lowered[start..];
    // The bin value is a string or an array (of strings or pairs). Scan to its
    // end instead of guessing from indentation, so later keys never match.
    let Some(value_start) = section.find(':').map(|pos| pos + 1) else {
        return false;
    };
    let value = section[value_start..].trim_start();
    let end = if let Some(rest) = value.strip_prefix('[') {
        // Find the matching bracket; nested pairs are one level deep.
        let mut depth = 1usize;
        let mut close = rest.len();
        for (index, ch) in rest.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        close = index + ch.len_utf8();
                        break;
                    }
                }
                _ => {}
            }
        }
        value.len() - rest.len() + close
    } else if value.starts_with('"') {
        value[1..]
            .find('"')
            .map(|pos| pos + 2)
            .unwrap_or(value.len())
    } else {
        0
    };
    terms.iter().all(|term| value[..end].contains(term))
}

impl PortableLauncher {
    fn refresh_pkg_apps(&mut self) {
        self.pkg_apps = scoop_installed(&self.drive_root);
    }

    fn start_pkg_job(&mut self, task: PkgTask, subject: String, line: String) {
        if self.pkg_job.is_some() {
            return;
        }
        let root = self.drive_root.clone();
        let scoop = scoop_cmd(&root);
        let (tx, rx) = std::sync::mpsc::channel();
        let thread_subject = subject.clone();
        std::thread::spawn(move || {
            // Search reads the bucket manifests on disk first: it needs no
            // PowerShell formatting, git, or network. `scoop search` is only
            // the fallback when there is no local bucket at all.
            if task == PkgTask::Search {
                if let Some(found) = search_scoop_buckets(&root, &thread_subject) {
                    let _ = tx.send(PkgMsg::Found(found));
                    let _ = tx.send(PkgMsg::Done(0));
                    return;
                }
            }
            let mut cmd = Command::new("cmd");
            cmd.arg("/C");
            // The root can hold a space, so quote the scoop path.
            cmd.arg(format!("\"{}\" {}", scoop.display(), line));
            cmd.current_dir(root.join("Scoop"));
            cmd.env("SCOOP", root.join("Scoop"));
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            match cmd.output() {
                Ok(out) => {
                    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
                    text.push('\n');
                    text.push_str(&String::from_utf8_lossy(&out.stderr));
                    let _ = tx.send(PkgMsg::Output(text));
                    let _ = tx.send(PkgMsg::Done(out.status.code().unwrap_or(-1)));
                }
                Err(e) => {
                    let _ = tx.send(PkgMsg::Output(format!("Could not start scoop: {e}")));
                    let _ = tx.send(PkgMsg::Done(-1));
                }
            }
        });
        self.pkg_note = format!("{}...", task.label());
        self.pkg_job = Some(PkgJob {
            rx,
            task,
            subject,
            text: String::new(),
            found: None,
        });
    }

    fn poll_pkg_job(&mut self, ctx: &egui::Context) {
        let Some(mut job) = self.pkg_job.take() else {
            return;
        };
        let mut done: Option<i32> = None;
        loop {
            match job.rx.try_recv() {
                Ok(PkgMsg::Output(text)) => job.text.push_str(&text),
                Ok(PkgMsg::Found(found)) => job.found = Some(found),
                Ok(PkgMsg::Done(code)) => {
                    done = Some(code);
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done = Some(-1);
                    break;
                }
            }
        }
        if done.is_none() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            self.pkg_job = Some(job);
            return;
        }
        let code = done.unwrap_or(-1);
        for line in job.text.lines() {
            let line = line.trim_end();
            if !line.is_empty() {
                self.pkg_log.push(line.to_string());
            }
        }
        if self.pkg_log.len() > 300 {
            let cut = self.pkg_log.len() - 300;
            self.pkg_log.drain(0..cut);
        }
        match job.task {
            PkgTask::Check => {
                self.pkg_updates = parse_scoop_updates(&job.text);
                self.pkg_note = if code != 0 {
                    format!("Check failed (exit {code}). See the log.")
                } else if self.pkg_updates.is_empty() {
                    "Everything is up to date.".to_string()
                } else {
                    format!("{} update(s) available.", self.pkg_updates.len())
                };
            }
            PkgTask::Search => {
                // Disk results win; the parsed `scoop search` output is the
                // fallback used when no local bucket could be read.
                self.pkg_found = match job.found {
                    Some(found) => found,
                    None => parse_scoop_search(&job.text),
                };
                self.pkg_note = if self.pkg_found.is_empty() && code != 0 {
                    format!("Search failed (exit {code}). See the log.")
                } else if self.pkg_found.is_empty() {
                    format!("No matches for \"{}\".", job.subject)
                } else {
                    format!("{} result(s) for \"{}\".", self.pkg_found.len(), job.subject)
                };
            }
            PkgTask::Install | PkgTask::Uninstall | PkgTask::UpdateOne | PkgTask::UpdateAll => {
                self.pkg_note = if code == 0 {
                    format!("{} done: {}", job.task.label(), job.subject)
                } else {
                    format!("{} failed for {}. See the log.", job.task.label(), job.subject)
                };
                if code == 0 {
                    match job.task {
                        // Every row was updated, so no marker stays behind.
                        PkgTask::UpdateAll => self.pkg_updates.clear(),
                        _ => self.pkg_updates.retain(|(name, _, _)| name != &job.subject),
                    }
                    if job.task == PkgTask::Uninstall {
                        // Drop favorites that point into the removed app folder.
                        let prefix = format!("scoop\\apps\\{}\\", job.subject.to_lowercase());
                        let root = self.drive_root.clone();
                        self.pinned.retain(|path| {
                            let stored = relative_stored(path, &root)
                                .to_string_lossy()
                                .to_lowercase();
                            !stored.starts_with(&prefix)
                        });
                        self.save_state();
                    }
                }
                // New or removed apps change the tiles; reload them without moving the focus.
                self.apps = scan_portable_apps(&self.drive_root);
                self.apply_config();
                self.icons.clear();
                self.refresh_pkg_apps();
            }
        }
    }

    // Write a new apps.json entry for an exe that the scan does not know.
    fn add_manifest_entry(&mut self) {
        let path = PathBuf::from(self.add_path.trim());
        if !path.is_file() {
            self.pkg_note = "That file does not exist.".to_string();
            return;
        }
        // A portable entry must stay on this drive.
        if !path.starts_with(&self.drive_root) {
            self.pkg_note = "The file must be on this drive.".to_string();
            return;
        }
        let rel = relative_trimmed(&path, &self.drive_root).replace('\\', "/");
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("app")
            .to_string();
        let name = if self.add_name.trim().is_empty() {
            prettify_name(&stem)
        } else {
            self.add_name.trim().to_string()
        };
        let id: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let manifest = self.drive_root.join("apps.json");
        let mut root: serde_json::Value = std::fs::read_to_string(&manifest)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| serde_json::json!({ "$schema": "launcher-manifest-v1", "apps": [] }));
        let Some(apps) = root.get_mut("apps").and_then(|value| value.as_array_mut()) else {
            self.pkg_note = "apps.json has no \"apps\" list.".to_string();
            return;
        };
        let known = apps.iter().any(|entry| {
            entry
                .get("exe")
                .and_then(|value| value.as_str())
                .map(|exe| exe.replace('\\', "/").eq_ignore_ascii_case(&rel))
                .unwrap_or(false)
        });
        if known {
            self.pkg_note = format!("{name} is already in apps.json.");
            return;
        }
        apps.push(serde_json::json!({
            "id": id,
            "name": name,
            "exe": rel,
            "portable": true
        }));
        let write = serde_json::to_string_pretty(&root)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(&manifest, text).map_err(|e| e.to_string()));
        match write {
            Ok(()) => {
                self.pkg_note = format!("Added {name}.");
                self.add_path.clear();
                self.add_name.clear();
                self.apps = scan_portable_apps(&self.drive_root);
                self.apply_config();
                self.icons.clear();
            }
            Err(e) => self.pkg_note = format!("Could not write apps.json: {e}"),
        }
    }

    // The six TUI tools are console programs, so the scan keeps them out of the
    // grid. One tile opens this picker instead and starts the chosen tool.
    fn terminal_window(&mut self, ctx: &egui::Context) {
        if !self.terminal_open {
            return;
        }
        let mut open = true;
        let tools: [(&str, &str, &str); 6] = [
            ("trippy", "trip.exe", "Traceroute and ping, live TUI"),
            ("gping", "gping.exe", "Ping with an inline graph"),
            ("bottom", "btm.exe", "Process and system monitor"),
            ("dust", "dust.exe", "Disk usage as a tree"),
            ("dua", "dua.exe", "Disk usage with a delete TUI"),
            ("fastfetch", "fastfetch.exe", "System information"),
        ];
        egui::Window::new("Terminal tools")
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .default_width(470.0)
            .show(ctx, |ui| {
                ui.weak("Each tool opens in its own console window. Type q or press Ctrl+C to quit.");
                ui.add_space(6.0);
                for (name, file, about) in tools {
                    let exe = self
                        .drive_root
                        .join("Scoop")
                        .join("apps")
                        .join(name)
                        .join("current")
                        .join(file);
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [70.0, 18.0],
                            egui::Label::new(egui::RichText::new(name).strong()),
                        );
                        ui.weak(about);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(exe.is_file(), egui::Button::new("Open").small())
                                .clicked()
                            {
                                match open_in_terminal(&exe) {
                                    Ok(()) => self.status = format!("Opened {name}"),
                                    Err(e) => {
                                        self.status = format!("Could not open {name}: {e}")
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
                ui.separator();
                if ui.button("Open a shell in Scoop\\shims").clicked() {
                    let shell = self.drive_root.join("Scoop").join("shims");
                    match Command::new("cmd").current_dir(&shell).spawn() {
                        Ok(_) => self.status = "Opened a shell in Scoop\\shims".to_string(),
                        Err(e) => self.status = format!("Could not open a shell: {e}"),
                    }
                }
            });
        self.terminal_open = open;
    }

    fn packages_window(&mut self, ctx: &egui::Context) {
        if !self.packages_open {
            return;
        }
        let mut open = true;
        let idle = self.pkg_job.is_none();
        let scoop = scoop_cmd(&self.drive_root);
        let mut action: Option<(PkgTask, String, String)> = None;

        egui::Window::new("📦 Packages")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(700.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.pkg_tab == PkgTab::Installed, "Installed")
                        .clicked()
                    {
                        self.pkg_tab = PkgTab::Installed;
                    }
                    if ui
                        .selectable_label(self.pkg_tab == PkgTab::Add, "Add apps")
                        .clicked()
                    {
                        self.pkg_tab = PkgTab::Add;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!(
                            "{} Scoop apps on {}",
                            self.pkg_apps.len(),
                            self.drive_root.display()
                        ));
                    });
                });
                ui.separator();

                if self.pkg_tab == PkgTab::Installed {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(idle, egui::Button::new("🔄 Check for updates"))
                            .on_hover_text("Refreshes the buckets first. This can take a minute.")
                            .clicked()
                        {
                            action = Some((
                                PkgTask::Check,
                                String::new(),
                                format!("update; \"{}\" status", scoop.display()),
                            ));
                        }
                        if ui
                            .add_enabled(idle, egui::Button::new("⬆ Update all"))
                            .clicked()
                        {
                            action = Some((PkgTask::UpdateAll, "all".to_string(), "update *".to_string()));
                        }
                        if ui.add_enabled(idle, egui::Button::new("Refresh list")).clicked() {
                            self.refresh_pkg_apps();
                        }
                    });

                    ui.add_space(4.0);
                    if !self.pkg_note.is_empty() {
                        ui.horizontal(|ui| {
                            if !idle {
                                ui.spinner();
                            }
                            ui.label(&self.pkg_note);
                        });
                    }

                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("pkg_list")
                        .max_height(340.0)
                        .show(ui, |ui| {
                            let updates = self.pkg_updates.clone();
                            for (name, version) in self.pkg_apps.clone() {
                                let latest = updates
                                    .iter()
                                    .find(|(known, _, _)| known == &name)
                                    .map(|(_, _, latest)| latest.clone());
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [190.0, 18.0],
                                        egui::Label::new(egui::RichText::new(&name).strong())
                                            .truncate(),
                                    );
                                    ui.weak(&version);
                                    if let Some(latest) = &latest {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(250, 204, 21),
                                            format!("→ {latest}"),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add_enabled(idle, egui::Button::new("Remove").small())
                                                .clicked()
                                            {
                                                self.pkg_pending = Some(name.clone());
                                            }
                                            if latest.is_some()
                                                && ui
                                                    .add_enabled(
                                                        idle,
                                                        egui::Button::new("Update").small(),
                                                    )
                                                    .clicked()
                                            {
                                                action = Some((
                                                    PkgTask::UpdateOne,
                                                    name.clone(),
                                                    format!("update {name}"),
                                                ));
                                            }
                                        },
                                    );
                                });
                            }
                        });

                    if let Some(name) = self.pkg_pending.clone() {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(248, 113, 113),
                                format!("Remove {name}? This deletes its folder."),
                            );
                            if ui.button("Yes, remove").clicked() {
                                action = Some((
                                    PkgTask::Uninstall,
                                    name.clone(),
                                    format!("uninstall {name}"),
                                ));
                                self.pkg_pending = None;
                            }
                            if ui.button("Cancel").clicked() {
                                self.pkg_pending = None;
                            }
                        });
                    }
                } else {
                    ui.label(egui::RichText::new("INSTALL FROM SCOOP").strong().small());
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.pkg_search)
                                .desired_width(260.0)
                                .hint_text("e.g. firefox"),
                        );
                        let go = ui.add_enabled(idle, egui::Button::new("Search")).clicked()
                            || (resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                        if go {
                            match clean_query(&self.pkg_search) {
                                Some(term) => {
                                    action = Some((
                                        PkgTask::Search,
                                        term.clone(),
                                        format!("search {term}"),
                                    ));
                                }
                                None => {
                                    self.pkg_note =
                                        "Use letters, numbers, dots, dashes or spaces only."
                                            .to_string();
                                }
                            }
                        }
                    });
                    if !self.pkg_note.is_empty() {
                        ui.horizontal(|ui| {
                            if !idle {
                                ui.spinner();
                            }
                            ui.weak(&self.pkg_note);
                        });
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("pkg_found")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (name, bucket) in self.pkg_found.clone() {
                                ui.horizontal(|ui| {
                                    ui.monospace(&name);
                                    if !bucket.is_empty() {
                                        ui.weak(&bucket);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add_enabled(idle, egui::Button::new("Install").small())
                                                .clicked()
                                            {
                                                action = Some((
                                                    PkgTask::Install,
                                                    name.clone(),
                                                    format!("install {name}"),
                                                ));
                                            }
                                        },
                                    );
                                });
                            }
                        });

                    ui.separator();
                    ui.label(egui::RichText::new("ADD A LOCAL APP").strong().small());
                    ui.horizontal(|ui| {
                        ui.label("Exe:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.add_path)
                                .desired_width(420.0)
                                .hint_text("D:\\_PortableApps\\Tool\\tool.exe"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Name:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.add_name)
                                .desired_width(200.0)
                                .hint_text("Tool"),
                        );
                        if ui.button("Add tile").clicked() {
                            self.add_manifest_entry();
                        }
                    });
                    ui.weak(format!(
                        "The entry is written to {}.",
                        self.drive_root.join("apps.json").display()
                    ));
                }

                ui.separator();
                ui.label(egui::RichText::new("LOG").strong().small());
                egui::ScrollArea::vertical()
                    .id_salt("pkg_log")
                    .max_height(110.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.pkg_log {
                            ui.label(egui::RichText::new(line).monospace().size(11.0));
                        }
                    });
            });

        self.packages_open = open;
        if let Some((task, subject, line)) = action {
            self.start_pkg_job(task, subject, line);
        }
    }
}

impl eframe::App for PortableLauncher {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Dark or light visuals, tinted by the chosen accent.
        let palette = self.palette();
        let mut visuals = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.window_rounding = egui::Rounding::same(12.0);
        // Panels and fields take the navy from the icon.
        visuals.panel_fill = palette.panel;
        visuals.window_fill = palette.panel;
        visuals.extreme_bg_color = palette.field;
        visuals.faint_bg_color = palette.bar;
        visuals.window_stroke = egui::Stroke::new(1.0_f32, palette.tile_border);
        visuals.widgets.noninteractive.bg_fill = palette.bar;
        visuals.widgets.inactive.bg_fill = palette.tile;
        visuals.widgets.inactive.weak_bg_fill = palette.tile;
        visuals.widgets.hovered.bg_fill = palette.tile_hover;
        visuals.widgets.hovered.weak_bg_fill = palette.tile_hover;
        visuals.widgets.active.bg_fill = palette.accent;
        visuals.widgets.active.weak_bg_fill = palette.accent;
        visuals.selection.bg_fill = palette.accent;
        let accent_luma = (palette.accent.r() as f32 * 0.2126
            + palette.accent.g() as f32 * 0.7152
            + palette.accent.b() as f32 * 0.0722)
            / 255.0;
        visuals.selection.stroke = egui::Stroke::new(
            1.0_f32,
            if accent_luma > 0.68 {
                egui::Color32::BLACK
            } else {
                egui::Color32::WHITE
            },
        );
        visuals.hyperlink_color = palette.accent;
        ctx.set_visuals(visuals);

        if self.fonts_dirty {
            self.fonts_dirty = false;
            self.apply_font(ctx);
        }
        self.take_dropped_font(ctx);
        self.poll_pkg_job(ctx);

        let filtered = self.matches();

        // Enter launches the top match. Handled before the widgets, so the search box cannot eat the key.
        // Enter launches the top match, but not while the Packages window is open.
        if !self.packages_open && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(top) = filtered.first() {
                self.launch(top);
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
        }

        for app in &filtered {
            self.ensure_icon(ctx, app);
        }

        // Top Search Bar (Start Menu Header)
        egui::TopBottomPanel::top("top_search")
            .exact_height(52.0)
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.heading(egui::RichText::new("⚙").color(palette.accent));
                    ui.heading("Portable Start");
                    ui.add_space(12.0);
                    // The buttons sit on the right; the search box fills the space that is left.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("🔄 Rescan").clicked() {
                            self.rescan();
                        }
                        if ui
                            .button("⚙")
                            .on_hover_text("Settings: theme, mode and font")
                            .clicked()
                        {
                            self.settings_open = true;
                        }
                        if ui
                            .button("📦")
                            .on_hover_text("Packages: install, remove and update apps")
                            .clicked()
                        {
                            self.packages_open = true;
                            self.refresh_pkg_apps();
                        }
                        let width = ui.available_width().max(120.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text("Type to search apps (Press Enter to launch top match)...")
                                .desired_width(width),
                        );
                        if self.focus_search {
                            resp.request_focus();
                            self.focus_search = false;
                        }
                    });
                });
            });

        // Bottom Status Bar
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("Root: {}", self.drive_root.display()));
                    });
                });
            });

        // The edit and settings windows float above the grid.
        self.edit_window(ctx);
        self.settings_window(ctx);
        self.packages_window(ctx);
        self.terminal_window(ctx);

        // Left Category Rail (Start Menu Sidebar)
        egui::SidePanel::left("category_rail")
            .exact_width(175.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("CATEGORIES")
                        .strong()
                        .small()
                        .color(palette.accent),
                );
                ui.add_space(6.0);

                let categories = [
                    Category::All,
                    Category::Favorites,
                    Category::RustDev,
                    Category::Creative,
                    Category::TechDiag,
                ];

                for cat in categories {
                    let count = match cat {
                        Category::All => self.apps.len(),
                        Category::Favorites => {
                            self.apps.iter().filter(|a| self.is_pinned(a)).count()
                        }
                        _ => self.apps.iter().filter(|a| a.category == cat).count(),
                    };
                    let selected = self.selected_category == cat;
                    let text = format!("{}  ({})", cat.label(), count);
                    if ui
                        .add_sized([155.0, 32.0], egui::SelectableLabel::new(selected, text))
                        .clicked()
                    {
                        self.selected_category = cat;
                    }
                }

                ui.add_space(16.0);
                ui.separator();
                ui.add_space(8.0);
                ui.weak(format!("★ {} pinned", self.pinned.len()));
                ui.add_space(6.0);
                ui.weak("Click ☆ to pin a tile.\nRight-click a tile to edit or remove it.");
                if !self.hidden.is_empty() {
                    ui.add_space(8.0);
                    let label = format!("↺ Restore {} removed", self.hidden.len());
                    if ui.add_sized([155.0, 26.0], egui::Button::new(label)).clicked() {
                        self.restore_hidden();
                    }
                }
                ui.add_space(10.0);
                ui.weak("Scans:\n• Scoop\\apps\\*\\current\n• _PortableApps\\*\n• other apps on this drive");

                // Donation button, pinned to the bottom-left corner of the window.
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(8.0);
                    let texture = self.donate_texture(ui.ctx());
                    let response = ui.add(
                        egui::Image::new((texture, egui::vec2(155.0, 36.0)))
                            .sense(egui::Sense::click()),
                    );
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if response.clicked() {
                        open_url(DONATE_URL);
                    }
                    response.on_hover_text(DONATE_URL);
                    ui.add_space(2.0);
                });
            });

        // Main App Tile Grid
        egui::CentralPanel::default().show(ctx, |ui| {
            if filtered.is_empty() {
                let text = if self.selected_category == Category::Favorites {
                    "No favorites yet. Click ☆ on a tile to pin it."
                } else {
                    "No matching portable apps found. Add tools to D:\\Scoop\\apps or D:\\_PortableApps and click Rescan."
                };
                ui.centered_and_justified(|ui| {
                    ui.label(text);
                });
                return;
            }

            // Pinned section shows only for the unfiltered All Apps view, like the Start Menu.
            let show_pinned = self.search.trim().is_empty() && self.selected_category == Category::All;
            let pinned_apps = if show_pinned {
                self.pinned_apps()
            } else {
                Vec::new()
            };
            let pinned_keys: Vec<String> = pinned_apps
                .iter()
                .map(|a| relative_key(&a.exe_path, &self.drive_root))
                .collect();

            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(8.0);
                // One spacing value for every row, so the tiles line up in both sections.
                ui.spacing_mut().item_spacing = egui::vec2(TILE_SPACING, TILE_SPACING);

                if !pinned_apps.is_empty() {
                    ui.label(
                        egui::RichText::new("PINNED")
                            .strong()
                            .small()
                            .color(palette.accent),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for app in &pinned_apps {
                            let icon = self.icons.get(&path_key(&app.exe_path)).cloned();
                            let mut menu = None;
                            match app_tile(ui, app, icon.as_ref(), true, &mut menu, palette) {
                                TileAction::Launch => self.launch(app),
                                TileAction::TogglePin => self.toggle_pin(app),
                                TileAction::None => {}
                            }
                            match menu {
                                Some(TileMenu::Edit) => self.begin_edit(app),
                                Some(TileMenu::Hide) => self.hide_app(app),
                                None => {}
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("ALL APPS")
                            .strong()
                            .small()
                            .color(palette.accent),
                    );
                    ui.add_space(4.0);
                }

                // The pinned tiles are only cut out when the PINNED section shows above them.
                let listed: Vec<&AppEntry> = filtered
                    .iter()
                    .filter(|a| {
                        !show_pinned
                            || !pinned_keys.contains(&relative_key(&a.exe_path, &self.drive_root))
                    })
                    .collect();

                // Group Sysinternals while browsing. A search still shows each tool.
                let cells = grid_cells(&listed, self.search.trim().is_empty(), self.sysinternals_open);

                // Wrap the tiles to the real width. A fixed column count spread the
                // columns out and pushed the last tile past the right edge.
                ui.horizontal_wrapped(|ui| {
                    for cell in cells.iter() {
                        match *cell {
                            GridCell::App(app) => {
                                let icon = self.icons.get(&path_key(&app.exe_path)).cloned();
                                let mut menu = None;
                                let pinned = self.is_pinned(app);
                                match app_tile(ui, app, icon.as_ref(), pinned, &mut menu, palette) {
                                    TileAction::Launch => self.launch(app),
                                    TileAction::TogglePin => self.toggle_pin(app),
                                    TileAction::None => {}
                                }
                                match menu {
                                    Some(TileMenu::Edit) => self.begin_edit(app),
                                    Some(TileMenu::Hide) => self.hide_app(app),
                                    None => {}
                                }
                            }
                            GridCell::Sysinternals(count) => {
                                if group_tile(ui, count, self.sysinternals_open, palette) {
                                    self.sysinternals_open = !self.sysinternals_open;
                                }
                            }
                        }
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_drive_root() {
        let root = detect_drive_root();
        let apps = scan_portable_apps(&root);
        for app in &apps {
            println!("{:?}\t{}\t{}", app.category, app.name, app.exe_path.display());
        }
        assert!(!apps.is_empty(), "no apps found on {}", root.display());
        assert!(apps.iter().any(|a| a.name.eq_ignore_ascii_case("Zed")));
        assert!(apps.iter().any(|a| a.name.eq_ignore_ascii_case("Krita")));
        assert!(
            !apps.iter().any(|a| a.name.to_lowercase().ends_with("-cli")),
            "CLI companions should stay out of the grid"
        );
    }

    #[test]
    fn config_round_trip() {
        let dir = std::env::temp_dir().join("portable_launcher_config_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("launcher.json");
        let config = Config {
            pinned: vec![
                r"Scoop\apps\zed\current\zed.exe".to_string(),
                r#"tools\say "hi".exe"#.to_string(),
            ],
            hidden: vec![r"_PortableApps\Old\old.exe".to_string()],
            edits: vec![EditSpec {
                path: r"_PortableApps\New\new.exe".to_string(),
                name: Some("New Tool".to_string()),
                description: Some("Does one small job".to_string()),
                category: Some("tech".to_string()),
            }],
            dark: Some(false),
            accent: Some("Amber".to_string()),
            font: Some(r"ui-fonts\MyFont.ttf".to_string()),
        };
        save_config(&path, &config).unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded.pinned, config.pinned);
        assert_eq!(loaded.hidden, config.hidden);
        assert_eq!(loaded.edits.len(), 1);
        assert_eq!(loaded.edits[0].name.as_deref(), Some("New Tool"));
        assert_eq!(
            loaded.edits[0].description.as_deref(),
            Some("Does one small job")
        );
        assert_eq!(loaded.dark, Some(false));
        assert_eq!(loaded.accent.as_deref(), Some("Amber"));
        assert_eq!(loaded.font.as_deref(), Some(r"ui-fonts\MyFont.ttf"));
        let text = std::fs::read_to_string(&path).unwrap();
        println!("{text}");
        assert!(text.contains("\"pinned\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_and_remove_are_saved() {
        let dir = std::env::temp_dir().join("portable_launcher_edit_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = PathBuf::from("D:\\");
        let config = dir.join("launcher.json");
        let mut launcher = test_launcher(&root, config.clone());
        let app = sample_app();
        launcher.apps = vec![app.clone()];

        launcher.begin_edit(&app);
        {
            let state = launcher.editing.as_mut().unwrap();
            state.name = "Zed Editor".to_string();
            state.description = "Fast Rust code editor".to_string();
            state.category = Category::Creative;
        }
        launcher.save_edit();
        assert!(launcher.editing.is_none(), "window should close on save");
        launcher.apps.retain(|app| !app.terminal_tools);
        assert_eq!(launcher.apps[0].name, "Zed Editor");
        assert_eq!(launcher.apps[0].description, "Fast Rust code editor");
        assert_eq!(launcher.apps[0].category, Category::Creative);

        let saved = load_config(&config);
        assert_eq!(saved.edits.len(), 1);
        assert_eq!(saved.edits[0].name.as_deref(), Some("Zed Editor"));
        assert_eq!(saved.edits[0].category.as_deref(), Some("creative"));
        assert!(
            !saved.edits[0].path.contains("D:"),
            "edit path must drop the drive letter: {}",
            saved.edits[0].path
        );

        // A second save replaces the first edit instead of adding a row.
        launcher.begin_edit(&launcher.apps[0].clone());
        launcher.editing.as_mut().unwrap().description = "Changed".to_string();
        launcher.save_edit();
        launcher.apps.retain(|app| !app.terminal_tools);
        assert_eq!(load_config(&config).edits.len(), 1);

        launcher.toggle_pin(&app);
        assert_eq!(launcher.pinned.len(), 1);
        let pinned_app = launcher.apps[0].clone();
        launcher.hide_app(&pinned_app);
        launcher.apps.retain(|app| !app.terminal_tools);
        assert!(launcher.apps.is_empty(), "removed tile must leave the list");
        assert!(launcher.pinned.is_empty(), "a removed tile must also unpin");
        let saved = load_config(&config);
        assert_eq!(saved.hidden.len(), 1);
        assert!(!saved.hidden[0].contains("D:"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn donation_button_picture_has_the_right_shape() {
        assert_eq!(DONATE_RGBA.len(), DONATE_W * DONATE_H * 4);
        assert!(DONATE_URL.starts_with("https://"));
    }

    #[test]
    fn palette_follows_the_mode_and_the_accent() {
        let orange = accent_color("Circuit");
        let dark = Palette::new(true, orange);
        let light = Palette::new(false, orange);
        assert!(dark.tile.r() < 60, "dark tiles stay dark");
        assert!(light.tile.r() > 200, "light tiles stay light");
        assert_eq!(dark.accent, orange);
        assert_eq!(accent_color("Cyan"), egui::Color32::from_rgb(79, 195, 217));
        assert_eq!(accent_color("no such theme"), orange, "unknown names fall back");
        assert!(dark.panel.b() > dark.panel.r(), "dark panels are navy");
        assert!(is_font_file(Path::new(r"C:\Windows\Fonts\arial.ttf")));
        assert!(is_font_file(Path::new(r"D:\ui-fonts\My.OTF")));
        assert!(!is_font_file(Path::new(r"D:\_PortableApps\Zed\zed.exe")));
    }

    #[test]
    fn a_system_font_can_be_loaded() {
        let path = std::path::PathBuf::from(r"C:\Windows\Fonts\arial.ttf");
        if !path.is_file() {
            return;
        }
        let fonts = load_font_definitions(&path).expect("arial should load");
        assert!(fonts.font_data.contains_key("user"));
        assert_eq!(
            fonts.families[&egui::FontFamily::Proportional].first(),
            Some(&"user".to_string()),
            "the chosen font must come first"
        );
    }

    #[test]
    fn stored_font_paths_resolve_on_any_drive() {
        let root = PathBuf::from(r"E:\");
        assert_eq!(
            resolve_stored(r"ui-fonts\MyFont.ttf", &root),
            PathBuf::from(r"E:\ui-fonts\MyFont.ttf")
        );
        assert_eq!(
            resolve_stored(r"C:\Windows\Fonts\arial.ttf", &root),
            PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
            "an absolute path stays as it is"
        );
    }

    #[test]
    fn elevated_launch_quotes_arguments() {
        let args = vec![
            "-accepteula".to_string(),
            r"D:\Scoop apps\tool.exe".to_string(),
            "plain".to_string(),
        ];
        assert_eq!(
            quote_args(&args),
            r#"-accepteula "D:\Scoop apps\tool.exe" plain"#
        );
        assert_eq!(quote_args(&[]), "");
    }

    #[test]
    fn pinned_apps_are_in_name_order() {
        let root = PathBuf::from(r"D:\");
        let mut launcher = test_launcher(&root, root.join("launcher.json"));
        let zed = plain_app("Zed", r"D:\Scoop\apps\zed\current\Zed.exe", Category::RustDev);
        let seven = plain_app("7-Zip", r"D:\Scoop\apps\7zip\current\7zFM.exe", Category::TechDiag);
        let falkon = plain_app("Falkon", r"D:\_PortableApps\Falkon\bin\falkon.exe", Category::TechDiag);
        launcher.apps = vec![zed.clone(), seven.clone(), falkon.clone()];
        launcher.pinned = vec![zed.exe_path.clone(), seven.exe_path.clone(), falkon.exe_path.clone()];
        let names: Vec<String> = launcher.pinned_apps().into_iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["7-Zip".to_string(), "Falkon".to_string(), "Zed".to_string()]);
    }

    #[test]
    fn orphan_scoop_pins_are_dropped() {
        // Never point the test config at the real launcher.json: save_state writes it.
        let dir = std::env::temp_dir().join("portable_launcher_orphan_pins");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = PathBuf::from(r"D:\");
        let mut launcher = test_launcher(&root, dir.join("launcher.json"));
        launcher.pinned = vec![
            PathBuf::from(r"Scoop\apps\definitely-missing-pkg\current\tool.exe"),
            PathBuf::from(r"_PortableApps\Keep\keep.exe"),
        ];
        launcher.drop_orphan_pins();
        assert_eq!(launcher.pinned.len(), 1, "the missing Scoop app pin is gone");
        assert!(
            launcher.pinned[0].to_string_lossy().contains("Keep"),
            "pins outside Scoop\\apps stay"
        );
        let text = std::fs::read_to_string(dir.join("launcher.json")).unwrap();
        assert!(text.contains("Keep"), "the test config holds the test pins");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_terminal_tile_is_added_once() {
        let root = PathBuf::from(r"D:\");
        let mut launcher = test_launcher(&root, root.join("launcher.json"));
        launcher.apps = vec![plain_app("Zed", r"D:\Scoop\apps\zed\current\Zed.exe", Category::RustDev)];
        launcher.apply_config();
        launcher.apply_config();
        let terminal: Vec<&AppEntry> = launcher.apps.iter().filter(|a| a.terminal_tools).collect();
        assert_eq!(terminal.len(), 1, "one terminal tile, also after a rescan");
        assert_eq!(terminal[0].category, Category::TechDiag);
        assert!(terminal[0].tags.iter().any(|tag| tag == "fastfetch"));
    }

    #[test]
    fn favorites_category_lists_only_pins() {
        let root = PathBuf::from(r"D:\");
        let mut launcher = test_launcher(&root, root.join("launcher.json"));
        let zed = plain_app("Zed", r"D:\Scoop\apps\zed\current\Zed.exe", Category::RustDev);
        let seven = plain_app("7-Zip", r"D:\Scoop\apps\7zip\current\7zFM.exe", Category::TechDiag);
        launcher.apps = vec![seven, zed.clone()];
        launcher.pinned = vec![zed.exe_path.clone()];
        launcher.selected_category = Category::Favorites;
        let names: Vec<String> = launcher.matches().into_iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["Zed".to_string()]);
        launcher.selected_category = Category::All;
        assert_eq!(launcher.matches().len(), 2);
    }

    #[test]
    fn pin_key_ignores_the_drive_letter() {
        let root = PathBuf::from(r"D:\");
        let absolute = PathBuf::from(r"D:\Scoop\apps\zed\current\Zed.exe");
        let relative = PathBuf::from(r"Scoop\apps\zed\current\Zed.exe");
        assert_eq!(
            relative_key(&absolute, &root),
            relative_key(&relative, &root)
        );
        assert_eq!(relative_key(&relative, &root), "scoop\\apps\\zed\\current\\zed.exe");
        let other_drive = PathBuf::from(r"E:\Scoop\apps\zed\current\Zed.exe");
        assert_ne!(relative_key(&other_drive, &root), relative_key(&absolute, &root));
    }

    #[test]
    fn extracts_real_windows_icon() {
        let root = detect_drive_root();
        let apps = scan_portable_apps(&root);
        let app = apps
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Zed"))
            .expect("zed not found");
        let image = winicon::load_icon(&app.exe_path, 32).expect("no icon extracted");
        assert_eq!(image.size, [32, 32]);
        let opaque = image.pixels.iter().filter(|p| p.a() > 0).count();
        println!("{} opaque pixels for {}", opaque, app.exe_path.display());
        assert!(opaque > 100, "icon looks empty");
    }

    fn test_launcher(root: &Path, config: PathBuf) -> PortableLauncher {
        PortableLauncher {
            drive_root: root.to_path_buf(),
            config_path: config,
            apps: Vec::new(),
            pinned: Vec::new(),
            hidden: Vec::new(),
            edits: Vec::new(),
            editing: None,
            icons: HashMap::new(),
            donate_icon: None,
            dark: true,
            accent: DEFAULT_ACCENT.to_string(),
            font_path: None,
            fonts_dirty: false,
            settings_open: false,
            system_fonts: Vec::new(),
            search: String::new(),
            selected_category: Category::All,
            status: String::new(),
            focus_search: false,
            sysinternals_open: false,
            terminal_open: false,
            packages_open: false,
            pkg_tab: PkgTab::Installed,
            pkg_job: None,
            pkg_log: Vec::new(),
            pkg_apps: Vec::new(),
            pkg_updates: Vec::new(),
            pkg_search: String::new(),
            pkg_found: Vec::new(),
            pkg_pending: None,
            pkg_note: String::new(),
            add_path: String::new(),
            add_name: String::new(),
        }
    }

    fn plain_app(name: &str, path: &str, category: Category) -> AppEntry {
        AppEntry {
            name: name.to_string(),
            exe_path: PathBuf::from(path),
            category,
            rel_dir: String::new(),
            ..Default::default()
        }
    }

    fn sample_app() -> AppEntry {
        let mut app = plain_app(
            "Zed",
            "D:\\Scoop\\apps\\zed\\current\\Zed.exe",
            Category::RustDev,
        );
        app.rel_dir = "Scoop\\apps\\zed\\current".to_string();
        app
    }

    fn run_tile_frame(
        ctx: &egui::Context,
        screen: egui::Rect,
        time: f64,
        events: Vec<egui::Event>,
        app: &AppEntry,
    ) -> (TileAction, egui::Rect, egui::Rect) {
        let outcome = std::cell::RefCell::new(TileAction::None);
        let tile = std::cell::Cell::new(egui::Rect::ZERO);
        let star = std::cell::Cell::new(egui::Rect::ZERO);
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(ui.cursor().min, TILE_SIZE);
                let mut menu = None;
                *outcome.borrow_mut() = app_tile(
                    ui,
                    app,
                    None,
                    false,
                    &mut menu,
                    Palette::new(true, accent_color(DEFAULT_ACCENT)),
                );
                let (_, star_rect) = tile_rects(rect);
                tile.set(rect);
                star.set(star_rect);
            });
        });
        (outcome.into_inner(), tile.get(), star.get())
    }

    fn click(ctx: &egui::Context, screen: egui::Rect, app: &AppEntry, pos: egui::Pos2) -> TileAction {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run_tile_frame(ctx, screen, 0.10, vec![egui::Event::PointerMoved(pos)], app);
        run_tile_frame(ctx, screen, 0.15, vec![button(true)], app);
        run_tile_frame(ctx, screen, 0.20, vec![button(false)], app).0
    }

    #[test]
    fn pins_and_unpins_an_app() {
        let dir = std::env::temp_dir().join("portable_launcher_pin_toggle");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = PathBuf::from("D:\\");
        let config = dir.join("launcher.json");
        let mut launcher = test_launcher(&root, config.clone());
        let app = sample_app();

        launcher.toggle_pin(&app);
        assert!(launcher.is_pinned(&app), "app should be pinned");
        assert_eq!(launcher.pinned.len(), 1);
        assert!(launcher.status.contains("Pinned"));

        let saved = std::fs::read_to_string(&config).unwrap();
        assert!(
            saved.contains("Scoop\\\\apps\\\\zed\\\\current\\\\Zed.exe"),
            "favorite should be saved without the drive letter: {saved}"
        );
        assert!(!saved.contains("D:"), "favorite must not keep the drive letter: {saved}");
        let reloaded: Vec<PathBuf> = load_config(&config).pinned.iter().map(PathBuf::from).collect();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(
            relative_key(&reloaded[0], &root),
            relative_key(&app.exe_path, &root)
        );

        launcher.apps = vec![app.clone()];
        let shown = launcher.pinned_apps();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].name, "Zed");

        launcher.toggle_pin(&app);
        assert!(!launcher.is_pinned(&app), "second click should unpin");
        assert!(launcher.pinned.is_empty());
        assert!(launcher.pinned_apps().is_empty());
        assert!(launcher.status.contains("Unpinned"));
        let saved = std::fs::read_to_string(&config).unwrap();
        assert!(!saved.contains("Zed.exe"));
        assert!(load_config(&config).pinned.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn console_tools_stay_out_of_the_grid() {
        let root = detect_drive_root();
        assert!(is_console_exe(&root.join(r"Scoop\apps\czkawka\current\czkawka.exe")));
        assert!(is_console_exe(&root.join(r"Scoop\apps\7zip\current\7z.exe")));
        assert!(!is_console_exe(
            &root.join(r"Scoop\apps\7zip\current\7zG.exe")
        ));
        assert!(!is_console_exe(
            &root.join(r"_PortableApps\PhotoCraft\photocraft.exe")
        ));

        // apps.json may add a console server on purpose; the scan itself must not.
        let apps = scan_auto_apps(&root);
        let console: Vec<&str> = apps
            .iter()
            .filter(|a| is_console_exe(&a.exe_path))
            .map(|a| a.name.as_str())
            .collect();
        assert!(console.is_empty(), "console tiles left: {console:?}");
    }

    #[test]
    fn apps_json_sets_args_env_and_workdir() {
        let dir = std::env::temp_dir().join("portable_launcher_manifest_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("AI\\Lemonade")).unwrap();
        std::fs::write(dir.join("AI\\Lemonade\\lemond.exe"), b"MZ").unwrap();
        let manifest = r#"{
          "$schema": "launcher-manifest-v1",
          "apps": [
            {
              "id": "lemonade",
              "name": "Lemonade Server",
              "category": "AI",
              "exe": "AI/Lemonade/lemond.exe",
              "args": ["--port", "8000", "--config_dir", "{root}/AI/Lemonade/config"],
              "env": { "HF_HOME": "{root}/AI/Lemonade/models" },
              "workdir": "AI/Lemonade",
              "tags": ["llm", "local-ai"],
              "description": "Local OpenAI-style server",
              "version": "1.0"
            },
            { "id": "gone", "exe": "AI/Nope/nope.exe" }
          ]
        }"#;
        std::fs::write(dir.join("apps.json"), manifest).unwrap();

        let apps = scan_portable_apps(&dir);
        assert_eq!(apps.len(), 1, "missing exe must be skipped: {apps:?}");
        let app = &apps[0];
        assert_eq!(app.name, "Lemonade Server");
        assert_eq!(app.category, Category::TechDiag);
        assert_eq!(app.args[0], "--port");
        assert_eq!(app.args[1], "8000");
        assert!(
            app.args[3].ends_with(r"\AI\Lemonade\config"),
            "{{root}} should expand: {}",
            app.args[3]
        );
        assert!(!app.args[3].contains("{root}"));
        assert_eq!(app.env[0].0, "HF_HOME");
        assert!(app.env[0].1.ends_with(r"\AI\Lemonade\models"));
        assert_eq!(app.workdir, Some(dir.join(r"AI\Lemonade")));
        assert_eq!(app.tags, vec!["llm", "local-ai"]);
        assert_eq!(app.description, "Local OpenAI-style server");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apps_json_overrides_the_scanned_tile() {
        let dir = std::env::temp_dir().join("portable_launcher_manifest_override");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Zed.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let manifest = format!(
            r#"{{"apps":[{{"id":"zed","name":"Zed (Manifest)","exe":"{}"}}]}}"#,
            exe.to_string_lossy().replace('\\', "\\\\")
        );
        std::fs::write(dir.join("apps.json"), manifest).unwrap();

        let scanned = plain_app("Zed", &exe.to_string_lossy(), Category::RustDev);
        let merged = merge_manifest(vec![scanned], &dir);
        assert_eq!(merged.len(), 1, "one tile per exe: {merged:?}");
        assert_eq!(merged[0].name, "Zed (Manifest)");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn craft_apps_are_creative() {
        let app = |name: &str, path: &str| classify_app(name, &path.to_lowercase());
        assert_eq!(
            app("photocraft", r"D:\_PortableApps\PhotoCraft\photocraft.exe"),
            Category::Creative
        );
        assert_eq!(
            app("gridcraft", r"D:\_PortableApps\GridCraft\gridcraft.exe"),
            Category::Creative
        );
        assert_eq!(
            app(
                "artcraft-launcher",
                r"D:\_PortableApps\ArtCraftLauncher\artcraft-launcher.exe"
            ),
            Category::Creative
        );
        assert_eq!(
            app("procmon", r"D:\Scoop\apps\sysinternals\current\Procmon.exe"),
            Category::TechDiag
        );
    }

    #[test]
    fn collapses_sysinternals_while_browsing() {
        let other = sample_app();
        let tools: Vec<AppEntry> = ["Procmon", "Autoruns"]
            .iter()
            .map(|name| {
                plain_app(
                    name,
                    &format!(r"D:\Scoop\apps\sysinternals\current\{name}.exe"),
                    Category::TechDiag,
                )
            })
            .collect();
        let listed: Vec<&AppEntry> = std::iter::once(&other).chain(tools.iter()).collect();

        let collapsed = grid_cells(&listed, true, false);
        assert_eq!(collapsed.len(), 2, "80 tools should shrink to one tile");
        assert!(matches!(collapsed[0], GridCell::App(a) if a.name == "Zed"));
        assert_eq!(collapsed[1], GridCell::Sysinternals(2));

        let open = grid_cells(&listed, true, true);
        assert_eq!(open.len(), 4);
        assert_eq!(open[3], GridCell::Sysinternals(2));

        // A search shows each tool, so typing a tool name still reaches it.
        let searched = grid_cells(&listed, false, false);
        assert_eq!(searched.len(), 3);
    }

    #[test]
    fn star_click_pins_without_launching() {
        let app = sample_app();
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 260.0));

        let (first, tile, star) = run_tile_frame(&ctx, screen, 0.0, vec![], &app);
        assert_eq!(first, TileAction::None, "no click yet");

        let (launch, star_rect) = tile_rects(tile);
        assert!(
            !launch.intersects(star_rect),
            "launch area and star button overlap: {launch:?} {star_rect:?}"
        );

        let outcome = click(&ctx, screen, &app, star.center());
        assert_eq!(
            outcome,
            TileAction::TogglePin,
            "star click must pin and must not launch"
        );

        // Release the pointer, then click the app name area on the same tile.
        run_tile_frame(&ctx, screen, 0.30, vec![egui::Event::PointerMoved(egui::pos2(4.0, 4.0))], &app);
        let target = egui::pos2(launch.left() + 42.0, launch.center().y);
        let outcome = click(&ctx, screen, &app, target);
        assert_eq!(outcome, TileAction::Launch, "clicking the tile should launch");
    }
}

// Keep one launcher only: a second copy would open a second window.
#[cfg(windows)]
fn already_running() -> bool {
    extern "system" {
        fn CreateMutexW(attributes: *mut std::ffi::c_void, owner: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }
    let name: Vec<u16> = "PortableStartLauncher_singleton\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle == 0 {
        return false;
    }
    // 183 = ERROR_ALREADY_EXISTS. The handle stays open until this process ends.
    unsafe { GetLastError() == 183 }
}

#[cfg(not(windows))]
fn already_running() -> bool {
    false
}

// Panics go to logs\launcher.log on the drive, not to AppData.
fn install_crash_log(root: &Path) {
    let dir = root.join("logs");
    let path = dir.join("launcher.log");
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(file, "[{secs}] {info}");
        }
    }));
}

// Window and taskbar icon: 64x64 RGBA, written by tools/icons.ps1.
#[cfg(test)]
mod package_tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(version_cmp("1.10.0", "1.9.9").is_gt());
        assert!(version_cmp("24.09", "24.10").is_lt());
        assert_eq!(version_cmp("1.2", "1.2.0"), std::cmp::Ordering::Equal);
    }

    // Build a Scoop table with fixed column widths, two spaces apart.
    fn scoop_table(widths: &[usize], rows: &[&[&str]]) -> String {
        let mut text = String::from("Name\n");
        for (index, width) in widths.iter().enumerate() {
            text.push_str(&"-".repeat(*width));
            if index + 1 < widths.len() {
                text.push_str("  ");
            }
        }
        text.push('\n');
        for row in rows {
            for (index, cell) in row.iter().enumerate() {
                text.push_str(cell);
                if index + 1 < row.len() {
                    let pad = widths[index].saturating_sub(cell.chars().count()) + 2;
                    text.push_str(&" ".repeat(pad));
                }
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn parses_scoop_status_rows() {
        let text = format!(
            "WARN  Scoop bucket(s) out of date.\n{}",
            scoop_table(
                &[21, 17, 14],
                &[
                    &["7zip", "24.09", "24.10"],
                    &["zed", "0.178.0", "0.178.0"],
                    &["bulk-crap-uninstaller", "2.5.0.1", "2.6.0"],
                ]
            )
        );
        let updates = parse_scoop_updates(&text);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].0, "7zip");
        assert_eq!(updates[0].1, "24.09");
        assert_eq!(updates[0].2, "24.10");
        assert_eq!(
            updates[1].0, "bulk-crap-uninstaller",
            "a long name must not merge with its version"
        );
    }

    #[test]
    fn parses_scoop_search_rows() {
        let text = format!(
            "Results from local buckets...\n{}",
            scoop_table(
                &[20, 8, 10],
                &[
                    &["firefox", "main", ""],
                    &["firefox-developer", "main", ""],
                ]
            )
        );
        let found = parse_scoop_search(&text);
        assert_eq!(
            found,
            vec![
                ("firefox".to_string(), String::new()),
                ("firefox-developer".to_string(), String::new()),
            ]
        );
    }

    #[test]
    fn parses_pwsh_list_format_search_output() {
        // pwsh does not render a table for piped output; scoop prints the raw
        // objects, which used to parse as zero results.
        let text = "Results from local buckets...\n\
                    @{Name=firefox; Version=133.0; Source=extras; Binaries=}\n\
                    @{Name=firefox-developer; Version=133.0b9; Source=extras; Binaries=}\n";
        let found = parse_scoop_search(text);
        assert_eq!(
            found,
            vec![
                ("firefox".to_string(), "extras".to_string()),
                ("firefox-developer".to_string(), "extras".to_string()),
            ]
        );
    }

    #[test]
    fn parses_the_coloured_scoop_table() {
        let text = "WARN  Scoop bucket(s) out of date.\r\n\r\n\u{1b}[32;1mName       \u{1b}[0m\u{1b}[32;1m Installed Version\u{1b}[0m\u{1b}[32;1m Latest Version\u{1b}[0m\r\n\u{1b}[32;1m----       \u{1b}[0m \u{1b}[32;1m-----------------\u{1b}[0m \u{1b}[32;1m--------------\u{1b}[0m\r\nnirlauncher          Install failed, Manifest removed\r\nfirefox  120.0            121.0\r\n";
        let updates = parse_scoop_updates(text);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].0, "firefox");
        assert_eq!(updates[0].2, "121.0");
    }

    #[test]
    fn keeps_a_name_that_fills_its_column() {
        // One space between the columns, as Scoop writes when the name is longest.
        let text = "Name\n--------------------- -----------------\nbulk-crap-uninstaller 2.5.0.1\n";
        let found = parse_scoop_search(text);
        assert_eq!(
            found,
            vec![("bulk-crap-uninstaller".to_string(), String::new())]
        );
    }

    #[test]
    fn searches_bucket_manifests_on_disk() {
        let dir = std::env::temp_dir().join("portable_launcher_bucket_search_test");
        let _ = std::fs::remove_dir_all(&dir);
        let extras = dir
            .join("Scoop")
            .join("buckets")
            .join("extras")
            .join("bucket");
        let main = dir.join("Scoop").join("buckets").join("main").join("bucket");
        std::fs::create_dir_all(&extras).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        std::fs::write(
            extras.join("firefox.json"),
            "{\"version\":\"133.0\",\"bin\":[[\"firefox.exe\",\"firefox\"]]}",
        )
        .unwrap();
        std::fs::write(
            main.join("ripgrep.json"),
            "{\"version\":\"14.1.0\",\"bin\":[[\"rg.exe\",\"rg\"]]}",
        )
        .unwrap();
        std::fs::write(
            main.join("bat.json"),
            "{\"description\":\"a cat clone\",\"version\":\"0.25.0\",\"bin\":[[\"bat.exe\",\"bat\"]]}",
        )
        .unwrap();
        // Real manifests are pretty-printed with 4-space indent, and a word
        // after the bin value must not count as a binary match.
        std::fs::write(
            main.join("pretty.json"),
            "{\n    \"version\": \"1.0\",\n    \"bin\": \"pretty.exe\",\n    \"post_install\": [\"run the clone helper\"]\n}",
        )
        .unwrap();

        // By name.
        assert_eq!(
            search_scoop_buckets(&dir, "fire").unwrap(),
            vec![("firefox".to_string(), "extras".to_string())]
        );
        // By shipped binary, like `scoop search rg` does.
        assert_eq!(
            search_scoop_buckets(&dir, "rg").unwrap(),
            vec![("ripgrep".to_string(), "main".to_string())]
        );
        // A word only in the description, or after the bin value, does not match.
        assert_eq!(search_scoop_buckets(&dir, "clone").unwrap(), Vec::new());
        // A plain string bin value, as ripgrep ships, matches by binary name.
        assert_eq!(
            search_scoop_buckets(&dir, "pretty.exe").unwrap(),
            vec![("pretty".to_string(), "main".to_string())]
        );
        // Buckets present but nothing matched is Some(empty), not a fallback.
        assert_eq!(search_scoop_buckets(&dir, "zzz").unwrap(), Vec::new());

        // No buckets on disk at all: the caller falls back to `scoop search`.
        let empty = std::env::temp_dir().join("portable_launcher_no_buckets_test");
        let _ = std::fs::remove_dir_all(&empty);
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(search_scoop_buckets(&empty, "fire"), None);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }

    #[test]
    fn reads_scoop_versions_from_the_drive() {
        let root = detect_drive_root();
        let apps = scoop_installed(&root);
        assert!(apps.iter().any(|(name, _)| name == "7zip"));
        assert!(apps.iter().all(|(name, _)| name != "scoop"));
    }
}

fn app_icon() -> egui::IconData {
    egui::IconData {
        rgba: include_bytes!("../app_icon_64.rgba").to_vec(),
        width: 64,
        height: 64,
    }
}

fn main() -> eframe::Result<()> {
    let root = detect_drive_root();
    install_crash_log(&root);
    if already_running() {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([760.0, 520.0])
            .with_min_inner_size([560.0, 380.0])
            .with_icon(app_icon())
            .with_title("Portable Start Launcher"),
        ..Default::default()
    };

    eframe::run_native(
        "Portable Start Launcher",
        options,
        Box::new(|_cc| Ok(Box::new(PortableLauncher::new()))),
    )
}
