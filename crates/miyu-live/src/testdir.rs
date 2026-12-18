//! 测试用的临时目录：每个测试一个，名字带进程号和测试自己的名字，测试结束删掉。里面只放几个小文件。

use std::path::{Path, PathBuf};

/// 一个临时目录。
pub struct TempDir(PathBuf);

impl TempDir {
    /// 新建 `<系统临时目录>/miyu-live-test-<进程号>-<name>`（已有的先清掉）。
    pub fn new(name: &str) -> TempDir {
        let path =
            std::env::temp_dir().join(format!("miyu-live-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    /// 路径。
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
