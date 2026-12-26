//! Value-only import/export for the first worksheet, compatible with the legacy desktop files.
use crate::{Kind, Result, Table, duty::date_index};
use calamine::{
    Data, ExcelDateTime, ExcelDateTimeType, Reader, Sheets, open_workbook_auto_from_rs,
};
use rust_xlsxwriter::Workbook;
use std::io::Cursor;

pub(crate) fn parse(kind: Kind, bytes: &[u8]) -> Result<Table> {
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|_| "无法识别工作簿，请选择有效的 .xls 或 .xlsx 文件")?;
    let is_1904 = match &workbook {
        Sheets::Xls(book) => book.has_1904_epoch(),
        Sheets::Xlsx(book) => book.has_1904_epoch(),
        _ => return Err("仅支持 .xls 或 .xlsx 文件".into()),
    };
    let range = workbook
        .worksheet_range_at(0)
        .ok_or("工作簿没有工作表")?
        .map_err(|e| format!("无法读取第一个工作表：{e}"))?;
    let mut source = range.rows();
    let headers = source
        .next()
        .ok_or("工作表为空")?
        .iter()
        .map(|cell| text(cell, false, is_1904))
        .collect::<Result<Vec<_>>>()?;
    let date_col = if kind == Kind::Duty {
        date_index(&headers)
    } else {
        None
    };
    let mut rows = Vec::new();
    for (i, row) in source.enumerate() {
        rows.push(
            row.iter()
                .enumerate()
                .map(|(j, cell)| {
                    text(cell, Some(j) == date_col, is_1904)
                        .map_err(|e| format!("第 {} 行第 {} 列：{e}", i + 2, j + 1))
                })
                .collect::<Result<Vec<_>>>()?,
        );
    }
    normalize(kind, Table { headers, rows })
}

fn text(cell: &Data, date_col: bool, is_1904: bool) -> Result<String> {
    let raw = match cell {
        Data::Empty => return Ok(String::new()),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.trim().to_owned(),
        Data::Bool(b) => b.to_string(),
        Data::Int(n) => n.to_string(),
        Data::Float(n) => n.to_string(),
        Data::DateTime(dt) => dt.as_f64().to_string(),
        Data::Error(_) => return Err("单元格中有 Excel 错误，请修正后重试".into()),
    };
    if !date_col {
        return Ok(raw);
    }
    // Excel serials were also stored as five-digit text by older versions.
    let serial = match cell {
        Data::DateTime(dt) if dt.is_datetime() => Some(dt.as_f64()),
        Data::Float(n) if *n >= 100.0 => Some(*n),
        Data::Int(n) if *n >= 100 => Some(*n as f64),
        Data::String(_) if legacy_serial(&raw) => raw.parse::<f64>().ok(),
        Data::DateTimeIso(_) => {
            return Ok(raw
                .split_once('T')
                .map_or(raw.clone(), |(d, _)| d.to_owned()));
        }
        _ => None,
    };
    let Some(serial) = serial else { return Ok(raw) };
    // Excel 1900 erroneously includes 1900-02-29. Ignore the time, including fractional seconds.
    if !(0.0..2_958_466.0).contains(&serial) || (!is_1904 && serial.floor() == 60.0) {
        return Err("Excel 日期无效".into());
    }
    ExcelDateTime::new(serial.floor(), ExcelDateTimeType::DateTime, is_1904)
        .as_datetime()
        .map(|d| d.date().to_string())
        .ok_or_else(|| "Excel 日期无效".into())
}

fn legacy_serial(value: &str) -> bool {
    let (int, frac) = value.split_once('.').unwrap_or((value, "0"));
    int.len() == 5
        && !frac.is_empty()
        && int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
}

pub(crate) fn normalize(kind: Kind, mut table: Table) -> Result<Table> {
    let width = table.headers.len();
    if width == 0 || width > 16_384 || table.headers.iter().all(|s| s.trim().is_empty()) {
        return Err("请检查 Excel 表头".into());
    }
    if table.rows.len() >= 1_048_576 {
        return Err("数据行超过 Excel 工作表上限".into());
    }
    for (i, row) in table.rows.iter().enumerate() {
        if row.len() != width {
            return Err(format!("第 {} 行列数与表头不一致", i + 2));
        }
    }
    for cell in table
        .headers
        .iter_mut()
        .chain(table.rows.iter_mut().flatten())
    {
        if cell.trim().len() != cell.len() {
            *cell = cell.trim().to_owned();
        }
    }
    while table
        .rows
        .last()
        .is_some_and(|row| row.iter().all(String::is_empty))
    {
        table.rows.pop();
    }
    if kind == Kind::Alias {
        let name = table
            .headers
            .iter()
            .position(|h| matches!(h.as_str(), "中文名" | "姓名" | "名字"))
            .unwrap_or(0);
        let alias = table.headers.iter().position(|h| h == "别名").unwrap_or(1);
        if name == alias {
            return Err("别名表需要中文名列，可另设别名列".into());
        }
        for (i, row) in table.rows.iter_mut().enumerate() {
            if row
                .iter()
                .enumerate()
                .any(|(j, v)| j != name && j != alias && !v.is_empty())
            {
                return Err(format!(
                    "第 {} 行包含多余数据，请只保留中文名和别名两列",
                    i + 2
                ));
            }
            let value = row.get(alias).cloned().unwrap_or_default();
            if row[name].is_empty() && !value.is_empty() {
                return Err(format!("第 {} 行缺少中文名", i + 2));
            }
            *row = vec![row[name].clone(), value];
        }
        table.rows.retain(|row| !row[0].is_empty());
        table.headers = vec!["中文名".into(), "别名".into()];
    }
    Ok(table)
}

pub(crate) fn encode(kind: Kind, table: &Table) -> Result<Vec<u8>> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet
        .set_name(match kind {
            Kind::Duty => "值日表",
            Kind::Alias => "别名表",
        })
        .map_err(|e| e.to_string())?;
    for (col, label) in table.headers.iter().enumerate() {
        let width = match label.as_str() {
            "星期" | "组次" => 8.0,
            "备注" | "注" => 20.0,
            _ if label.contains("日期") || label.contains("时间") => 26.0,
            _ => 14.0,
        };
        sheet
            .set_column_width(col as u16, width)
            .map_err(|e| e.to_string())?;
    }
    for (i, row) in std::iter::once(&table.headers)
        .chain(&table.rows)
        .enumerate()
    {
        for (j, value) in row.iter().enumerate() {
            if !value.is_empty() {
                sheet
                    .write_string(i as u32, j as u16, value)
                    .map_err(|e| format!("第 {} 行写入失败：{e}", i + 1))?;
            }
        }
    }
    book.save_to_buffer().map_err(|e| e.to_string())
}
