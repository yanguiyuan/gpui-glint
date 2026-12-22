use gpui_glint::components::FileFallback;
use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
};

#[derive(Debug)]
pub struct PreviewSource {
    path: PathBuf,
    size: u64,
    git: Option<(PathBuf, String)>,
    root: Option<PathBuf>,
}

impl PreviewSource {
    pub fn local(path: &Path, size: u64) -> Self {
        Self {
            path: path.into(),
            size,
            git: None,
            root: None,
        }
    }
    pub fn worktree(root: &Path, path: &Path, size: u64) -> Self {
        Self {
            root: Some(root.into()),
            ..Self::local(path, size)
        }
    }
    pub fn blob(root: &Path, path: &Path, spec: &str, size: u64) -> Self {
        Self {
            git: Some((root.into(), spec.into())),
            ..Self::local(path, size)
        }
    }
    pub fn fallback(self, binary: bool) -> FileFallback {
        FileFallback::new(self.path.clone(), self.size, binary, move |offset, len| {
            self.read(offset, len).map_err(|e| e.to_string())
        })
    }
    fn read(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        if let Some((root, spec)) = &self.git {
            let mut child = crate::child_process::command("git")
                .current_dir(root)
                .args(["cat-file", "blob", spec])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let mut stream = child.stdout.take().unwrap();
            let result = std::io::copy(&mut stream.by_ref().take(offset), &mut std::io::sink())
                .and_then(|_| stream.take(len as u64).read_to_end(&mut bytes));
            let _ = child.kill();
            child.wait()?;
            result?;
        } else {
            if let Some(root) = &self.root
                && (self.path.symlink_metadata()?.file_type().is_symlink()
                    || !self.path.canonicalize()?.starts_with(root))
            {
                return Err(std::io::Error::other("文件位于仓库外，未读取"));
            }
            let mut file = std::fs::File::open(&self.path)?;
            file.seek(SeekFrom::Start(offset))?;
            file.take(len as u64).read_to_end(&mut bytes)?;
        }
        if bytes.len() as u64 != self.size.saturating_sub(offset).min(len as u64) {
            return Err(std::io::Error::other("文件已更改或无法读取，请重新打开"));
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_reads_requested_range_from_index_and_disk() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let path = root.join("sample");
        let git = |dir: &Path, args: &[&str]| {
            let out = crate::child_process::command("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&root, &["init"]);
        std::fs::write(&path, b"abc123").unwrap();
        git(&root, &["add", "sample"]);
        std::fs::write(&path, b"xyz456").unwrap();
        let index = PreviewSource::blob(&root, &path, ":0:sample", 6);
        let disk = PreviewSource::worktree(&root, &path, 6);
        assert_eq!(index.read(2, 3).unwrap(), b"c12");
        assert_eq!(disk.read(2, 3).unwrap(), b"z45");
        assert_eq!(disk.read(4, 9).unwrap(), b"56");
    }
}
