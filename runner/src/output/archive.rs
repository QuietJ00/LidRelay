//! Inspect archive entries in memory. Archive paths are never opened or extracted.
use super::*;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

const LIMIT: usize = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;

#[repr(C)]
struct Stream {
    input: *const u8,
    available_in: c_uint,
    total_in: c_ulong,
    output: *mut u8,
    available_out: c_uint,
    total_out: c_ulong,
    message: *const c_char,
    state: *mut c_void,
    allocate: Option<unsafe extern "C" fn(*mut c_void, c_uint, c_uint) -> *mut c_void>,
    free: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

#[link(name = "z")]
extern "C" {
    fn zlibVersion() -> *const c_char;
    fn inflateInit2_(
        stream: *mut Stream,
        window: c_int,
        version: *const c_char,
        size: c_int,
    ) -> c_int;
    fn inflate(stream: *mut Stream, flush: c_int) -> c_int;
    fn inflateEnd(stream: *mut Stream) -> c_int;
    fn crc32(initial: c_ulong, input: *const u8, size: c_uint) -> c_ulong;
}

pub(super) fn crc(bytes: &[u8]) -> u32 {
    crc_after(0, bytes)
}

/// Continues a checksum over the next part of the data.
pub(crate) fn crc_after(initial: u32, bytes: &[u8]) -> u32 {
    // Inputs are bounded below the zlib unsigned length limit.
    unsafe { crc32(initial.into(), bytes.as_ptr(), bytes.len() as c_uint) as u32 }
}

fn inflate_entry(input: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; size + 1];
    // zlib's null allocator callbacks select its default allocator. The buffers live
    // through inflateEnd and lengths include a spare byte to detect excess output.
    let mut stream: Stream = unsafe { std::mem::zeroed() };
    stream.input = input.as_ptr();
    stream.available_in = input.len().try_into().ok()?;
    stream.output = bytes.as_mut_ptr();
    stream.available_out = bytes.len().try_into().ok()?;
    unsafe {
        if inflateInit2_(
            &mut stream,
            -15,
            zlibVersion(),
            std::mem::size_of::<Stream>() as c_int,
        ) != 0
        {
            return None;
        }
        let result = inflate(&mut stream, 4);
        inflateEnd(&mut stream);
        if result != 1
            || stream.total_out as usize != size
            || stream.total_in as usize != input.len()
        {
            return None;
        }
    }
    bytes.truncate(size);
    Some(bytes)
}

fn u16_at(bytes: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(i..i.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn u32_at(bytes: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn safe_entry(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && !name.trim_end_matches('/').is_empty()
        && name
            .strip_suffix('/')
            .unwrap_or(name)
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
}

struct Entry<'a> {
    name: &'a str,
    from: usize,
    data: &'a [u8],
    end: usize,
    method: usize,
    length: usize,
    crc: u32,
}

fn directory(bytes: &[u8], deck: bool) -> Option<Vec<Entry<'_>>> {
    let end = (bytes.len().saturating_sub(65_557)..=bytes.len().checked_sub(22)?)
        .rev()
        .find(|&i| {
            bytes.get(i..i + 4) == Some(b"PK\x05\x06")
                && u16_at(bytes, i + 20) == Some(bytes.len() - i - 22)
        })?;
    if u16_at(bytes, end + 4)? != 0 || u16_at(bytes, end + 6)? != 0 {
        return None;
    }
    let count = u16_at(bytes, end + 10)?;
    if !(1..=MAX_ENTRIES).contains(&count) || u16_at(bytes, end + 8)? != count {
        return None;
    }
    let start = u32_at(bytes, end + 16)?;
    if start.checked_add(u32_at(bytes, end + 12)?)? != end {
        return None;
    }
    let mut cursor = start;
    let mut total = 0usize;
    let max_total = if deck { super::DECK_LIMIT } else { LIMIT };
    let mut names = BTreeSet::new();
    let mut items = Vec::new();
    for _ in 0..count {
        let h = bytes.get(cursor..cursor.checked_add(46)?)?;
        if &h[..4] != b"PK\x01\x02" || u16_at(h, 34)? != 0 {
            return None;
        }
        let flags = u16_at(h, 8)?;
        let method = u16_at(h, 10)?;
        if flags & !0x080e != 0 || !matches!(method, 0 | 8) {
            return None;
        }
        let crc = u32_at(h, 16)? as u32;
        let packed = u32_at(h, 20)?;
        let length = u32_at(h, 24)?;
        total = total.checked_add(length)?;
        if total > max_total || (deck && length > 64 * 1024 * 1024) {
            return None;
        }
        let n = u16_at(h, 28)?;
        let name_start = cursor + 46;
        let name = std::str::from_utf8(bytes.get(name_start..name_start + n)?).ok()?;
        if !safe_entry(name) || !names.insert(name) {
            return None;
        }
        if h[5] == 3 && !matches!(u32_at(h, 38)? >> 28, 0 | 4 | 8) {
            return None;
        }
        cursor = name_start + n + u16_at(h, 30)? + u16_at(h, 32)?;
        if cursor > end {
            return None;
        }

        let from = u32_at(h, 42)?;
        if from >= start {
            return None;
        }
        let local = bytes.get(from..from.checked_add(30)?)?;
        if &local[..4] != b"PK\x03\x04"
            || u16_at(local, 6)? != flags
            || u16_at(local, 8)? != method
            || u16_at(local, 26)? != n
            || bytes.get(from + 30..from + 30 + n)? != name.as_bytes()
        {
            return None;
        }
        let start_data = from + 30 + n + u16_at(local, 28)?;
        let mut end_data = start_data.checked_add(packed)?;
        let data = bytes.get(start_data..end_data)?;
        if flags & 8 != 0 {
            let no_signature = u32_at(bytes, end_data)? == crc as usize
                && u32_at(bytes, end_data + 4)? == packed
                && u32_at(bytes, end_data + 8)? == length;
            if !no_signature {
                if bytes.get(end_data..end_data + 4) != Some(b"PK\x07\x08") {
                    return None;
                }
                end_data += 4;
            }
            if u32_at(bytes, end_data)? != crc as usize
                || u32_at(bytes, end_data + 4)? != packed
                || u32_at(bytes, end_data + 8)? != length
            {
                return None;
            }
            end_data += 12;
        } else if u32_at(local, 14)? != crc as usize
            || u32_at(local, 18)? != packed
            || u32_at(local, 22)? != length
        {
            return None;
        }
        if end_data > start {
            return None;
        }
        items.push(Entry {
            name,
            from,
            data,
            end: end_data,
            method,
            length,
            crc,
        });
    }
    if cursor != end {
        return None;
    }
    let mut order: Vec<_> = items.iter().map(|e| (e.from, e.end)).collect();
    order.sort_unstable();
    if order.first()?.0 != 0
        || order.last()?.1 != start
        || order.windows(2).any(|w| w[0].1 != w[1].0)
    {
        return None;
    }
    Some(items)
}

struct Xml<'a> {
    local: &'a str,
    attrs: &'a str,
    parent: &'a str,
    depth: usize,
    content: &'a str,
}

fn xml(text: &str, visit: &mut impl FnMut(Xml<'_>)) -> Option<String> {
    let mut text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut stack: Vec<&str> = Vec::new();
    let mut root = None;
    while !text.is_empty() {
        let split = text.find('<').unwrap_or(text.len());
        if stack.is_empty() && !text[..split].trim().is_empty() {
            return None;
        }
        text = &text[split..];
        if text.is_empty() {
            break;
        }
        if let Some(rest) = text.strip_prefix("<!--") {
            text = &rest[rest.find("-->")? + 3..];
            continue;
        }
        if let Some(rest) = text.strip_prefix("<?") {
            text = &rest[rest.find("?>")? + 2..];
            continue;
        }
        if let Some(rest) = text.strip_prefix("<![CDATA[") {
            if stack.is_empty() {
                return None;
            }
            text = &rest[rest.find("]]>")? + 3..];
            continue;
        }
        if text.starts_with("<!") {
            return None;
        }
        let mut quote = None;
        let mut end = None;
        for (i, c) in text[1..].char_indices() {
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c);
            } else if c == '>' {
                end = Some(i + 1);
                break;
            } else if c == '<' {
                return None;
            }
        }
        let end = end?;
        let tag = &text[1..end];
        text = &text[end + 1..];
        if let Some(closing) = tag.strip_prefix('/') {
            if stack.pop()? != closing.trim_end() {
                return None;
            }
            continue;
        }
        let (tag, closed) = tag
            .strip_suffix('/')
            .map_or((tag, false), |t| (t.trim_end(), true));
        let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let name = &tag[..name_end];
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.'))
        {
            return None;
        }
        let local = name.rsplit(':').next()?;
        if stack.is_empty() && root.replace(local.to_owned()).is_some() {
            return None;
        }
        let attrs = tag[name_end..].trim();
        // Check quoted attributes without expanding entities or following relationships.
        let mut tail = attrs;
        let mut keys = BTreeSet::new();
        while !tail.is_empty() {
            let (key, value) = tail.split_once('=')?;
            let key = key.trim_end();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.'))
                || !keys.insert(key)
            {
                return None;
            }
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
            let rest = &value[1..];
            let stop = rest.find(quote)?;
            if rest[..stop].contains('<') {
                return None;
            }
            tail = &rest[stop + 1..];
            if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
                return None;
            }
            tail = tail.trim_start();
        }
        let parent = stack
            .last()
            .and_then(|x| x.rsplit(':').next())
            .unwrap_or("");
        visit(Xml {
            local,
            attrs,
            parent,
            depth: stack.len(),
            content: if closed {
                ""
            } else {
                text.split_once('<').map_or("", |(content, _)| content)
            },
        });
        if !closed {
            if stack.len() == 128 {
                return None;
            }
            stack.push(name);
        }
    }
    stack.is_empty().then_some(root).flatten()
}

fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    static ATTR: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#));
    ATTR.captures_iter(attrs)
        .find(|c| c.get(1).is_some_and(|m| m.as_str() == key))
        .and_then(|c| c.get(2).or_else(|| c.get(3)))
        .map(|m| m.as_str())
}

#[derive(Default)]
struct SlideShape {
    kind: String,
    location: Option<(i64, i64)>,
    extent: Option<(i64, i64)>,
    transform_depth: Option<usize>,
    rotated: bool,
    has_text: bool,
}

impl SlideShape {
    fn observe(&mut self, tag: &Xml<'_>) {
        match (tag.local, tag.parent) {
            ("xfrm", "spPr") => {
                self.transform_depth = Some(tag.depth);
                self.rotated = attr(tag.attrs, "rot").is_some_and(|rot| rot != "0");
            }
            ("off", "xfrm") if self.transform_depth.is_some_and(|d| d + 1 == tag.depth) => {
                self.location = coordinates(tag.attrs, "x", "y");
            }
            ("ext", "xfrm") if self.transform_depth.is_some_and(|d| d + 1 == tag.depth) => {
                self.extent = coordinates(tag.attrs, "cx", "cy");
            }
            ("t", "r") if !tag.content.trim().is_empty() => self.has_text = true,
            _ => (),
        }
    }

    fn outside(&self, width: i64, height: i64, allow_image_bleed: bool) -> bool {
        if self.rotated || (self.kind != "pic" && !self.has_text) {
            return false;
        }
        let (Some((x, y)), Some((w, h))) = (self.location, self.extent) else {
            return false;
        };
        let slack = 25_400; // 2 pt, matching the tolerance of the original text-box check.
        w < 0
            || h < 0
            || ((!allow_image_bleed || self.kind != "pic")
                && (x < -slack
                    || y < -slack
                    || x.saturating_add(w) > width.saturating_add(slack)
                    || y.saturating_add(h) > height.saturating_add(slack)))
    }
}

fn coordinates(attrs: &str, x: &str, y: &str) -> Option<(i64, i64)> {
    Some((attr(attrs, x)?.parse().ok()?, attr(attrs, y)?.parse().ok()?))
}

/// How wide a Word table is according to the file. The macOS preview ignores this.
#[derive(Default)]
struct TableWidth {
    kind: String,
    value: i64,
    columns: Vec<i64>,
}

#[derive(Default)]
struct WordTables {
    /// Page width and side margins of every section.
    sections: Vec<(i64, i64)>,
    rows: Vec<TableWidth>,
    /// Some text runs in several columns, so the page does not tell how much room a table has.
    split: bool,
    /// The outermost open table, and an element whose content does not count.
    table: Option<usize>,
    skip: Option<usize>,
}

pub(super) const TABLES: &str = "Table widths stored in the file";

impl WordTables {
    fn observe(&mut self, tag: &Xml<'_>) {
        for open in [&mut self.table, &mut self.skip] {
            if open.is_some_and(|depth| tag.depth <= depth) {
                *open = None;
            }
        }
        if self.skip.is_some() {
            return;
        }
        // Damaged files can hold any number. No page is wider than this.
        let number = |key: &str| {
            attr(tag.attrs, key)
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(0, 1_000_000)
        };
        match (tag.parent, tag.local) {
            // The layout from before a tracked change.
            (_, change) if change.ends_with("Change") => self.skip = Some(tag.depth),
            (_, "sectPr") => self.sections.push((0, 0)),
            ("sectPr", "pgSz") => {
                if let Some(section) = self.sections.last_mut() {
                    section.0 = number("w:w");
                }
            }
            ("sectPr", "pgMar") => {
                if let Some(section) = self.sections.last_mut() {
                    section.1 = number("w:left") + number("w:right");
                }
            }
            ("sectPr", "cols") => self.split |= number("w:num") > 1,
            // A table in a cell is measured against that cell, whose width is not known here.
            (_, "tbl") if self.table.is_some() || self.rows.len() == 40 => {
                self.skip = Some(tag.depth);
            }
            (_, "tbl") => {
                self.table = Some(tag.depth);
                self.rows.push(TableWidth::default());
            }
            ("tblPr", "tblW") => {
                if let Some(table) = self.rows.last_mut() {
                    table.kind = attr(tag.attrs, "w:type").unwrap_or("auto").into();
                    table.value = number("w:w");
                    // Newer files may write "50%" instead of fiftieths of a percent.
                    let share = attr(tag.attrs, "w:w").and_then(|v| v.strip_suffix('%'));
                    if let Some(share) = share.and_then(|v| v.parse::<f64>().ok()) {
                        table.kind = "pct".into();
                        table.value = (share.clamp(0.0, 20_000.0) * 50.0) as i64;
                    }
                }
            }
            ("tblGrid", "gridCol") => {
                if let Some(table) = self.rows.last_mut() {
                    table.columns.push(number("w:w"));
                }
            }
            _ => (),
        }
    }

    fn note(&self) -> Option<String> {
        let area = self
            .sections
            .first()
            .map(|(page, margins)| page - margins)?;
        // With different sections it is not known which one a table belongs to.
        if area <= 0 || self.split || self.sections.iter().any(|(p, m)| p - m != area) {
            return None;
        }
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, table)| {
                let grid: i64 = table.columns.iter().sum();
                let width = match table.kind.as_str() {
                    "pct" => table.value / 50,
                    "dxa" if table.value > 0 => table.value.saturating_mul(100) / area,
                    _ => grid.saturating_mul(100) / area,
                };
                (width > 0 && grid > 0).then(|| {
                    let columns: Vec<_> = table
                        .columns
                        .iter()
                        .take(20)
                        .map(|c| (c * 100 / grid).to_string())
                        .collect();
                    format!(
                        "table {} is {width}% of the text area, columns {}%",
                        i + 1,
                        columns.join("/")
                    )
                })
            })
            .take(12)
            .collect();
        (!rows.is_empty()).then(|| format!("{TABLES}: {}", rows.join("; ")))
    }
}

pub(super) fn validate(bytes: &[u8], format: &str, allow_image_bleed: bool) -> Result<String> {
    let entries = directory(bytes, allow_image_bleed && format == "pptx")
        .ok_or("손상되었거나 지원하지 않는 ZIP 구조입니다.")?;
    let (main, root) = match format {
        "pptx" => ("ppt/presentation.xml", "presentation"),
        "docx" => ("word/document.xml", "document"),
        "xlsx" => ("xl/workbook.xml", "workbook"),
        _ => ("", ""),
    };
    let mut parts = BTreeSet::new();
    let mut evidence = Vec::new();
    let mut units = 0;
    let mut relationships = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut slide_size = None;
    let mut slide_shapes = Vec::new();
    let mut shape_budget = 300_000usize;
    let mut tables = WordTables::default();
    for e in &entries {
        if e.name.split('/').any(|part| {
            SENSITIVE.is_match(part)
                && !word(
                    "vendor node_modules dist build coverage fixtures_private",
                    part,
                )
        }) {
            return Err("압축 파일에 민감한 경로가 포함됐습니다.".into());
        }
        let inflated;
        let data = if e.method == 0 && e.data.len() == e.length {
            e.data
        } else if e.method == 8 {
            inflated =
                inflate_entry(e.data, e.length).ok_or("ZIP 압축 데이터를 열 수 없습니다.")?;
            &inflated
        } else {
            return Err("ZIP entry length mismatch".into());
        };
        if crc(data) != e.crc {
            return Err("ZIP 무결성 검사에 실패했습니다.".into());
        }
        if SECRET.is_match(data) {
            return Err("압축 파일에 민감정보가 포함됐습니다.".into());
        }
        if !main.is_empty() && matches!(ext(e.name).as_str(), "xml" | "rels") {
            let text = std::str::from_utf8(data).map_err(|_| "Office XML must be UTF-8")?;
            let staff = e.name.starts_with("xl/worksheets/") && e.name.ends_with(".xml");
            let main_rel = format!(
                "{}/_rels/{}.rels",
                main.split_once('/').map_or("", |p| p.0),
                leaf(main)
            );
            let mut defect = None;
            let slide = format == "pptx"
                && e.name.starts_with("ppt/slides/")
                && !e.name["ppt/slides/".len()..].contains('/');
            let mut shapes: Vec<SlideShape> = Vec::new();
            let mut content = String::new();
            let mut shape_depth = None;
            let found = xml(text, &mut |tag| {
                if format == "pptx" && e.name == main && tag.local == "sldSz" {
                    slide_size = coordinates(tag.attrs, "cx", "cy");
                }
                if format == "docx" && e.name == main {
                    tables.observe(&tag);
                }
                if slide {
                    if shape_depth.is_some_and(|depth| tag.depth <= depth) {
                        shape_depth = None;
                    }
                    if tag.parent == "spTree"
                        && matches!(tag.local, "pic" | "sp")
                        && shapes.len() < 1000
                    {
                        shapes.push(SlideShape {
                            kind: tag.local.into(),
                            ..SlideShape::default()
                        });
                        shape_depth = Some(tag.depth);
                    }
                    if shape_depth.is_some() {
                        if let Some(shape) = shapes.last_mut() {
                            shape.observe(&tag);
                        }
                    }
                }
                if content.len() < 2400 {
                    if word("t v", tag.local) && !tag.content.trim().is_empty() {
                        content.push_str(&clean(tag.content.trim(), 160));
                        content.push(' ');
                    } else if tag.local == "sheet" {
                        if let Some(name) = attr(tag.attrs, "name") {
                            content.push_str(&clean(name, 160));
                            content.push(' ');
                        }
                    }
                }
                if staff && tag.local == "c" && attr(tag.attrs, "t") == Some("e") {
                    defect = Some(format!(
                        "{}: {} formula error",
                        e.name,
                        attr(tag.attrs, "r").unwrap_or("cell")
                    ));
                }
                if staff
                    && tag.local == "row"
                    && attr(tag.attrs, "ht")
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some_and(|h| !(0.0..=409.0).contains(&h))
                {
                    defect = Some(format!(
                        "{}: row {} height exceeds Excel limits",
                        e.name,
                        attr(tag.attrs, "r").unwrap_or("?")
                    ));
                }
                if e.name == main
                    && ((tag.local == "sldId" && tag.parent == "sldIdLst")
                        || (tag.local == "sheet" && tag.parent == "sheets")
                        || (format == "docx" && tag.local == "body"))
                {
                    units += 1;
                    if let Some(id) = attr(tag.attrs, "r:id") {
                        ids.insert(id.to_owned());
                    }
                }
                if e.name == main_rel
                    && tag.local == "Relationship"
                    && attr(tag.attrs, "TargetMode") != Some("External")
                {
                    if let (Some(id), Some(target)) =
                        (attr(tag.attrs, "Id"), attr(tag.attrs, "Target"))
                    {
                        let path = if let Some(target) = target.strip_prefix('/') {
                            target.to_owned()
                        } else {
                            format!("{}/{target}", main.split_once('/').map_or("", |p| p.0))
                        };
                        if safe_entry(&path) {
                            relationships.insert(id.to_owned(), path);
                        }
                    }
                }
            })
            .ok_or_else(|| format!("손상된 Office XML: {}", clean(e.name, 180)))?;
            if let Some(defect) = defect {
                return Err(defect);
            }
            let expected = if e.name == main {
                Some(root)
            } else if e.name == "[Content_Types].xml" {
                Some("Types")
            } else if e.name.ends_with(".rels") {
                Some("Relationships")
            } else if staff {
                Some("worksheet")
            } else {
                None
            };
            if expected.is_some_and(|expected| expected != found) {
                return Err(format!("잘못된 Office XML 루트: {}", clean(e.name, 180)));
            }
            if slide && found == "sld" {
                // Bound retained geometry, not the number of slides.
                shapes.truncate(shape_budget);
                shape_budget -= shapes.len();
                slide_shapes.push((e.name, shapes));
            }
            if !content.is_empty() && evidence.len() < 60 {
                evidence.push(format!("{}: {}", e.name, content.trim()));
            }
        }
        parts.insert(e.name);
    }
    if !main.is_empty() {
        if !parts.contains(main)
            || !parts.contains("[Content_Types].xml")
            || !parts.contains("_rels/.rels")
            || units == 0
        {
            return Err("Office 문서의 필수 구성 요소가 없거나 비어 있습니다.".into());
        }
        if format != "docx"
            && (ids.len() != units
                || ids.iter().any(|id| {
                    relationships
                        .get(id)
                        .is_none_or(|target| !parts.contains(target.as_str()))
                }))
        {
            return Err("슬라이드 또는 워크시트 관계가 손상됐습니다.".into());
        }
    }
    if let Some((width, height)) = slide_size {
        if width <= 0 || height <= 0 {
            return Err("Invalid PowerPoint slide dimensions".into());
        }
        for (name, shapes) in slide_shapes {
            if let Some(index) = shapes
                .iter()
                .position(|shape| shape.outside(width, height, allow_image_bleed))
            {
                return Err(format!("{name}: shape {} is outside the slide", index + 1));
            }
        }
    }
    if let Some(note) = tables.note() {
        evidence.insert(0, note);
    }
    Ok(if main.is_empty() {
        format!(
            "ZIP {} entries: {}",
            entries.len(),
            entries
                .iter()
                .take(25)
                .map(|e| clean(e.name, 180))
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        format!(
            "{} · {} units\n{}",
            format.to_uppercase(),
            units,
            evidence.join("\n")
        )
    })
}
