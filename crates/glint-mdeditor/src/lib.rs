pub mod storage;
mod workspace;

pub use workspace::{
    CloseDocument, MarkdownWorkspace, NewDocument, OpenDocument, QuitWorkspace,
    RegisterDefaultAppHandler, SaveDocument, SendToAgentHandler, bind_workspace_keys,
    open_external,
};

mod feature;
pub use feature::NAVIGATION;
