use super::*;
use gpui::EventEmitter;

mod host;
mod views;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct CollectionTreeRow {
    pub(crate) node: model::TreeNode,
    pub(crate) depth: usize,
    pub(crate) label: String,
    pub(crate) expanded: Option<bool>,
    pub(crate) method: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct CollectionTreeHostContext {
    pub(crate) has_collections: bool,
    pub(crate) rows: Vec<CollectionTreeRow>,
    pub(crate) collection_directories: Vec<(usize, Vec<String>)>,
    pub(crate) request_names: Vec<String>,
    pub(crate) active_request: usize,
    pub(crate) current_collection: usize,
    pub(crate) current_directory: String,
    pub(crate) importers: Vec<plugins::CollectionImportEntry>,
}

pub(crate) enum CollectionTreeEvent {
    AddRequest,
    CreateCollection,
    OpenCurlImport,
    ImportCollectionWithPlugin(plugins::CollectionImportEntry),
    SelectRequest(usize),
    SelectDirectory {
        collection: usize,
        path: String,
    },
    OpenDirectorySettings {
        collection: usize,
        path: String,
    },
    DirectoryMenuAction {
        collection: usize,
        path: String,
        action: usize,
    },
    DuplicateRequest(usize),
    DeleteRequest(usize),
    DeleteDirectory {
        collection: usize,
        path: String,
    },
    DropNode {
        source: model::TreeNode,
        target: model::TreeNode,
        placement: model::Placement,
    },
    ClearTabMenu,
    FocusRoot,
}

pub(crate) fn node_key(node: &model::TreeNode) -> String {
    match node {
        model::TreeNode::Request(index) => format!("request-leaf:{index}"),
        model::TreeNode::Directory { collection, path } => {
            format!("request-directory:{collection}:{path}")
        }
    }
}

pub(crate) struct CollectionTreeSidebar {
    pub(crate) filter: Entity<TextEntry>,
    pub(crate) show_collection_menu: bool,
    pub(crate) collapsed_directories: HashSet<(usize, String)>,
    pub(crate) hovered_tree_row: Option<String>,
    pub(crate) tree_drop: Option<(model::TreeNode, model::Placement)>,
    pub(crate) tree_menu: Option<(usize, String)>,
    pub(crate) tree_context_menu: Option<(gpui::Point<gpui::Pixels>, Option<model::TreeNode>)>,
    pub(crate) request_menu: Option<usize>,
    pub(crate) tree_delete: Option<model::TreeNode>,
    pub(super) host: CollectionTreeHostContext,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CollectionTreeEvent> for CollectionTreeSidebar {}

impl CollectionTreeSidebar {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextEntry::new(cx, "筛选集合、目录或请求…", ""));
        let filter_sub = cx.observe(&filter, |_, _, cx| cx.notify());
        Self {
            filter,
            show_collection_menu: false,
            collapsed_directories: HashSet::new(),
            hovered_tree_row: None,
            tree_drop: None,
            tree_menu: None,
            tree_context_menu: None,
            request_menu: None,
            tree_delete: None,
            host: CollectionTreeHostContext::default(),
            _subscriptions: vec![filter_sub],
        }
    }

    pub(crate) fn sync_host_context(&mut self, host: CollectionTreeHostContext) {
        self.host = host;
    }

    pub(crate) fn node_from_key(&self, key: &str) -> Option<model::TreeNode> {
        if let Some(index) = key
            .strip_prefix("request-leaf:")
            .and_then(|s| s.parse::<usize>().ok())
        {
            return (index < self.host.request_names.len())
                .then_some(model::TreeNode::Request(index));
        }
        let (collection, path) = key.strip_prefix("request-directory:")?.split_once(':')?;
        let collection = collection.parse::<usize>().ok()?;
        let (_, names) = self
            .host
            .collection_directories
            .iter()
            .find(|(idx, _)| *idx == collection)?;
        if !path.is_empty() && !names.iter().any(|name| name == path) {
            return None;
        }
        Some(model::TreeNode::Directory {
            collection,
            path: path.into(),
        })
    }

    pub(crate) fn set_filter(&mut self, value: &str, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |entry, cx| entry.set_value(value.to_owned(), cx));
        cx.notify();
    }

    pub(crate) fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.set_filter("", cx);
    }

    pub(crate) fn clear_menus(&mut self, cx: &mut Context<Self>) {
        self.show_collection_menu = false;
        self.tree_menu = None;
        self.tree_context_menu = None;
        self.request_menu = None;
        self.tree_delete = None;
        cx.notify();
    }

    pub(crate) fn clear_all_state(&mut self, cx: &mut Context<Self>) {
        self.collapsed_directories.clear();
        self.hovered_tree_row = None;
        self.tree_drop = None;
        self.clear_menus(cx);
    }

    pub(crate) fn dismiss_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.request_menu.take().is_some()
            || self.tree_delete.take().is_some()
            || self.tree_menu.take().is_some()
            || self.tree_context_menu.take().is_some()
            || std::mem::take(&mut self.show_collection_menu)
        {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn expand_ancestors(
        &mut self,
        collection: usize,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        let mut current = path;
        loop {
            self.collapsed_directories
                .remove(&(collection, current.to_owned()));
            if current.is_empty() {
                break;
            }
            current = RequestGroups::parent(current);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn collapse_all(&mut self, collections: &[RequestGroups], cx: &mut Context<Self>) {
        for (collection, group) in collections.iter().enumerate() {
            self.collapsed_directories
                .insert((collection, String::new()));
            for path in &group.names {
                self.collapsed_directories
                    .insert((collection, path.clone()));
            }
        }
        self.tree_context_menu = None;
        cx.notify();
    }

    pub(crate) fn collapse_all_from_host(&mut self, cx: &mut Context<Self>) {
        for (collection, names) in &self.host.collection_directories {
            self.collapsed_directories
                .insert((*collection, String::new()));
            for path in names {
                self.collapsed_directories
                    .insert((*collection, path.clone()));
            }
        }
        self.tree_context_menu = None;
        cx.notify();
    }

    pub(crate) fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.collapsed_directories.clear();
        self.tree_context_menu = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn all_directories_collapsed(&self, collections: &[RequestGroups]) -> bool {
        collections.iter().enumerate().all(|(collection, group)| {
            self.collapsed_directories
                .contains(&(collection, String::new()))
                && group
                    .names
                    .iter()
                    .all(|path| self.collapsed_directories.contains(&(collection, path.clone())))
        })
    }

    pub(crate) fn all_host_directories_collapsed(&self) -> bool {
        self.host
            .collection_directories
            .iter()
            .all(|(collection, names)| {
                self.collapsed_directories
                    .contains(&(*collection, String::new()))
                    && names.iter().all(|path| {
                        self.collapsed_directories
                            .contains(&(*collection, path.clone()))
                    })
            })
    }

    pub(crate) fn remap_collapsed_after_rename(&mut self, collection: usize, old: &str, new: &str) {
        let prefix = format!("{old}/");
        self.collapsed_directories = self
            .collapsed_directories
            .iter()
            .map(|(col, path)| {
                if *col == collection && (path == old || path.starts_with(&prefix)) {
                    (*col, format!("{new}{}", &path[old.len()..]))
                } else {
                    (*col, path.clone())
                }
            })
            .collect();
    }

    pub(crate) fn retain_collapsed_after_delete(&mut self, collection: usize, path: &str) {
        let prefix = format!("{path}/");
        self.collapsed_directories
            .retain(|(c, folder)| *c != collection || (folder != path && !folder.starts_with(&prefix)));
    }
}
