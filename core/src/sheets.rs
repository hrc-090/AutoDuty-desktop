use crate::{
    Preview, Result, Table,
    duty::{Aliases, Ambiguity},
    excel, storage,
};
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Duty,
    Alias,
}

impl Kind {
    pub(crate) fn file_name(self) -> &'static str {
        match self {
            Self::Duty => "值日表.xlsx",
            Self::Alias => "aliases.xlsx",
        }
    }

    fn sample(self) -> Table {
        let strings = |values: &[&str]| values.iter().map(|s| s.to_string()).collect();
        match self {
            Self::Duty => Table {
                headers: strings(&["星期", "扫", "拖", "倒", "伞", "值日日期", "组次", "注"]),
                rows: vec![
                    strings(&["", "张三", "李四", "王五", "赵六", "", "1", ""]),
                    strings(&["", "钱七", "孙八", "周九", "吴十", "", "2", ""]),
                ],
            },
            Self::Alias => Table {
                headers: strings(&["中文名", "别名"]),
                rows: vec![strings(&["张三", "zs"]), strings(&["李四", "lisi"])],
            },
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(flatten)]
    pub table: Table,
    pub date_index: Option<usize>,
    pub version: String,
}

// File paths never come from IPC. Import requires a native file picker in the host.
pub enum Edit {
    Save(Table),
    Import(PathBuf),
    Assign { weekdays: Vec<u8> },
    Fill,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", content = "data", rename_all = "lowercase")]
pub enum Action {
    Save(Table),
    Import {},
    Assign { weekdays: Vec<u8> },
    Fill {},
}

#[derive(Debug, Deserialize)]
pub struct EditRequest {
    pub name: Kind,
    pub version: String,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Default, Serialize)]
pub struct EditResult {
    pub success: bool,
    pub conflict: bool,
    pub canceled: bool,
    pub message: String,
    pub assigned: usize,
    pub changed: usize,
    pub ambiguities: Vec<Ambiguity>,
    pub version: String,
}

impl EditResult {
    fn conflict(version: String) -> Self {
        Self {
            conflict: true,
            version,
            message: "本地表格已更改，请先核对两个版本".into(),
            ..Default::default()
        }
    }
}

struct Cached {
    snapshot: Snapshot,
    aliases: Aliases,
    recent: Mutex<VecDeque<(NaiveDate, Result<usize>)>>,
}

/// A consistent, read-only pair of workbooks for rendering several previews.
/// Delivery always acquires a fresh pair and rechecks file contents.
pub struct Roster {
    duty: Arc<Cached>,
    aliases: Arc<Cached>,
}

impl Roster {
    pub fn preview(&self, target: NaiveDate, template: &str) -> Preview {
        let table = &self.duty.snapshot.table;
        let assignment = {
            // Typing a template should not rescan all dates on every keystroke.
            // A new file hash creates a new Cached instance with an empty index.
            let mut recent = self.duty.recent.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, value)) = recent.iter().find(|(date, _)| *date == target) {
                value.clone()
            } else {
                let value = table.assignment(target);
                recent.push_front((target, value.clone()));
                recent.truncate(8);
                value
            }
        };
        match assignment {
            Ok(i) => table.preview_row(i, &self.aliases.aliases, target, template),
            Err(reason) => Preview::unavailable(target, reason),
        }
    }
}

type Cache = HashMap<Kind, Arc<Cached>>;

pub struct Workbooks {
    dir: PathBuf,
    // Serialize edits, including version checks. One parsed snapshot per file.
    cache: Mutex<Cache>,
}

fn version(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

impl Workbooks {
    pub fn new(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let books = Self {
            dir,
            cache: Mutex::default(),
        };
        for kind in [Kind::Duty, Kind::Alias] {
            let path = books.path(kind);
            if !path.try_exists().map_err(|e| e.to_string())? {
                let data = excel::encode(kind, &kind.sample())?;
                storage::stage(&path, &data)?
                    .persist_noclobber(&path)
                    .map_err(|e| e.error.to_string())?;
            }
        }
        Ok(books)
    }

    pub fn path(&self, kind: Kind) -> PathBuf {
        self.dir.join(kind.file_name())
    }

    fn bytes(&self, kind: Kind) -> Result<Vec<u8>> {
        fs::read(self.path(kind)).map_err(|e| format!("无法读取 {}：{e}", kind.file_name()))
    }

    pub fn read(&self, kind: Kind) -> Result<Table> {
        Ok(self.snapshot(kind)?.table)
    }

    pub fn version(&self, kind: Kind) -> Result<String> {
        Ok(version(&self.bytes(kind)?))
    }

    fn load(&self, cache: &mut Cache, kind: Kind) -> Result<Arc<Cached>> {
        let bytes = self.bytes(kind)?;
        let id = version(&bytes);
        if let Some(cached) = cache.get(&kind)
            && cached.snapshot.version == id
        {
            return Ok(cached.clone());
        }
        let table = excel::parse(kind, &bytes)?;
        let aliases = if kind == Kind::Alias {
            Aliases::new(&table)
        } else {
            Aliases::default()
        };
        let snapshot = Snapshot {
            date_index: table.date_index(),
            table,
            version: id,
        };
        let cached = Arc::new(Cached {
            snapshot,
            aliases,
            recent: Mutex::default(),
        });
        cache.insert(kind, cached.clone());
        Ok(cached)
    }

    pub fn snapshot(&self, kind: Kind) -> Result<Snapshot> {
        let mut cache = self.cache.lock().map_err(|_| "读取表格失败")?;
        Ok(self.load(&mut cache, kind)?.snapshot.clone())
    }

    pub fn roster(&self) -> Result<Roster> {
        let mut cache = self.cache.lock().map_err(|_| "读取表格失败")?;
        Ok(Roster {
            duty: self.load(&mut cache, Kind::Duty)?,
            aliases: self.load(&mut cache, Kind::Alias)?,
        })
    }

    pub(crate) fn preview(&self, target: NaiveDate, template: &str) -> Result<Preview> {
        Ok(self.roster()?.preview(target, template))
    }

    pub fn apply(
        &self,
        request: EditRequest,
        pick: impl FnOnce() -> Result<Option<PathBuf>>,
    ) -> Result<EditResult> {
        let action = match request.action {
            Action::Save(table) => Edit::Save(table),
            Action::Assign { weekdays } => Edit::Assign { weekdays },
            Action::Fill {} => Edit::Fill,
            Action::Import {} => match pick()? {
                Some(path) => Edit::Import(path),
                None => {
                    return Ok(EditResult {
                        canceled: true,
                        ..Default::default()
                    });
                }
            },
        };
        self.edit(request.name, action, &request.version)
    }

    pub fn edit(&self, kind: Kind, edit: Edit, expected: &str) -> Result<EditResult> {
        let mut cache = self.cache.lock().map_err(|_| "读写表格失败")?;
        let current = self.load(&mut cache, kind)?;
        let old = &current.snapshot;
        if expected != old.version {
            return Ok(EditResult::conflict(old.version.clone()));
        }
        let mut result = EditResult {
            success: true,
            version: old.version.clone(),
            ..Default::default()
        };
        let today = Local::now().date_naive();
        let table = match edit {
            Edit::Save(table) => {
                result.message = "表格已保存".into();
                excel::normalize(kind, table)?
            }
            Edit::Import(path) => {
                let bytes = fs::read(path).map_err(|e| format!("无法读取所选文件：{e}"))?;
                let mut table = excel::parse(kind, &bytes)?;
                if table.rows.is_empty() {
                    return Err("文件为空或没有数据行".into());
                }
                if kind == Kind::Duty && table.date_index().is_none() {
                    table.headers.insert(0, "值日日期".into());
                    for row in &mut table.rows {
                        row.insert(0, String::new());
                    }
                }
                result.message = format!("导入成功，共 {} 条记录", table.rows.len());
                table
            }
            Edit::Assign { weekdays } if kind == Kind::Duty => {
                let mut table = old.table.clone();
                result.assigned = table.assign(&weekdays, today)?;
                if result.assigned == 0 {
                    return Ok(EditResult {
                        success: false,
                        message: "没有待分配日期的值日组".into(),
                        ..result
                    });
                }
                result.message = format!("已分配 {} 组的值日日期", result.assigned);
                table
            }
            Edit::Fill if kind == Kind::Duty => {
                let aliases = self.load(&mut cache, Kind::Alias)?;
                let mut table = old.table.clone();
                result.ambiguities = table.fill(&aliases.aliases);
                result.message = if table != old.table {
                    "已填充可确定的姓名"
                } else {
                    "没有可自动替换的姓名"
                }
                .into();
                table
            }
            _ => return Err("此操作仅适用于值日表".into()),
        };
        if kind == Kind::Duty {
            table.validate_dates(today)?;
        }
        if table == old.table {
            return Ok(result);
        }
        result.changed = table
            .rows
            .iter()
            .zip(&old.table.rows)
            .filter(|(a, b)| a != b)
            .count()
            + table.rows.len().abs_diff(old.table.rows.len());
        let path = self.path(kind);
        let bytes = excel::encode(kind, &table)?;
        let staged = storage::stage(&path, &bytes)?;
        // Excel may have replaced the file while we generated the new workbook.
        let latest = self.version(kind)?;
        if latest != expected {
            return Ok(EditResult::conflict(latest));
        }
        storage::commit(&path, staged)?;
        result.version = version(&bytes);
        cache.remove(&kind);
        Ok(result)
    }
}
