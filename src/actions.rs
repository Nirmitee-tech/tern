//! Everything Tern can do from a menu or shortcut. Kept apart from the views because the
//! `Action` derive needs the `gpui` crate name unshadowed.

use gpui::{Action, actions};
use serde::Deserialize;

actions!(
    tern,
    [
        NewTerminal,
        NewTerminalInFolder,
        NewWindow,
        OpenFolder,
        SaveFile,
        CloseTab,
        CloseWindow,
        ToggleFiles,
        ToggleGit,
        FocusTerminal,
        ClearTerminal,
        NextTerminal,
        PrevTerminal,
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
    ]
);

#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct SelectTerminal {
    pub index: usize,
}

#[derive(Clone, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = tern)]
pub struct OpenRecent {
    pub id: String,
}

