use crate::Result;
use serde::Serialize;
use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;

// Stage in the destination directory so a single rename can replace an existing file on Windows.
pub(crate) fn stage(path: &Path, data: &[u8]) -> Result<NamedTempFile> {
    let dir = path.parent().ok_or("没有找到数据目录")?;
    let mut temp = NamedTempFile::new_in(dir).map_err(|e| format!("无法创建临时文件：{e}"))?;
    temp.write_all(data)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|e| format!("临时文件写入失败：{e}"))?;
    Ok(temp)
}

pub(crate) fn commit(path: &Path, temp: NamedTempFile) -> Result<()> {
    temp.persist(path)
        .map_err(|e| format!("保存失败，请检查文件是否被占用：{}", e.error))?;
    Ok(())
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    commit(path, stage(path, &data)?)
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "数据文件格式有误，原文件已保留".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("无法读取本地数据：{err}")),
    }
}
