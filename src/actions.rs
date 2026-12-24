//! Everything Tern can do from a menu or shortcut. Kept apart from the views because the
//! `Action` derive needs the `gpui` crate name unshadowed.

use gpui::{Action, actions};
use serde::Deserialize;

actions!(
    tern,
    [
        NewTerminal,
        NewTerminalInFolder,
        NewProject,
        NewTextFile,
        NewWindow,
        OpenFolder,
        SaveFile,
        CloseTab,
        CloseWindow,
        ToggleFiles,
        ToggleGit,
        ToggleRemote,
        FocusTerminal,
        ClearTerminal,
        NextTerminal,
        PrevTerminal,
        SplitTerminal,
        NextPane,
        PrevPane,
        OwnTab,
        NextProject,
        PrevProject,
        FontBigger,
        FontSmaller,
        FontReset,
        RenameWorkspace,
        Quit,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        OpenSettings,
        CloseSettings,
        CheckForUpdates,
        ReportIssue,
        CommandPalette,
        QuickOpen,
        FormatDocument,
        GoToDefinition,
        ToggleRendered,
        ToggleSidebar,
        ToggleFocusMode,
        AddTask,
        SwitchTask,
    ]
);

#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SelectTerminal {
    pub index: usize,
}

/// ⌘1…⌘9: the nth project in the list on the left.
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SelectProject {
    pub index: usize,
}

/// A command (by its id in `bindings.rs`), for a key chosen for one part of the window. The menu bar shows the key of
/// an item's own action and runs it wherever the keyboard is, so such a key can't be that action's.
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct RunCommand {
    pub id: String,
}

#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct OpenRecent {
    pub id: String,
}

/// Theme from the View menu: "dark", "light" or "system".
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SetTheme {
    pub theme: String,
}

/// Show or hide a line in the project list: "folder", "branch" or "program".
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct ToggleListDetail {
    pub detail: String,
}

/// Where the editor goes: "beside" the terminal, "above" or "below" it.
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SetEditorPosition {
    pub at: String,
}

/// How the terminals in one tab are laid out: "beside" each other or "stacked".
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SetTerminalSplit {
    pub to: String,
}

/// Where the projects go: "left" (a list on the left) or "top" (a bar under the title bar).
#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SetProjectList {
    pub at: String,
}
