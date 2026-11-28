mod diff;
mod workspace;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use workspace::Workspace;

actions!(
    tcode,
    [
        Save,
        SaveAs,
        OpenFile,
        NewFile,
        CloseTab,
        ToggleSettings,
        ToggleLeftDock,
        ToggleBottomDock,
        NextTab,
        PrevTab,
    ]
);

fn key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("ctrl-shift-s", SaveAs, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("ctrl-o", OpenFile, None),
        KeyBinding::new("cmd-n", NewFile, None),
        KeyBinding::new("ctrl-n", NewFile, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("ctrl-w", CloseTab, None),
        KeyBinding::new("cmd-,", ToggleSettings, None),
        KeyBinding::new("ctrl-,", ToggleSettings, None),
        KeyBinding::new("cmd-b", ToggleLeftDock, None),
        KeyBinding::new("ctrl-b", ToggleLeftDock, None),
        KeyBinding::new("cmd-j", ToggleBottomDock, None),
        KeyBinding::new("ctrl-j", ToggleBottomDock, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
    ]
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        cx.bind_keys(key_bindings());

        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("tcode".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(760.), px(480.))),
            ..Default::default()
        };

        open_window(options, cx, |window, cx| {
            let workspace = cx.new(|cx| Workspace::new(window, cx));
            workspace.update(cx, |workspace, cx| workspace.setup(window, cx));
            workspace
        })
        .expect("failed to open window");
    });
}
