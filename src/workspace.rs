use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, Theme, ThemeMode,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffFile, DiffMode, DiffState},
    dock::{
        BasePanel, DockArea, DockLayout, DockPlacement, DockSkin, Panel, PanelEvent, panel_handle,
    },
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    h_flex,
    input::{Editor, EditorState},
    scroll::ScrollableElement as _,
    setting::{
        NumberFieldOptions, RenderOptions, SettingField, SettingGroup, SettingItem, SettingPage,
        Settings,
    },
    status_bar::StatusBar,
    switch::Switch,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::diff::unified_diff;
use crate::{
    CloseTab, NewFile, NextTab, OpenFile as OpenFileAction, PrevTab, Save, SaveAs,
    ToggleBottomDock, ToggleLeftDock, ToggleSettings,
};

const WELCOME: &str = r#"//! Welcome to tcode

//! A small code editor built with GPUI Kit.
//!
//! Try this:
//! - Edit this buffer and watch the Changes panel update
//! - Open a file from the Explorer (Cmd/Ctrl+O)
//! - Press Cmd/Ctrl+S to save
//! - Press Cmd/Ctrl+, for settings

fn main() {
    let greeting = "Hello from tcode";

    for line in greeting.lines() {
        println!("{line}");
    }
}
"#;

struct OpenFile {
    path: PathBuf,
    name: SharedString,
    language: SharedString,
    editor: Entity<EditorState>,
    saved_text: String,
    modified: bool,
    last_diff_text: String,
    _observe: Subscription,
}

#[derive(Clone)]
pub struct ExplorerRow {
    pub path: PathBuf,
    pub name: SharedString,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

struct WorkspaceSettings {
    dark: bool,
    font_size: f32,
    line_numbers: bool,
    soft_wrap: bool,
    folding: bool,
    diff_split: bool,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            dark: true,
            font_size: 13.0,
            line_numbers: true,
            soft_wrap: false,
            folding: true,
            diff_split: false,
        }
    }
}

pub struct Workspace {
    dock_area: Entity<DockArea>,
    root: PathBuf,
    settings: WorkspaceSettings,
    files: Vec<OpenFile>,
    active: usize,
    expanded: HashSet<PathBuf>,
    explorer_rows: Vec<ExplorerRow>,
    diff: Entity<DiffState>,
    show_settings: bool,
    cursor_line: usize,
    cursor_column: usize,
    status_message: Option<SharedString>,
    focus_handle: FocusHandle,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, _skin) = DockSkin::dock_area("tcode-dock", None, window, cx);
        let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

        let mut this = Self {
            dock_area,
            root,
            settings: WorkspaceSettings::default(),
            files: Vec::new(),
            active: 0,
            expanded: HashSet::new(),
            explorer_rows: Vec::new(),
            diff: cx.new(|cx| DiffState::new(Vec::new(), cx)),
            show_settings: false,
            cursor_line: 0,
            cursor_column: 0,
            status_message: None,
            focus_handle: cx.focus_handle(),
        };

        this.refresh_explorer();
        let welcome_path = this.root.join("welcome.rs");
        this.open_buffer(welcome_path, WELCOME.to_string(), String::new(), window, cx);
        this
    }

    /// Create the dock panels. Called once the `Entity<Workspace>` exists so
    /// the panels can observe it.
    pub fn setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity();

        let explorer = cx.new(|cx| ExplorerPanel::new(workspace.clone(), cx));
        let editor = cx.new(|cx| EditorPanel::new(workspace.clone(), cx));
        let changes = cx.new(|cx| DiffPanel::new(workspace, cx));

        let center = DockLayout::tabs().panel_view(panel_handle(editor), cx);
        let left = DockLayout::tabs().panel_view(panel_handle(explorer), cx);
        let bottom = DockLayout::tabs().panel_view(panel_handle(changes), cx);

        self.dock_area.update(cx, |area, cx| {
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock(DockPlacement::Bottom, bottom, window, cx);
            area.set_dock_size(DockPlacement::Left, px(230.), window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(210.), window, cx);
            area.set_dock_collapsible(DockPlacement::Left, true, window, cx);
            area.set_dock_collapsible(DockPlacement::Bottom, true, window, cx);
        });

        self.focus_editor(window, cx);
    }

    fn active_file(&self) -> Option<&OpenFile> {
        self.files.get(self.active)
    }

    fn display_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn refresh_explorer(&mut self) {
        self.explorer_rows.clear();
        collect_rows(&self.root, &self.expanded, 0, &mut self.explorer_rows);
    }

    fn toggle_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.refresh_explorer();
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.files.iter().position(|file| file.path == path) {
            self.activate(index, window, cx);
            return;
        }

        match fs::read_to_string(&path) {
            Ok(text) => {
                let saved = text.clone();
                self.open_buffer(path, text, saved, window, cx);
            }
            Err(error) => {
                self.status_message =
                    Some(format!("Cannot open {}: {error}", path.display()).into());
                cx.notify();
            }
        }
    }

    fn open_buffer(
        &mut self,
        path: PathBuf,
        content: String,
        saved_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.files.iter().position(|file| file.path == path) {
            self.activate(index, window, cx);
            return;
        }

        let language = language_for_path(&path);
        let name: SharedString = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string())
            .into();
        let line_numbers = self.settings.line_numbers;
        let soft_wrap = self.settings.soft_wrap;
        let folding = self.settings.folding;
        let editor_language = language.to_owned();
        let initial_text = content.clone();

        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(editor_language)
                .line_number(line_numbers)
                .soft_wrap(soft_wrap)
                .folding(folding)
                .default_value(initial_text)
        });
        let observe = cx.observe(&editor, |this, editor, cx| {
            this.on_editor_changed(editor, cx);
        });

        let modified = content != saved_text;
        self.files.push(OpenFile {
            path,
            name,
            language: language.into(),
            editor,
            saved_text,
            modified,
            last_diff_text: content,
            _observe: observe,
        });
        self.active = self.files.len() - 1;
        self.status_message = None;
        self.rebuild_diff(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn create_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !path.exists()
            && let Err(error) = fs::write(&path, "")
        {
            self.status_message = Some(format!("Cannot create {}: {error}", path.display()).into());
            cx.notify();
            return;
        }
        self.refresh_explorer();
        self.open_path(path, window, cx);
    }

    fn on_editor_changed(&mut self, editor: Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(index) = self.files.iter().position(|file| file.editor == editor) else {
            return;
        };

        let (text, cursor) = {
            let state = editor.read(cx);
            (state.value().to_string(), state.cursor_position())
        };

        let needs_diff;
        {
            let file = &mut self.files[index];
            file.modified = text != file.saved_text;
            needs_diff = index == self.active && file.last_diff_text != text;
        }

        if index == self.active {
            self.cursor_line = cursor.line as usize;
            self.cursor_column = cursor.character as usize;
        }

        if needs_diff {
            self.rebuild_diff(cx);
        }

        cx.notify();
    }

    fn update_cursor_position(&mut self, cx: &App) {
        if let Some(file) = self.files.get(self.active) {
            let position = file.editor.read(cx).cursor_position();
            self.cursor_line = position.line as usize;
            self.cursor_column = position.character as usize;
        }
    }

    fn rebuild_diff(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(self.active) else {
            self.diff
                .update(cx, |state, cx| state.set_files(Vec::new(), cx));
            return;
        };

        let text = file.editor.read(cx).value().to_string();
        let name = file.name.to_string();
        let patch = unified_diff(&name, &file.saved_text, &text);
        let files = patch
            .as_deref()
            .and_then(|patch| DiffFile::parse(patch).ok())
            .unwrap_or_default();

        self.diff.update(cx, |state, cx| state.set_files(files, cx));

        if let Some(file) = self.files.get_mut(self.active) {
            file.last_diff_text = text;
        }
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.files.get(self.active) {
            file.editor.update(cx, |state, cx| state.focus(window, cx));
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.files.len() {
            return;
        }
        self.active = index;
        self.update_cursor_position(cx);
        self.rebuild_diff(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn close_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.files.len() {
            return;
        }
        self.files.remove(index);

        if self.files.is_empty() {
            self.active = 0;
            self.cursor_line = 0;
            self.cursor_column = 0;
        } else {
            if index < self.active {
                self.active -= 1;
            } else if self.active >= self.files.len() {
                self.active = self.files.len() - 1;
            }
            self.update_cursor_position(cx);
        }

        self.rebuild_diff(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn next_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.is_empty() {
            return;
        }
        let next = (self.active + 1) % self.files.len();
        self.activate(next, window, cx);
    }

    fn previous_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.is_empty() {
            return;
        }
        let previous = if self.active == 0 {
            self.files.len() - 1
        } else {
            self.active - 1
        };
        self.activate(previous, window, cx);
    }

    fn save(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(self.active) else {
            return;
        };
        let path = file.path.clone();
        let name = file.name.clone();
        let text = file.editor.read(cx).value().to_string();

        match fs::write(&path, &text) {
            Ok(()) => {
                if let Some(file) = self.files.get_mut(self.active) {
                    file.saved_text = text.clone();
                    file.modified = false;
                    file.last_diff_text = text;
                }
                self.status_message = Some(format!("Saved {name}").into());
                self.refresh_explorer();
            }
            Err(error) => {
                self.status_message = Some(format!("Save failed: {error}").into());
            }
        }

        self.rebuild_diff(cx);
        cx.notify();
    }

    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (directory, suggested) = match self.files.get(self.active) {
            Some(file) => (
                file.path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| self.root.clone()),
                file.name.to_string(),
            ),
            None => (self.root.clone(), "untitled.rs".to_string()),
        };
        let index = self.active;
        let receiver = cx.prompt_for_new_path(&directory, Some(suggested.as_str()));

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = receiver.await {
                this.update_in(cx, |this, _window, cx| {
                    this.finish_save_as(index, path, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn finish_save_as(&mut self, index: usize, path: PathBuf, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(index) else {
            return;
        };
        let text = file.editor.read(cx).value().to_string();

        if let Err(error) = fs::write(&path, &text) {
            self.status_message = Some(format!("Save failed: {error}").into());
            cx.notify();
            return;
        }

        let name: SharedString = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string())
            .into();
        let language = language_for_path(&path);

        let editor = self.files.get(index).map(|file| file.editor.clone());

        if let Some(file) = self.files.get_mut(index) {
            file.path = path.clone();
            file.name = name;
            file.language = language.into();
            file.saved_text = text.clone();
            file.modified = false;
            file.last_diff_text = text;
        }

        if let Some(editor) = editor {
            editor.update(cx, |state, cx| {
                state.set_highlighter(language, cx);
            });
        }

        self.status_message = Some(format!("Saved {}", path.display()).into());
        self.refresh_explorer();
        self.rebuild_diff(cx);
        cx.notify();
    }

    fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Open File".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                this.update_in(cx, |this, window, cx| {
                    for path in paths {
                        this.open_path(path, window, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn new_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.root.clone();
        let receiver = cx.prompt_for_new_path(&directory, Some("untitled.rs"));

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = receiver.await {
                this.update_in(cx, |this, window, cx| {
                    this.create_file(path, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        if self.settings.dark == dark {
            return;
        }
        self.settings.dark = dark;
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        cx.notify();
    }

    fn set_font_size(&mut self, font_size: f32, cx: &mut Context<Self>) {
        self.settings.font_size = font_size.clamp(9.0, 32.0);
        cx.notify();
    }

    fn set_line_numbers(&mut self, value: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.line_numbers = value;
        for file in &self.files {
            file.editor
                .update(cx, |state, cx| state.set_line_number(value, window, cx));
        }
        cx.notify();
    }

    fn set_soft_wrap(&mut self, value: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.soft_wrap = value;
        for file in &self.files {
            file.editor
                .update(cx, |state, cx| state.set_soft_wrap(value, window, cx));
        }
        cx.notify();
    }

    fn set_folding(&mut self, value: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.folding = value;
        for file in &self.files {
            file.editor
                .update(cx, |state, cx| state.set_folding(value, window, cx));
        }
        cx.notify();
    }

    fn set_diff_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.settings.diff_split = split;
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        self.diff.update(cx, |state, cx| state.set_mode(mode, cx));
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings = false;
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_settings {
            self.close_settings(window, cx);
        } else {
            self.show_settings = true;
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_dock(
        &mut self,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock_area
            .update(cx, |area, cx| area.toggle_dock(placement, window, cx));
        cx.notify();
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();

        let theme_ws = weak.clone();
        let theme_field = SettingField::dropdown(
            vec![
                ("Dark".into(), "Dark".into()),
                ("Light".into(), "Light".into()),
            ],
            move |cx: &App| -> SharedString {
                if theme_ws
                    .read_with(cx, |workspace, _| workspace.settings.dark)
                    .unwrap_or(true)
                {
                    "Dark".into()
                } else {
                    "Light".into()
                }
            },
            {
                let ws = weak.clone();
                move |value: SharedString, cx: &mut App| {
                    let dark = value.as_ref() == "Dark";
                    ws.update(cx, |workspace, cx| workspace.set_dark(dark, cx))
                        .ok();
                }
            },
        );

        let font_ws = weak.clone();
        let font_field = SettingField::number_input(
            NumberFieldOptions {
                min: 9.0,
                max: 32.0,
                step: 1.0,
            },
            move |cx: &App| -> f64 {
                font_ws
                    .read_with(cx, |workspace, _| workspace.settings.font_size as f64)
                    .unwrap_or(13.0)
            },
            {
                let ws = weak.clone();
                move |value: f64, cx: &mut App| {
                    ws.update(cx, |workspace, cx| {
                        workspace.set_font_size(value as f32, cx);
                    })
                    .ok();
                }
            },
        );

        let line_ws = weak.clone();
        let line_field = SettingField::render(
            move |_options: &RenderOptions, _window: &mut Window, cx: &mut App| {
                let checked = line_ws
                    .read_with(cx, |workspace, _| workspace.settings.line_numbers)
                    .unwrap_or(true);
                let ws = line_ws.clone();
                Switch::new("tcode-line-numbers").checked(checked).on_click(
                    move |&value, window, cx| {
                        ws.update(cx, |workspace, cx| {
                            workspace.set_line_numbers(value, window, cx);
                        })
                        .ok();
                    },
                )
            },
        );

        let wrap_ws = weak.clone();
        let wrap_field = SettingField::render(
            move |_options: &RenderOptions, _window: &mut Window, cx: &mut App| {
                let checked = wrap_ws
                    .read_with(cx, |workspace, _| workspace.settings.soft_wrap)
                    .unwrap_or(false);
                let ws = wrap_ws.clone();
                Switch::new("tcode-soft-wrap").checked(checked).on_click(
                    move |&value, window, cx| {
                        ws.update(cx, |workspace, cx| {
                            workspace.set_soft_wrap(value, window, cx);
                        })
                        .ok();
                    },
                )
            },
        );

        let fold_ws = weak.clone();
        let fold_field = SettingField::render(
            move |_options: &RenderOptions, _window: &mut Window, cx: &mut App| {
                let checked = fold_ws
                    .read_with(cx, |workspace, _| workspace.settings.folding)
                    .unwrap_or(true);
                let ws = fold_ws.clone();
                Switch::new("tcode-folding")
                    .checked(checked)
                    .on_click(move |&value, window, cx| {
                        ws.update(cx, |workspace, cx| {
                            workspace.set_folding(value, window, cx);
                        })
                        .ok();
                    })
            },
        );

        let diff_ws = weak.clone();
        let diff_field = SettingField::dropdown(
            vec![
                ("Unified".into(), "Unified".into()),
                ("Split".into(), "Split".into()),
            ],
            move |cx: &App| -> SharedString {
                if diff_ws
                    .read_with(cx, |workspace, _| workspace.settings.diff_split)
                    .unwrap_or(false)
                {
                    "Split".into()
                } else {
                    "Unified".into()
                }
            },
            {
                let ws = weak.clone();
                move |value: SharedString, cx: &mut App| {
                    ws.update(cx, |workspace, cx| {
                        workspace.set_diff_split(value.as_ref() == "Split", cx);
                    })
                    .ok();
                }
            },
        );

        let page = SettingPage::new("General")
            .icon(IconName::Settings)
            .resettable(false)
            .group(
                SettingGroup::new()
                    .title("Appearance")
                    .item(
                        SettingItem::new("Theme", theme_field)
                            .description("Switch between the light and dark color schemes."),
                    )
                    .item(
                        SettingItem::new("Editor font size", font_field)
                            .description("The size of code text, in pixels."),
                    ),
            )
            .group(
                SettingGroup::new()
                    .title("Editor")
                    .item(
                        SettingItem::new("Line numbers", line_field)
                            .description("Show a line number gutter."),
                    )
                    .item(
                        SettingItem::new("Word wrap", wrap_field)
                            .description("Wrap long lines at the editor width."),
                    )
                    .item(
                        SettingItem::new("Code folding", fold_field)
                            .description("Allow collapsible blocks in the gutter."),
                    ),
            )
            .group(
                SettingGroup::new().title("Diff").item(
                    SettingItem::new("Layout", diff_field)
                        .description("Show changes in one column or side by side."),
                ),
            );

        let back = weak.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .h(px(44.))
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().tab_bar)
                    .child(
                        Button::new("settings-back")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .tooltip("Back to editor")
                            .on_click(move |_, window, cx| {
                                back.update(cx, |workspace, cx| {
                                    workspace.close_settings(window, cx);
                                })
                                .ok();
                            }),
                    )
                    .child(div().text_sm().font_medium().child("Settings")),
            )
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    Settings::new("tcode-settings")
                        .sidebar_width(px(200.))
                        .page(page),
                ),
            )
            .into_any_element()
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_file();
        let path = active
            .map(|file| self.display_path(&file.path))
            .unwrap_or_else(|| "tcode".to_string());
        let language = active
            .map(|file| file.language.to_string())
            .unwrap_or_else(|| "text".to_string());
        let modified = active.is_some_and(|file| file.modified);
        let line = self.cursor_line + 1;
        let column = self.cursor_column + 1;
        let message = self.status_message.clone();
        let weak = cx.entity().downgrade();

        let explorer_ws = weak.clone();
        let changes_ws = weak.clone();
        let settings_ws = weak;

        StatusBar::new()
            .left(div().child(if modified {
                format!("{path} •")
            } else {
                path
            }))
            .child(div().when_some(message, |this, message| {
                this.text_color(cx.theme().muted_foreground).child(message)
            }))
            .right(div().child(language))
            .right(div().child(format!("Ln {line}, Col {column}")))
            .right(
                Button::new("status-explorer")
                    .ghost()
                    .xsmall()
                    .icon(IconName::PanelLeft)
                    .tooltip("Toggle Explorer")
                    .on_click(move |_, window, cx| {
                        explorer_ws
                            .update(cx, |workspace, cx| {
                                workspace.toggle_dock(DockPlacement::Left, window, cx);
                            })
                            .ok();
                    }),
            )
            .right(
                Button::new("status-changes")
                    .ghost()
                    .xsmall()
                    .icon(IconName::PanelBottom)
                    .tooltip("Toggle Changes")
                    .on_click(move |_, window, cx| {
                        changes_ws
                            .update(cx, |workspace, cx| {
                                workspace.toggle_dock(DockPlacement::Bottom, window, cx);
                            })
                            .ok();
                    }),
            )
            .right(
                Button::new("status-settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .on_click(move |_, window, cx| {
                        settings_ws
                            .update(cx, |workspace, cx| {
                                workspace.toggle_settings(window, cx);
                            })
                            .ok();
                    }),
            )
            .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = if self.show_settings {
            self.render_settings(cx)
        } else {
            self.dock_area.clone().into_any_element()
        };

        let status = self.render_status_bar(cx);

        div()
            .id("tcode-workspace")
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_as(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenFileAction, window, cx| {
                    this.open_file_dialog(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &NewFile, window, cx| this.new_file_dialog(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                let active = this.active;
                this.close_file(active, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleSettings, window, cx| {
                    this.toggle_settings(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleLeftDock, window, cx| {
                this.toggle_dock(DockPlacement::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleBottomDock, window, cx| {
                this.toggle_dock(DockPlacement::Bottom, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.next_tab(window, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| this.previous_tab(window, cx)))
            .child(div().flex_1().min_h_0().child(content))
            .child(status)
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn language_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => "rust",
        "toml" => "toml",
        "md" | "markdown" | "mdx" => "markdown",
        "json" | "jsonc" => "json",
        "js" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "html" | "htm" => "html",
        "css" | "scss" => "css",
        "sh" | "bash" => "bash",
        "yaml" | "yml" => "yaml",
        "c" => "c",
        "h" | "hpp" | "cpp" | "cc" => "cpp",
        "go" => "go",
        "toml.h" => "toml",
        _ => "text",
    }
}

fn collect_rows(
    dir: &Path,
    expanded: &HashSet<PathBuf>,
    depth: usize,
    rows: &mut Vec<ExplorerRow>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by(|left, right| {
        let left_dir = left.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        let right_dir = right.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        right_dir.cmp(&left_dir).then_with(|| {
            left.file_name()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&right.file_name().to_string_lossy().to_lowercase())
        })
    });

    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }

        let path = entry.path();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        let is_expanded = is_dir && expanded.contains(&path);

        rows.push(ExplorerRow {
            path: path.clone(),
            name: name.into(),
            depth,
            is_dir,
            expanded: is_expanded,
        });

        if is_expanded {
            collect_rows(&path, expanded, depth + 1, rows);
        }
    }
}

struct ExplorerPanel {
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    _observe: Subscription,
}

impl ExplorerPanel {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace: workspace.downgrade(),
            focus_handle: cx.focus_handle(),
            _observe: observe,
        }
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let workspace_ref = workspace.read(cx);

        let rows = workspace_ref.explorer_rows.clone();
        let active_path = workspace_ref.active_file().map(|file| file.path.clone());
        let open_paths: HashSet<PathBuf> = workspace_ref
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect();

        let border = cx.theme().border;
        let header_bg = cx.theme().tab_bar;
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().list_hover;
        let active_bg = cx.theme().list_active;
        let primary = cx.theme().primary;
        let foreground = cx.theme().foreground;

        let refresh_ws = self.workspace.clone();
        let header = h_flex()
            .h(px(34.))
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .px_2()
            .border_b_1()
            .border_color(border)
            .bg(header_bg)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child("EXPLORER"),
            )
            .child(
                Button::new("explorer-refresh")
                    .ghost()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .tooltip("Refresh")
                    .on_click(move |_, _, cx| {
                        refresh_ws
                            .update(cx, |workspace, cx| {
                                workspace.refresh_explorer();
                                cx.notify();
                            })
                            .ok();
                    }),
            );

        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar().py_1();

        for (index, row) in rows.into_iter().enumerate() {
            let ExplorerRow {
                path,
                name,
                depth,
                is_dir,
                expanded,
            } = row;
            let is_active = active_path.as_ref() == Some(&path);
            let is_open = open_paths.contains(&path);
            let icon = if is_dir {
                if expanded {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                }
            } else {
                IconName::FileCode
            };
            let row_ws = self.workspace.clone();
            let row_path = path.clone();

            list = list.child(
                h_flex()
                    .id(("explorer-row", index))
                    .h(px(26.))
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .pl(px(8. + depth as f32 * 14.))
                    .pr_2()
                    .text_sm()
                    .cursor_pointer()
                    .when(is_active, |this| this.bg(active_bg).text_color(foreground))
                    .when(!is_active && is_open, |this| this.text_color(foreground))
                    .when(!is_open && !is_dir, |this| this.text_color(muted))
                    .hover(move |style| style.bg(hover))
                    .on_click(move |_, window, cx| {
                        row_ws
                            .update(cx, |workspace, cx| {
                                if is_dir {
                                    workspace.toggle_dir(row_path.clone(), cx);
                                } else {
                                    workspace.open_path(row_path.clone(), window, cx);
                                }
                            })
                            .ok();
                    })
                    .child(Icon::new(icon).text_color(if is_dir { primary } else { muted }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name),
                    ),
            );
        }

        v_flex()
            .size_full()
            .child(header)
            .child(list)
            .into_any_element()
    }
}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str {
        "Explorer"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ExplorerPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("Explorer")
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

struct EditorPanel {
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    _observe: Subscription,
}

impl EditorPanel {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace: workspace.downgrade(),
            focus_handle: cx.focus_handle(),
            _observe: observe,
        }
    }
}

impl Render for EditorPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let workspace_ref = workspace.read(cx);

        let selected = workspace_ref.active;
        let font_size = workspace_ref.settings.font_size;
        let editor = workspace_ref.active_file().map(|file| file.editor.clone());
        let tabs: Vec<Tab> = workspace_ref
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let close_ws = self.workspace.clone();
                let label = if file.modified {
                    format!("{} •", file.name)
                } else {
                    file.name.to_string()
                };

                Tab::new().label(label).prefix(IconName::FileCode).suffix(
                    Button::new(("editor-close", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            close_ws
                                .update(cx, |workspace, cx| {
                                    workspace.close_file(index, window, cx);
                                })
                                .ok();
                        }),
                )
            })
            .collect();

        let open_ws = self.workspace.clone();
        let new_ws = self.workspace.clone();
        let save_ws = self.workspace.clone();
        let settings_ws = self.workspace.clone();

        let actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .pr_2()
            .child(
                Button::new("editor-open")
                    .ghost()
                    .xsmall()
                    .icon(IconName::FolderOpen)
                    .tooltip("Open File")
                    .on_click(move |_, window, cx| {
                        open_ws
                            .update(cx, |workspace, cx| {
                                workspace.open_file_dialog(window, cx);
                            })
                            .ok();
                    }),
            )
            .child(
                Button::new("editor-new")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip("New File")
                    .on_click(move |_, window, cx| {
                        new_ws
                            .update(cx, |workspace, cx| {
                                workspace.new_file_dialog(window, cx);
                            })
                            .ok();
                    }),
            )
            .child(
                Button::new("editor-save")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Save)
                    .tooltip("Save")
                    .on_click(move |_, window, cx| {
                        save_ws
                            .update(cx, |workspace, cx| {
                                workspace.save(window, cx);
                            })
                            .ok();
                    }),
            )
            .child(
                Button::new("editor-settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .on_click(move |_, window, cx| {
                        settings_ws
                            .update(cx, |workspace, cx| {
                                workspace.toggle_settings(window, cx);
                            })
                            .ok();
                    }),
            );

        let tab_ws = self.workspace.clone();
        let tab_bar = TabBar::new("editor-tabs")
            .small()
            .selected_index(selected)
            .children(tabs)
            .suffix(actions)
            .on_click(move |index, window, cx| {
                tab_ws
                    .update(cx, |workspace, cx| {
                        workspace.activate(*index, window, cx);
                    })
                    .ok();
            });

        let body: AnyElement =
            if let Some(editor) = editor {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        Editor::new(&editor)
                            .bordered(false)
                            .appearance(false)
                            .size_full()
                            .text_size(px(font_size)),
                    )
                    .into_any_element()
            } else {
                let empty_ws = self.workspace.clone();
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        Empty::new()
                            .header(
                                EmptyHeader::new()
                                    .media(
                                        EmptyMedia::new()
                                            .with_variant(EmptyMediaVariant::Icon)
                                            .child(IconName::FileCode),
                                    )
                                    .title(EmptyTitle::new().child("No file open"))
                                    .description(EmptyDescription::new().child(
                                        "Open a file from the Explorer, or create a new one.",
                                    )),
                            )
                            .child(
                                Button::new("editor-empty-open")
                                    .primary()
                                    .label("Open File")
                                    .on_click(move |_, window, cx| {
                                        empty_ws
                                            .update(cx, |workspace, cx| {
                                                workspace.open_file_dialog(window, cx);
                                            })
                                            .ok();
                                    }),
                            ),
                    )
                    .into_any_element()
            };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(tab_bar)
            .child(body)
            .into_any_element()
    }
}

impl Focusable for EditorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "Editor"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for EditorPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("Editor")
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

struct DiffPanel {
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    _observe: Subscription,
}

impl DiffPanel {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace: workspace.downgrade(),
            focus_handle: cx.focus_handle(),
            _observe: observe,
        }
    }
}

impl Render for DiffPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let workspace_ref = workspace.read(cx);

        let diff_state = workspace_ref.diff.clone();
        let has_file = workspace_ref.active_file().is_some();
        let diff_split = workspace_ref.settings.diff_split;
        let files = workspace_ref.diff.read(cx).files().to_vec();

        let additions: usize = files.iter().map(|file| file.additions()).sum();
        let deletions: usize = files.iter().map(|file| file.deletions()).sum();
        let changed = !files.is_empty();

        let mode_ws = self.workspace.clone();
        let header = h_flex()
            .h(px(34.))
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().tab_bar)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child("CHANGES"),
            )
            .child(div().flex_1())
            .when(additions > 0, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().success)
                        .child(format!("+{additions}")),
                )
            })
            .when(deletions > 0, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(format!("-{deletions}")),
                )
            })
            .child(
                Button::new("diff-layout")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Columns2)
                    .tooltip(if diff_split {
                        "Show unified diff"
                    } else {
                        "Show split diff"
                    })
                    .on_click(move |_, _, cx| {
                        mode_ws
                            .update(cx, |workspace, cx| {
                                workspace.set_diff_split(!diff_split, cx);
                            })
                            .ok();
                    }),
            );

        let body: AnyElement = if changed {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    Diff::new(&diff_state)
                        .size_full()
                        .line_number(true)
                        .syntax_highlight(true)
                        .soft_wrap(false),
                )
                .into_any_element()
        } else {
            let title = if has_file {
                "No changes"
            } else {
                "No file open"
            };
            let description = if has_file {
                "Edit the file to see its changes here."
            } else {
                "Open a file to compare it with its saved contents."
            };

            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    Empty::new().header(
                        EmptyHeader::new()
                            .media(
                                EmptyMedia::new()
                                    .with_variant(EmptyMediaVariant::Icon)
                                    .child(IconName::FileDiff),
                            )
                            .title(EmptyTitle::new().child(title))
                            .description(EmptyDescription::new().child(description)),
                    ),
                )
                .into_any_element()
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(header)
            .child(body)
            .into_any_element()
    }
}

impl Focusable for DiffPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for DiffPanel {}

impl BasePanel for DiffPanel {
    fn panel_name(&self) -> &'static str {
        "Changes"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DiffPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("Changes")
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}
