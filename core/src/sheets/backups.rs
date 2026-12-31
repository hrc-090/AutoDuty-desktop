//! Preserve the exact Excel file before a value-only edit. A backup's identity
//! is captured when the user opens the list, never inferred from its row index.
use super::{Cache, EditResult, Kind, Workbooks, version};
use crate::{Result, excel, storage};
use chrono::Utc;
use std::{fs, path::PathBuf};

const KEEP: usize = 5;

#[derive(Clone, Debug)]
pub struct Backup {
    kind: Kind,
    stamp: i64,
    version: String,
    size: u64,
}

impl Backup {
    pub fn created_micros(&self) -> i64 {
        self.stamp
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn name(&self) -> String {
        format!("{:020}-{}.xlsx", self.stamp, self.version)
    }

    fn parse(kind: Kind, name: &str, size: u64) -> Option<Self> {
        let (stamp, version) = name.strip_suffix(".xlsx")?.split_once('-')?;
        if stamp.len() != 20
            || !stamp.bytes().all(|b| b.is_ascii_digit())
            || version.len() != 64
            || !version
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return None;
        }
        let stamp = stamp.parse().ok()?;
        chrono::DateTime::from_timestamp_micros(stamp)?;
        Some(Self {
            kind,
            stamp,
            version: version.into(),
            size,
        })
    }
}

impl Workbooks {
    pub fn backup_dir(&self, kind: Kind) -> PathBuf {
        self.dir.join("backups").join(match kind {
            Kind::Duty => "duty",
            Kind::Alias => "alias",
        })
    }

    pub fn backups(&self, kind: Kind) -> Result<Vec<Backup>> {
        let _guard = self.cache.lock().map_err(|_| "读取备份失败")?;
        Ok(self
            .list_backups(kind)?
            .into_iter()
            .filter(|entry| self.backup_bytes(entry).is_ok())
            .take(KEEP)
            .collect())
    }

    fn list_backups(&self, kind: Kind) -> Result<Vec<Backup>> {
        let entries = match fs::read_dir(self.backup_dir(kind)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("无法读取备份目录：{e}")),
        };
        let mut found = vec![];
        for entry in entries {
            let entry = entry.map_err(|e| format!("无法读取备份目录：{e}"))?;
            let meta = entry
                .metadata()
                .map_err(|e| format!("无法读取备份信息：{e}"))?;
            if meta.is_file()
                && let Some(item) =
                    Backup::parse(kind, &entry.file_name().to_string_lossy(), meta.len())
            {
                found.push(item);
            }
        }
        found.sort_unstable_by_key(|b| std::cmp::Reverse(b.stamp));
        Ok(found)
    }

    fn backup_bytes(&self, backup: &Backup) -> Result<Vec<u8>> {
        let path = self.backup_dir(backup.kind).join(backup.name());
        let bytes = fs::read(path).map_err(|_| "备份已移走或无法读取，请重新打开备份列表")?;
        if version(&bytes) != backup.version {
            return Err("备份内容已改变，未覆盖当前工作簿".into());
        }
        Ok(bytes)
    }

    fn create_backup(&self, kind: Kind, data: &[u8], id: &str) -> Result<()> {
        let folder = self.backup_dir(kind);
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let latest = self.list_backups(kind)?.into_iter().next();
        // A blocked rename (e.g. Excel has the file open) can leave an already
        // valid backup behind. Reusing it avoids evicting useful older copies.
        if let Some(ref prior) = latest
            && prior.version == id
            && self.backup_bytes(prior).is_ok()
        {
            return Ok(());
        }
        let stamp = Utc::now()
            .timestamp_micros()
            .max(latest.map_or(0, |b| b.stamp + 1));
        let item = Backup {
            kind,
            stamp,
            version: id.into(),
            size: data.len() as u64,
        };
        let path = folder.join(item.name());
        storage::stage(&path, data)?
            .persist_noclobber(path)
            .map_err(|e| e.error.to_string())?;
        Ok(())
    }

    fn prune_backups(&self, kind: Kind) {
        // A cleanup error cannot turn a successful commit into a failed save.
        // Never delete renamed, modified or unrelated files in this folder.
        if let Ok(versions) = self.list_backups(kind)
            && versions.len() > KEEP
        {
            for old in versions
                .into_iter()
                .filter(|item| self.backup_bytes(item).is_ok())
                .skip(KEEP)
            {
                let _ = fs::remove_file(self.backup_dir(kind).join(old.name()));
            }
        }
    }

    /// Restore the original bytes, including styles, formulas and other sheets.
    /// Even a damaged current workbook can be recovered using its content ID.
    pub fn restore(&self, backup: &Backup, expected: &str) -> Result<EditResult> {
        let mut cache = self.cache.lock().map_err(|_| "恢复工作簿失败")?;
        let bytes = self.backup_bytes(backup)?;
        excel::parse(backup.kind, &bytes).map_err(|_| "无法读取所选备份，请选择其他版本")?;
        let result = EditResult {
            success: true,
            message: "已恢复所选备份，原文件已保留".into(),
            ..Default::default()
        };
        self.replace(&mut cache, backup.kind, expected, &bytes, result)
    }

    pub(super) fn replace(
        &self,
        cache: &mut Cache,
        kind: Kind,
        expected: &str,
        bytes: &[u8],
        mut result: EditResult,
    ) -> Result<EditResult> {
        let path = self.path(kind);
        let current = self.bytes(kind)?;
        let id = version(&current);
        if id != expected {
            return Ok(EditResult::conflict(id));
        }
        result.version = version(bytes);
        if id == result.version {
            result.message = "当前工作簿已是所选版本".into();
            return Ok(result);
        }
        let staged = storage::stage(&path, bytes)?;
        self.create_backup(kind, &current, &id)
            .map_err(|e| format!("无法备份，原工作簿未更改。{e}"))?;
        self.check_alias_version(result.alias_version.as_deref())?;
        // Excel can replace the file during either encoding or backup.
        let latest = self.version(kind)?;
        if latest != expected {
            return Ok(EditResult::conflict(latest));
        }
        storage::commit(&path, staged)?;
        cache.remove(&kind);
        self.prune_backups(kind);
        Ok(result)
    }
}
