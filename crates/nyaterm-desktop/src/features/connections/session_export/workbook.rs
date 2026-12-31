use nyaterm_core::session_export::{FieldValue, protocol_name};
use nyaterm_i18n::t;
use nyaterm_store::session_export::{ExportData, ExportRow};
use rust_xlsxwriter::{Format, Workbook, Worksheet, XlsxError};
use std::collections::BTreeMap;
use std::io::Write;
use time::{OffsetDateTime, macros::format_description};

const COMMON: &[&str] = &[
    "id", "group", "name", "protocol", "address", "port", "username", "auth",
];
const MAX_ROWS: usize = 1_048_575;

struct Styles {
    header: Format,
    body: [Format; 2],
}

impl Styles {
    fn new() -> Self {
        let body = Format::new().set_text_wrap();
        Self {
            header: Format::new()
                .set_bold()
                .set_font_color("#FFFFFF")
                .set_background_color("#17365D"),
            body: [body.clone(), body.set_background_color("#EAF1F8")],
        }
    }
}

struct Sheet<'a> {
    sheet: &'a mut Worksheet,
    styles: &'a Styles,
    row: u32,
    col: u16,
}

impl<'a> Sheet<'a> {
    fn new(
        book: &'a mut Workbook,
        styles: &'a Styles,
        locale: &str,
        name: &str,
        headers: &[&str],
        count: usize,
        secret: bool,
    ) -> Result<Self, XlsxError> {
        if count > MAX_ROWS {
            return Err(XlsxError::RowColumnLimitError);
        }
        let sheet = book.add_worksheet();
        sheet
            .set_name(name)?
            .set_freeze_panes(1, 0)?
            .set_row_height(0, 23)?;
        if secret {
            sheet.set_tab_color("#BF3030");
        }
        if count > 0 {
            sheet.autofilter(0, 0, count as u32, headers.len() as u16 - 1)?;
        }
        for (i, key) in headers.iter().enumerate() {
            let title = t!(format!("excel.{key}"), locale = locale);
            let width: f64 = match *key {
                "keys" => 80.,
                "notes" | "group" | "address" | "passwords" | "passphrases" => 36.,
                "name" | "username" | "keyName" | "tags" => 26.,
                "port" | "id" => 11.,
                _ => 22.,
            };
            let header_width = title
                .chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
                + 5;
            sheet
                .set_column_width(i as u16, width.max(header_width as f64))?
                .write_string_with_format(0, i as u16, title.as_ref(), &styles.header)?;
        }
        Ok(Self {
            sheet,
            styles,
            row: 0,
            col: 0,
        })
    }

    fn next(&mut self) {
        self.row += 1;
        self.col = 0;
    }

    fn style(&self) -> &'a Format {
        &self.styles.body[(self.row as usize - 1) % 2]
    }

    // Explicit string cells prevent formula/link interpretation and preserve
    // identifiers, leading zeros and whitespace (including in passwords).
    fn text(&mut self, s: &str) -> Result<(), XlsxError> {
        if s.encode_utf16().count() > 32767 {
            return Err(XlsxError::MaxStringLengthExceeded);
        }
        self.sheet
            .write_string_with_format(self.row, self.col, s, self.style())?;
        self.col += 1;
        Ok(())
    }

    fn number(&mut self, n: u32) -> Result<(), XlsxError> {
        self.sheet
            .write_number_with_format(self.row, self.col, n, self.style())?;
        self.col += 1;
        Ok(())
    }

    fn common(&mut self, index: usize, row: &ExportRow) -> Result<(), XlsxError> {
        self.next();
        let info = &row.info;
        self.text(&format!("C{:04}", index + 1))?;
        self.text(&info.group)?;
        self.text(&info.name)?;
        self.text(protocol_name(info.protocol))?;
        self.text(&info.address)?;
        if let Some(port) = info.port {
            self.number(port.into())?;
        } else {
            self.text("")?;
        }
        self.text(&info.username)?;
        self.text(&info.auth)
    }
}

fn timestamp(ms: Option<u64>) -> String {
    ms.and_then(|ms| OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok())
        .and_then(|date| {
            date.format(format_description!(
                "[year]-[month]-[day] [hour]:[minute]:[second] UTC"
            ))
            .ok()
        })
        .unwrap_or_default()
}

pub(super) fn write(
    data: &ExportData,
    locale: &str,
    output: impl Write + Send,
) -> Result<(), XlsxError> {
    let mut book = Workbook::new();
    let styles = Styles::new();
    let mut headers = COMMON.to_vec();
    if data.options.notes {
        headers.extend(["tags", "notes"]);
    }
    headers.extend(["created", "updated", "used"]);
    let mut overview = Sheet::new(
        &mut book,
        &styles,
        locale,
        &t!("excel.overview", locale = locale),
        &headers,
        data.rows.len(),
        false,
    )?;
    let mut by_protocol = BTreeMap::<_, Vec<_>>::new();
    for (i, row) in data.rows.iter().enumerate() {
        overview.common(i, row)?;
        if data.options.notes {
            overview.text(&row.info.tags)?;
            overview.text(&row.info.notes)?;
        }
        for value in row.info.timestamps {
            overview.text(&timestamp(value))?;
        }
        if data.options.details {
            by_protocol
                .entry(row.info.protocol)
                .or_default()
                .push((i, row));
        }
    }
    for (protocol, rows) in by_protocol {
        let mut headers = COMMON.to_vec();
        headers.extend(rows[0].1.info.details.iter().map(|(key, _)| *key));
        let mut sheet = Sheet::new(
            &mut book,
            &styles,
            locale,
            protocol_name(protocol),
            &headers,
            rows.len(),
            false,
        )?;
        for (i, row) in rows {
            sheet.common(i, row)?;
            for (_, value) in &row.info.details {
                match value {
                    FieldValue::Text(s) => sheet.text(s)?,
                    FieldValue::Empty => sheet.text("")?,
                    FieldValue::Number(n) => sheet.number(*n)?,
                    FieldValue::Flag(b) => {
                        sheet.sheet.write_boolean_with_format(
                            sheet.row,
                            sheet.col,
                            *b,
                            sheet.style(),
                        )?;
                        sheet.col += 1;
                    }
                }
            }
        }
    }
    let secrets = data.options.secrets;
    if secrets.any() {
        let mut headers = vec!["id", "name", "username"];
        if secrets.passwords {
            headers.push("passwords");
        }
        if secrets.keys || secrets.passphrases {
            headers.push("keyId");
        }
        let mut sheet = Sheet::new(
            &mut book,
            &styles,
            locale,
            &t!("excel.credentials", locale = locale),
            &headers,
            data.rows.len(),
            true,
        )?;
        for (i, row) in data.rows.iter().enumerate() {
            sheet.next();
            sheet.text(&format!("C{:04}", i + 1))?;
            sheet.text(&row.info.name)?;
            sheet.text(&row.info.username)?;
            if secrets.passwords {
                sheet.text(row.password.as_deref().unwrap_or_default())?;
            }
            if secrets.keys || secrets.passphrases {
                sheet.text(
                    &row.key_index
                        .map(|k| format!("K{:04}", k + 1))
                        .unwrap_or_default(),
                )?;
            }
        }
    }
    if secrets.keys || secrets.passphrases {
        let mut headers = vec!["keyId", "keyName"];
        if secrets.keys {
            headers.push("keys");
        }
        if secrets.passphrases {
            headers.push("passphrases");
        }
        let mut sheet = Sheet::new(
            &mut book,
            &styles,
            locale,
            &t!("excel.keySheet", locale = locale),
            &headers,
            data.keys.len(),
            true,
        )?;
        for (i, key) in data.keys.iter().enumerate() {
            sheet.next();
            sheet.text(&format!("K{:04}", i + 1))?;
            sheet.text(&key.name)?;
            if secrets.keys {
                sheet.text(key.key.as_deref().unwrap_or_default())?;
            }
            if secrets.passphrases {
                sheet.text(key.passphrase.as_deref().unwrap_or_default())?;
            }
        }
    }
    book.save_to_writer(output)
}
