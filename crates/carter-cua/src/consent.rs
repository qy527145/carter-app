//! 应用级授权的持久化。
//!
//! DSH 的模型是「智能体只能操作你已授权的应用」，并且授权在**连接之间**保留
//! （`saved permissions` 活过 `cua_reset`）。这里同样：默认拒绝，允许要显式落盘。
//!
//! 落盘格式是给人看的普通 JSON，不是二进制 —— 出问题时用户可以自己打开改。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::types::{CuaError, CuaResult, ErrorCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    Allow,
    Deny,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    apps: BTreeMap<String, Grant>,
}

/// 授权表。没有记录 = 拒绝（fail-closed）。
#[derive(Debug)]
pub struct GrantStore {
    /// `None` = 只在内存里存活（测试、或还没确定数据目录）。
    path: Option<PathBuf>,
    apps: BTreeMap<String, Grant>,
}

impl GrantStore {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            apps: BTreeMap::new(),
        }
    }

    /// 读盘。文件不存在或读坏了都当空表 —— 授权表坏了不该让整个应用起不来，
    /// 代价只是用户需要重新授权一次。
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let apps = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<File>(&s).ok())
            .map(|f| f.apps)
            .unwrap_or_default();
        Self {
            path: Some(path),
            apps,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 没有记录一律拒绝。
    pub fn get(&self, app: &str) -> Grant {
        self.apps.get(app).copied().unwrap_or(Grant::Deny)
    }

    pub fn is_allowed(&self, app: &str) -> bool {
        self.get(app) == Grant::Allow
    }

    /// 记一条并落盘。先写临时文件再 rename：写到一半断电不会留下半个 JSON。
    pub fn set(&mut self, app: &str, grant: Grant) -> CuaResult<()> {
        self.apps.insert(app.to_string(), grant);
        self.flush()
    }

    pub fn revoke(&mut self, app: &str) -> CuaResult<()> {
        self.apps.remove(app);
        self.flush()
    }

    pub fn list(&self) -> Vec<(String, Grant)> {
        self.apps.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }

    fn flush(&self) -> CuaResult<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                CuaError::new(ErrorCode::Internal, format!("建目录失败 {dir:?}: {e}"))
            })?;
        }
        let body = serde_json::to_vec_pretty(&File {
            apps: self.apps.clone(),
        })
        .map_err(|e| CuaError::new(ErrorCode::Internal, format!("序列化授权表失败: {e}")))?;

        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &body).map_err(|e| {
            CuaError::new(ErrorCode::Internal, format!("写授权表失败 {tmp:?}: {e}"))
        })?;
        std::fs::rename(&tmp, path).map_err(|e| {
            CuaError::new(ErrorCode::Internal, format!("替换授权表失败 {path:?}: {e}"))
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_deny() {
        let s = GrantStore::in_memory();
        assert_eq!(s.get("notepad"), Grant::Deny);
        assert!(!s.is_allowed("notepad"));
    }

    #[test]
    fn grant_survives_reload() {
        let dir = std::env::temp_dir().join(format!("carter-cua-{}", std::process::id()));
        let path = dir.join("grants.json");
        let _ = std::fs::remove_file(&path);

        let mut s = GrantStore::open(&path);
        s.set("notepad", Grant::Allow).unwrap();
        drop(s);

        let again = GrantStore::open(&path);
        assert!(again.is_allowed("notepad"));

        // revoke 之后要能被重新读到
        let mut again = again;
        again.revoke("notepad").unwrap();
        assert!(!GrantStore::open(&path).is_allowed("notepad"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_degrades_to_empty() {
        let dir = std::env::temp_dir().join(format!("carter-cua-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("grants.json");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(!GrantStore::open(&path).is_allowed("notepad"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
