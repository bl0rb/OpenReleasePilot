//! The few things an upload does on a server, behind a trait: implemented by `sftp::Connection`,
//! and in memory for tests.

use anyhow::Result;
use std::io::Read;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteKind {
    File,
    Dir,
    Symlink,
    Other,
}

#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub name: String,
    pub kind: RemoteKind,
    pub size: u64,
}

pub trait RemoteFs {
    /// The entries of a folder; `None` when it does not exist.
    fn list_dir(&self, path: &str) -> Result<Option<Vec<RemoteEntry>>>;
    /// What is at `path`, without following a symlink; `None` when there is nothing.
    fn lstat(&self, path: &str) -> Result<Option<RemoteEntry>>;
    fn read(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;
    fn mkdir(&self, path: &str) -> Result<()>;
    /// Creates or replaces the file; also fails when closing it fails.
    fn write(&self, path: &str, source: &mut dyn Read) -> Result<()>;
    /// Without `overwrite` an existing `to` is an error.
    fn rename(&self, from: &str, to: &str, overwrite: bool) -> Result<()>;
    /// `false` when there was no such file.
    fn remove_file(&self, path: &str) -> Result<bool>;
    /// Only an empty folder.
    fn remove_dir(&self, path: &str) -> Result<()>;
}

#[cfg(test)]
pub(crate) mod memory {
    use super::{RemoteEntry, RemoteFs, RemoteKind};
    use crate::shell::Runner;
    use anyhow::{bail, Result};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::sync::Arc;

    #[derive(Clone, PartialEq, Debug)]
    pub enum Node {
        File(Vec<u8>),
        Dir,
        Symlink,
    }

    /// A server in memory. Logs every writing call and can fail on demand.
    #[derive(Default)]
    pub struct MemoryRemote {
        pub nodes: RefCell<BTreeMap<String, Node>>,
        pub log: RefCell<Vec<String>>,
        /// Overwriting renames onto an existing file fail, as on SFTP v3 servers.
        pub no_overwrite: Cell<bool>,
        pub fail_plain_rename: Cell<bool>,
        /// An overwriting rename happens but reports an error.
        pub lose_rename_reply: Cell<bool>,
        /// `remove_file` fails for paths ending like this.
        pub fail_remove: RefCell<Option<String>>,
        /// The n-th write (1-based) fails.
        pub fail_write: Cell<Option<usize>>,
        pub fail_list: Cell<bool>,
        /// Cancels during the n-th write (1-based), which then stops in the middle.
        pub cancel_in_write: RefCell<Option<(usize, Arc<Runner>)>>,
        writes: Cell<usize>,
    }

    impl MemoryRemote {
        pub fn new(root: &str) -> Self {
            let remote = Self::default();
            remote.dir(root);
            remote
        }

        pub fn dir(&self, path: &str) {
            self.nodes.borrow_mut().insert(path.into(), Node::Dir);
        }

        pub fn file(&self, path: &str, content: &str) {
            self.nodes.borrow_mut().insert(path.into(), Node::File(content.as_bytes().to_vec()));
        }

        pub fn link(&self, path: &str) {
            self.nodes.borrow_mut().insert(path.into(), Node::Symlink);
        }

        pub fn content(&self, path: &str) -> Option<String> {
            match self.nodes.borrow().get(path) {
                Some(Node::File(data)) => Some(String::from_utf8_lossy(data).into_owned()),
                _ => None,
            }
        }

        pub fn temps(&self) -> Vec<String> {
            self.nodes.borrow().keys().filter(|p| p.ends_with(".ofu-upload")).cloned().collect()
        }

        fn entry(name: &str, node: &Node) -> RemoteEntry {
            let (kind, size) = match node {
                Node::File(data) => (RemoteKind::File, data.len() as u64),
                Node::Dir => (RemoteKind::Dir, 0),
                Node::Symlink => (RemoteKind::Symlink, 0),
            };
            RemoteEntry { name: name.into(), kind, size }
        }

        fn parent_exists(&self, path: &str) -> bool {
            path.rsplit_once('/').is_none_or(|(parent, _)| self.nodes.borrow().get(parent) == Some(&Node::Dir))
        }
    }

    impl RemoteFs for MemoryRemote {
        fn list_dir(&self, path: &str) -> Result<Option<Vec<RemoteEntry>>> {
            if self.fail_list.get() {
                bail!("Liste nicht lesbar");
            }
            let nodes = self.nodes.borrow();
            if nodes.get(path) != Some(&Node::Dir) {
                return Ok(None);
            }
            let prefix = if path == "." { String::new() } else { format!("{}/", path.trim_end_matches('/')) };
            Ok(Some(
                nodes
                    .iter()
                    .filter_map(|(key, node)| {
                        let name = key.strip_prefix(&prefix)?;
                        (!name.is_empty() && name != "." && !name.contains('/')).then(|| Self::entry(name, node))
                    })
                    .collect(),
            ))
        }

        fn lstat(&self, path: &str) -> Result<Option<RemoteEntry>> {
            Ok(self.nodes.borrow().get(path).map(|node| Self::entry(path.rsplit('/').next().unwrap_or(path), node)))
        }

        fn read(&self, path: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
            let Some(Node::File(data)) = self.nodes.borrow().get(path).cloned() else { bail!("{path} nicht lesbar") };
            data.chunks(2).try_for_each(sink)
        }

        fn mkdir(&self, path: &str) -> Result<()> {
            self.log.borrow_mut().push(format!("mkdir {path}"));
            if !self.parent_exists(path) || self.nodes.borrow().contains_key(path) {
                bail!("mkdir {path} fehlgeschlagen");
            }
            self.dir(path);
            Ok(())
        }

        fn write(&self, path: &str, source: &mut dyn Read) -> Result<()> {
            self.log.borrow_mut().push(format!("write {path}"));
            if !self.parent_exists(path) {
                bail!("Ordner fehlt: {path}");
            }
            let n = self.writes.get() + 1;
            self.writes.set(n);
            // What an interrupted write leaves behind.
            self.file(path, "");
            if let Some((at, cancel)) = self.cancel_in_write.borrow().as_ref() {
                if *at == n {
                    cancel.cancel();
                }
            }
            if self.fail_write.get() == Some(n) {
                bail!("Schreiben fehlgeschlagen");
            }
            let mut data = Vec::new();
            source.read_to_end(&mut data)?;
            self.nodes.borrow_mut().insert(path.into(), Node::File(data));
            Ok(())
        }

        fn rename(&self, from: &str, to: &str, overwrite: bool) -> Result<()> {
            self.log.borrow_mut().push(format!("rename {from} {to} {overwrite}"));
            let exists = self.nodes.borrow().contains_key(to);
            if (exists && (!overwrite || self.no_overwrite.get())) || (!overwrite && self.fail_plain_rename.get()) {
                bail!("rename fehlgeschlagen");
            }
            let Some(node) = self.nodes.borrow_mut().remove(from) else { bail!("{from} fehlt") };
            self.nodes.borrow_mut().insert(to.into(), node);
            if overwrite && self.lose_rename_reply.get() {
                bail!("Antwort verloren");
            }
            Ok(())
        }

        fn remove_file(&self, path: &str) -> Result<bool> {
            self.log.borrow_mut().push(format!("remove {path}"));
            if self.fail_remove.borrow().as_ref().is_some_and(|end| path.ends_with(end)) {
                bail!("keine Berechtigung");
            }
            if self.nodes.borrow().get(path) == Some(&Node::Dir) {
                bail!("{path} ist ein Ordner");
            }
            Ok(self.nodes.borrow_mut().remove(path).is_some())
        }

        fn remove_dir(&self, path: &str) -> Result<()> {
            self.log.borrow_mut().push(format!("rmdir {path}"));
            if self.nodes.borrow().get(path) != Some(&Node::Dir) || self.nodes.borrow().keys().any(|k| k.starts_with(&format!("{path}/"))) {
                bail!("rmdir {path} fehlgeschlagen");
            }
            self.nodes.borrow_mut().remove(path);
            Ok(())
        }
    }
}
