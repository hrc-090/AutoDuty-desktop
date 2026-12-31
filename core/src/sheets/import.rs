//! Read a user-picked workbook once for review. Only the reviewed values may
//! reach the destination, and a later edit of the source invalidates the plan.
use super::{Kind, version};
use crate::{Result, Table, excel};
use chrono::Local;
use std::{fs, path::PathBuf};

#[derive(Debug)]
pub struct ImportPlan {
    kind: Kind,
    path: PathBuf,
    source_version: String,
    table: Table,
    added_date: bool,
}

impl ImportPlan {
    pub fn read(kind: Kind, path: PathBuf) -> Result<Self> {
        let bytes = fs::read(&path).map_err(|e| format!("无法读取所选文件：{e}"))?;
        let mut table = excel::parse(kind, &bytes)?;
        if table.rows.is_empty() {
            return Err("文件为空或没有数据行".into());
        }
        let added_date = kind == Kind::Duty && table.date_index().is_none();
        if kind == Kind::Duty {
            table.date_first()?;
            table.validate_dates(Local::now().date_naive())?;
        }
        Ok(Self {
            kind,
            path,
            source_version: version(&bytes),
            table,
            added_date,
        })
    }

    pub fn table(&self) -> &Table {
        &self.table
    }

    pub fn added_date(&self) -> bool {
        self.added_date
    }

    pub(super) fn into_table(self) -> Table {
        self.table
    }

    pub(super) fn checked_table(self, kind: Kind) -> Result<Table> {
        if kind != self.kind {
            return Err("导入目标已改变，请重新选择文件".into());
        }
        let bytes = fs::read(&self.path).map_err(|_| "源文件已移走或无法读取，请重新选择文件")?;
        if version(&bytes) != self.source_version {
            return Err("源文件已更改，请重新预览导入内容".into());
        }
        Ok(self.table)
    }
}
